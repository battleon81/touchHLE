/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `UITabBarController` and `UITabBar`.

use super::{set_parent_view_controller, UIViewControllerHostObject};
use crate::frameworks::core_graphics::{CGFloat, CGPoint, CGRect, CGSize};
use crate::frameworks::foundation::{ns_array, NSUInteger};
use crate::frameworks::uikit::ui_font::UITextAlignmentCenter;
use crate::objc::{
    autorelease, id, impl_HostObject_with_superclass, msg, msg_class, msg_super, nil, objc_classes,
    release, retain, Class, ClassExports, NSZonePtr, SEL,
};
use crate::Environment;

pub const TAB_BAR_HEIGHT: CGFloat = 49.0;

const UIControlEventTouchUpInside: NSUInteger = 1 << 6;

#[derive(Default)]
struct UITabBarControllerHostObject {
    superclass: UIViewControllerHostObject,
    /// Strong references
    view_controllers: Vec<id>,
    selected_index: usize,
    /// Weak reference
    delegate: id,
    /// `UIView*` (a `UITabBar`)
    tab_bar: id,
    /// One button per tab. Strong references.
    tab_buttons: Vec<id>,
    /// Is the selected view controller's view currently shown?
    showing: bool,
}
impl_HostObject_with_superclass!(UITabBarControllerHostObject);

fn host(env: &mut Environment, tbc: id) -> &mut UITabBarControllerHostObject {
    env.objc.borrow_mut::<UITabBarControllerHostObject>(tbc)
}

fn responds(env: &mut Environment, object: id, selector: &str) -> bool {
    if object == nil {
        return false;
    }
    let sel: SEL = env
        .objc
        .register_host_selector(selector.to_string(), &mut env.mem);
    msg![env; object respondsToSelector:sel]
}

fn ensure_view(env: &mut Environment, tbc: id) -> id {
    msg![env; tbc view]
}

/// Lay out the tab bar, its buttons, and the selected view controller's view.
fn layout(env: &mut Environment, tbc: id) {
    let view = host(env, tbc).superclass.view;
    if view == nil {
        return;
    }
    let bounds: CGRect = msg![env; view bounds];
    let tab_bar = host(env, tbc).tab_bar;
    let bar_frame = CGRect {
        origin: CGPoint {
            x: 0.0,
            y: bounds.size.height - TAB_BAR_HEIGHT,
        },
        size: CGSize {
            width: bounds.size.width,
            height: TAB_BAR_HEIGHT,
        },
    };
    () = msg![env; tab_bar setFrame:bar_frame];

    let buttons = host(env, tbc).tab_buttons.clone();
    let n = buttons.len().max(1) as CGFloat;
    let button_width = bounds.size.width / n;
    for (i, &button) in buttons.iter().enumerate() {
        let frame = CGRect {
            origin: CGPoint {
                x: button_width * i as CGFloat,
                y: 0.0,
            },
            size: CGSize {
                width: button_width,
                height: TAB_BAR_HEIGHT,
            },
        };
        () = msg![env; button setFrame:frame];
        () = msg![env; button layoutSubviews];
        // Layout of the icon and the title inside the button
        let subviews: id = msg![env; button subviews];
        let count: NSUInteger = msg![env; subviews count];
        for j in 0..count {
            let subview: id = msg![env; subviews objectAtIndex:j];
            let tag: crate::frameworks::foundation::NSInteger = msg![env; subview tag];
            let frame = match tag {
                1 => CGRect {
                    // icon
                    origin: CGPoint {
                        x: (button_width - 30.0) / 2.0,
                        y: 3.0,
                    },
                    size: CGSize {
                        width: 30.0,
                        height: 30.0,
                    },
                },
                2 => CGRect {
                    // title
                    origin: CGPoint { x: 0.0, y: 33.0 },
                    size: CGSize {
                        width: button_width,
                        height: 14.0,
                    },
                },
                _ => continue,
            };
            () = msg![env; subview setFrame:frame];
        }
    }
    update_buttons(env, tbc);

    let selected = selected_vc(env, tbc);
    if selected != nil && host(env, tbc).showing {
        let vc_view: id = msg![env; selected view];
        let frame = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: bounds.size.width,
                height: bounds.size.height - TAB_BAR_HEIGHT,
            },
        };
        () = msg![env; vc_view setFrame:frame];
    }
}

fn selected_vc(env: &mut Environment, tbc: id) -> id {
    let host = host(env, tbc);
    host.view_controllers
        .get(host.selected_index)
        .copied()
        .unwrap_or(nil)
}

