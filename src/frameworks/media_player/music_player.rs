/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `MPMusicPlayerController` etc.
//!
//! Plays songs from the host music library (see [super::itunes_library]).
//! Songs are decoded a little at a time with [crate::audio::SymphoniaStream]
//! and streamed to an OpenAL source from [handle_player], which the run loop
//! calls regularly.

use super::itunes_library;
use super::media_entity::{item_for_track, track_of_item};
use super::media_item_collection::CollectionHostObject;
use crate::audio::openal as al;
use crate::audio::openal::al_types::*;
use crate::audio::SymphoniaStream;
use crate::dyld::{ConstantExports, HostConstant};
use crate::frameworks::foundation::{NSInteger, NSTimeInterval};
use crate::objc::{id, msg, nil, objc_classes, ClassExports, HostObject, NSZonePtr};
use crate::Environment;
use std::collections::VecDeque;

pub const MPMusicPlayerControllerNowPlayingItemDidChangeNotification: &str =
    "MPMusicPlayerControllerNowPlayingItemDidChangeNotification";
pub const MPMusicPlayerControllerPlaybackStateDidChangeNotification: &str =
    "MPMusicPlayerControllerPlaybackStateDidChangeNotification";

/// `NSNotificationName` values.
pub const CONSTANTS: ConstantExports = &[
    (
        "_MPMusicPlayerControllerNowPlayingItemDidChangeNotification",
        HostConstant::NSString(MPMusicPlayerControllerNowPlayingItemDidChangeNotification),
    ),
    (
        "_MPMusicPlayerControllerPlaybackStateDidChangeNotification",
        HostConstant::NSString(MPMusicPlayerControllerPlaybackStateDidChangeNotification),
    ),
];

type MPMusicPlaybackState = NSInteger;
const MPMusicPlaybackStateStopped: MPMusicPlaybackState = 0;
const MPMusicPlaybackStatePlaying: MPMusicPlaybackState = 1;
const MPMusicPlaybackStatePaused: MPMusicPlaybackState = 2;

type MPMusicRepeatMode = NSInteger;
const MPMusicRepeatModeDefault: MPMusicRepeatMode = 0;
const MPMusicRepeatModeOne: MPMusicRepeatMode = 2;
const MPMusicRepeatModeAll: MPMusicRepeatMode = 3;

type MPMusicShuffleMode = NSInteger;
const MPMusicShuffleModeSongs: MPMusicShuffleMode = 2;
const MPMusicShuffleModeAlbums: MPMusicShuffleMode = 3;

// Not in the touchHLE OpenAL wrapper's list of constants.
const AL_GAIN: ALenum = 0x100A;
const AL_SAMPLE_OFFSET: ALenum = 0x1025;

/// Length of audio in each OpenAL buffer.
const BUFFER_SECONDS: f64 = 0.25;
/// How many OpenAL buffers to keep queued, i.e. how far ahead to decode.
const BUFFER_COUNT: usize = 6;

pub struct State {
    /// The shared `MPMusicPlayerController` (never deallocated).
    controller: id,
    /// The track indices to play, in the order they will be played.
    queue: Vec<usize>,
    /// The track indices in the order they were given (for unshuffling).
    unshuffled_queue: Vec<usize>,
    index: usize,
    repeat_mode: MPMusicRepeatMode,
    shuffle_mode: MPMusicShuffleMode,
    volume: f32,
    playback_state: MPMusicPlaybackState,
    stream: Option<SymphoniaStream>,
    stream_ended: bool,
    /// Decoded audio not yet put into an OpenAL buffer:
    /// (16-bit PCM bytes, sample rate, channels).
    pending: Option<(Vec<u8>, u32, u32)>,
    al_source: Option<ALuint>,
    al_free_buffers: Vec<ALuint>,
    /// OpenAL buffers in the source's queue: (buffer, frames, sample rate).
    queued: VecDeque<(ALuint, u64, u32)>,
    /// Playback position (seconds) at the start of the first queued buffer.
    position_base: f64,
}
impl Default for State {
    fn default() -> Self {
        State {
            controller: nil,
            queue: Vec::new(),
            unshuffled_queue: Vec::new(),
            index: 0,
            repeat_mode: MPMusicRepeatModeDefault,
            shuffle_mode: 0,
            volume: 1.0,
            playback_state: MPMusicPlaybackStateStopped,
            stream: None,
            stream_ended: false,
            pending: None,
            al_source: None,
            al_free_buffers: Vec::new(),
            queued: VecDeque::new(),
            position_base: 0.0,
        }
    }
}

struct MusicPlayerHostObject;
impl HostObject for MusicPlayerHostObject {}

