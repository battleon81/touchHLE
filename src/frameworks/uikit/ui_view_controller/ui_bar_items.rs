/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `UIBarItem`, `UIBarButtonItem`, `UITabBarItem` and `UINavigationItem`.
//!
//! These are just models: [super::ui_navigation_controller] and
//! [super::ui_tab_bar_controller] create the views that display them.

use crate::frameworks::core_graphics::CGFloat;
use crate::frameworks::foundation::ns_string::get_static_str;
use crate::frameworks::foundation::NSInteger;
use crate::objc::{
    id, impl_HostObject_with_superclass, msg, msg_send, msg_super, nil, objc_classes, release,
    retain, ClassExports, HostObject, NSZonePtr, SEL,
};
use crate::Environment;

type UIBarButtonSystemItem = NSInteger;
type UIBarButtonItemStyle = NSInteger;

pub struct UIBarItemHostObject {
    /// `NSString*`
    title: id,
    /// `UIImage*`
    image: id,
    tag: NSInteger,
    enabled: bool,
}
impl HostObject for UIBarItemHostObject {}
impl Default for UIBarItemHostObject {
    fn default() -> Self {
        UIBarItemHostObject {
            title: nil,
            image: nil,
            tag: 0,
            enabled: true,
        }
    }
}

#[derive(Default)]
pub struct UIBarButtonItemHostObject {
    superclass: UIBarItemHostObject,
    /// Weak reference
    target: id,
    action: Option<SEL>,
    style: UIBarButtonItemStyle,
    system_item: Option<UIBarButtonSystemItem>,
    width: CGFloat,
    /// `UIView*`
    custom_view: id,
    /// The view currently displaying this item, if any. Weak reference.
    pub(super) displayed_in: id,
}
impl_HostObject_with_superclass!(UIBarButtonItemHostObject);

#[derive(Default)]
pub struct UITabBarItemHostObject {
    superclass: UIBarItemHostObject,
    /// `NSString*`
    badge_value: id,
}
impl_HostObject_with_superclass!(UITabBarItemHostObject);

#[derive(Default)]
pub struct UINavigationItemHostObject {
    /// `NSString*`
    title: id,
    /// `NSString*`
    prompt: id,
    /// `UIView*`
    title_view: id,
    /// `UIBarButtonItem*`
    back_bar_button_item: id,
    /// `UIBarButtonItem*`
    left_bar_button_item: id,
    /// `UIBarButtonItem*`
    right_bar_button_item: id,
    hides_back_button: bool,
}
impl HostObject for UINavigationItemHostObject {}

/// Title to show for a system bar button item.
fn system_item_title(item: UIBarButtonSystemItem) -> &'static str {
    match item {
        0 => "Done",
        1 => "Cancel",
        2 => "Edit",
        3 => "Save",
        4 => "+",
        7 => "Reply",
        8 => "Action",
        13 => "Search",
        14 => "Refresh",
        15 => "Stop",
        16 => "Camera",
        17 => "Trash",
        18 => "Play",
        19 => "Pause",
        20 => "<<",
        21 => ">>",
        22 => "Undo",
        23 => "Redo",
        _ => "",
    }
}

/// Text to display for a bar button item (a title or a system item's name).
pub fn bar_button_item_display_title(env: &mut Environment, item: id) -> id {
    let title = env.objc.borrow::<UIBarItemHostObject>(item).title;
    if title != nil {
        return title;
    }
    if let Some(system_item) = env
        .objc
        .borrow::<UIBarButtonItemHostObject>(item)
        .system_item
    {
        return get_static_str(env, system_item_title(system_item));
    }
    nil
}

/// Fire the action of a bar button item, as if it was tapped.
pub fn fire_bar_button_item(env: &mut Environment, item: id, sender: id) {
    let enabled = env.objc.borrow::<UIBarItemHostObject>(item).enabled;
    if !enabled {
        return;
    }
    let &UIBarButtonItemHostObject { target, action, .. } = env.objc.borrow(item);
    let Some(action) = action else {
        return;
    };
    if target == nil {
        log!(
            "TODO: UIBarButtonItem {:?} with nil target (responder chain)",
            item
        );
        return;
    }
    let sel_str = action.as_str(&env.mem);
    log_dbg!(
        "UIBarButtonItem {:?}: sending {} to {:?}",
        item,
        sel_str,
        target
    );
    if sel_str.ends_with(':') {
        () = msg_send(env, (target, action, sender));
    } else {
        () = msg_send(env, (target, action));
    }
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation UIBarItem: NSObject

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UIBarItemHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (())dealloc {
    let &UIBarItemHostObject { title, image, .. } = env.objc.borrow(this);
    release(env, title);
    release(env, image);
    env.objc.dealloc_object(this, &mut env.mem)
}

- (id)title {
    env.objc.borrow::<UIBarItemHostObject>(this).title
}
- (())setTitle:(id)title { // NSString*
    let title: id = msg![env; title copy];
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UIBarItemHostObject>(this).title, title);
    release(env, old);
}

