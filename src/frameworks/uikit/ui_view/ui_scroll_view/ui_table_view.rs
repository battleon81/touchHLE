/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! `UITableView` and `UITableViewCell`.
//!
//! This is a fairly simple implementation: rows have the same height within
//! a section (the delegate is asked about the first row of each section),
//! section headers don't stick to the top, and there's no editing mode.
//! Cells are created lazily for the visible rows only and are reused, so
//! large tables (thousands of rows) are fine.

use super::UIScrollViewHostObject;
use crate::frameworks::core_graphics::{CGFloat, CGPoint, CGRect, CGSize};
use crate::frameworks::foundation::ns_index_path::{index_path_for_row, section_and_row};
use crate::frameworks::foundation::ns_string::{from_rust_string, get_static_str, to_rust_string};
use crate::frameworks::foundation::{NSInteger, NSUInteger};
use crate::frameworks::uikit::ui_font::{UITextAlignmentCenter, UITextAlignmentRight};
use crate::frameworks::uikit::ui_view::{autoresize_subviews, UIViewHostObject};
use crate::objc::{
    autorelease, id, impl_HostObject_with_superclass, msg, msg_class, msg_super, nil, objc_classes,
    release, retain, ClassExports, NSZonePtr, SEL,
};
use crate::Environment;
use std::collections::HashMap;

type UITableViewStyle = NSInteger;
const UITableViewStylePlain: UITableViewStyle = 0;

type UITableViewCellStyle = NSInteger;
const UITableViewCellStyleDefault: UITableViewCellStyle = 0;

type UITableViewCellAccessoryType = NSInteger;
const UITableViewCellAccessoryNone: UITableViewCellAccessoryType = 0;

type UITableViewCellSelectionStyle = NSInteger;
const UITableViewCellSelectionStyleNone: UITableViewCellSelectionStyle = 0;
const UITableViewCellSelectionStyleBlue: UITableViewCellSelectionStyle = 1;

type UITableViewScrollPosition = NSInteger;
const UITableViewScrollPositionNone: UITableViewScrollPosition = 0;
const UITableViewScrollPositionTop: UITableViewScrollPosition = 1;
const UITableViewScrollPositionMiddle: UITableViewScrollPosition = 2;
const UITableViewScrollPositionBottom: UITableViewScrollPosition = 3;

const DEFAULT_ROW_HEIGHT: CGFloat = 44.0;
const DEFAULT_SECTION_HEADER_HEIGHT: CGFloat = 22.0;
const INDEX_WIDTH: CGFloat = 24.0;
/// How far (in points) a touch can move before it's a scroll, not a tap.
const TAP_SLOP: CGFloat = 8.0;

type RowIndex = (usize, usize); // (section, row)

struct SectionGeometry {
    /// Top of the section (its header, if any) in content co-ordinates.
    y: CGFloat,
    header_height: CGFloat,
    header_title: Option<String>,
    row_count: usize,
    row_height: CGFloat,
}
impl SectionGeometry {
    fn rows_y(&self) -> CGFloat {
        self.y + self.header_height
    }
    fn height(&self) -> CGFloat {
        self.header_height + self.row_height * self.row_count as CGFloat
    }
}

struct Tracking {
    /// Window co-ordinates where the touch started.
    start: CGPoint,
    row: Option<RowIndex>,
    scrolling: bool,
}

pub struct UITableViewHostObject {
    superclass: UIScrollViewHostObject,
    /// Weak reference
    data_source: id,
    style: UITableViewStyle,
    row_height: CGFloat,
    section_header_height: CGFloat,
    allows_selection: bool,
    /// `UIColor*`
    separator_color: id,
    separator_style: NSInteger,
    /// `UIView*`
    table_header_view: id,
    /// `UIView*`
    table_footer_view: id,
    loaded: bool,
    sections: Vec<SectionGeometry>,
    /// Cells currently in the view hierarchy. Strong references.
    visible_cells: HashMap<RowIndex, id>,
    /// Cells available for reuse, by reuse identifier. Strong references.
    reusable_cells: HashMap<String, Vec<id>>,
    /// Section header labels currently in the view hierarchy. Strong
    /// references.
    header_views: HashMap<usize, id>,
    selected: Option<RowIndex>,
    tracking: Option<Tracking>,
    /// `_touchHLE_UITableViewIndex*`, the section index on the right side.
    index_view: id,
    index_section_count: usize,
    laying_out: bool,
}

/// Most entries the section index shows; long indexes are sampled.
fn index_display_entries(count: usize, height: CGFloat) -> Vec<usize> {
    let max = ((height / 12.0).floor() as usize).max(1);
    if count <= max {
        return (0..count).collect();
    }
    (0..max).map(|i| i * count / max).collect()
}
impl_HostObject_with_superclass!(UITableViewHostObject);
impl Default for UITableViewHostObject {
    fn default() -> Self {
        UITableViewHostObject {
            superclass: Default::default(),
            data_source: nil,
            style: UITableViewStylePlain,
            row_height: DEFAULT_ROW_HEIGHT,
            section_header_height: DEFAULT_SECTION_HEADER_HEIGHT,
            allows_selection: true,
            separator_color: nil,
            separator_style: 1,
            table_header_view: nil,
            table_footer_view: nil,
            loaded: false,
            sections: Vec::new(),
            visible_cells: HashMap::new(),
            reusable_cells: HashMap::new(),
            header_views: HashMap::new(),
            selected: None,
            tracking: None,
            index_view: nil,
            index_section_count: 0,
            laying_out: false,
        }
    }
}

pub struct UITableViewCellHostObject {
    superclass: UIViewHostObject,
    /// `NSString*`
    reuse_identifier: id,
    /// `UIView*`
    content_view: id,
    /// `UILabel*`, created lazily
    text_label: id,
    /// `UILabel*`, created lazily
    detail_text_label: id,
    /// `UIImageView*`, created lazily
    image_view: id,
    /// `UIView*`
    accessory_view: id,
    /// `UILabel*` showing the standard accessory (if any)
    accessory_label: id,
    style: UITableViewCellStyle,
    accessory_type: UITableViewCellAccessoryType,
    selection_style: UITableViewCellSelectionStyle,
    selected: bool,
    highlighted: bool,
}
impl_HostObject_with_superclass!(UITableViewCellHostObject);
impl Default for UITableViewCellHostObject {
    fn default() -> Self {
        UITableViewCellHostObject {
            superclass: Default::default(),
            reuse_identifier: nil,
            content_view: nil,
            text_label: nil,
            detail_text_label: nil,
            image_view: nil,
            accessory_view: nil,
            accessory_label: nil,
            style: UITableViewCellStyleDefault,
            accessory_type: UITableViewCellAccessoryNone,
            selection_style: UITableViewCellSelectionStyleBlue,
            selected: false,
            highlighted: false,
        }
    }
}

