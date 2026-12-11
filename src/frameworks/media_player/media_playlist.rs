/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `MPMediaPlaylist`.

use super::itunes_library;
use super::media_entity::{prop_value_to_object, PropValue};
use super::media_item_collection::CollectionHostObject;
use crate::dyld::{ConstantExports, HostConstant};
use crate::frameworks::foundation::ns_string;
use crate::objc::{id, msg, nil, objc_classes, ClassExports};

pub const MPMediaPlaylistPropertyPersistentID: &str = "playlistPersistentID";
pub const MPMediaPlaylistPropertyName: &str = "name";
pub const MPMediaPlaylistPropertyPlaylistAttributes: &str = "playlistAttributes";
pub const MPMediaPlaylistPropertySeedItems: &str = "seedItems";

pub const CONSTANTS: ConstantExports = &[
    (
        "_MPMediaPlaylistPropertyPersistentID",
        HostConstant::NSString(MPMediaPlaylistPropertyPersistentID),
    ),
    (
        "_MPMediaPlaylistPropertyName",
        HostConstant::NSString(MPMediaPlaylistPropertyName),
    ),
    (
        "_MPMediaPlaylistPropertyPlaylistAttributes",
        HostConstant::NSString(MPMediaPlaylistPropertyPlaylistAttributes),
    ),
    (
        "_MPMediaPlaylistPropertySeedItems",
        HostConstant::NSString(MPMediaPlaylistPropertySeedItems),
    ),
];

/// Look up a playlist property. `None` means `nil`.
pub fn playlist_property(
    lib: &itunes_library::Library,
    playlist: usize,
    property: &str,
) -> Option<PropValue> {
    let pl = &lib.playlists[playlist];
    match property {
        MPMediaPlaylistPropertyPersistentID => Some(PropValue::Num(pl.persistent_id)),
        MPMediaPlaylistPropertyName => Some(PropValue::Str(pl.name.clone())),
        MPMediaPlaylistPropertyPlaylistAttributes => Some(PropValue::Num(0)),
        _ => None,
    }
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation MPMediaPlaylist: MPMediaItemCollection

- (id)valueForProperty:(id)property { // NSString*
    let property = ns_string::to_rust_string(env, property).to_string();
    let Some(playlist) = env.objc.borrow::<CollectionHostObject>(this).playlist else {
        return nil;
    };
    let value = playlist_property(itunes_library::get(env), playlist, &property);
    log_dbg!("[(MPMediaPlaylist*){:?} valueForProperty:{:?}] => {:?}", this, property, value);
    prop_value_to_object(env, value)
}

- (id)name {
    let key = ns_string::get_static_str(env, MPMediaPlaylistPropertyName);
    msg![env; this valueForProperty:key]
}

@end

};