/// Run `f` with the player state and the (current) internal OpenAL context.
fn with_al<R>(env: &mut Environment, f: impl FnOnce(&mut State, &al::OpenAL) -> R) -> R {
    let framework_state: &mut crate::frameworks::State = &mut env.framework_state;
    let context = framework_state
        .audio_toolbox
        .make_al_context_current(env.openal_manager.as_mut());
    let state = &mut framework_state.media_player.music_player;
    f(state, &context)
}

impl State {
    fn ensure_source(&mut self, context: &al::OpenAL) -> ALuint {
        if let Some(source) = self.al_source {
            return source;
        }
        let mut source = 0;
        unsafe {
            context.GenSources(1, &mut source);
            context.Sourcef(source, AL_GAIN, self.volume);
        }
        self.al_source = Some(source);
        source
    }

    /// Stop the OpenAL source and take all buffers off it.
    fn flush_al(&mut self, context: &al::OpenAL) {
        if let Some(source) = self.al_source {
            unsafe {
                context.SourceStop(source);
                let mut processed: ALint = 0;
                context.GetSourcei(source, al::AL_BUFFERS_PROCESSED, &mut processed);
                for _ in 0..processed {
                    let mut buffer = 0;
                    context.SourceUnqueueBuffers(source, 1, &mut buffer);
                }
            }
        }
        for (buffer, _, _) in self.queued.drain(..) {
            self.al_free_buffers.push(buffer);
        }
        self.pending = None;
    }

    /// Current playback position in seconds.
    fn current_time(&self, context: &al::OpenAL) -> f64 {
        let mut time = self.position_base;
        if let (Some(source), Some(&(_, _, rate))) = (self.al_source, self.queued.front()) {
            let mut offset: ALint = 0;
            unsafe { context.GetSourcei(source, AL_SAMPLE_OFFSET, &mut offset) };
            time += offset.max(0) as f64 / rate as f64;
        }
        time
    }

    /// Take finished buffers off the source and decode more audio into new
    /// ones, keeping the source playing. Returns `true` if the current song
    /// has completely finished playing.
    fn pump(&mut self, context: &al::OpenAL) -> bool {
        let source = self.ensure_source(context);
        unsafe {
            let mut processed: ALint = 0;
            context.GetSourcei(source, al::AL_BUFFERS_PROCESSED, &mut processed);
            for _ in 0..processed {
                let mut buffer = 0;
                context.SourceUnqueueBuffers(source, 1, &mut buffer);
                if let Some((_, frames, rate)) = self.queued.pop_front() {
                    self.position_base += frames as f64 / rate as f64;
                }
                self.al_free_buffers.push(buffer);
            }
        }

        while self.queued.len() < BUFFER_COUNT && !self.stream_ended {
            let Some(stream) = self.stream.as_mut() else {
                self.stream_ended = true;
                break;
            };
            // Gather about BUFFER_SECONDS of audio in one format.
            let (mut data, rate, channels) = match self.pending.take() {
                Some(p) => p,
                None => match stream.next_chunk() {
                    Some(c) => c,
                    None => {
                        self.stream_ended = true;
                        break;
                    }
                },
            };
            let bytes_wanted = (rate as f64 * BUFFER_SECONDS) as usize * channels as usize * 2;
            while data.len() < bytes_wanted {
                match stream.next_chunk() {
                    Some((more, r, c)) if r == rate && c == channels => {
                        data.extend_from_slice(&more)
                    }
                    Some(other) => {
                        self.pending = Some(other);
                        break;
                    }
                    None => {
                        self.stream_ended = true;
                        break;
                    }
                }
            }
            if data.is_empty() {
                continue;
            }
            let buffer = self.al_free_buffers.pop().unwrap_or_else(|| {
                let mut buffer = 0;
                unsafe { context.GenBuffers(1, &mut buffer) };
                buffer
            });
            let format = if channels == 1 {
                al::AL_FORMAT_MONO16
            } else {
                al::AL_FORMAT_STEREO16
            };
            let frames = (data.len() / (channels as usize * 2)) as u64;
            unsafe {
                context.BufferData(
                    buffer,
                    format,
                    data.as_ptr() as *const ALvoid,
                    data.len() as ALsizei,
                    rate as ALsizei,
                );
                context.SourceQueueBuffers(source, 1, &buffer);
            }
            self.queued.push_back((buffer, frames, rate));
        }

        if self.queued.is_empty() {
            return self.stream_ended;
        }
        unsafe {
            let mut source_state: ALint = 0;
            context.GetSourcei(source, al::AL_SOURCE_STATE, &mut source_state);
            if source_state != al::AL_PLAYING {
                // Not started yet, or ran out of data (decoding too slow).
                context.SourcePlay(source);
            }
        }
        false
    }
}