#[derive(Default)]
struct UITableViewIndexHostObject {
    superclass: UIViewHostObject,
    /// Weak reference
    table_view: id,
    /// `UILabel*`s, strong references
    labels: Vec<id>,
    /// Number of index entries (may be more than the labels shown)
    entry_count: usize,
}
impl_HostObject_with_superclass!(UITableViewIndexHostObject);

fn responds(env: &mut Environment, object: id, selector: &str) -> Option<SEL> {
    if object == nil {
        return None;
    }
    let sel = env
        .objc
        .register_host_selector(selector.to_string(), &mut env.mem);
    let responds: bool = msg![env; object respondsToSelector:sel];
    if responds {
        Some(sel)
    } else {
        None
    }
}

fn host(env: &mut Environment, table_view: id) -> &mut UITableViewHostObject {
    env.objc.borrow_mut::<UITableViewHostObject>(table_view)
}

/// Content-space rectangle of a row.
fn rect_for_row(env: &mut Environment, table_view: id, (section, row): RowIndex) -> CGRect {
    let width = {
        let bounds: CGRect = msg![env; table_view bounds];
        bounds.size.width
    };
    let host = host(env, table_view);
    let Some(geometry) = host.sections.get(section) else {
        return CGRect::default();
    };
    CGRect {
        origin: CGPoint {
            x: 0.0,
            y: geometry.rows_y() + geometry.row_height * row as CGFloat,
        },
        size: CGSize {
            width,
            height: geometry.row_height,
        },
    }
}

/// Which row is at a point (in content co-ordinates), if any.
fn row_at_point(env: &mut Environment, table_view: id, point: CGPoint) -> Option<RowIndex> {
    let host = host(env, table_view);
    for (section, geometry) in host.sections.iter().enumerate() {
        let rows_y = geometry.rows_y();
        if point.y < geometry.y || point.y >= geometry.y + geometry.height() {
            continue;
        }
        if point.y < rows_y || geometry.row_height <= 0.0 {
            return None; // header
        }
        let row = ((point.y - rows_y) / geometry.row_height) as usize;
        if row < geometry.row_count {
            return Some((section, row));
        }
        return None;
    }
    None
}

/// Move a cell out of the view hierarchy and into the reuse queue.
fn enqueue_cell(env: &mut Environment, table_view: id, cell: id) {
    () = msg![env; cell removeFromSuperview];
    let reuse_identifier = env
        .objc
        .borrow::<UITableViewCellHostObject>(cell)
        .reuse_identifier;
    if reuse_identifier == nil {
        release(env, cell);
        return;
    }
    let key = to_rust_string(env, reuse_identifier).to_string();
    host(env, table_view)
        .reusable_cells
        .entry(key)
        .or_default()
        .push(cell);
}

fn remove_all_visible(env: &mut Environment, table_view: id) {
    let cells: Vec<id> = host(env, table_view)
        .visible_cells
        .drain()
        .map(|(_, c)| c)
        .collect();
    for cell in cells {
        enqueue_cell(env, table_view, cell);
    }
    let headers: Vec<id> = host(env, table_view)
        .header_views
        .drain()
        .map(|(_, h)| h)
        .collect();
    for header in headers {
        () = msg![env; header removeFromSuperview];
        release(env, header);
    }
}

fn reload_data(env: &mut Environment, table_view: id) {
    remove_all_visible(env, table_view);

    let data_source = host(env, table_view).data_source;
    let delegate: id = msg![env; table_view delegate];
    let row_height = host(env, table_view).row_height;
    let default_header_height = host(env, table_view).section_header_height;

    let mut sections = Vec::new();
    if data_source != nil {
        let section_count: NSInteger =
            if responds(env, data_source, "numberOfSectionsInTableView:").is_some() {
                msg![env; data_source numberOfSectionsInTableView:table_view]
            } else {
                1
            };
        let wants_title =
            responds(env, data_source, "tableView:titleForHeaderInSection:").is_some();
        let wants_header_height =
            responds(env, delegate, "tableView:heightForHeaderInSection:").is_some();
        let wants_row_height =
            responds(env, delegate, "tableView:heightForRowAtIndexPath:").is_some();

        let mut y: CGFloat = 0.0;
        for section in 0..section_count.max(0) {
            let row_count: NSInteger =
                msg![env; data_source tableView:table_view numberOfRowsInSection:section];
            let row_count = row_count.max(0) as usize;

            let header_title = if wants_title {
                let title: id =
                    msg![env; data_source tableView:table_view titleForHeaderInSection:section];
                if title == nil {
                    None
                } else {
                    Some(to_rust_string(env, title).to_string()).filter(|t| !t.is_empty())
                }
            } else {
                None
            };
            let header_height = if wants_header_height {
                msg![env; delegate tableView:table_view heightForHeaderInSection:section]
            } else if header_title.is_some() {
                default_header_height
            } else {
                0.0
            };

            // For performance, only ask about the first row of the section.
            let row_height = if wants_row_height && row_count > 0 {
                let index_path = index_path_for_row(env, 0, section as NSUInteger);
                let height: CGFloat =
                    msg![env; delegate tableView:table_view heightForRowAtIndexPath:index_path];
                release(env, index_path);
                height
            } else {
                row_height
            };

            let geometry = SectionGeometry {
                y,
                header_height,
                header_title,
                row_count,
                row_height,
            };
            y += geometry.height();
            sections.push(geometry);
        }
    }
    let total_height: CGFloat = sections.iter().map(|s| s.height()).sum();
    let section_count = sections.len();
    {
        let host = host(env, table_view);
        host.sections = sections;
        host.loaded = true;
        if let Some((section, row)) = host.selected {
            if section >= section_count || row >= host.sections[section].row_count {
                host.selected = None;
            }
        }
    }

    let bounds: CGRect = msg![env; table_view bounds];
    let content_size = CGSize {
        width: bounds.size.width,
        height: total_height,
    };
    () = msg![env; table_view setContentSize:content_size];

    update_index(env, table_view);

    // Keep the content offset within the new content.
    let offset: CGPoint = msg![env; table_view contentOffset];
    let max_y = (total_height - bounds.size.height).max(0.0);
    if offset.y > max_y {
        let offset = CGPoint {
            x: offset.x,
            y: max_y,
        };
        () = msg![env; table_view setContentOffset:offset];
    }

    layout_cells(env, table_view);
}

