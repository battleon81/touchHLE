/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Host-side music library, loaded from an iTunes/Music library XML export
//! (`iTunes Music Library.xml`). This backs `MPMediaQuery` and friends so
//! that apps which read the iPod library (e.g. Song Summoner) see the user's
//! real songs and play counts.

use crate::Environment;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Track {
    pub title: String,
    pub sort_title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub composer: Option<String>,
    /// Milliseconds.
    pub total_time: u64,
    pub play_count: u64,
    pub skip_count: u64,
    /// 0-100, iTunes style.
    pub rating: u64,
    pub track_number: u64,
    pub track_count: u64,
    pub disc_number: u64,
    pub disc_count: u64,
    pub compilation: bool,
    pub persistent_id: u64,
    /// Host filesystem path of the audio file, if it could be decoded from
    /// the `Location` URL.
    pub location: Option<PathBuf>,
    /// Number of pictures embedded in the file, according to iTunes.
    pub artwork_count: u64,
}

#[derive(Debug, Clone)]
pub struct Playlist {
    pub name: String,
    pub persistent_id: u64,
    /// Indices into [Library::tracks].
    pub tracks: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct Library {
    pub tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    /// Indices into [Library::tracks], sorted the way the iPod app sorts songs.
    pub songs_sorted: Vec<usize>,
}

/// Decode a `file://localhost/E:/Music/...` URL into a host path.
fn location_to_path(url: &str) -> Option<PathBuf> {
    let rest = url
        .strip_prefix("file://localhost")
        .or_else(|| url.strip_prefix("file://"))?;
    // Percent-decode
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let s = String::from_utf8(out).ok()?;
    // Windows: "/E:/Music/..." -> "E:/Music/..."
    let s = if s.len() > 3 && s.as_bytes()[0] == b'/' && s.as_bytes()[2] == b':' {
        s[1..].to_string()
    } else {
        s
    };
    Some(PathBuf::from(s))
}

fn sort_key(s: &str) -> String {
    let lower = s.trim().to_lowercase();
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = lower.strip_prefix(article) {
            return rest.to_string();
        }
    }
    lower
}

fn parse_pid(s: &str) -> u64 {
    u64::from_str_radix(s, 16).unwrap_or(0)
}

