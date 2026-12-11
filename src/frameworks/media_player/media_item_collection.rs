/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `MPMediaItemCollection`.

use crate::frameworks::foundation::{ns_array, NSUInteger};
use crate::objc::{autorelease, id, msg, nil, objc_classes, ClassExports, HostObject, NSZonePtr};
use crate::Environment;

pub struct CollectionHostObject {
    /// `MPMediaItem`s. These are never deallocated, so they aren't retained.
    pub items: Vec<id>,
    /// For `MPMediaPlaylist`: index into the library's playlists.
    pub playlist: Option<usize>,
}
impl HostObject for CollectionHostObject {}

/// Create an autoreleased collection (or playlist, depending on `class_name`).
pub fn new_collection(
    env: &mut Environment,
    class_name: &str,
    items: Vec<id>,
    playlist: Option<usize>,
) -> id {
    let class = env.objc.get_known_class(class_name, &mut env.mem);
    let obj = env.objc.alloc_object(
        class,
        Box::new(CollectionHostObject { items, playlist }),
        &mut env.mem,
    );
    autorelease(env, obj)
}

/// Read the contents of an `NSArray` into a `Vec` (no retaining).
pub fn array_to_vec(env: &mut Environment, array: id) -> Vec<id> {
    if array == nil {
        return Vec::new();
    }
    let count: NSUInteger = msg![env; array count];
    (0..count)
        .map(|i| -> id { msg![env; array objectAtIndex:i] })
        .collect()
}

/// Make an autoreleased `NSArray` of items.
pub fn items_array(env: &mut Environment, items: Vec<id>) -> id {
    let array = ns_array::from_vec(env, items);
    autorelease(env, array)
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation MPMediaItemCollection: MPMediaEntity

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::new(CollectionHostObject { items: Vec::new(), playlist: None });
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

+ (id)collectionWithItems:(id)items { // NSArray<MPMediaItem*>*
    let new: id = msg![env; this alloc];
    let new: id = msg![env; new initWithItems:items];
    autorelease(env, new)
}

- (id)initWithItems:(id)items { // NSArray<MPMediaItem*>*
    let items = array_to_vec(env, items);
    env.objc.borrow_mut::<CollectionHostObject>(this).items = items;
    this
}

- (id)items {
    let items = env.objc.borrow::<CollectionHostObject>(this).items.clone();
    items_array(env, items)
}

- (NSUInteger)count {
    env.objc.borrow::<CollectionHostObject>(this).items.len() as NSUInteger
}

- (id)representativeItem {
    env.objc.borrow::<CollectionHostObject>(this).items.first().copied().unwrap_or(nil)
}

- (NSUInteger)mediaTypes {
    1 // MPMediaTypeMusic
}

- (id)copyWithZone:(NSZonePtr)_zone {
    crate::objc::retain(env, this)
}

@end

};