/// Create/remove cells and headers so the visible area is covered.
fn layout_cells(env: &mut Environment, table_view: id) {
    if !host(env, table_view).loaded || host(env, table_view).laying_out {
        return;
    }
    host(env, table_view).laying_out = true;

    let bounds: CGRect = msg![env; table_view bounds];
    let top = bounds.origin.y;
    let bottom = top + bounds.size.height;
    let width = bounds.size.width;

    // Work out what should be visible
    let mut wanted_rows = Vec::new();
    let mut wanted_headers = Vec::new();
    for (section, geometry) in host(env, table_view).sections.iter().enumerate() {
        if geometry.y + geometry.height() <= top || geometry.y >= bottom {
            continue;
        }
        if geometry.header_height > 0.0 && geometry.y + geometry.header_height > top {
            wanted_headers.push((section, geometry.y, geometry.header_height));
        }
        if geometry.row_count == 0 || geometry.row_height <= 0.0 {
            continue;
        }
        let rows_y = geometry.rows_y();
        let first = ((top - rows_y) / geometry.row_height).floor().max(0.0) as usize;
        let last = (((bottom - rows_y) / geometry.row_height).ceil().max(0.0) as usize)
            .min(geometry.row_count);
        for row in first..last {
            wanted_rows.push((section, row));
        }
    }

    // Recycle cells that scrolled out of view
    let stale: Vec<(RowIndex, id)> = host(env, table_view)
        .visible_cells
        .iter()
        .filter(|(index, _)| !wanted_rows.contains(index))
        .map(|(&index, &cell)| (index, cell))
        .collect();
    for (index, cell) in stale {
        host(env, table_view).visible_cells.remove(&index);
        enqueue_cell(env, table_view, cell);
    }
    let stale_headers: Vec<(usize, id)> = host(env, table_view)
        .header_views
        .iter()
        .filter(|(section, _)| !wanted_headers.iter().any(|(s, _, _)| s == *section))
        .map(|(&section, &view)| (section, view))
        .collect();
    for (section, view) in stale_headers {
        host(env, table_view).header_views.remove(&section);
        () = msg![env; view removeFromSuperview];
        release(env, view);
    }

    // Add cells that scrolled into view
    let data_source = host(env, table_view).data_source;
    let delegate: id = msg![env; table_view delegate];
    let will_display = responds(
        env,
        delegate,
        "tableView:willDisplayCell:forRowAtIndexPath:",
    );
    for index in wanted_rows {
        if host(env, table_view).visible_cells.contains_key(&index) {
            continue;
        }
        let index_path = index_path_for_row(env, index.1 as NSUInteger, index.0 as NSUInteger);
        let cell: id = msg![env; data_source tableView:table_view cellForRowAtIndexPath:index_path];
        if cell == nil {
            log!(
                "Warning: table view data source {:?} returned nil cell for {:?}",
                data_source,
                index
            );
            release(env, index_path);
            continue;
        }
        retain(env, cell);
        host(env, table_view).visible_cells.insert(index, cell);

        let frame = rect_for_row(env, table_view, index);
        () = msg![env; cell setFrame:frame];
        let selected = host(env, table_view).selected == Some(index);
        () = msg![env; cell setSelected:selected];
        if will_display.is_some() {
            () = msg![env; delegate tableView:table_view willDisplayCell:cell forRowAtIndexPath:index_path];
        }
        release(env, index_path);

        // Keep cells behind the headers and the index
        () = msg![env; table_view insertSubview:cell atIndex:0];
    }

    // Section headers
    for (section, y, height) in wanted_headers {
        if host(env, table_view).header_views.contains_key(&section) {
            continue;
        }
        let title = host(env, table_view).sections[section]
            .header_title
            .clone()
            .unwrap_or_default();
        let frame = CGRect {
            origin: CGPoint { x: 0.0, y },
            size: CGSize { width, height },
        };
        let label: id = msg_class![env; UILabel alloc];
        let label: id = msg![env; label initWithFrame:frame];
        let text = from_rust_string(env, format!("  {}", title));
        () = msg![env; label setText:text];
        release(env, text);
        let font: id = msg_class![env; UIFont boldSystemFontOfSize:(height * 0.75)];
        () = msg![env; label setFont:font];
        let white: id = msg_class![env; UIColor whiteColor];
        () = msg![env; label setTextColor:white];
        let bg: id = msg_class![env; UIColor colorWithRed:(0.45 as CGFloat)
                                                    green:(0.5 as CGFloat)
                                                     blue:(0.56 as CGFloat)
                                                    alpha:(0.9 as CGFloat)];
        () = msg![env; label setBackgroundColor:bg];
        host(env, table_view).header_views.insert(section, label);
        () = msg![env; table_view addSubview:label];
    }

    // The section index stays at the right edge of the visible area, on top.
    let index_view = host(env, table_view).index_view;
    if index_view != nil {
        let frame = CGRect {
            origin: CGPoint {
                x: width - INDEX_WIDTH,
                y: top,
            },
            size: CGSize {
                width: INDEX_WIDTH,
                height: bounds.size.height,
            },
        };
        () = msg![env; index_view setFrame:frame];
        layout_index(env, index_view);
        () = msg![env; table_view bringSubviewToFront:index_view];
    }

    host(env, table_view).laying_out = false;
}

