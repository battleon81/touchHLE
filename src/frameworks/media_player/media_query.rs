/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `MPMediaQuery`, `MPMediaPredicate` and `MPMediaPropertyPredicate`.

use super::itunes_library::{self, Library};
use super::media_entity::{item_for_track, track_property, PropValue};
use super::media_item_collection::{items_array, new_collection};
use super::media_playlist::playlist_property;
use crate::frameworks::foundation::{ns_string, NSInteger, NSUInteger};
use crate::objc::{
    autorelease, id, msg, msg_class, nil, objc_classes, release, retain, ClassExports, HostObject,
    NSZonePtr,
};
use crate::Environment;
use std::collections::HashMap;

type MPMediaPredicateComparison = NSInteger;
const MPMediaPredicateComparisonEqualTo: MPMediaPredicateComparison = 0;
const MPMediaPredicateComparisonContains: MPMediaPredicateComparison = 1;

type MPMediaGrouping = NSInteger;
const MPMediaGroupingTitle: MPMediaGrouping = 0;
const MPMediaGroupingAlbum: MPMediaGrouping = 1;
const MPMediaGroupingArtist: MPMediaGrouping = 2;
const MPMediaGroupingAlbumArtist: MPMediaGrouping = 3;
const MPMediaGroupingComposer: MPMediaGrouping = 4;
const MPMediaGroupingGenre: MPMediaGrouping = 5;
const MPMediaGroupingPlaylist: MPMediaGrouping = 6;
const MPMediaGroupingPodcastTitle: MPMediaGrouping = 7;

struct PredicateHostObject {
    property: String,
    value: Option<PropValue>,
    comparison: MPMediaPredicateComparison,
    /// The original value and property objects, retained, for the getters.
    value_obj: id,
    property_obj: id,
}
impl HostObject for PredicateHostObject {}

#[derive(Clone, Debug)]
struct Filter {
    property: String,
    value: Option<PropValue>,
    comparison: MPMediaPredicateComparison,
}

struct QueryHostObject {
    grouping: MPMediaGrouping,
    filters: Vec<Filter>,
    /// Retained `MPMediaPropertyPredicate`s, for `filterPredicates`.
    predicate_objs: Vec<id>,
}
impl HostObject for QueryHostObject {}

/// Convert an Objective-C value (NSString/NSNumber) to a host value.
fn object_to_prop_value(env: &mut Environment, value: id) -> Option<PropValue> {
    if value == nil {
        return None;
    }
    let string_class = env.objc.get_known_class("NSString", &mut env.mem);
    let number_class = env.objc.get_known_class("NSNumber", &mut env.mem);
    if msg![env; value isKindOfClass:string_class] {
        Some(PropValue::Str(
            ns_string::to_rust_string(env, value).to_string(),
        ))
    } else if msg![env; value isKindOfClass:number_class] {
        let n: u64 = msg![env; value unsignedLongLongValue];
        let f: f64 = msg![env; value doubleValue];
        if f.fract() != 0.0 {
            Some(PropValue::Float(f))
        } else {
            Some(PropValue::Num(n))
        }
    } else {
        log!(
            "TODO: MPMediaPropertyPredicate with unsupported value {:?}",
            value
        );
        None
    }
}

fn values_match(
    have: &Option<PropValue>,
    want: &Option<PropValue>,
    comparison: MPMediaPredicateComparison,
) -> bool {
    use PropValue::*;
    match (have, want) {
        (None, None) => true,
        (None, _) | (_, None) => false,
        (Some(Str(h)), Some(Str(w))) => {
            if comparison == MPMediaPredicateComparisonContains {
                h.to_lowercase().contains(&w.to_lowercase())
            } else {
                h == w
            }
        }
        (Some(Num(h)), Some(Num(w))) => h == w,
        (Some(a), Some(b)) => {
            let as_f = |v: &PropValue| match v {
                Num(n) => Some(*n as f64),
                Float(f) => Some(*f),
                Str(s) => s.parse().ok(),
            };
            as_f(a).is_some() && as_f(a) == as_f(b)
        }
    }
}

fn is_playlist_property(property: &str) -> bool {
    property.starts_with("playlist")
        || property == super::media_playlist::MPMediaPlaylistPropertyName
}

/// Songs matching all the item filters, in the iPod app's song order.
fn filtered_tracks(lib: &Library, filters: &[Filter]) -> Vec<usize> {
    lib.songs_sorted
        .iter()
        .copied()
        .filter(|&t| {
            filters
                .iter()
                .filter(|f| !is_playlist_property(&f.property))
                .all(|f| {
                    values_match(
                        &track_property(&lib.tracks[t], &f.property),
                        &f.value,
                        f.comparison,
                    )
                })
        })
        .collect()
}

