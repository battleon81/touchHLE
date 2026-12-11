/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `UINavigationController` and `UINavigationBar`.

use super::ui_bar_items::{bar_button_item_display_title, UIBarButtonItemHostObject};
use super::{set_parent_view_controller, UIViewControllerHostObject};
use crate::frameworks::core_graphics::{CGFloat, CGPoint, CGRect, CGSize};
use crate::frameworks::foundation::ns_string::get_static_str;
use crate::frameworks::foundation::{ns_array, NSInteger, NSUInteger};
use crate::frameworks::uikit::ui_font::UITextAlignmentCenter;
use crate::frameworks::uikit::ui_view::UIViewHostObject;
use crate::objc::{
    autorelease, id, impl_HostObject_with_superclass, msg, msg_class, msg_super, nil, objc_classes,
    release, retain, ClassExports, NSZonePtr, SEL,
};
use crate::Environment;

// TODO: toolbar
// TODO: animations

pub const NAVIGATION_BAR_HEIGHT: CGFloat = 44.0;

const UIControlStateNormal: NSUInteger = 0;
const UIControlEventTouchUpInside: NSUInteger = 1 << 6;

type UIBarStyle = NSInteger;

#[derive(Default)]
struct UINavigationControllerHostObject {
    superclass: UIViewControllerHostObject,
    /// something implementing UINavigationControllerDelegate
    delegate: id,
    /// Navigation stack of view controllers, non-retaining
    /// (we explicitly retain/release on push/pop messages)
    navigation_stack: Vec<id>,
    /// `UINavigationBar*`
    navigation_bar: id,
    navigation_bar_hidden: bool,
}
impl_HostObject_with_superclass!(UINavigationControllerHostObject);

#[derive(Default)]
struct UINavigationBarHostObject {
    superclass: UIViewHostObject,
    bar_style: UIBarStyle,
    /// `UIColor*`
    tint_color: id,
    /// Views currently showing the items (title, buttons). Strong references.
    item_views: Vec<id>,
    /// Weak reference
    delegate: id,
}
impl_HostObject_with_superclass!(UINavigationBarHostObject);

fn host(env: &mut Environment, nav: id) -> &mut UINavigationControllerHostObject {
    env.objc.borrow_mut::<UINavigationControllerHostObject>(nav)
}

fn call_delegate(env: &mut Environment, nav: id, will: bool, vc: id) {
    let delegate = host(env, nav).delegate;
    if delegate == nil {
        return;
    }
    let selector = if will {
        "navigationController:willShowViewController:animated:"
    } else {
        "navigationController:didShowViewController:animated:"
    };
    let sel: SEL = env
        .objc
        .register_host_selector(selector.to_string(), &mut env.mem);
    let responds: bool = msg![env; delegate respondsToSelector:sel];
    if responds {
        if will {
            () = msg![env; delegate navigationController:nav willShowViewController:vc animated:false];
        } else {
            () = msg![env; delegate navigationController:nav didShowViewController:vc animated:false];
        }
    }
}

/// Size the navigation bar and the top view controller's view to fit the
/// navigation controller's view.
fn layout(env: &mut Environment, nav: id) {
    let view = host(env, nav).superclass.view;
    if view == nil {
        return;
    }
    let bounds: CGRect = msg![env; view bounds];
    let bar = host(env, nav).navigation_bar;
    let bar_hidden = host(env, nav).navigation_bar_hidden;
    let bar_height = if bar_hidden {
        0.0
    } else {
        NAVIGATION_BAR_HEIGHT
    };
    if bar != nil {
        let frame = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: bounds.size.width,
                height: NAVIGATION_BAR_HEIGHT,
            },
        };
        () = msg![env; bar setFrame:frame];
        () = msg![env; bar setHidden:bar_hidden];
        update_bar(env, nav);
    }
    if let Some(&top) = host(env, nav).navigation_stack.last() {
        let top_view = env.objc.borrow::<UIViewControllerHostObject>(top).view;
        if top_view != nil {
            let frame = CGRect {
                origin: CGPoint {
                    x: 0.0,
                    y: bar_height,
                },
                size: CGSize {
                    width: bounds.size.width,
                    height: bounds.size.height - bar_height,
                },
            };
            () = msg![env; top_view setFrame:frame];
        }
    }
}

