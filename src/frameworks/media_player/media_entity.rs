/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `MPMediaEntity`, `MPMediaItem` and the `MPMediaItemProperty*` constants.

use super::itunes_library::{self, Track};
use crate::dyld::{ConstantExports, HostConstant};
use crate::frameworks::core_graphics::cg_image::{self, CGImageRelease};
use crate::frameworks::core_graphics::{CGPoint, CGRect, CGSize};
use crate::frameworks::foundation::{ns_string, NSUInteger};
use crate::image::Image;
use crate::objc::{
    autorelease, id, msg, msg_class, nil, objc_classes, ClassExports, HostObject, NSZonePtr,
};
use crate::Environment;

// Values match the real iPhone OS strings.
pub const MPMediaItemPropertyPersistentID: &str = "persistentID";
pub const MPMediaItemPropertyMediaType: &str = "mediaType";
pub const MPMediaItemPropertyTitle: &str = "title";
pub const MPMediaItemPropertyAlbumTitle: &str = "albumTitle";
pub const MPMediaItemPropertyArtist: &str = "artist";
pub const MPMediaItemPropertyAlbumArtist: &str = "albumArtist";
pub const MPMediaItemPropertyGenre: &str = "genre";
pub const MPMediaItemPropertyComposer: &str = "composer";
pub const MPMediaItemPropertyPlaybackDuration: &str = "playbackDuration";
pub const MPMediaItemPropertyAlbumTrackNumber: &str = "albumTrackNumber";
pub const MPMediaItemPropertyAlbumTrackCount: &str = "albumTrackCount";
pub const MPMediaItemPropertyDiscNumber: &str = "discNumber";
pub const MPMediaItemPropertyDiscCount: &str = "discCount";
pub const MPMediaItemPropertyArtwork: &str = "artwork";
pub const MPMediaItemPropertyLyrics: &str = "lyrics";
pub const MPMediaItemPropertyIsCompilation: &str = "isCompilation";
pub const MPMediaItemPropertyPodcastTitle: &str = "podcastTitle";
pub const MPMediaItemPropertyPlayCount: &str = "playCount";
pub const MPMediaItemPropertySkipCount: &str = "skipCount";
pub const MPMediaItemPropertyRating: &str = "rating";
pub const MPMediaItemPropertyLastPlayedDate: &str = "lastPlayedDate";
pub const MPMediaItemPropertyUserGrouping: &str = "userGrouping";
pub const MPMediaItemPropertyAssetURL: &str = "assetURL";

macro_rules! constants {
    ($($name:ident),*) => {
        pub const CONSTANTS: ConstantExports = &[
            $((concat!("_", stringify!($name)), HostConstant::NSString($name)),)*
        ];
    };
}
constants!(
    MPMediaItemPropertyPersistentID,
    MPMediaItemPropertyMediaType,
    MPMediaItemPropertyTitle,
    MPMediaItemPropertyAlbumTitle,
    MPMediaItemPropertyArtist,
    MPMediaItemPropertyAlbumArtist,
    MPMediaItemPropertyGenre,
    MPMediaItemPropertyComposer,
    MPMediaItemPropertyPlaybackDuration,
    MPMediaItemPropertyAlbumTrackNumber,
    MPMediaItemPropertyAlbumTrackCount,
    MPMediaItemPropertyDiscNumber,
    MPMediaItemPropertyDiscCount,
    MPMediaItemPropertyArtwork,
    MPMediaItemPropertyLyrics,
    MPMediaItemPropertyIsCompilation,
    MPMediaItemPropertyPodcastTitle,
    MPMediaItemPropertyPlayCount,
    MPMediaItemPropertySkipCount,
    MPMediaItemPropertyRating,
    MPMediaItemPropertyLastPlayedDate,
    MPMediaItemPropertyUserGrouping,
    MPMediaItemPropertyAssetURL
);

/// `MPMediaTypeMusic`
const MPMediaTypeMusic: NSUInteger = 1;

/// A property value, in host form, used for both returning values to the app
/// and for evaluating `MPMediaPropertyPredicate`s.
#[derive(Debug, Clone, PartialEq)]
pub enum PropValue {
    Str(String),
    Num(u64),
    Float(f64),
}

/// Look up a property of a track. `None` means the app gets `nil`.
pub fn track_property(track: &Track, property: &str) -> Option<PropValue> {
    use PropValue::*;
    let opt_str = |s: &Option<String>| s.clone().map(Str);
    let nonzero = |n: u64| if n == 0 { None } else { Some(Num(n)) };
    match property {
        MPMediaItemPropertyPersistentID => Some(Num(track.persistent_id)),
        MPMediaItemPropertyMediaType => Some(Num(MPMediaTypeMusic as u64)),
        MPMediaItemPropertyTitle => Some(Str(track.title.clone())),
        MPMediaItemPropertyAlbumTitle => opt_str(&track.album),
        MPMediaItemPropertyArtist => opt_str(&track.artist),
        MPMediaItemPropertyAlbumArtist => opt_str(&track.album_artist),
        MPMediaItemPropertyGenre => opt_str(&track.genre),
        MPMediaItemPropertyComposer => opt_str(&track.composer),
        MPMediaItemPropertyPlaybackDuration => Some(Float(track.total_time as f64 / 1000.0)),
        MPMediaItemPropertyAlbumTrackNumber => nonzero(track.track_number),
        MPMediaItemPropertyAlbumTrackCount => nonzero(track.track_count),
        MPMediaItemPropertyDiscNumber => nonzero(track.disc_number),
        MPMediaItemPropertyDiscCount => nonzero(track.disc_count),
        MPMediaItemPropertyIsCompilation => Some(Num(track.compilation as u64)),
        MPMediaItemPropertyPlayCount => Some(Num(track.play_count)),
        MPMediaItemPropertySkipCount => Some(Num(track.skip_count)),
        MPMediaItemPropertyRating => Some(Num(track.rating / 20)),
        // Artwork is handled by artwork_for_track().
        // TODO: lyrics, dates, asset URL
        _ => None,
    }
}

