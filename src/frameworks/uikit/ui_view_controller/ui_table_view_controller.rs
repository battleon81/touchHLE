/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `UITableViewController`.

use crate::frameworks::core_graphics::CGRect;
use crate::frameworks::foundation::NSInteger;
use crate::objc::{
    id, impl_HostObject_with_superclass, msg, msg_class, msg_super, nil, objc_classes, release,
    ClassExports, NSZonePtr,
};

type UITableViewStyle = NSInteger;

struct UITableViewControllerHostObject {
    superclass: super::UIViewControllerHostObject,
    style: UITableViewStyle,
    clears_selection_on_view_will_appear: bool,
}
impl_HostObject_with_superclass!(UITableViewControllerHostObject);
impl Default for UITableViewControllerHostObject {
    fn default() -> Self {
        UITableViewControllerHostObject {
            superclass: Default::default(),
            style: 0,
            clears_selection_on_view_will_appear: true,
        }
    }
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation UITableViewController: UIViewController

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UITableViewControllerHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (id)init {
    msg![env; this initWithStyle:0]
}

- (id)initWithStyle:(UITableViewStyle)style {
    let this: id = msg![env; this initWithNibName:nil bundle:nil];
    env.objc.borrow_mut::<UITableViewControllerHostObject>(this).style = style;
    this
}

- (())loadView {
    let style = env.objc.borrow::<UITableViewControllerHostObject>(this).style;
    let screen: id = msg_class![env; UIScreen mainScreen];
    let frame: CGRect = msg![env; screen applicationFrame];
    let table_view: id = msg_class![env; UITableView alloc];
    let table_view: id = msg![env; table_view initWithFrame:frame style:style];
    () = msg![env; table_view setDataSource:this];
    () = msg![env; table_view setDelegate:this];
    () = msg![env; this setView:table_view];
    release(env, table_view);
}

- (id)tableView {
    msg![env; this view]
}
- (())setTableView:(id)table_view {
    msg![env; this setView:table_view]
}

- (bool)clearsSelectionOnViewWillAppear {
    env.objc.borrow::<UITableViewControllerHostObject>(this).clears_selection_on_view_will_appear
}
- (())setClearsSelectionOnViewWillAppear:(bool)clears {
    env.objc.borrow_mut::<UITableViewControllerHostObject>(this).clears_selection_on_view_will_appear = clears;
}

- (())viewWillAppear:(bool)animated {
    () = msg_super![env; this viewWillAppear:animated];
    let table_view: id = msg![env; this tableView];
    if table_view == nil {
        return;
    }
    () = msg![env; table_view _touchHLE_reloadDataIfNeeded];
    let clears = env.objc.borrow::<UITableViewControllerHostObject>(this).clears_selection_on_view_will_appear;
    if clears {
        let selected: id = msg![env; table_view indexPathForSelectedRow];
        if selected != nil {
            () = msg![env; table_view deselectRowAtIndexPath:selected animated:animated];
        }
    }
}

@end

};