/// Put the top view controller's view on screen.
fn show_top(env: &mut Environment, nav: id) {
    let Some(&top) = host(env, nav).navigation_stack.last() else {
        return;
    };
    let self_view: id = msg![env; nav view];
    call_delegate(env, nav, true, top);
    let top_view: id = msg![env; top view];
    () = msg![env; top viewWillAppear:false];
    () = msg![env; self_view insertSubview:top_view atIndex:0];
    layout(env, nav);
    () = msg![env; top viewDidAppear:false];
    call_delegate(env, nav, false, top);
}

/// Take the top view controller's view off screen.
fn hide_top(env: &mut Environment, nav: id) {
    let Some(&top) = host(env, nav).navigation_stack.last() else {
        return;
    };
    let top_view = env.objc.borrow::<UIViewControllerHostObject>(top).view;
    if top_view == nil {
        return;
    }
    () = msg![env; top viewWillDisappear:false];
    () = msg![env; top_view removeFromSuperview];
    () = msg![env; top viewDidDisappear:false];
}

/// Make a button for the navigation bar (returns a retained view).
fn make_bar_button(
    env: &mut Environment,
    title: id,
    target: id,
    action: SEL,
    x: CGFloat,
    right_aligned: bool,
    bar_width: CGFloat,
) -> id {
    let font: id = msg_class![env; UIFont boldSystemFontOfSize:(12.0 as CGFloat)];
    let text_size: CGSize = if title != nil {
        msg![env; title sizeWithFont:font]
    } else {
        CGSize {
            width: 30.0,
            height: 15.0,
        }
    };
    let width = (text_size.width + 20.0).max(44.0);
    let height: CGFloat = 30.0;
    let x = if right_aligned {
        bar_width - x - width
    } else {
        x
    };
    let frame = CGRect {
        origin: CGPoint {
            x,
            y: (NAVIGATION_BAR_HEIGHT - height) / 2.0,
        },
        size: CGSize { width, height },
    };
    let button: id = msg_class![env; UIButton alloc];
    let button: id = msg![env; button initWithFrame:frame];
    () = msg![env; button setTitle:title forState:UIControlStateNormal];
    () = msg![env; button setFont:font];
    let white: id = msg_class![env; UIColor whiteColor];
    () = msg![env; button setTitleColor:white forState:UIControlStateNormal];
    let bg: id = msg_class![env; UIColor colorWithWhite:(1.0 as CGFloat) alpha:(0.2 as CGFloat)];
    () = msg![env; button setBackgroundColor:bg];
    let layer: id = msg![env; button layer];
    () = msg![env; layer setCornerRadius:(5.0 as CGFloat)];
    () = msg![env; button addTarget:target action:action forControlEvents:UIControlEventTouchUpInside];
    // Size the title label to the button
    () = msg![env; button layoutSubviews];
    button
}

/// Make the view showing a bar button item (returns a retained view).
fn item_view(
    env: &mut Environment,
    item: id,
    x: CGFloat,
    right_aligned: bool,
    bar_width: CGFloat,
) -> id {
    let custom_view: id = msg![env; item customView];
    if custom_view != nil {
        let frame: CGRect = msg![env; custom_view frame];
        let frame = CGRect {
            origin: CGPoint {
                x: if right_aligned {
                    bar_width - x - frame.size.width
                } else {
                    x
                },
                y: (NAVIGATION_BAR_HEIGHT - frame.size.height) / 2.0,
            },
            size: frame.size,
        };
        () = msg![env; custom_view setFrame:frame];
        retain(env, custom_view);
        return custom_view;
    }
    let title = bar_button_item_display_title(env, item);
    let sel = env
        .objc
        .register_host_selector("_touchHLE_barButtonTapped:".to_string(), &mut env.mem);
    let button = make_bar_button(env, title, item, sel, x, right_aligned, bar_width);
    let enabled: bool = msg![env; item isEnabled];
    if !enabled {
        () = msg![env; button setAlpha:(0.4 as CGFloat)];
    }
    env.objc
        .borrow_mut::<UIBarButtonItemHostObject>(item)
        .displayed_in = button;
    button
}