/// Create or update the section index (A-Z bar), if the data source has one.
fn update_index(env: &mut Environment, table_view: id) {
    let data_source = host(env, table_view).data_source;
    let mut titles: Vec<String> = Vec::new();
    if responds(env, data_source, "sectionIndexTitlesForTableView:").is_some() {
        let array: id = msg![env; data_source sectionIndexTitlesForTableView:table_view];
        if array != nil {
            let count: NSUInteger = msg![env; array count];
            for i in 0..count {
                let title: id = msg![env; array objectAtIndex:i];
                titles.push(to_rust_string(env, title).to_string());
            }
        }
    }
    host(env, table_view).index_section_count = titles.len();

    let old = std::mem::take(&mut host(env, table_view).index_view);
    if old != nil {
        () = msg![env; old removeFromSuperview];
        release(env, old);
    }
    if titles.is_empty() {
        return;
    }

    let index_view: id = msg_class![env; _touchHLE_UITableViewIndex alloc];
    let index_view: id = msg![env; index_view initWithFrame:(CGRect::default())];
    let clear: id =
        msg_class![env; UIColor colorWithWhite:(0.0 as CGFloat) alpha:(0.25 as CGFloat)];
    () = msg![env; index_view setBackgroundColor:clear];
    env.objc
        .borrow_mut::<UITableViewIndexHostObject>(index_view)
        .table_view = table_view;
    let bounds: CGRect = msg![env; table_view bounds];
    let shown = index_display_entries(titles.len(), bounds.size.height);
    let mut labels = Vec::new();
    for title in shown.into_iter().map(|i| titles[i].clone()) {
        let label: id = msg_class![env; UILabel alloc];
        let label: id = msg![env; label initWithFrame:(CGRect::default())];
        let text = from_rust_string(env, title);
        () = msg![env; label setText:text];
        release(env, text);
        let font: id = msg_class![env; UIFont boldSystemFontOfSize:(11.0 as CGFloat)];
        () = msg![env; label setFont:font];
        let white: id = msg_class![env; UIColor whiteColor];
        () = msg![env; label setTextColor:white];
        let clear: id = msg_class![env; UIColor clearColor];
        () = msg![env; label setBackgroundColor:clear];
        () = msg![env; label setTextAlignment:UITextAlignmentCenter];
        () = msg![env; index_view addSubview:label];
        labels.push(label);
    }
    {
        let host = env
            .objc
            .borrow_mut::<UITableViewIndexHostObject>(index_view);
        host.labels = labels;
        host.entry_count = titles.len();
    }
    host(env, table_view).index_view = index_view;
    () = msg![env; table_view addSubview:index_view];
}

fn layout_index(env: &mut Environment, index_view: id) {
    let labels = env
        .objc
        .borrow::<UITableViewIndexHostObject>(index_view)
        .labels
        .clone();
    if labels.is_empty() {
        return;
    }
    let bounds: CGRect = msg![env; index_view bounds];
    let label_height = bounds.size.height / labels.len() as CGFloat;
    for (i, label) in labels.into_iter().enumerate() {
        let frame = CGRect {
            origin: CGPoint {
                x: 0.0,
                y: label_height * i as CGFloat,
            },
            size: CGSize {
                width: bounds.size.width,
                height: label_height,
            },
        };
        () = msg![env; label setFrame:frame];
    }
}

/// Scroll so that the given content y is at the top (clamped).
fn scroll_to_y(env: &mut Environment, table_view: id, y: CGFloat) {
    let bounds: CGRect = msg![env; table_view bounds];
    let content_size: CGSize = msg![env; table_view contentSize];
    let max_y = (content_size.height - bounds.size.height).max(0.0);
    let offset = CGPoint {
        x: bounds.origin.x,
        y: y.min(max_y).max(0.0),
    };
    () = msg![env; table_view setContentOffset:offset];
}

fn set_cell_highlight(env: &mut Environment, table_view: id, index: RowIndex, highlighted: bool) {
    if let Some(&cell) = host(env, table_view).visible_cells.get(&index) {
        () = msg![env; cell setHighlighted:highlighted];
    }
}

fn deselect(env: &mut Environment, table_view: id) {
    if let Some(index) = host(env, table_view).selected.take() {
        if let Some(&cell) = host(env, table_view).visible_cells.get(&index) {
            () = msg![env; cell setSelected:false];
        }
    }
}

fn select(env: &mut Environment, table_view: id, index: RowIndex) {
    if host(env, table_view).selected == Some(index) {
        return;
    }
    deselect(env, table_view);
    host(env, table_view).selected = Some(index);
    if let Some(&cell) = host(env, table_view).visible_cells.get(&index) {
        () = msg![env; cell setSelected:true];
    }
}

/// The user tapped a row: ask/tell the delegate, like UIKit does.
fn user_selected_row(env: &mut Environment, table_view: id, index: RowIndex) {
    let delegate: id = msg![env; table_view delegate];
    let mut index_path = index_path_for_row(env, index.1 as NSUInteger, index.0 as NSUInteger);
    autorelease(env, index_path);
    if responds(env, delegate, "tableView:willSelectRowAtIndexPath:").is_some() {
        index_path = msg![env; delegate tableView:table_view willSelectRowAtIndexPath:index_path];
        if index_path == nil {
            set_cell_highlight(env, table_view, index, false);
            return;
        }
    }
    let (section, row) = section_and_row(env, index_path);
    let index = (section as usize, row as usize);
    select(env, table_view, index);
    if responds(env, delegate, "tableView:didSelectRowAtIndexPath:").is_some() {
        () = msg![env; delegate tableView:table_view didSelectRowAtIndexPath:index_path];
    }
}

fn first_touch(env: &mut Environment, touches: id) -> id {
    let touch_arr: id = msg![env; touches allObjects];
    msg![env; touch_arr objectAtIndex:0u32]
}