- (id)image {
    env.objc.borrow::<UIBarItemHostObject>(this).image
}
- (())setImage:(id)image { // UIImage*
    retain(env, image);
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UIBarItemHostObject>(this).image, image);
    release(env, old);
}

- (NSInteger)tag {
    env.objc.borrow::<UIBarItemHostObject>(this).tag
}
- (())setTag:(NSInteger)tag {
    env.objc.borrow_mut::<UIBarItemHostObject>(this).tag = tag;
}

- (bool)isEnabled {
    env.objc.borrow::<UIBarItemHostObject>(this).enabled
}
- (())setEnabled:(bool)enabled {
    env.objc.borrow_mut::<UIBarItemHostObject>(this).enabled = enabled;
}

@end

@implementation UIBarButtonItem: UIBarItem

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UIBarButtonItemHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (id)init {
    this
}

- (id)initWithBarButtonSystemItem:(UIBarButtonSystemItem)system_item
                           target:(id)target
                           action:(SEL)action {
    let host = env.objc.borrow_mut::<UIBarButtonItemHostObject>(this);
    host.system_item = Some(system_item);
    host.target = target;
    host.action = Some(action);
    this
}

- (id)initWithTitle:(id)title // NSString*
              style:(UIBarButtonItemStyle)style
             target:(id)target
             action:(SEL)action {
    () = msg![env; this setTitle:title];
    let host = env.objc.borrow_mut::<UIBarButtonItemHostObject>(this);
    host.style = style;
    host.target = target;
    host.action = Some(action);
    this
}

- (id)initWithImage:(id)image // UIImage*
              style:(UIBarButtonItemStyle)style
             target:(id)target
             action:(SEL)action {
    () = msg![env; this setImage:image];
    let host = env.objc.borrow_mut::<UIBarButtonItemHostObject>(this);
    host.style = style;
    host.target = target;
    host.action = Some(action);
    this
}

- (id)initWithCustomView:(id)view { // UIView*
    retain(env, view);
    env.objc.borrow_mut::<UIBarButtonItemHostObject>(this).custom_view = view;
    this
}

- (())dealloc {
    let custom_view = env.objc.borrow::<UIBarButtonItemHostObject>(this).custom_view;
    release(env, custom_view);
    msg_super![env; this dealloc]
}

- (())setEnabled:(bool)enabled {
    env.objc.borrow_mut::<UIBarItemHostObject>(this).enabled = enabled;
    // Reflect the change in the button currently showing this item
    let displayed_in = env.objc.borrow::<UIBarButtonItemHostObject>(this).displayed_in;
    if displayed_in != nil {
        let alpha: CGFloat = if enabled { 1.0 } else { 0.4 };
        () = msg![env; displayed_in setAlpha:alpha];
    }
}

- (id)target {
    env.objc.borrow::<UIBarButtonItemHostObject>(this).target
}
- (())setTarget:(id)target {
    env.objc.borrow_mut::<UIBarButtonItemHostObject>(this).target = target;
}
- (())setAction:(SEL)action {
    env.objc.borrow_mut::<UIBarButtonItemHostObject>(this).action = if action.is_null() { None } else { Some(action) };
}
- (UIBarButtonItemStyle)style {
    env.objc.borrow::<UIBarButtonItemHostObject>(this).style
}
- (())setStyle:(UIBarButtonItemStyle)style {
    env.objc.borrow_mut::<UIBarButtonItemHostObject>(this).style = style;
}
- (CGFloat)width {
    env.objc.borrow::<UIBarButtonItemHostObject>(this).width
}
- (())setWidth:(CGFloat)width {
    env.objc.borrow_mut::<UIBarButtonItemHostObject>(this).width = width;
}
- (id)customView {
    env.objc.borrow::<UIBarButtonItemHostObject>(this).custom_view
}
- (())setCustomView:(id)view {
    retain(env, view);
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UIBarButtonItemHostObject>(this).custom_view, view);
    release(env, old);
}

// Internal: action of the UIButton displaying this item
- (())_touchHLE_barButtonTapped:(id)sender {
    fire_bar_button_item(env, this, sender);
}

@end