fn update_buttons(env: &mut Environment, tbc: id) {
    let buttons = host(env, tbc).tab_buttons.clone();
    let selected_index = host(env, tbc).selected_index;
    for (i, button) in buttons.into_iter().enumerate() {
        let selected = i == selected_index;
        let bg: id = if selected {
            msg_class![env; UIColor colorWithWhite:(1.0 as CGFloat) alpha:(0.18 as CGFloat)]
        } else {
            msg_class![env; UIColor clearColor]
        };
        () = msg![env; button setBackgroundColor:bg];
        let subviews: id = msg![env; button subviews];
        let count: NSUInteger = msg![env; subviews count];
        for j in 0..count {
            let subview: id = msg![env; subviews objectAtIndex:j];
            let tag: crate::frameworks::foundation::NSInteger = msg![env; subview tag];
            match tag {
                1 => {
                    let alpha: CGFloat = if selected { 1.0 } else { 0.5 };
                    () = msg![env; subview setAlpha:alpha];
                }
                2 => {
                    let color: id = if selected {
                        msg_class![env; UIColor whiteColor]
                    } else {
                        msg_class![env; UIColor grayColor]
                    };
                    () = msg![env; subview setTextColor:color];
                }
                _ => (),
            }
        }
    }
}

fn rebuild_buttons(env: &mut Environment, tbc: id) {
    let tab_bar = host(env, tbc).tab_bar;
    let old = std::mem::take(&mut host(env, tbc).tab_buttons);
    for button in old {
        () = msg![env; button removeFromSuperview];
        release(env, button);
    }
    let vcs = host(env, tbc).view_controllers.clone();
    let mut buttons = Vec::new();
    let action: SEL = env
        .objc
        .register_host_selector("_touchHLE_tabButtonTapped:".to_string(), &mut env.mem);
    for vc in vcs {
        let item: id = msg![env; vc tabBarItem];
        let button: id = msg_class![env; UIButton alloc];
        let button: id = msg![env; button initWithFrame:(CGRect::default())];
        () = msg![env; button addTarget:tbc action:action forControlEvents:UIControlEventTouchUpInside];

        let image: id = msg![env; item image];
        if image != nil {
            let image_view: id = msg_class![env; UIImageView alloc];
            let image_view: id = msg![env; image_view initWithImage:image];
            () = msg![env; image_view setTag:1];
            () = msg![env; button addSubview:image_view];
            release(env, image_view);
        }
        let title: id = msg![env; item title];
        if title != nil {
            let label: id = msg_class![env; UILabel alloc];
            let label: id = msg![env; label initWithFrame:(CGRect::default())];
            () = msg![env; label setText:title];
            let font: id = msg_class![env; UIFont boldSystemFontOfSize:(10.0 as CGFloat)];
            () = msg![env; label setFont:font];
            let clear: id = msg_class![env; UIColor clearColor];
            () = msg![env; label setBackgroundColor:clear];
            () = msg![env; label setTextAlignment:UITextAlignmentCenter];
            () = msg![env; label setTag:2];
            () = msg![env; button addSubview:label];
            release(env, label);
        }
        () = msg![env; tab_bar addSubview:button];
        buttons.push(button);
    }
    host(env, tbc).tab_buttons = buttons;
}

fn hide_selected(env: &mut Environment, tbc: id) {
    if !host(env, tbc).showing {
        return;
    }
    host(env, tbc).showing = false;
    let vc = selected_vc(env, tbc);
    if vc == nil {
        return;
    }
    let vc_view = env.objc.borrow::<UIViewControllerHostObject>(vc).view;
    () = msg![env; vc viewWillDisappear:false];
    if vc_view != nil {
        () = msg![env; vc_view removeFromSuperview];
    }
    () = msg![env; vc viewDidDisappear:false];
}