/// Lay out the standard subviews of a cell (content view, labels...).
fn layout_cell(env: &mut Environment, cell: id) {
    let bounds: CGRect = msg![env; cell bounds];
    let &UITableViewCellHostObject {
        content_view,
        text_label,
        detail_text_label,
        image_view,
        accessory_view,
        accessory_label,
        ..
    } = env.objc.borrow(cell);

    let accessory = if accessory_view != nil {
        accessory_view
    } else {
        accessory_label
    };
    let accessory_width = if accessory != nil {
        let frame: CGRect = msg![env; accessory frame];
        let width = if frame.size.width > 0.0 {
            frame.size.width
        } else {
            20.0
        };
        let frame = CGRect {
            origin: CGPoint {
                x: bounds.size.width - width - 4.0,
                y: (bounds.size.height - frame.size.height.max(20.0)) / 2.0,
            },
            size: CGSize {
                width,
                height: frame.size.height.max(20.0),
            },
        };
        () = msg![env; accessory setFrame:frame];
        width + 4.0
    } else {
        0.0
    };

    let old_content_size = {
        let b: CGRect = msg![env; content_view bounds];
        b.size
    };
    let content_frame = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: bounds.size.width - accessory_width,
            height: bounds.size.height,
        },
    };
    () = msg![env; content_view setFrame:content_frame];
    autoresize_subviews(env, content_view, old_content_size);

    let mut x: CGFloat = 10.0;
    if image_view != nil {
        let image: id = msg![env; image_view image];
        if image != nil {
            let size: CGSize = msg![env; image size];
            let frame = CGRect {
                origin: CGPoint {
                    x: 0.0,
                    y: (bounds.size.height - size.height) / 2.0,
                },
                size,
            };
            () = msg![env; image_view setFrame:frame];
            x = size.width + 10.0;
        }
    }
    let text_width = (content_frame.size.width - x - 10.0).max(0.0);
    if text_label != nil && detail_text_label != nil {
        let half = content_frame.size.height / 2.0;
        let frame = CGRect {
            origin: CGPoint { x, y: half - 20.0 },
            size: CGSize {
                width: text_width,
                height: 20.0,
            },
        };
        () = msg![env; text_label setFrame:frame];
        let frame = CGRect {
            origin: CGPoint { x, y: half },
            size: CGSize {
                width: text_width,
                height: 18.0,
            },
        };
        () = msg![env; detail_text_label setFrame:frame];
    } else if text_label != nil {
        let frame = CGRect {
            origin: CGPoint { x, y: 0.0 },
            size: CGSize {
                width: text_width,
                height: content_frame.size.height,
            },
        };
        () = msg![env; text_label setFrame:frame];
    } else if detail_text_label != nil {
        let frame = CGRect {
            origin: CGPoint { x, y: 0.0 },
            size: CGSize {
                width: text_width,
                height: content_frame.size.height,
            },
        };
        () = msg![env; detail_text_label setFrame:frame];
    }
}

/// Update how a cell looks for its selected/highlighted state.
fn update_cell_highlight(env: &mut Environment, cell: id) {
    let &UITableViewCellHostObject {
        content_view,
        text_label,
        detail_text_label,
        selection_style,
        selected,
        highlighted,
        ..
    } = env.objc.borrow(cell);
    let on = (selected || highlighted) && selection_style != UITableViewCellSelectionStyleNone;

    // Like UIKit, tell the content view's subviews (e.g. custom-drawn
    // views) that they're highlighted.
    let subviews: id = msg![env; content_view subviews];
    let count: NSUInteger = msg![env; subviews count];
    let sel = env
        .objc
        .register_host_selector("setHighlighted:".to_string(), &mut env.mem);
    for i in 0..count {
        let subview: id = msg![env; subviews objectAtIndex:i];
        if subview == text_label || subview == detail_text_label {
            continue;
        }
        let responds: bool = msg![env; subview respondsToSelector:sel];
        if responds {
            () = msg![env; subview setHighlighted:on];
        }
    }

    // Standard cells get the standard blue background.
    if text_label != nil || detail_text_label != nil {
        let color: id = if on {
            msg_class![env; UIColor colorWithRed:(0.02 as CGFloat)
                                            green:(0.45 as CGFloat)
                                             blue:(0.92 as CGFloat)
                                            alpha:(1.0 as CGFloat)]
        } else {
            msg_class![env; UIColor clearColor]
        };
        () = msg![env; content_view setBackgroundColor:color];
        let text_color: id = if on {
            msg_class![env; UIColor whiteColor]
        } else {
            msg_class![env; UIColor blackColor]
        };
        if text_label != nil {
            () = msg![env; text_label setTextColor:text_color];
        }
    }
}

fn make_label(env: &mut Environment, cell: id, font_size: CGFloat, bold: bool) -> id {
    let label: id = msg_class![env; UILabel alloc];
    let label: id = msg![env; label initWithFrame:(CGRect::default())];
    let font: id = if bold {
        msg_class![env; UIFont boldSystemFontOfSize:font_size]
    } else {
        msg_class![env; UIFont systemFontOfSize:font_size]
    };
    () = msg![env; label setFont:font];
    let clear: id = msg_class![env; UIColor clearColor];
    () = msg![env; label setBackgroundColor:clear];
    let content_view = env
        .objc
        .borrow::<UITableViewCellHostObject>(cell)
        .content_view;
    () = msg![env; content_view addSubview:label];
    label
}