/// Playlists matching the playlist filters, and only containing the songs
/// that match the item filters (like iOS).
fn filtered_playlists(lib: &Library, filters: &[Filter]) -> Vec<(usize, Vec<usize>)> {
    let allowed: std::collections::HashSet<usize> =
        filtered_tracks(lib, filters).into_iter().collect();
    lib.playlists
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            filters
                .iter()
                .filter(|f| is_playlist_property(&f.property))
                .all(|f| {
                    values_match(
                        &playlist_property(lib, *i, &f.property),
                        &f.value,
                        f.comparison,
                    )
                })
        })
        .map(|(i, pl)| {
            (
                i,
                pl.tracks
                    .iter()
                    .copied()
                    .filter(|t| allowed.contains(t))
                    .collect::<Vec<_>>(),
            )
        })
        .filter(|(_, tracks)| !tracks.is_empty())
        .collect()
}

/// Group songs for `collections`. Returns groups of track indices.
fn group_tracks(lib: &Library, tracks: &[usize], grouping: MPMediaGrouping) -> Vec<Vec<usize>> {
    let key = |t: usize| -> Option<String> {
        let tr = &lib.tracks[t];
        match grouping {
            MPMediaGroupingAlbum => Some(tr.album.clone().unwrap_or_default()),
            MPMediaGroupingArtist => Some(tr.artist.clone().unwrap_or_default()),
            MPMediaGroupingAlbumArtist => Some(
                tr.album_artist
                    .clone()
                    .or_else(|| tr.artist.clone())
                    .unwrap_or_default(),
            ),
            MPMediaGroupingComposer => Some(tr.composer.clone().unwrap_or_default()),
            MPMediaGroupingGenre => Some(tr.genre.clone().unwrap_or_default()),
            MPMediaGroupingPodcastTitle => Some(String::new()),
            _ => None, // MPMediaGroupingTitle: one collection per song
        }
    };
    if grouping == MPMediaGroupingTitle {
        return tracks.iter().map(|&t| vec![t]).collect();
    }
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for &t in tracks {
        let k = key(t).unwrap();
        let entry = groups.entry(k.clone()).or_insert_with(|| {
            order.push(k.clone());
            Vec::new()
        });
        entry.push(t);
    }
    order.sort_by_key(|k| k.to_lowercase());
    order
        .into_iter()
        .map(|k| {
            let mut g = groups.remove(&k).unwrap();
            if grouping == MPMediaGroupingAlbum {
                // Album order: disc, then track number.
                g.sort_by_key(|&t| (lib.tracks[t].disc_number, lib.tracks[t].track_number));
            }
            g
        })
        .collect()
}