/// Open the song at the current queue position, skipping songs that can't
/// be played. Returns `false` if nothing in the queue can be played.
fn open_current(env: &mut Environment) -> bool {
    with_al(env, |state, context| {
        state.flush_al(context);
        state.stream = None;
        state.stream_ended = false;
        state.position_base = 0.0;
    });
    let queue_len = env.framework_state.media_player.music_player.queue.len();
    for _ in 0..queue_len {
        let state = &env.framework_state.media_player.music_player;
        let track = state.queue[state.index];
        let (path, title) = {
            let t = &itunes_library::get(env).tracks[track];
            (t.location.clone(), t.title.clone())
        };
        let result = match &path {
            Some(path) => SymphoniaStream::open_host_file(path),
            None => Err("no file location in the library".to_string()),
        };
        match result {
            Ok(stream) => {
                log!(
                    "MPMusicPlayerController: playing {:?} ({:?})",
                    title,
                    path.unwrap()
                );
                env.framework_state.media_player.music_player.stream = Some(stream);
                return true;
            }
            Err(e) => {
                log!(
                    "Warning: MPMusicPlayerController can't play {:?} ({:?}): {}",
                    title,
                    path,
                    e
                );
                let state = &mut env.framework_state.media_player.music_player;
                state.index = (state.index + 1) % queue_len;
            }
        }
    }
    false
}

/// Move to the next song after one finishes. Returns `false` if playback
/// should stop.
fn advance(env: &mut Environment) -> bool {
    let state = &mut env.framework_state.media_player.music_player;
    if state.queue.is_empty() {
        return false;
    }
    match state.repeat_mode {
        MPMusicRepeatModeOne => {}
        MPMusicRepeatModeAll => state.index = (state.index + 1) % state.queue.len(),
        _ => {
            // MPMusicRepeatModeDefault uses the user's iPod setting, which we
            // treat as "no repeat".
            if state.index + 1 >= state.queue.len() {
                state.index = 0;
                return false;
            }
            state.index += 1;
        }
    }
    open_current(env)
}

fn stop(env: &mut Environment) {
    with_al(env, |state, context| {
        state.flush_al(context);
        state.stream = None;
        state.stream_ended = false;
        state.position_base = 0.0;
        state.playback_state = MPMusicPlaybackStateStopped;
    });
}

fn play(env: &mut Environment) {
    let state = &env.framework_state.media_player.music_player;
    if state.queue.is_empty() {
        log!("MPMusicPlayerController: play with an empty queue, ignoring");
        return;
    }
    if state.stream.is_none() && !open_current(env) {
        stop(env);
        return;
    }
    env.framework_state.media_player.music_player.playback_state = MPMusicPlaybackStatePlaying;
    handle_player(env);
}

fn pause(env: &mut Environment) {
    with_al(env, |state, context| {
        if state.playback_state == MPMusicPlaybackStatePlaying {
            state.playback_state = MPMusicPlaybackStatePaused;
            if let Some(source) = state.al_source {
                unsafe { context.SourcePause(source) };
            }
        }
    });
}

fn seek(env: &mut Environment, time: f64) {
    let state = &env.framework_state.media_player.music_player;
    if state.queue.is_empty() {
        return;
    }
    if state.stream.is_none() && !open_current(env) {
        return;
    }
    let playing = with_al(env, |state, context| {
        state.flush_al(context);
        let ok = state.stream.as_mut().unwrap().seek(time);
        state.position_base = if ok { time.max(0.0) } else { 0.0 };
        state.stream_ended = false;
        state.playback_state == MPMusicPlaybackStatePlaying
    });
    if playing {
        handle_player(env);
    }
}