pub const CLASSES: ClassExports = objc_classes! {

(env, this, _cmd);

@implementation UITableView: UIScrollView

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UITableViewHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (id)initWithFrame:(CGRect)frame {
    msg![env; this initWithFrame:frame style:UITableViewStylePlain]
}

- (id)initWithFrame:(CGRect)frame
              style:(UITableViewStyle)style {
    let this: id = msg_super![env; this initWithFrame:frame];
    host(env, this).style = style;
    let white: id = msg_class![env; UIColor whiteColor];
    () = msg![env; this setBackgroundColor:white];
    this
}

- (())dealloc {
    let host = host(env, this);
    let mut to_release: Vec<id> = host.visible_cells.drain().map(|(_, c)| c).collect();
    to_release.extend(host.header_views.drain().map(|(_, h)| h));
    for (_, cells) in host.reusable_cells.drain() {
        to_release.extend(cells);
    }
    to_release.push(host.separator_color);
    to_release.push(host.table_header_view);
    to_release.push(host.table_footer_view);
    to_release.push(host.index_view);
    for object in to_release {
        release(env, object);
    }
    msg_super![env; this dealloc]
}

- (id)dataSource {
    host(env, this).data_source
}
- (())setDataSource:(id)data_source {
    host(env, this).data_source = data_source;
}

- (UITableViewStyle)style {
    host(env, this).style
}

- (CGFloat)rowHeight {
    host(env, this).row_height
}
- (())setRowHeight:(CGFloat)height {
    host(env, this).row_height = height;
}
- (CGFloat)sectionHeaderHeight {
    host(env, this).section_header_height
}
- (())setSectionHeaderHeight:(CGFloat)height {
    host(env, this).section_header_height = height;
}
- (())setSectionFooterHeight:(CGFloat)_height {
    // TODO: section footers
}

- (bool)allowsSelection {
    host(env, this).allows_selection
}
- (())setAllowsSelection:(bool)allows {
    host(env, this).allows_selection = allows;
}
- (())setAllowsSelectionDuringEditing:(bool)_allows {
}
- (())setEditing:(bool)_editing animated:(bool)_animated {
    // TODO: editing mode
}

- (id)separatorColor {
    host(env, this).separator_color
}
- (())setSeparatorColor:(id)color { // UIColor*
    retain(env, color);
    let old = std::mem::replace(&mut host(env, this).separator_color, color);
    release(env, old);
}
- (NSInteger)separatorStyle {
    host(env, this).separator_style
}
- (())setSeparatorStyle:(NSInteger)style {
    host(env, this).separator_style = style;
}

- (id)tableHeaderView {
    host(env, this).table_header_view
}
- (())setTableHeaderView:(id)view { // UIView*
    // TODO: display it
    retain(env, view);
    let old = std::mem::replace(&mut host(env, this).table_header_view, view);
    release(env, old);
}
- (id)tableFooterView {
    host(env, this).table_footer_view
}
- (())setTableFooterView:(id)view { // UIView*
    // TODO: display it
    retain(env, view);
    let old = std::mem::replace(&mut host(env, this).table_footer_view, view);
    release(env, old);
}

- (())reloadData {
    log_dbg!("[(UITableView*){:?} reloadData]", this);
    reload_data(env, this);
}
- (())_touchHLE_reloadDataIfNeeded {
    if !host(env, this).loaded {
        reload_data(env, this);
    }
}

- (())beginUpdates {
}
- (())endUpdates {
    reload_data(env, this);
}

- (NSInteger)numberOfSections {
    host(env, this).sections.len() as NSInteger
}
- (NSInteger)numberOfRowsInSection:(NSInteger)section {
    host(env, this)
        .sections
        .get(section as usize)
        .map_or(0, |s| s.row_count as NSInteger)
}

- (id)dequeueReusableCellWithIdentifier:(id)identifier { // NSString*
    if identifier == nil {
        return nil;
    }
    let key = to_rust_string(env, identifier).to_string();
    let Some(cell) = host(env, this).reusable_cells.get_mut(&key).and_then(|v| v.pop()) else {
        return nil;
    };
    () = msg![env; cell prepareForReuse];
    autorelease(env, cell)
}

- (id)cellForRowAtIndexPath:(id)index_path { // NSIndexPath*
    let (section, row) = section_and_row(env, index_path);
    host(env, this)
        .visible_cells
        .get(&(section as usize, row as usize))
        .copied()
        .unwrap_or(nil)
}

- (id)visibleCells {
    let cells: Vec<id> = host(env, this).visible_cells.values().copied().collect();
    let array: id = msg_class![env; NSMutableArray array];
    for cell in cells {
        () = msg![env; array addObject:cell];
    }
    array
}

- (id)indexPathsForVisibleRows {
    let mut rows: Vec<RowIndex> = host(env, this).visible_cells.keys().copied().collect();
    rows.sort();
    let array: id = msg_class![env; NSMutableArray array];
    for (section, row) in rows {
        let index_path = index_path_for_row(env, row as NSUInteger, section as NSUInteger);
        () = msg![env; array addObject:index_path];
        release(env, index_path);
    }
    array
}

- (id)indexPathForCell:(id)cell {
    let found = host(env, this)
        .visible_cells
        .iter()
        .find(|(_, &c)| c == cell)
        .map(|(&i, _)| i);
    match found {
        Some((section, row)) => {
            let index_path = index_path_for_row(env, row as NSUInteger, section as NSUInteger);
            autorelease(env, index_path)
        }
        None => nil,
    }
}

- (id)indexPathForRowAtPoint:(CGPoint)point {
    match row_at_point(env, this, point) {
        Some((section, row)) => {
            let index_path = index_path_for_row(env, row as NSUInteger, section as NSUInteger);
            autorelease(env, index_path)
        }
        None => nil,
    }
}

- (CGRect)rectForRowAtIndexPath:(id)index_path {
    let (section, row) = section_and_row(env, index_path);
    rect_for_row(env, this, (section as usize, row as usize))
}

- (id)indexPathForSelectedRow {
    match host(env, this).selected {
        Some((section, row)) => {
            let index_path = index_path_for_row(env, row as NSUInteger, section as NSUInteger);
            autorelease(env, index_path)
        }
        None => nil,
    }
}

- (())selectRowAtIndexPath:(id)index_path
                  animated:(bool)_animated
            scrollPosition:(UITableViewScrollPosition)position {
    if index_path == nil {
        deselect(env, this);
        return;
    }
    let (section, row) = section_and_row(env, index_path);
    select(env, this, (section as usize, row as usize));
    if position != UITableViewScrollPositionNone {
        () = msg![env; this scrollToRowAtIndexPath:index_path atScrollPosition:position animated:false];
    }
}

- (())deselectRowAtIndexPath:(id)index_path
                    animated:(bool)_animated {
    let (section, row) = section_and_row(env, index_path);
    if host(env, this).selected == Some((section as usize, row as usize)) {
        deselect(env, this);
    }
}

- (())scrollToRowAtIndexPath:(id)index_path
            atScrollPosition:(UITableViewScrollPosition)position
                    animated:(bool)_animated {
    let (section, row) = section_and_row(env, index_path);
    let rect = rect_for_row(env, this, (section as usize, row as usize));
    let bounds: CGRect = msg![env; this bounds];
    let y = match position {
        UITableViewScrollPositionMiddle => rect.origin.y - (bounds.size.height - rect.size.height) / 2.0,
        UITableViewScrollPositionBottom => rect.origin.y + rect.size.height - bounds.size.height,
        UITableViewScrollPositionTop => rect.origin.y,
        _ => {
            // Minimal scrolling to make it visible
            if rect.origin.y < bounds.origin.y {
                rect.origin.y
            } else if rect.origin.y + rect.size.height > bounds.origin.y + bounds.size.height {
                rect.origin.y + rect.size.height - bounds.size.height
            } else {
                bounds.origin.y
            }
        }
    };
    scroll_to_y(env, this, y);
}

- (())scrollToNearestSelectedRowAtScrollPosition:(UITableViewScrollPosition)position
                                        animated:(bool)animated {
    let index_path: id = msg![env; this indexPathForSelectedRow];
    if index_path != nil {
        () = msg![env; this scrollToRowAtIndexPath:index_path atScrollPosition:position animated:animated];
    }
}

// Re-layout whenever the visible area changes

- (())setContentOffset:(CGPoint)offset {
    () = msg_super![env; this setContentOffset:offset];
    layout_cells(env, this);
}
- (())setContentOffset:(CGPoint)offset animated:(bool)_animated {
    msg![env; this setContentOffset:offset]
}

- (())setFrame:(CGRect)frame {
    () = msg_super![env; this setFrame:frame];
    if host(env, this).loaded {
        // Widths of cells may need to change
        reload_data(env, this);
    }
}

- (())layoutSubviews {
    layout_cells(env, this);
}

// Touch handling: tap to select, drag to scroll

- (())touchesBegan:(id)touches
         withEvent:(id)_event {
    let touch = first_touch(env, touches);
    let start: CGPoint = msg![env; touch locationInView:nil];
    let point: CGPoint = msg![env; touch locationInView:this];
    let row = if host(env, this).allows_selection {
        row_at_point(env, this, point)
    } else {
        None
    };
    host(env, this).tracking = Some(Tracking {
        start,
        row,
        scrolling: false,
    });
    if let Some(row) = row {
        set_cell_highlight(env, this, row, true);
    }
}

- (())touchesMoved:(id)touches
         withEvent:(id)event {
    let Some(tracking) = host(env, this).tracking.as_ref() else {
        return;
    };
    let (start, row, scrolling) = (tracking.start, tracking.row, tracking.scrolling);
    if !scrolling {
        let touch = first_touch(env, touches);
        let now: CGPoint = msg![env; touch locationInView:nil];
        let distance = ((now.x - start.x).powi(2) + (now.y - start.y).powi(2)).sqrt();
        if distance < TAP_SLOP {
            return;
        }
        host(env, this).tracking.as_mut().unwrap().scrolling = true;
        if let Some(row) = row {
            if host(env, this).selected != Some(row) {
                set_cell_highlight(env, this, row, false);
            }
        }
    }
    // UIScrollView does the scrolling, and setContentOffset: re-lays out.
    () = msg_super![env; this touchesMoved:touches withEvent:event];
}

- (())touchesEnded:(id)_touches
         withEvent:(id)_event {
    let Some(tracking) = host(env, this).tracking.take() else {
        return;
    };
    if tracking.scrolling {
        return;
    }
    if let Some(row) = tracking.row {
        user_selected_row(env, this, row);
    }
}

- (())touchesCancelled:(id)_touches
             withEvent:(id)_event {
    if let Some(tracking) = host(env, this).tracking.take() {
        if let Some(row) = tracking.row {
            if host(env, this).selected != Some(row) {
                set_cell_highlight(env, this, row, false);
            }
        }
    }
}

// Internal, from the section index
- (())_touchHLE_scrollToIndexEntry:(NSInteger)entry {
    let data_source = host(env, this).data_source;
    let count = host(env, this).index_section_count;
    if count == 0 {
        return;
    }
    let entry = entry.clamp(0, count as NSInteger - 1);
    let section: NSInteger = if responds(env, data_source, "tableView:sectionForSectionIndexTitle:atIndex:").is_some() {
        let titles: id = msg![env; data_source sectionIndexTitlesForTableView:this];
        let title: id = msg![env; titles objectAtIndex:(entry as NSUInteger)];
        msg![env; data_source tableView:this sectionForSectionIndexTitle:title atIndex:entry]
    } else {
        entry
    };
    let y = host(env, this).sections.get(section.max(0) as usize).map(|s| s.y);
    if let Some(y) = y {
        scroll_to_y(env, this, y);
    }
}

@end

@implementation UITableViewCell: UIView

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UITableViewCellHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (id)initWithStyle:(UITableViewCellStyle)style
    reuseIdentifier:(id)reuse_identifier { // NSString*
    let frame = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize { width: 320.0, height: DEFAULT_ROW_HEIGHT },
    };
    let this: id = msg_super![env; this initWithFrame:frame];
    let reuse_identifier: id = msg![env; reuse_identifier copy];
    let content_view: id = msg_class![env; UIView alloc];
    let content_view: id = msg![env; content_view initWithFrame:frame];
    let clear: id = msg_class![env; UIColor clearColor];
    () = msg![env; content_view setBackgroundColor:clear];
    () = msg![env; this addSubview:content_view];
    // In plain-style tables the table's background shows through cells.
    () = msg![env; this setBackgroundColor:clear];
    {
        let host = env.objc.borrow_mut::<UITableViewCellHostObject>(this);
        host.reuse_identifier = reuse_identifier;
        host.content_view = content_view;
        host.style = style;
    }
    this
}

