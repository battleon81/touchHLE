/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `NSIndexPath`, including the UIKit additions (`row`, `section`).

use crate::frameworks::foundation::ns_string::from_rust_string;
use crate::frameworks::foundation::{
    NSComparisonResult, NSInteger, NSOrderedAscending, NSOrderedDescending, NSOrderedSame,
    NSUInteger,
};
use crate::mem::{ConstPtr, MutPtr};
use crate::objc::{
    autorelease, id, msg, msg_class, nil, objc_classes, retain, Class, ClassExports, HostObject,
    NSZonePtr,
};
use crate::Environment;

#[derive(Default)]
pub struct NSIndexPathHostObject {
    indexes: Vec<NSUInteger>,
}
impl HostObject for NSIndexPathHostObject {}

/// Create a new (retained) index path for a UITableView row.
pub fn index_path_for_row(env: &mut Environment, row: NSUInteger, section: NSUInteger) -> id {
    let new: id = msg_class![env; NSIndexPath alloc];
    env.objc.borrow_mut::<NSIndexPathHostObject>(new).indexes = vec![section, row];
    new
}

/// Get `(section, row)` of an index path.
/// Like UIKit, a nil index path gives an invalid (very large) section/row.
pub fn section_and_row(env: &Environment, index_path: id) -> (NSUInteger, NSUInteger) {
    if index_path == nil {
        return (NSUInteger::MAX, NSUInteger::MAX);
    }
    let indexes = &env.objc.borrow::<NSIndexPathHostObject>(index_path).indexes;
    (
        indexes.first().copied().unwrap_or(0),
        indexes.get(1).copied().unwrap_or(0),
    )
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation NSIndexPath: NSObject

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<NSIndexPathHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

+ (id)indexPathWithIndex:(NSUInteger)index {
    let new: id = msg![env; this alloc];
    let new: id = msg![env; new initWithIndex:index];
    autorelease(env, new)
}

+ (id)indexPathWithIndexes:(ConstPtr<NSUInteger>)indexes
                    length:(NSUInteger)length {
    let new: id = msg![env; this alloc];
    let new: id = msg![env; new initWithIndexes:indexes length:length];
    autorelease(env, new)
}

// UIKit addition
+ (id)indexPathForRow:(NSInteger)row
            inSection:(NSInteger)section {
    let new = index_path_for_row(env, row as NSUInteger, section as NSUInteger);
    autorelease(env, new)
}

- (id)init {
    this
}

- (id)initWithIndex:(NSUInteger)index {
    env.objc.borrow_mut::<NSIndexPathHostObject>(this).indexes = vec![index];
    this
}

- (id)initWithIndexes:(ConstPtr<NSUInteger>)indexes
               length:(NSUInteger)length {
    let mut v = Vec::with_capacity(length as usize);
    for i in 0..length {
        v.push(env.mem.read(indexes + i));
    }
    env.objc.borrow_mut::<NSIndexPathHostObject>(this).indexes = v;
    this
}

- (NSUInteger)length {
    env.objc.borrow::<NSIndexPathHostObject>(this).indexes.len() as NSUInteger
}

- (NSUInteger)indexAtPosition:(NSUInteger)position {
    env.objc
        .borrow::<NSIndexPathHostObject>(this)
        .indexes
        .get(position as usize)
        .copied()
        .unwrap_or(0x7fffffff) // NSNotFound
}

- (())getIndexes:(MutPtr<NSUInteger>)indexes {
    let v = env.objc.borrow::<NSIndexPathHostObject>(this).indexes.clone();
    for (i, index) in v.into_iter().enumerate() {
        env.mem.write(indexes + i as NSUInteger, index);
    }
}

- (id)indexPathByAddingIndex:(NSUInteger)index {
    let mut v = env.objc.borrow::<NSIndexPathHostObject>(this).indexes.clone();
    v.push(index);
    let new: id = msg_class![env; NSIndexPath alloc];
    env.objc.borrow_mut::<NSIndexPathHostObject>(new).indexes = v;
    autorelease(env, new)
}

// UIKit additions
- (NSInteger)row {
    section_and_row(env, this).1 as NSInteger
}
- (NSInteger)section {
    section_and_row(env, this).0 as NSInteger
}

- (NSComparisonResult)compare:(id)other {
    let a = env.objc.borrow::<NSIndexPathHostObject>(this).indexes.clone();
    let b = env.objc.borrow::<NSIndexPathHostObject>(other).indexes.clone();
    match a.cmp(&b) {
        std::cmp::Ordering::Less => NSOrderedAscending,
        std::cmp::Ordering::Equal => NSOrderedSame,
        std::cmp::Ordering::Greater => NSOrderedDescending,
    }
}

- (bool)isEqual:(id)other {
    if other == nil {
        return false;
    }
    let class: Class = msg_class![env; NSIndexPath class];
    let is_index_path: bool = msg![env; other isKindOfClass:class];
    if !is_index_path {
        return false;
    }
    env.objc.borrow::<NSIndexPathHostObject>(this).indexes
        == env.objc.borrow::<NSIndexPathHostObject>(other).indexes
}

- (NSUInteger)hash {
    let mut hash: NSUInteger = 0;
    for &i in &env.objc.borrow::<NSIndexPathHostObject>(this).indexes {
        hash = hash.wrapping_mul(31).wrapping_add(i);
    }
    hash
}

- (id)copyWithZone:(NSZonePtr)_zone {
    // Immutable
    retain(env, this)
}

- (id)description {
    let v = env.objc.borrow::<NSIndexPathHostObject>(this).indexes.clone();
    let s = format!(
        "<NSIndexPath {:?}> {{length = {}, path = {}}}",
        this,
        v.len(),
        v.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(" - ")
    );
    let s = from_rust_string(env, s);
    autorelease(env, s)
}

@end

};