/// Rebuild the navigation bar's contents for the current top item.
fn update_bar(env: &mut Environment, nav: id) {
    let bar = host(env, nav).navigation_bar;
    if bar == nil {
        return;
    }
    let old = std::mem::take(
        &mut env
            .objc
            .borrow_mut::<UINavigationBarHostObject>(bar)
            .item_views,
    );
    for view in old {
        let superview: id = msg![env; view superview];
        if superview == bar {
            () = msg![env; view removeFromSuperview];
        }
        release(env, view);
    }
    let stack = host(env, nav).navigation_stack.clone();
    let Some(&top) = stack.last() else {
        return;
    };
    let bar_bounds: CGRect = msg![env; bar bounds];
    let bar_width = bar_bounds.size.width;
    let item: id = msg![env; top navigationItem];
    let mut new_views = Vec::new();

    // Left: left item, or the back button
    let left_item: id = msg![env; item leftBarButtonItem];
    let hides_back: bool = msg![env; item hidesBackButton];
    let mut left_edge: CGFloat = 0.0;
    if left_item != nil {
        let view = item_view(env, left_item, 5.0, false, bar_width);
        let frame: CGRect = msg![env; view frame];
        left_edge = frame.origin.x + frame.size.width;
        () = msg![env; bar addSubview:view];
        new_views.push(view);
    } else if stack.len() > 1 && !hides_back {
        let previous = stack[stack.len() - 2];
        let previous_item: id = msg![env; previous navigationItem];
        let back_item: id = msg![env; previous_item backBarButtonItem];
        let mut title = if back_item != nil {
            bar_button_item_display_title(env, back_item)
        } else {
            msg![env; previous_item title]
        };
        if title == nil {
            title = get_static_str(env, "Back");
        }
        let sel = env
            .objc
            .register_host_selector("_touchHLE_backButtonTapped:".to_string(), &mut env.mem);
        let button = make_bar_button(env, title, nav, sel, 5.0, false, bar_width);
        let frame: CGRect = msg![env; button frame];
        left_edge = frame.origin.x + frame.size.width;
        () = msg![env; bar addSubview:button];
        new_views.push(button);
    }

    // Right
    let right_item: id = msg![env; item rightBarButtonItem];
    let mut right_edge: CGFloat = bar_width;
    if right_item != nil {
        let view = item_view(env, right_item, 5.0, true, bar_width);
        let frame: CGRect = msg![env; view frame];
        right_edge = frame.origin.x;
        () = msg![env; bar addSubview:view];
        new_views.push(view);
    }

    // Title
    let title_view: id = msg![env; item titleView];
    if title_view != nil {
        let frame: CGRect = msg![env; title_view frame];
        let max_width = (right_edge - left_edge - 10.0).max(0.0);
        let width = frame.size.width.min(max_width);
        let frame = CGRect {
            origin: CGPoint {
                x: ((bar_width - width) / 2.0)
                    .min(right_edge - 5.0 - width)
                    .max(left_edge + 5.0),
                y: (NAVIGATION_BAR_HEIGHT - frame.size.height) / 2.0,
            },
            size: CGSize {
                width,
                height: frame.size.height,
            },
        };
        () = msg![env; title_view setFrame:frame];
        () = msg![env; bar addSubview:title_view];
        retain(env, title_view);
        new_views.push(title_view);
    } else {
        let title: id = msg![env; item title];
        if title != nil {
            let width = (right_edge - left_edge - 10.0).max(0.0);
            let frame = CGRect {
                origin: CGPoint {
                    x: left_edge + 5.0,
                    y: 0.0,
                },
                size: CGSize {
                    width,
                    height: NAVIGATION_BAR_HEIGHT,
                },
            };
            let label: id = msg_class![env; UILabel alloc];
            let label: id = msg![env; label initWithFrame:frame];
            () = msg![env; label setText:title];
            let font: id = msg_class![env; UIFont boldSystemFontOfSize:(18.0 as CGFloat)];
            () = msg![env; label setFont:font];
            let white: id = msg_class![env; UIColor whiteColor];
            () = msg![env; label setTextColor:white];
            let clear: id = msg_class![env; UIColor clearColor];
            () = msg![env; label setBackgroundColor:clear];
            () = msg![env; label setTextAlignment:UITextAlignmentCenter];
            () = msg![env; bar addSubview:label];
            new_views.push(label);
        }
    }

    env.objc
        .borrow_mut::<UINavigationBarHostObject>(bar)
        .item_views = new_views;
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation UINavigationController: UIViewController

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UINavigationControllerHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (id)initWithRootViewController:(id)root_vc { // UIViewController *
    () = msg![env; this pushViewController:root_vc animated:false];
    this
}

- (())dealloc {
    let stack = std::mem::take(&mut host(env, this).navigation_stack);
    for vc in stack {
        set_parent_view_controller(env, vc, nil);
        release(env, vc);
    }
    let bar = host(env, this).navigation_bar;
    release(env, bar);
    msg_super![env; this dealloc]
}

- (())loadView {
    let screen: id = msg_class![env; UIScreen mainScreen];
    let frame: CGRect = msg![env; screen applicationFrame];
    let view: id = msg_class![env; _touchHLE_UILayoutContainerView alloc];
    let view: id = msg![env; view initWithFrame:frame];
    () = msg![env; this setView:view];
    release(env, view);

    let bar_frame = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize { width: frame.size.width, height: NAVIGATION_BAR_HEIGHT },
    };
    let bar: id = msg_class![env; UINavigationBar alloc];
    let bar: id = msg![env; bar initWithFrame:bar_frame];
    host(env, this).navigation_bar = bar;
    () = msg![env; view addSubview:bar];
}