- (id)initWithFrame:(CGRect)frame
    reuseIdentifier:(id)reuse_identifier { // NSString*
    let this: id = msg![env; this initWithStyle:UITableViewCellStyleDefault reuseIdentifier:reuse_identifier];
    // Real UIKit ignores a zero frame and uses the default size.
    if frame.size.width > 0.0 && frame.size.height > 0.0 {
        () = msg![env; this setFrame:frame];
    }
    this
}

- (id)initWithFrame:(CGRect)frame {
    msg![env; this initWithFrame:frame reuseIdentifier:nil]
}

- (())dealloc {
    let &UITableViewCellHostObject {
        reuse_identifier,
        content_view,
        text_label,
        detail_text_label,
        image_view,
        accessory_view,
        accessory_label,
        ..
    } = env.objc.borrow(this);
    release(env, reuse_identifier);
    release(env, content_view);
    release(env, text_label);
    release(env, detail_text_label);
    release(env, image_view);
    release(env, accessory_view);
    release(env, accessory_label);
    msg_super![env; this dealloc]
}

- (id)reuseIdentifier {
    env.objc.borrow::<UITableViewCellHostObject>(this).reuse_identifier
}

- (id)contentView {
    env.objc.borrow::<UITableViewCellHostObject>(this).content_view
}

- (id)textLabel {
    let label = env.objc.borrow::<UITableViewCellHostObject>(this).text_label;
    if label != nil {
        return label;
    }
    let label = make_label(env, this, 18.0, true);
    env.objc.borrow_mut::<UITableViewCellHostObject>(this).text_label = label;
    layout_cell(env, this);
    label
}

- (id)detailTextLabel {
    let label = env.objc.borrow::<UITableViewCellHostObject>(this).detail_text_label;
    if label != nil {
        return label;
    }
    let label = make_label(env, this, 14.0, false);
    let gray: id = msg_class![env; UIColor grayColor];
    () = msg![env; label setTextColor:gray];
    env.objc.borrow_mut::<UITableViewCellHostObject>(this).detail_text_label = label;
    layout_cell(env, this);
    label
}

- (id)imageView {
    let image_view = env.objc.borrow::<UITableViewCellHostObject>(this).image_view;
    if image_view != nil {
        return image_view;
    }
    let image_view: id = msg_class![env; UIImageView alloc];
    let image_view: id = msg![env; image_view initWithFrame:(CGRect::default())];
    let content_view = env.objc.borrow::<UITableViewCellHostObject>(this).content_view;
    () = msg![env; content_view addSubview:image_view];
    env.objc.borrow_mut::<UITableViewCellHostObject>(this).image_view = image_view;
    image_view
}