impl Library {
    pub fn load(path: &Path) -> Result<Library, String> {
        let value = plist::Value::from_file(path).map_err(|e| e.to_string())?;
        let root = value
            .as_dictionary()
            .ok_or("library file is not a dictionary")?;

        let mut lib = Library::default();
        let mut by_track_id: HashMap<u64, usize> = HashMap::new();

        let tracks = root
            .get("Tracks")
            .and_then(|t| t.as_dictionary())
            .ok_or("library file has no Tracks")?;
        for (_key, track) in tracks {
            let Some(t) = track.as_dictionary() else {
                continue;
            };
            let s = |k: &str| {
                t.get(k)
                    .and_then(|v| v.as_string())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            };
            let n = |k: &str| {
                t.get(k)
                    .and_then(|v| v.as_signed_integer())
                    .unwrap_or(0)
                    .max(0) as u64
            };
            let b = |k: &str| t.get(k).and_then(|v| v.as_boolean()).unwrap_or(false);

            // Music only: skip video, podcasts, audiobooks, streams etc.
            let kind = s("Kind").unwrap_or_default().to_lowercase();
            if !kind.contains("audio")
                || b("Movie")
                || b("TV Show")
                || b("Podcast")
                || b("Music Video")
                || b("Has Video")
                || kind.contains("audiobook")
                || s("Track Type").as_deref() == Some("URL")
            {
                continue;
            }

            let title = s("Name").unwrap_or_else(|| "Unknown Song".to_string());
            let sort_title = sort_key(&s("Sort Name").unwrap_or_else(|| title.clone()));
            // A real iPod library gives nil for missing tags, but the game
            // (and the iPod app) show "Unknown ..." instead. The game crashes
            // on a nil artist, so fill these in.
            let artist = s("Artist")
                .or_else(|| s("Album Artist"))
                .unwrap_or_else(|| "Unknown Artist".to_string());
            let track = Track {
                sort_title,
                title,
                album_artist: Some(s("Album Artist").unwrap_or_else(|| artist.clone())),
                artist: Some(artist),
                album: Some(s("Album").unwrap_or_else(|| "Unknown Album".to_string())),
                genre: Some(s("Genre").unwrap_or_else(|| "Unknown Genre".to_string())),
                composer: s("Composer"),
                total_time: n("Total Time"),
                play_count: n("Play Count"),
                skip_count: n("Skip Count"),
                rating: n("Rating"),
                track_number: n("Track Number"),
                track_count: n("Track Count"),
                disc_number: n("Disc Number"),
                disc_count: n("Disc Count"),
                compilation: b("Compilation"),
                persistent_id: s("Persistent ID").map(|p| parse_pid(&p)).unwrap_or(0),
                location: s("Location").and_then(|l| location_to_path(&l)),
                artwork_count: n("Artwork Count"),
            };
            by_track_id.insert(n("Track ID"), lib.tracks.len());
            lib.tracks.push(track);
        }

        if let Some(playlists) = root.get("Playlists").and_then(|p| p.as_array()) {
            for pl in playlists {
                let Some(p) = pl.as_dictionary() else {
                    continue;
                };
                let b = |k: &str| p.get(k).and_then(|v| v.as_boolean()).unwrap_or(false);
                // Skip the hidden master library list, iTunes' built-in
                // "Music"/"Movies"/... lists, and folders.
                if b("Master") || b("Folder") || p.contains_key("Distinguished Kind") {
                    continue;
                }
                if p.get("Visible").and_then(|v| v.as_boolean()) == Some(false) {
                    continue;
                }
                let name = p
                    .get("Name")
                    .and_then(|v| v.as_string())
                    .unwrap_or("")
                    .to_string();
                let persistent_id = p
                    .get("Playlist Persistent ID")
                    .and_then(|v| v.as_string())
                    .map(parse_pid)
                    .unwrap_or(0);
                let tracks: Vec<usize> = p
                    .get("Playlist Items")
                    .and_then(|v| v.as_array())
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| {
                                let id =
                                    item.as_dictionary()?.get("Track ID")?.as_signed_integer()?;
                                by_track_id.get(&(id as u64)).copied()
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if tracks.is_empty() {
                    continue;
                }
                lib.playlists.push(Playlist {
                    name,
                    persistent_id,
                    tracks,
                });
            }
        }

        let mut sorted: Vec<usize> = (0..lib.tracks.len()).collect();
        sorted.sort_by(|&a, &b| lib.tracks[a].sort_title.cmp(&lib.tracks[b].sort_title));
        lib.songs_sorted = sorted;

        Ok(lib)
    }
}

/// Where to look for the library if no path was given with
/// `--itunes-library=`.
fn default_paths() -> Vec<PathBuf> {
    let mut paths = vec![
        crate::paths::user_data_base_path().join("iTunes Music Library.xml"),
        crate::paths::user_data_base_path().join("iTunes Library.xml"),
    ];
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let home = PathBuf::from(home);
        for dir in ["Music/iTunes", "Music/Music"] {
            paths.push(home.join(dir).join("iTunes Music Library.xml"));
            paths.push(home.join(dir).join("iTunes Library.xml"));
        }
    }
    paths
}

/// Get the library, loading it on first use. Always succeeds: if no library
/// can be loaded, an empty one is used.
pub fn get(env: &mut Environment) -> &Library {
    let state = &mut env.framework_state.media_player.library;
    if state.is_none() {
        let candidates = match env.options.itunes_library.clone() {
            Some(p) => vec![p],
            None => default_paths(),
        };
        let mut loaded = None;
        for path in &candidates {
            if !path.exists() {
                continue;
            }
            let start = std::time::Instant::now();
            match Library::load(path) {
                Ok(lib) => {
                    echo!(
                        "Loaded music library {} ({} songs, {} playlists) in {:.1}s",
                        path.display(),
                        lib.tracks.len(),
                        lib.playlists.len(),
                        start.elapsed().as_secs_f32()
                    );
                    loaded = Some(lib);
                    break;
                }
                Err(e) => echo!(
                    "Warning: could not read music library {}: {}",
                    path.display(),
                    e
                ),
            }
        }
        if loaded.is_none() {
            echo!(
                "No music library found, the app will see an empty iPod library. Use --itunes-library=<path to iTunes Music Library.xml> to set one."
            );
        }
        *state = Some(loaded.unwrap_or_default());
    }
    env.framework_state.media_player.library.as_ref().unwrap()
}