fn show_selected(env: &mut Environment, tbc: id) {
    let vc = selected_vc(env, tbc);
    if vc == nil || host(env, tbc).showing {
        return;
    }
    let view = ensure_view(env, tbc);
    let vc_view: id = msg![env; vc view];
    () = msg![env; vc viewWillAppear:false];
    () = msg![env; view insertSubview:vc_view atIndex:0];
    host(env, tbc).showing = true;
    layout(env, tbc);
    () = msg![env; vc viewDidAppear:false];
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation UITabBarController: UIViewController

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UITabBarControllerHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (())dealloc {
    let vcs = std::mem::take(&mut host(env, this).view_controllers);
    for vc in vcs {
        set_parent_view_controller(env, vc, nil);
        release(env, vc);
    }
    let buttons = std::mem::take(&mut host(env, this).tab_buttons);
    for button in buttons {
        release(env, button);
    }
    let tab_bar = host(env, this).tab_bar;
    release(env, tab_bar);
    msg_super![env; this dealloc]
}

- (())loadView {
    let screen: id = msg_class![env; UIScreen mainScreen];
    let frame: CGRect = msg![env; screen applicationFrame];
    let view: id = msg_class![env; _touchHLE_UILayoutContainerView alloc];
    let view: id = msg![env; view initWithFrame:frame];
    let black: id = msg_class![env; UIColor blackColor];
    () = msg![env; view setBackgroundColor:black];
    () = msg![env; this setView:view];
    release(env, view);

    let tab_bar: id = msg_class![env; UITabBar alloc];
    let tab_bar: id = msg![env; tab_bar initWithFrame:(CGRect::default())];
    let bar_color: id = msg_class![env; UIColor colorWithWhite:(0.1 as CGFloat) alpha:(1.0 as CGFloat)];
    () = msg![env; tab_bar setBackgroundColor:bar_color];
    host(env, this).tab_bar = tab_bar;
    () = msg![env; view addSubview:tab_bar];
    rebuild_buttons(env, this);
    layout(env, this);
}

// Internal, called when the view changes size
- (())_touchHLE_layout {
    layout(env, this);
}

- (id)delegate {
    host(env, this).delegate
}
- (())setDelegate:(id)delegate {
    host(env, this).delegate = delegate;
}

- (id)tabBar {
    let _ = ensure_view(env, this);
    host(env, this).tab_bar
}

- (id)viewControllers {
    let vcs = host(env, this).view_controllers.clone();
    for &vc in &vcs {
        retain(env, vc);
    }
    let array = ns_array::from_vec(env, vcs);
    autorelease(env, array)
}
- (())setViewControllers:(id)controllers { // NSArray*
    msg![env; this setViewControllers:controllers animated:false]
}
- (())setViewControllers:(id)controllers // NSArray*
                animated:(bool)_animated {
    let _ = ensure_view(env, this);
    hide_selected(env, this);
    let old = std::mem::take(&mut host(env, this).view_controllers);
    let count: NSUInteger = if controllers == nil { 0 } else { msg![env; controllers count] };
    let mut new = Vec::new();
    for i in 0..count {
        let vc: id = msg![env; controllers objectAtIndex:i];
        retain(env, vc);
        set_parent_view_controller(env, vc, this);
        new.push(vc);
    }
    for vc in old {
        if !new.contains(&vc) {
            set_parent_view_controller(env, vc, nil);
        }
        release(env, vc);
    }
    let len = new.len();
    host(env, this).view_controllers = new;
    if host(env, this).selected_index >= len {
        host(env, this).selected_index = 0;
    }
    rebuild_buttons(env, this);
    show_selected(env, this);
    layout(env, this);
}

- (())setCustomizableViewControllers:(id)_controllers {
    // Customizing ("More..." tab) isn't supported
}
- (id)customizableViewControllers {
    nil
}
- (id)moreNavigationController {
    nil
}

- (NSUInteger)selectedIndex {
    host(env, this).selected_index as NSUInteger
}
- (())setSelectedIndex:(NSUInteger)index {
    let count = host(env, this).view_controllers.len();
    if index as usize >= count {
        log!("Warning: [UITabBarController setSelectedIndex:{}] with {} tabs, ignoring", index, count);
        return;
    }
    if host(env, this).selected_index == index as usize && host(env, this).showing {
        return;
    }
    let _ = ensure_view(env, this);
    hide_selected(env, this);
    host(env, this).selected_index = index as usize;
    show_selected(env, this);
    update_buttons(env, this);
}

- (id)selectedViewController {
    selected_vc(env, this)
}
- (())setSelectedViewController:(id)vc {
    let index = host(env, this).view_controllers.iter().position(|&v| v == vc);
    if let Some(index) = index {
        () = msg![env; this setSelectedIndex:(index as NSUInteger)];
    }
}

// Internal: a tab was tapped
- (())_touchHLE_tabButtonTapped:(id)sender {
    let Some(index) = host(env, this).tab_buttons.iter().position(|&b| b == sender) else {
        return;
    };
    let vc = host(env, this).view_controllers[index];
    let delegate = host(env, this).delegate;
    if responds(env, delegate, "tabBarController:shouldSelectViewController:") {
        let should: bool = msg![env; delegate tabBarController:this shouldSelectViewController:vc];
        if !should {
            return;
        }
    }
    if host(env, this).selected_index == index {
        // Tapping the current tab again goes back to the root of its
        // navigation controller.
        let nav_class: Class = env.objc.get_known_class("UINavigationController", &mut env.mem);
        let vc_class: Class = msg![env; vc class];
        if env.objc.class_is_subclass_of(vc_class, nav_class) {
            let _: id = msg![env; vc popToRootViewControllerAnimated:true];
        }
    } else {
        () = msg![env; this setSelectedIndex:(index as NSUInteger)];
    }
    if responds(env, delegate, "tabBarController:didSelectViewController:") {
        () = msg![env; delegate tabBarController:this didSelectViewController:vc];
    }
}

@end

@implementation UITabBar: UIView
@end

};