// iPhone OS 2.x API
- (id)text {
    let label = env.objc.borrow::<UITableViewCellHostObject>(this).text_label;
    if label == nil { nil } else { msg![env; label text] }
}
- (())setText:(id)text { // NSString*
    let label: id = msg![env; this textLabel];
    msg![env; label setText:text]
}
- (())setFont:(id)font { // UIFont*
    let label: id = msg![env; this textLabel];
    msg![env; label setFont:font]
}
- (())setTextColor:(id)color { // UIColor*
    let label: id = msg![env; this textLabel];
    msg![env; label setTextColor:color]
}
- (())setImage:(id)image { // UIImage*
    let image_view: id = msg![env; this imageView];
    () = msg![env; image_view setImage:image];
    layout_cell(env, this);
}

- (UITableViewCellAccessoryType)accessoryType {
    env.objc.borrow::<UITableViewCellHostObject>(this).accessory_type
}
- (())setAccessoryType:(UITableViewCellAccessoryType)type_ {
    env.objc.borrow_mut::<UITableViewCellHostObject>(this).accessory_type = type_;
    let old = std::mem::take(&mut env.objc.borrow_mut::<UITableViewCellHostObject>(this).accessory_label);
    if old != nil {
        () = msg![env; old removeFromSuperview];
        release(env, old);
    }
    let symbol = match type_ {
        1 | 2 => ">", // disclosure indicator/button
        3 => "\u{221a}", // checkmark (√, as the font has no ✓)
        _ => "",
    };
    if !symbol.is_empty() {
        let label: id = msg_class![env; UILabel alloc];
        let frame = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize { width: 16.0, height: 24.0 },
        };
        let label: id = msg![env; label initWithFrame:frame];
        let text = get_static_str(env, symbol);
        () = msg![env; label setText:text];
        let font: id = msg_class![env; UIFont boldSystemFontOfSize:(22.0 as CGFloat)];
        () = msg![env; label setFont:font];
        let gray: id = msg_class![env; UIColor grayColor];
        () = msg![env; label setTextColor:gray];
        let clear: id = msg_class![env; UIColor clearColor];
        () = msg![env; label setBackgroundColor:clear];
        () = msg![env; label setTextAlignment:UITextAlignmentRight];
        () = msg![env; this addSubview:label];
        env.objc.borrow_mut::<UITableViewCellHostObject>(this).accessory_label = label;
    }
    layout_cell(env, this);
}

- (id)accessoryView {
    env.objc.borrow::<UITableViewCellHostObject>(this).accessory_view
}
- (())setAccessoryView:(id)view { // UIView*
    retain(env, view);
    let old = std::mem::replace(&mut env.objc.borrow_mut::<UITableViewCellHostObject>(this).accessory_view, view);
    if old != nil {
        () = msg![env; old removeFromSuperview];
        release(env, old);
    }
    if view != nil {
        () = msg![env; this addSubview:view];
    }
    layout_cell(env, this);
}

- (UITableViewCellSelectionStyle)selectionStyle {
    env.objc.borrow::<UITableViewCellHostObject>(this).selection_style
}
- (())setSelectionStyle:(UITableViewCellSelectionStyle)style {
    env.objc.borrow_mut::<UITableViewCellHostObject>(this).selection_style = style;
}

- (bool)isSelected {
    env.objc.borrow::<UITableViewCellHostObject>(this).selected
}
- (())setSelected:(bool)selected {
    msg![env; this setSelected:selected animated:false]
}
- (())setSelected:(bool)selected animated:(bool)_animated {
    env.objc.borrow_mut::<UITableViewCellHostObject>(this).selected = selected;
    update_cell_highlight(env, this);
}

- (bool)isHighlighted {
    env.objc.borrow::<UITableViewCellHostObject>(this).highlighted
}
- (())setHighlighted:(bool)highlighted {
    msg![env; this setHighlighted:highlighted animated:false]
}
- (())setHighlighted:(bool)highlighted animated:(bool)_animated {
    env.objc.borrow_mut::<UITableViewCellHostObject>(this).highlighted = highlighted;
    update_cell_highlight(env, this);
}

- (())prepareForReuse {
    let host = env.objc.borrow_mut::<UITableViewCellHostObject>(this);
    host.selected = false;
    host.highlighted = false;
    update_cell_highlight(env, this);
}

- (())setFrame:(CGRect)frame {
    () = msg_super![env; this setFrame:frame];
    layout_cell(env, this);
}

- (())layoutSubviews {
    layout_cell(env, this);
}

@end

// The section index ("A B C ... Z" on the right of a table view).
@implementation _touchHLE_UITableViewIndex: UIView

+ (id)allocWithZone:(NSZonePtr)_zone {
    let host_object = Box::<UITableViewIndexHostObject>::default();
    env.objc.alloc_object(this, host_object, &mut env.mem)
}

- (())dealloc {
    let labels = std::mem::take(&mut env.objc.borrow_mut::<UITableViewIndexHostObject>(this).labels);
    for label in labels {
        release(env, label);
    }
    msg_super![env; this dealloc]
}

- (id)hitTest:(CGPoint)point
    withEvent:(id)event {
    if msg![env; this pointInside:point withEvent:event] {
        this
    } else {
        nil
    }
}

- (())touchesBegan:(id)touches
         withEvent:(id)_event {
    () = msg![env; this _touchHLE_jumpForTouches:touches];
}
- (())touchesMoved:(id)touches
         withEvent:(id)_event {
    () = msg![env; this _touchHLE_jumpForTouches:touches];
}
- (())touchesEnded:(id)_touches
         withEvent:(id)_event {
}

- (())_touchHLE_jumpForTouches:(id)touches {
    let &UITableViewIndexHostObject { table_view, entry_count: count, .. } = env.objc.borrow(this);
    if count == 0 || table_view == nil {
        return;
    }
    let touch = first_touch(env, touches);
    let point: CGPoint = msg![env; touch locationInView:this];
    let bounds: CGRect = msg![env; this bounds];
    let entry = ((point.y - bounds.origin.y) / bounds.size.height * count as CGFloat).floor() as NSInteger;
    () = msg![env; table_view _touchHLE_scrollToIndexEntry:entry];
}

@end

};