/// Simple shuffle without pulling in a random number crate.
fn shuffle(tracks: &mut [usize]) {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1)
        | 1;
    for i in (1..tracks.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        tracks.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

fn set_queue(env: &mut Environment, tracks: Vec<usize>) {
    stop(env);
    let state = &mut env.framework_state.media_player.music_player;
    state.unshuffled_queue = tracks.clone();
    state.queue = tracks;
    if matches!(
        state.shuffle_mode,
        MPMusicShuffleModeSongs | MPMusicShuffleModeAlbums
    ) {
        shuffle(&mut state.queue);
    }
    state.index = 0;
}

/// For use by `NSRunLoop` (via [super::handle_players]): keep the music
/// playing.
pub fn handle_player(env: &mut Environment) {
    if env.framework_state.media_player.music_player.playback_state != MPMusicPlaybackStatePlaying {
        return;
    }
    // Usually loops once, but skipping over several very short or broken
    // songs at once is possible.
    for _ in 0..8 {
        let finished = with_al(env, |state, context| state.pump(context));
        if !finished {
            return;
        }
        if !advance(env) {
            stop(env);
            return;
        }
    }
}

fn controller(env: &mut Environment) -> id {
    let existing = env.framework_state.media_player.music_player.controller;
    if existing != nil {
        return existing;
    }
    let class = env
        .objc
        .get_known_class("MPMusicPlayerController", &mut env.mem);
    let obj = env
        .objc
        .alloc_object(class, Box::new(MusicPlayerHostObject), &mut env.mem);
    env.framework_state.media_player.music_player.controller = obj;
    obj
}

fn skip(env: &mut Environment, forward: bool) {
    let state = &mut env.framework_state.media_player.music_player;
    if state.queue.is_empty() {
        return;
    }
    let was_playing = state.playback_state == MPMusicPlaybackStatePlaying;
    if forward {
        if state.index + 1 >= state.queue.len() {
            stop(env);
            return;
        }
        state.index += 1;
    } else {
        state.index = state.index.saturating_sub(1);
    }
    if open_current(env) && was_playing {
        play(env);
    }
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation MPMusicPlayerController: NSObject

// There's only one player (the iPod player and the application player are
// the same thing here), and it lives forever.
+ (id)iPodMusicPlayer {
    controller(env)
}
+ (id)applicationMusicPlayer {
    controller(env)
}

+ (id)allocWithZone:(NSZonePtr)_zone {
    controller(env)
}
- (id)init {
    this
}
- (id)retain {
    this
}
- (())release {
}
- (id)autorelease {
    this
}

- (())setQueueWithItemCollection:(id)collection { // MPMediaItemCollection*
    let items = if collection == nil {
        Vec::new()
    } else {
        env.objc.borrow::<CollectionHostObject>(collection).items.clone()
    };
    let tracks: Vec<usize> = items
        .into_iter()
        .filter_map(|item| track_of_item(env, item))
        .collect();
    log_dbg!("[MPMusicPlayerController setQueueWithItemCollection:] => {} songs", tracks.len());
    set_queue(env, tracks);
}

- (())setQueueWithQuery:(id)query { // MPMediaQuery*
    let items: id = msg![env; query items];
    let count: NSInteger = msg![env; items count];
    let mut tracks = Vec::new();
    for i in 0..count {
        let item: id = msg![env; items objectAtIndex:i];
        if let Some(track) = track_of_item(env, item) {
            tracks.push(track);
        }
    }
    set_queue(env, tracks);
}

- (())play {
    play(env);
}
- (())pause {
    pause(env);
}
- (())stop {
    stop(env);
}

- (())skipToNextItem {
    skip(env, true);
}
- (())skipToPreviousItem {
    skip(env, false);
}
- (())skipToBeginning {
    seek(env, 0.0);
}

- (MPMusicPlaybackState)playbackState {
    env.framework_state.media_player.music_player.playback_state
}

- (NSTimeInterval)currentPlaybackTime {
    with_al(env, |state, context| state.current_time(context))
}
- (())setCurrentPlaybackTime:(NSTimeInterval)time {
    log_dbg!("[MPMusicPlayerController setCurrentPlaybackTime:{}]", time);
    seek(env, time);
}

- (f32)volume {
    env.framework_state.media_player.music_player.volume
}
- (())setVolume:(f32)volume {
    let volume = volume.clamp(0.0, 1.0);
    with_al(env, |state, context| {
        state.volume = volume;
        if let Some(source) = state.al_source {
            unsafe { context.Sourcef(source, AL_GAIN, volume) };
        }
    });
}

- (MPMusicRepeatMode)repeatMode {
    env.framework_state.media_player.music_player.repeat_mode
}
- (())setRepeatMode:(MPMusicRepeatMode)mode {
    env.framework_state.media_player.music_player.repeat_mode = mode;
}

- (MPMusicShuffleMode)shuffleMode {
    env.framework_state.media_player.music_player.shuffle_mode
}
- (())setShuffleMode:(MPMusicShuffleMode)mode {
    let state = &mut env.framework_state.media_player.music_player;
    state.shuffle_mode = mode;
    // Only reorder songs that haven't started yet.
    if state.stream.is_none() {
        state.queue = state.unshuffled_queue.clone();
        if matches!(mode, MPMusicShuffleModeSongs | MPMusicShuffleModeAlbums) {
            shuffle(&mut state.queue);
        }
        state.index = 0;
    }
}

- (id)nowPlayingItem {
    let state = &env.framework_state.media_player.music_player;
    let active = state.playback_state != MPMusicPlaybackStateStopped || state.stream.is_some();
    match state.queue.get(state.index) {
        Some(&track) if active => item_for_track(env, track),
        _ => nil,
    }
}

- (())beginGeneratingPlaybackNotifications {
    log_dbg!("TODO: [MPMusicPlayerController beginGeneratingPlaybackNotifications] (no notifications are sent)");
}
- (())endGeneratingPlaybackNotifications {
}

@end

};