// Internal, called when the view changes size
- (())_touchHLE_layout {
    layout(env, this);
}

// weak/non-retaining
- (())setDelegate:(id)delegate { // something implementing UINavigationControllerDelegate
    log_dbg!("[(UINavigationController*){:?} setDelegate:{:?}]", this, delegate);
    host(env, this).delegate = delegate;
}
- (id)delegate {
    host(env, this).delegate
}

- (())pushViewController:(id)view_controller // UIViewController *
                animated:(bool)_animated {
    assert!(!host(env, this).navigation_stack.contains(&view_controller));
    hide_top(env, this);
    retain(env, view_controller);
    host(env, this).navigation_stack.push(view_controller);
    set_parent_view_controller(env, view_controller, this);
    show_top(env, this);
}

- (id)popViewControllerAnimated:(bool)_animated {
    if host(env, this).navigation_stack.len() <= 1 {
        return nil;
    }
    hide_top(env, this);
    let popped = host(env, this).navigation_stack.pop().unwrap();
    set_parent_view_controller(env, popped, nil);
    show_top(env, this);
    autorelease(env, popped)
}

- (id)popToRootViewControllerAnimated:(bool)_animated {
    let popped: id = msg_class![env; NSMutableArray array];
    if host(env, this).navigation_stack.len() <= 1 {
        return popped;
    }
    hide_top(env, this);
    while host(env, this).navigation_stack.len() > 1 {
        let vc = host(env, this).navigation_stack.pop().unwrap();
        set_parent_view_controller(env, vc, nil);
        () = msg![env; popped insertObject:vc atIndex:0u32];
        release(env, vc);
    }
    show_top(env, this);
    popped
}

- (id)popToViewController:(id)view_controller
                 animated:(bool)_animated {
    let popped: id = msg_class![env; NSMutableArray array];
    if !host(env, this).navigation_stack.contains(&view_controller) {
        return popped;
    }
    hide_top(env, this);
    while *host(env, this).navigation_stack.last().unwrap() != view_controller {
        let vc = host(env, this).navigation_stack.pop().unwrap();
        set_parent_view_controller(env, vc, nil);
        () = msg![env; popped insertObject:vc atIndex:0u32];
        release(env, vc);
    }
    show_top(env, this);
    popped
}

// Internal: the back button in the navigation bar
- (())_touchHLE_backButtonTapped:(id)_sender {
    let _: id = msg![env; this popViewControllerAnimated:true];
}

// Unless one was set explicitly, a navigation controller is represented in a
// tab bar by its root view controller's tab bar item.
- (id)tabBarItem {
    let own = host(env, this).superclass.tab_bar_item;
    if own == nil {
        if let Some(&root) = host(env, this).navigation_stack.first() {
            return msg![env; root tabBarItem];
        }
    }
    msg_super![env; this tabBarItem]
}

- (id)topViewController {
    host(env, this).navigation_stack.last().copied().unwrap_or(nil)
}
- (id)visibleViewController {
    msg![env; this topViewController]
}

- (id)viewControllers {
    let vcs = host(env, this).navigation_stack.to_vec();
    for vc in &vcs {
        retain(env, *vc);
    }
    let res = ns_array::from_vec(env, vcs);
    autorelease(env, res)
}
- (())setViewControllers:(id)controllers { // NSArray *
    msg![env; this setViewControllers:controllers animated:false]
}