fn new_query(env: &mut Environment, grouping: MPMediaGrouping) -> id {
    let query: id = msg_class![env; MPMediaQuery alloc];
    let query: id = msg![env; query init];
    env.objc.borrow_mut::<QueryHostObject>(query).grouping = grouping;
    autorelease(env, query)
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation MPMediaPredicate: NSObject
@end

@implementation MPMediaPropertyPredicate: MPMediaPredicate

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::new(PredicateHostObject {
        property: String::new(),
        value: None,
        comparison: MPMediaPredicateComparisonEqualTo,
        value_obj: nil,
        property_obj: nil,
    });
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

+ (id)predicateWithValue:(id)value forProperty:(id)property {
    msg![env; this predicateWithValue:value forProperty:property comparisonType:MPMediaPredicateComparisonEqualTo]
}

+ (id)predicateWithValue:(id)value
             forProperty:(id)property
          comparisonType:(MPMediaPredicateComparison)comparison {
    let pred: id = msg![env; this alloc];
    let property_str = ns_string::to_rust_string(env, property).to_string();
    let value_host = object_to_prop_value(env, value);
    log_dbg!("[MPMediaPropertyPredicate predicateWithValue:{:?} forProperty:{:?} comparisonType:{}]", value_host, property_str, comparison);
    retain(env, value);
    retain(env, property);
    let host = env.objc.borrow_mut::<PredicateHostObject>(pred);
    host.property = property_str;
    host.value = value_host;
    host.comparison = comparison;
    host.value_obj = value;
    host.property_obj = property;
    autorelease(env, pred)
}

- (())dealloc {
    let &PredicateHostObject { value_obj, property_obj, .. } = env.objc.borrow(this);
    release(env, value_obj);
    release(env, property_obj);
    env.objc.dealloc_object(this, &mut env.mem)
}

- (id)value {
    env.objc.borrow::<PredicateHostObject>(this).value_obj
}
- (id)property {
    env.objc.borrow::<PredicateHostObject>(this).property_obj
}
- (MPMediaPredicateComparison)comparisonType {
    env.objc.borrow::<PredicateHostObject>(this).comparison
}

@end

@implementation MPMediaQuery: NSObject

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::new(QueryHostObject {
        grouping: MPMediaGroupingTitle,
        filters: Vec::new(),
        predicate_objs: Vec::new(),
    });
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

+ (id)songsQuery { new_query(env, MPMediaGroupingTitle) }
+ (id)albumsQuery { new_query(env, MPMediaGroupingAlbum) }
+ (id)artistsQuery { new_query(env, MPMediaGroupingArtist) }
+ (id)genresQuery { new_query(env, MPMediaGroupingGenre) }
+ (id)composersQuery { new_query(env, MPMediaGroupingComposer) }
+ (id)playlistsQuery { new_query(env, MPMediaGroupingPlaylist) }
+ (id)compilationsQuery { new_query(env, MPMediaGroupingAlbum) }
+ (id)podcastsQuery { new_query(env, MPMediaGroupingPodcastTitle) }
+ (id)audiobooksQuery { new_query(env, MPMediaGroupingTitle) }

- (id)initWithFilterPredicates:(id)predicates { // NSSet*
    let all: id = msg![env; predicates allObjects];
    let count: NSUInteger = msg![env; all count];
    for i in 0..count {
        let p: id = msg![env; all objectAtIndex:i];
        () = msg![env; this addFilterPredicate:p];
    }
    this
}

- (())dealloc {
    let preds = std::mem::take(&mut env.objc.borrow_mut::<QueryHostObject>(this).predicate_objs);
    for p in preds {
        release(env, p);
    }
    env.objc.dealloc_object(this, &mut env.mem)
}

- (())addFilterPredicate:(id)predicate {
    if predicate == nil {
        return;
    }
    retain(env, predicate);
    let p = env.objc.borrow::<PredicateHostObject>(predicate);
    let filter = Filter { property: p.property.clone(), value: p.value.clone(), comparison: p.comparison };
    log_dbg!("[(MPMediaQuery*){:?} addFilterPredicate:{:?}]", this, filter);
    let host = env.objc.borrow_mut::<QueryHostObject>(this);
    host.filters.push(filter);
    host.predicate_objs.push(predicate);
}

- (())removeFilterPredicate:(id)predicate {
    let host = env.objc.borrow_mut::<QueryHostObject>(this);
    if let Some(i) = host.predicate_objs.iter().position(|&p| p == predicate) {
        host.predicate_objs.remove(i);
        host.filters.remove(i);
        release(env, predicate);
    }
}

- (MPMediaGrouping)groupingType {
    env.objc.borrow::<QueryHostObject>(this).grouping
}
- (())setGroupingType:(MPMediaGrouping)grouping {
    env.objc.borrow_mut::<QueryHostObject>(this).grouping = grouping;
}

- (id)items {
    let (grouping, filters) = {
        let h = env.objc.borrow::<QueryHostObject>(this);
        (h.grouping, h.filters.clone())
    };
    let tracks: Vec<usize> = {
        let lib = itunes_library::get(env);
        if grouping == MPMediaGroupingPlaylist {
            let mut seen = std::collections::HashSet::new();
            filtered_playlists(lib, &filters)
                .into_iter()
                .flat_map(|(_, t)| t)
                .filter(|t| seen.insert(*t))
                .collect()
        } else {
            let tracks = filtered_tracks(lib, &filters);
            // Items come out in the same order as the collections.
            group_tracks(lib, &tracks, grouping).into_iter().flatten().collect()
        }
    };
    log!("[(MPMediaQuery*){:?} items] => {} songs (filters: {:?})", this, tracks.len(), filters);
    let items: Vec<id> = tracks.into_iter().map(|t| item_for_track(env, t)).collect();
    items_array(env, items)
}

- (id)collections {
    let (grouping, filters) = {
        let h = env.objc.borrow::<QueryHostObject>(this);
        (h.grouping, h.filters.clone())
    };
    let mut result = Vec::new();
    if grouping == MPMediaGroupingPlaylist {
        let playlists = filtered_playlists(itunes_library::get(env), &filters);
        for (pl, tracks) in playlists {
            let items: Vec<id> = tracks.into_iter().map(|t| item_for_track(env, t)).collect();
            let c = new_collection(env, "MPMediaPlaylist", items, Some(pl));
            result.push(retain(env, c));
        }
    } else {
        let groups = {
            let lib = itunes_library::get(env);
            let tracks = filtered_tracks(lib, &filters);
            group_tracks(lib, &tracks, grouping)
        };
        for g in groups {
            let items: Vec<id> = g.into_iter().map(|t| item_for_track(env, t)).collect();
            let c = new_collection(env, "MPMediaItemCollection", items, None);
            result.push(retain(env, c));
        }
    }
    log!("[(MPMediaQuery*){:?} collections] => {} collections (grouping {}, filters: {:?})", this, result.len(), grouping, filters);
    let array = crate::frameworks::foundation::ns_array::from_vec(env, result);
    autorelease(env, array)
}

- (id)filterPredicates {
    let preds = env.objc.borrow::<QueryHostObject>(this).predicate_objs.clone();
    let set: id = msg_class![env; NSMutableSet set];
    for p in preds {
        () = msg![env; set addObject:p];
    }
    set
}

- (id)copyWithZone:(NSZonePtr)_zone {
    let (grouping, filters, preds) = {
        let h = env.objc.borrow::<QueryHostObject>(this);
        (h.grouping, h.filters.clone(), h.predicate_objs.clone())
    };
    let class: id = msg![env; this class];
    let new: id = msg![env; class alloc];
    for &p in &preds {
        retain(env, p);
    }
    let h = env.objc.borrow_mut::<QueryHostObject>(new);
    h.grouping = grouping;
    h.filters = filters;
    h.predicate_objs = preds;
    new
}

@end

};