/// Convert a host property value into an autoreleased Objective-C object.
pub fn prop_value_to_object(env: &mut Environment, value: Option<PropValue>) -> id {
    match value {
        None => nil,
        Some(PropValue::Str(s)) => {
            let s = ns_string::from_rust_string(env, s);
            autorelease(env, s)
        }
        Some(PropValue::Num(n)) => msg_class![env; NSNumber numberWithUnsignedLongLong:n],
        Some(PropValue::Float(f)) => msg_class![env; NSNumber numberWithDouble:f],
    }
}

pub struct ArtworkHostObject {
    /// The encoded image (JPEG/PNG).
    data: Vec<u8>,
}
impl HostObject for ArtworkHostObject {}

/// Get an autoreleased `MPMediaItemArtwork` for a track, or `nil` if the song
/// has no artwork.
pub fn artwork_for_track(env: &mut Environment, track: usize) -> id {
    if env
        .framework_state
        .media_player
        .tracks_without_artwork
        .contains(&track)
    {
        return nil;
    }
    let (path, embedded) = {
        let t = &itunes_library::get(env).tracks[track];
        (t.location.clone(), t.artwork_count > 0)
    };
    let Some(data) = path.and_then(|p| super::artwork::find_artwork(&p, embedded)) else {
        env.framework_state
            .media_player
            .tracks_without_artwork
            .insert(track);
        return nil;
    };
    let class = env.objc.get_known_class("MPMediaItemArtwork", &mut env.mem);
    let obj = env
        .objc
        .alloc_object(class, Box::new(ArtworkHostObject { data }), &mut env.mem);
    autorelease(env, obj)
}

fn decode_artwork(env: &mut Environment, artwork: id) -> Option<Image> {
    let data = &env.objc.borrow::<ArtworkHostObject>(artwork).data;
    match Image::from_bytes(data) {
        Ok(image) => Some(image),
        Err(e) => {
            log!("Warning: couldn't decode song artwork: {}", e);
            None
        }
    }
}

pub struct MediaItemHostObject {
    /// Index into [itunes_library::Library::tracks].
    pub track: usize,
}
impl HostObject for MediaItemHostObject {}

/// Get the (cached, never deallocated) `MPMediaItem` object for a track, so
/// that the same song is always the same object, like on a real device.
pub fn item_for_track(env: &mut Environment, track: usize) -> id {
    if let Some(&obj) = env.framework_state.media_player.item_objects.get(&track) {
        return obj;
    }
    let class = env.objc.get_known_class("MPMediaItem", &mut env.mem);
    let obj = env
        .objc
        .alloc_object(class, Box::new(MediaItemHostObject { track }), &mut env.mem);
    env.framework_state
        .media_player
        .item_objects
        .insert(track, obj);
    obj
}

/// Get the track index of an `MPMediaItem`, if it is one.
pub fn track_of_item(env: &mut Environment, item: id) -> Option<usize> {
    if item == nil {
        return None;
    }
    env.objc
        .get_host_object(item)
        .and_then(|h| h.as_any().downcast_ref::<MediaItemHostObject>())
        .map(|h| h.track)
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation MPMediaEntity: NSObject

- (id)valueForProperty:(id)_property {
    nil
}

@end

@implementation MPMediaItem: MPMediaEntity

// Items are only created by the library (see item_for_track()) and live
// forever, so reference counting doesn't need to do anything.
- (id)retain {
    this
}
- (())release {
}
- (id)autorelease {
    this
}
- (id)copyWithZone:(NSZonePtr)_zone {
    this
}

- (id)valueForProperty:(id)property { // NSString*
    let property = ns_string::to_rust_string(env, property).to_string();
    let track = env.objc.borrow::<MediaItemHostObject>(this).track;
    if property == MPMediaItemPropertyArtwork {
        let artwork = artwork_for_track(env, track);
        log_dbg!("[(MPMediaItem*){:?} valueForProperty:artwork] => {:?}", this, artwork);
        return artwork;
    }
    let value = {
        let lib = itunes_library::get(env);
        track_property(&lib.tracks[track], &property)
    };
    log_dbg!("[(MPMediaItem*){:?} valueForProperty:{:?}] => {:?}", this, property, value);
    prop_value_to_object(env, value)
}

- (u64)persistentID {
    let track = env.objc.borrow::<MediaItemHostObject>(this).track;
    itunes_library::get(env).tracks[track].persistent_id
}

- (id)title {
    let title = ns_string::get_static_str(env, MPMediaItemPropertyTitle);
    msg![env; this valueForProperty:title]
}

@end

@implementation MPMediaItemArtwork: NSObject

- (id)imageWithSize:(CGSize)size {
    let Some(image) = decode_artwork(env, this) else {
        return nil;
    };
    let scaled = super::artwork::scale_to_fit(
        &image,
        size.width.round().max(1.0) as u32,
        size.height.round().max(1.0) as u32,
    );
    let cg_image = cg_image::from_image(env, scaled);
    let ui_image: id = msg_class![env; UIImage imageWithCGImage:cg_image];
    CGImageRelease(env, cg_image);
    ui_image
}

- (CGRect)bounds {
    let (w, h) = decode_artwork(env, this).map_or((0, 0), |i| i.dimensions());
    CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize { width: w as f32, height: h as f32 },
    }
}

- (CGRect)imageCropRect {
    msg![env; this bounds]
}

@end

};