- (())setViewControllers:(id)controllers // NSArray *
                animated:(bool)_animated {
    hide_top(env, this);
    let old_stack = std::mem::take(&mut host(env, this).navigation_stack);

    let count: NSUInteger = msg![env; controllers count];
    let mut new_stack = Vec::new();
    for i in 0..count {
        let vc: id = msg![env; controllers objectAtIndex:i];
        retain(env, vc);
        set_parent_view_controller(env, vc, this);
        new_stack.push(vc);
    }
    for vc in old_stack {
        if !new_stack.contains(&vc) {
            set_parent_view_controller(env, vc, nil);
        }
        release(env, vc);
    }
    host(env, this).navigation_stack = new_stack;
    show_top(env, this);
}

- (id)navigationBar {
    let _: id = msg![env; this view];
    host(env, this).navigation_bar
}
- (bool)isNavigationBarHidden {
    host(env, this).navigation_bar_hidden
}
- (())setNavigationBarHidden:(bool)hidden {
    host(env, this).navigation_bar_hidden = hidden;
    layout(env, this);
}
- (())setNavigationBarHidden:(bool)hidden animated:(bool)_animated {
    msg![env; this setNavigationBarHidden:hidden]
}
- (())setToolbarHidden:(bool)_hidden {
    // TODO: toolbar
}

@end

@implementation UINavigationBar: UIView

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UINavigationBarHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (id)initWithFrame:(CGRect)frame {
    let this: id = msg_super![env; this initWithFrame:frame];
    () = msg![env; this setBarStyle:0];
    this
}

- (())dealloc {
    let host = env.objc.borrow_mut::<UINavigationBarHostObject>(this);
    let views = std::mem::take(&mut host.item_views);
    let tint_color = host.tint_color;
    for view in views {
        release(env, view);
    }
    release(env, tint_color);
    msg_super![env; this dealloc]
}

- (UIBarStyle)barStyle {
    env.objc.borrow::<UINavigationBarHostObject>(this).bar_style
}
- (())setBarStyle:(UIBarStyle)style {
    env.objc.borrow_mut::<UINavigationBarHostObject>(this).bar_style = style;
    let tint_color = env.objc.borrow::<UINavigationBarHostObject>(this).tint_color;
    let color: id = if tint_color != nil {
        tint_color
    } else if style == 0 {
        // UIBarStyleDefault: blue-grey
        msg_class![env; UIColor colorWithRed:(0.43 as CGFloat)
                                        green:(0.52 as CGFloat)
                                         blue:(0.63 as CGFloat)
                                        alpha:(1.0 as CGFloat)]
    } else {
        // UIBarStyleBlack(Opaque/Translucent)
        msg_class![env; UIColor colorWithWhite:(0.08 as CGFloat) alpha:(1.0 as CGFloat)]
    };
    () = msg![env; this setBackgroundColor:color];
}

- (id)tintColor {
    env.objc.borrow::<UINavigationBarHostObject>(this).tint_color
}
- (())setTintColor:(id)color { // UIColor*
    retain(env, color);
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UINavigationBarHostObject>(this).tint_color, color);
    release(env, old);
    let style = env.objc.borrow::<UINavigationBarHostObject>(this).bar_style;
    () = msg![env; this setBarStyle:style];
}

- (())setTranslucent:(bool)_translucent {
}

- (id)delegate {
    env.objc.borrow::<UINavigationBarHostObject>(this).delegate
}
- (())setDelegate:(id)delegate {
    env.objc.borrow_mut::<UINavigationBarHostObject>(this).delegate = delegate;
}

@end

// The root view of container view controllers (navigation and tab bar
// controllers). It tells its controller to lay out its contents when it
// changes size, since touchHLE doesn't do layout automatically.
@implementation _touchHLE_UILayoutContainerView: UIView

- (())setFrame:(CGRect)frame {
    () = msg_super![env; this setFrame:frame];
    () = msg![env; this _touchHLE_layoutController];
}
- (())setBounds:(CGRect)bounds {
    () = msg_super![env; this setBounds:bounds];
    () = msg![env; this _touchHLE_layoutController];
}
- (())_touchHLE_layoutController {
    let controller: id = msg![env; this nextResponder];
    if controller == nil {
        return;
    }
    let sel: SEL = env
        .objc
        .register_host_selector("_touchHLE_layout".to_string(), &mut env.mem);
    let responds: bool = msg![env; controller respondsToSelector:sel];
    if responds {
        () = msg![env; controller _touchHLE_layout];
    }
}

@end

};