@implementation UITabBarItem: UIBarItem

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UITabBarItemHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (id)initWithTitle:(id)title // NSString*
              image:(id)image // UIImage*
                tag:(NSInteger)tag {
    () = msg![env; this setTitle:title];
    () = msg![env; this setImage:image];
    () = msg![env; this setTag:tag];
    this
}

- (id)initWithTabBarSystemItem:(NSInteger)system_item
                           tag:(NSInteger)tag {
    let title = match system_item {
        0 => "More",
        1 => "Favorites",
        2 => "Featured",
        3 => "Top Rated",
        4 => "Recents",
        5 => "Contacts",
        6 => "History",
        7 => "Bookmarks",
        8 => "Search",
        9 => "Downloads",
        10 => "Most Recent",
        11 => "Most Viewed",
        _ => "",
    };
    let title = get_static_str(env, title);
    () = msg![env; this setTitle:title];
    () = msg![env; this setTag:tag];
    this
}

- (())dealloc {
    let badge_value = env.objc.borrow::<UITabBarItemHostObject>(this).badge_value;
    release(env, badge_value);
    msg_super![env; this dealloc]
}

- (id)badgeValue {
    env.objc.borrow::<UITabBarItemHostObject>(this).badge_value
}
- (())setBadgeValue:(id)value { // NSString*
    let value: id = msg![env; value copy];
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UITabBarItemHostObject>(this).badge_value, value);
    release(env, old);
}

@end

@implementation UINavigationItem: NSObject

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UINavigationItemHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (id)init {
    this
}

- (id)initWithTitle:(id)title { // NSString*
    () = msg![env; this setTitle:title];
    this
}

- (())dealloc {
    let &UINavigationItemHostObject {
        title,
        prompt,
        title_view,
        back_bar_button_item,
        left_bar_button_item,
        right_bar_button_item,
        ..
    } = env.objc.borrow(this);
    release(env, title);
    release(env, prompt);
    release(env, title_view);
    release(env, back_bar_button_item);
    release(env, left_bar_button_item);
    release(env, right_bar_button_item);
    env.objc.dealloc_object(this, &mut env.mem)
}

- (id)title {
    env.objc.borrow::<UINavigationItemHostObject>(this).title
}
- (())setTitle:(id)title { // NSString*
    let title: id = msg![env; title copy];
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UINavigationItemHostObject>(this).title, title);
    release(env, old);
}

- (id)prompt {
    env.objc.borrow::<UINavigationItemHostObject>(this).prompt
}
- (())setPrompt:(id)prompt { // NSString*
    let prompt: id = msg![env; prompt copy];
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UINavigationItemHostObject>(this).prompt, prompt);
    release(env, old);
}

- (id)titleView {
    env.objc.borrow::<UINavigationItemHostObject>(this).title_view
}
- (())setTitleView:(id)view { // UIView*
    retain(env, view);
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UINavigationItemHostObject>(this).title_view, view);
    release(env, old);
}

- (id)backBarButtonItem {
    env.objc.borrow::<UINavigationItemHostObject>(this).back_bar_button_item
}
- (())setBackBarButtonItem:(id)item { // UIBarButtonItem*
    retain(env, item);
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UINavigationItemHostObject>(this).back_bar_button_item, item);
    release(env, old);
}

- (id)leftBarButtonItem {
    env.objc.borrow::<UINavigationItemHostObject>(this).left_bar_button_item
}
- (())setLeftBarButtonItem:(id)item { // UIBarButtonItem*
    retain(env, item);
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UINavigationItemHostObject>(this).left_bar_button_item, item);
    release(env, old);
}
- (())setLeftBarButtonItem:(id)item animated:(bool)_animated {
    msg![env; this setLeftBarButtonItem:item]
}

- (id)rightBarButtonItem {
    env.objc.borrow::<UINavigationItemHostObject>(this).right_bar_button_item
}
- (())setRightBarButtonItem:(id)item { // UIBarButtonItem*
    retain(env, item);
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UINavigationItemHostObject>(this).right_bar_button_item, item);
    release(env, old);
}
- (())setRightBarButtonItem:(id)item animated:(bool)_animated {
    msg![env; this setRightBarButtonItem:item]
}

- (bool)hidesBackButton {
    env.objc.borrow::<UINavigationItemHostObject>(this).hides_back_button
}
- (())setHidesBackButton:(bool)hides {
    env.objc.borrow_mut::<UINavigationItemHostObject>(this).hides_back_button = hides;
}
- (())setHidesBackButton:(bool)hides animated:(bool)_animated {
    env.objc.borrow_mut::<UINavigationItemHostObject>(this).hides_back_button = hides;
}

@end

};
