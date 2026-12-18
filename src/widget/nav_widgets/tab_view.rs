// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! TabView widget — iOS-style segmented tab page view.
//!
//! Displays a horizontal segmented tab bar at the top and a content area
//! below showing the selected tab's content. Supports add/remove/clear
//! operations on tabs and emits a `tab_changed` signal on selection.

use crate::core::{Color, Font, HorizontalAlignment, ObjectId, Point, Rect};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::Signal1;
use crate::style::{MotionSlot, PropertyDriver};
use crate::widget::capability::coercion::{expect_bool, expect_usize};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::container_widgets::place::place_content_child;
use crate::widget::metrics::{effective_font, estimate_text_width};
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
use std::cell::RefCell;
use std::rc::Rc;

/// A single tab page with a title, optional content, and optional icon name.
pub struct TabPage {
    /// Display title shown in the tab bar.
    pub title: String,
    /// Optional content widget displayed when this tab is selected.
    pub content: Option<Box<dyn Widget>>,
    /// Optional icon identifier for the tab.
    pub icon: Option<String>,
}

/// iOS-style segmented tab page view.
///
/// Manages a vector of `TabPage` instances and draws a top segmented bar
/// plus the content of the currently selected tab below.
pub struct TabView {
    base: BaseWidget,
    tabs: Vec<TabPage>,
    selected_index: usize,
    /// Emitted when the selected tab index changes.
    pub tab_changed: Signal1<usize>,
    /// Emitted with the index of a tab whose close affordance was activated.
    pub tab_close_requested: Signal1<usize>,
    /// Emitted with `(from, to)` after a tab was reordered by a drag.
    pub tab_moved: Signal1<(usize, usize)>,
    /// The selection indicator's slide, `0.0` just after leaving a tab and `1.0` arrived.
    indicator: PropertyDriver,
    /// The tab the current indicator slide started from.
    indicator_from: usize,
    /// Whether each tab offers a close affordance.
    closable: bool,
    /// Whether a tab can be dragged to a new position.
    movable: bool,
    /// An in-flight strip drag: `(origin_x, tab_index)`.
    drag: Option<(f32, usize)>,
    /// Where a drag would insert the tab, for the painted insertion preview.
    drag_preview: Option<usize>,
    /// Whether Ctrl+PageUp/PageDown and Ctrl+Tab cycle the tabs.
    keyboard_navigation_enabled: bool,
    /// Object-ids of each tab's content, parallel to `tabs` (issue-20261104 DM-11).
    ///
    /// A declared page is mounted by the runtime, which owns it, so it cannot be stored in
    /// `TabPage::content` (a `Box<dyn Widget>`). The id is placed in [`Self::content_rect`] and
    /// shown only for the selected tab, and the tree painter draws it — the same contract
    /// `TabWidget` uses for its pages.
    content_ids: Vec<Option<ObjectId>>,
    /// Whether the strip scrolls instead of squeezing its tabs.
    scrollable_strip: bool,
    /// The strip's horizontal scroll offset, in pixels, when scrolling is enabled.
    strip_offset: i32,
    /// An in-flight content swipe: `(origin_x, origin_y)`.
    swipe: Option<(f32, f32)>,
    /// The close affordance armed by the current press, committed on release.
    pending_close: Option<usize>,
    /// Memoised measured width per tab, keyed by the inputs the measurement reads.
    ///
    /// `tab_widths` is asked by the paint path and by every pointer move's hit test. Each
    /// answer used to run `estimate_text_width` per tab. The key is the effective font plus a
    /// hash of `(title, icon-drawability)` in strip order, so adding/removing a tab or changing
    /// a caption/font re-measures without an invalidation list to keep in sync.
    tab_width_cache: RefCell<TabWidthCache>,
    /// Scratch text for the undrawable-icon fallback (icon name + caption).
    ///
    /// That fallback used to `format!` a new string per icon-bearing tab per frame. A tab whose
    /// icon cannot be resolved is common in builds without the bundled icon data, so a still strip
    /// allocated on every frame for a string that only changed with the tab. One buffer is enough:
    /// it is consumed by the draw call before the next tab is visited.
    tab_label_scratch: RefCell<String>,
    /// Per-tab badge text, parallel to `tabs` (N-10).
    badges: Vec<Option<String>>,
    /// The last derived tab boxes, with the inputs they were derived from (G-A05).
    ///
    /// A press and a release both ask for the strip twice; the widths were cached but the
    /// boxes were rebuilt (and the width vector cloned) each time.
    run_cache: RefCell<Vec<(RunKey, Rc<crate::compat::Vec<Rect>>)>>,
}

/// The measurement cache behind [`TabView::tab_widths`].
#[derive(Default)]
struct TabWidthCache {
    font: Option<Font>,
    fingerprint: u64,
    /// The widths, shared so a cache hit is a refcount bump.
    ///
    /// The hit path used to `clone()` the vector, which allocated once per call — and the draw
    /// path asks for the widths every frame, so a still tab strip paid an allocation per frame for
    /// a table it had already computed. Same shape as `preset_chip_bar` (GX-03).
    widths: crate::compat::Rc<crate::compat::Vec<i32>>,
}

/// The inputs a cached tab run was derived from.
#[derive(Clone, Copy, PartialEq, Eq)]
struct RunKey {
    strip: Rect,
    offset: i32,
    closable: bool,
    /// The measured-width fingerprint (captions, icons and badges).
    fingerprint: u64,
    /// The effective font's identity. The width cache already compares the font, but the run
    /// cache must too: a text-scale change invalidates the widths and would otherwise leave the
    /// cached boxes at the old sizes (G-A05).
    font: u64,
}

impl TabView {
    /// Creates a new empty TabView widget.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::TabView, geometry, "TabView"),
            tabs: Vec::new(),
            selected_index: 0,
            tab_changed: Signal1::new(),
            tab_close_requested: Signal1::new(),
            tab_moved: Signal1::new(),
            indicator: PropertyDriver::at(1.0, MotionSlot::Normal),
            indicator_from: 0,
            closable: false,
            movable: false,
            drag: None,
            drag_preview: None,
            keyboard_navigation_enabled: true,
            content_ids: Vec::new(),
            scrollable_strip: false,
            strip_offset: 0,
            swipe: None,
            pending_close: None,
            tab_width_cache: RefCell::new(TabWidthCache::default()),
            tab_label_scratch: RefCell::new(String::new()),
            badges: Vec::new(),
            run_cache: RefCell::new(Vec::new()),
        }
    }

    /// Adds a new tab page at the end of the tab list.
    /// If this is the first tab, it becomes the selected tab.
    pub fn add_tab(
        &mut self,
        title: impl Into<String>,
        content: Option<Box<dyn Widget>>,
        icon: Option<impl Into<String>>,
    ) {
        let was_empty = self.tabs.is_empty();
        self.tabs.push(TabPage { title: title.into(), content, icon: icon.map(|i| i.into()) });
        self.badges.push(None);
        self.content_ids.push(None);
        if was_empty {
            self.set_current_index(0);
        }
        self.sync_content_id_visibility();
        self.base.request_redraw();
    }

    /// Adds a tab whose content is an already-mounted control, addressed by id.
    ///
    /// This is the declaration path's entry (issue-20261104 DM-11): a JSON document's page is
    /// mounted by the runtime, so only its id can be handed over. The id slot is drawn by the
    /// tree painter and is placed and hidden exactly like the `Box` content.
    pub fn add_tab_id(
        &mut self,
        title: impl Into<String>,
        content: Option<ObjectId>,
        icon: Option<impl Into<String>>,
    ) {
        let was_empty = self.tabs.is_empty();
        self.tabs.push(TabPage {
            title: title.into(),
            content: None,
            icon: icon.map(|i| i.into()),
        });
        self.badges.push(None);
        if let Some(content) = content {
            self.base.add_child_linked(content);
        }
        self.content_ids.push(content);
        if was_empty {
            self.set_current_index(0);
        }
        self.sync_content_id_visibility();
        self.base.request_redraw();
    }

    /// Places and shows only the selected tab's id content.
    ///
    /// A `TabView` is defined by showing exactly one page, and the tree painter draws every
    /// visible child, so the inactive pages must be hidden explicitly — the same pass
    /// `TabWidget` and `StackedWidget` run for their own page lists.
    fn sync_content_id_visibility(&self) {
        let band = self.content_rect();
        for (index, id) in self.content_ids.iter().enumerate() {
            let Some(id) = *id else { continue };
            let shown = index == self.selected_index;
            crate::set_widget_visible(id, shown);
            if shown {
                place_content_child(Some(id), band);
            }
        }
    }

    /// Removes the tab at the given index.
    ///
    /// Adjusts selection if the removed tab was selected.
    ///
    /// The current index follows the tab it pointed at: removing an *earlier* tab shifts
    /// the rest left, so the index is decremented to keep naming the same tab rather than
    /// silently revealing its successor. Removing the visible tab clamps to the last one,
    /// and the change is announced through `tab_changed`.
    pub fn remove_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let before = self.selected_index;
        self.tabs.remove(index);
        if index < self.badges.len() {
            self.badges.remove(index);
        }
        if index < self.content_ids.len() {
            if let Some(removed) = self.content_ids.remove(index) {
                // A removed page must stop claiming to be a child of this control, or a walk
                // would keep visiting it and the painter would draw it over the new page.
                self.base.remove_child_linked(removed);
                crate::set_widget_visible(removed, false);
            }
        }
        if self.tabs.is_empty() {
            self.selected_index = 0;
        } else if index < before {
            self.selected_index = before - 1;
        } else if self.selected_index >= self.tabs.len() {
            self.selected_index = self.tabs.len() - 1;
        }
        if self.selected_index != before {
            self.tab_changed.emit(self.selected_index);
        }
        self.sync_content_id_visibility();
        self.base.request_redraw();
    }

    /// Returns the object id of the selected tab's content widget, when it has one.
    ///
    /// A `TabPage` carries its content as a `Box<dyn Widget>`, but a widget that is expected to
    /// be drawn by a host lives in that host's registry and is addressed by id. This is the
    /// bridge: the content's own id, or `None` when the selected page has no content.
    pub fn content_widget_id(&self) -> Option<ObjectId> {
        self.content_ids.get(self.selected_index).copied().flatten().or_else(|| {
            self.tabs.get(self.selected_index).and_then(|tab| tab.content.as_ref().map(|c| c.id()))
        })
    }

    /// Whether a content swipe may begin at `pos`: only the leading and trailing edges are
    /// gesture bands, so a horizontal drag that starts mid-content belongs to that content.
    fn swipe_starts_at_edge(&self, pos: Point) -> bool {
        let content = self.content_rect();
        if !content.contains_point(pos) {
            return false;
        }
        let band = TAB_VIEW_SWIPE_EDGE_BAND.min(content.width as i32 / 2);
        pos.x < content.x + band || pos.x >= content.right() - band
    }

    /// The shared press path for a mouse press and a touch begin.
    fn begin_pointer_press(&mut self, pos: Point) {
        // The band comes from the control's own derivation, so the region that accepts a press
        // is by construction the region the renderer drew.
        if !self.tabs.is_empty() {
            let strip = self.tab_bar_rect();
            if pos.y >= strip.y && pos.y < strip.y + strip.height as i32 {
                // The boxes are the painted boxes, including the strip's scroll offset.
                let clicked = self.visible_tab_run(strip).iter().position(|box_rect| {
                    let left = box_rect.x;
                    let right = left + box_rect.width as i32;
                    pos.x >= left && pos.x < right
                });
                if let Some(index) = clicked {
                    // A press inside a tab's close affordance arms the close and does not
                    // reorder or select that tab.
                    let close_hit = self
                        .visible_tab_run(strip)
                        .get(index)
                        .copied()
                        .and_then(|tab| self.close_box(tab))
                        .is_some_and(|close| close.contains_point(pos));
                    if close_hit {
                        self.pending_close = Some(index);
                        return;
                    }
                    if self.movable {
                        self.drag = Some((pos.x as f32, index));
                        self.drag_preview = Some(index);
                    }
                    self.set_current_index(index);
                    return;
                }
            }
            // The press was outside the strip, so it belongs to the content area. Only the
            // edge bands arm the swipe; a mid-content press is forwarded and nothing more.
            if self.swipe_starts_at_edge(pos) {
                self.swipe = Some((pos.x as f32, pos.y as f32));
            }
        }
    }

    /// The shared move path for a mouse move and a touch move.
    fn move_pointer(&mut self, pos: Point) {
        // While a tab is dragged, the strip paints an insertion marker at the slot the pointer
        // names. The preview is cleared on release, so a settled frame is byte-identical to the
        // pre-drag one.
        if self.drag.is_some() {
            let preview = self.drag_insertion_at(pos);
            if preview != self.drag_preview {
                self.drag_preview = preview;
                self.base.request_redraw();
            }
        }
    }

    /// The shared release path for a mouse release and a touch end.
    fn end_pointer_release(&mut self, pos: Point) {
        if let Some(index) = self.pending_close.take() {
            let strip = self.tab_bar_rect();
            let still_hit = self
                .visible_tab_run(strip)
                .get(index)
                .copied()
                .and_then(|tab| self.close_box(tab))
                .is_some_and(|close| close.contains_point(pos));
            if still_hit {
                self.tab_close_requested.emit(index);
            }
            return;
        }
        if let Some((origin, index)) = self.drag.take() {
            self.drag_preview = None;
            let strip = self.tab_bar_rect();
            let target = self.visible_tab_run(strip).iter().position(|box_rect| {
                pos.x >= box_rect.x
                    && pos.x < box_rect.x + box_rect.width as i32
                    && pos.y >= box_rect.y
                    && pos.y < box_rect.y + box_rect.height as i32
            });
            let dragged = (pos.x as f32 - origin).abs() > 4.0;
            if dragged {
                if let Some(target) = target {
                    if target != index {
                        self.move_tab(index, target);
                    }
                }
                return;
            }
        }
        if let Some((origin_x, origin_y)) = self.swipe.take() {
            let dx = pos.x as f32 - origin_x;
            let dy = pos.y as f32 - origin_y;
            let content = self.content_rect();
            let horizontal = dx.abs() > (content.width as f32 / 4.0) && dy.abs() < 40.0;
            if horizontal {
                if dx < 0.0 {
                    if self.selected_index + 1 < self.tabs.len() {
                        self.set_current_index(self.selected_index + 1);
                    }
                } else if self.selected_index > 0 {
                    self.set_current_index(self.selected_index - 1);
                }
            }
        }
    }

    /// Returns the number of tabs.
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Removes all tabs and resets the selection.
    pub fn clear_tabs(&mut self) {
        let had_selection = !self.tabs.is_empty();
        // Id-backed pages are mounted by the runtime, so clearing the tab list must also
        // unlink and hide them; otherwise the old selected page keeps painting over the
        // empty strip and the next `add_tab` inherits a stale content slot.
        for id in self.content_ids.drain(..).flatten() {
            self.base.remove_child_linked(id);
            crate::set_widget_visible(id, false);
        }
        self.tabs.clear();
        self.badges.clear();
        self.selected_index = 0;
        // An in-flight drag names a tab that no longer exists; both halves of the gesture go
        // with the list, so no insertion marker can be painted against an empty strip.
        self.drag = None;
        self.drag_preview = None;
        if had_selection {
            self.tab_changed.emit(0);
        }
        self.base.request_redraw();
    }

    /// Sets the current tab index. Clamped to valid range.
    /// Emits `tab_changed` if the index actually changed.
    pub fn set_current_index(&mut self, index: usize) {
        if self.tabs.is_empty() {
            return;
        }
        let clamped = index.min(self.tabs.len() - 1);
        if self.selected_index != clamped {
            // Re-aim from the indicator's fractional position so a second tap mid-slide resumes
            // from where the pill is, rather than snapping back to the tab it left.
            let position = self.indicator_position();
            self.indicator_from = position.floor().max(0.0) as usize;
            let from = self.indicator_from as f32;
            let to = clamped as f32;
            let fraction = if (to - from).abs() < f32::EPSILON {
                1.0
            } else {
                ((position - from) / (to - from)).clamp(0.0, 1.0)
            };
            self.selected_index = clamped;
            self.indicator.jump_to(fraction);
            self.indicator.set_target(1.0);
            self.reveal_tab_in_strip(clamped);
            self.tab_changed.emit(clamped);
            self.base.request_redraw();
        }
    }

    /// Scrolls a scrollable strip so `index` is inside its band.
    fn reveal_tab_in_strip(&mut self, index: usize) {
        if !self.scrollable_strip {
            return;
        }
        let strip = self.tab_bar_rect();
        let run = self.tab_run(strip);
        let Some(tab) = run.get(index) else { return };
        let left = tab.x - strip.x;
        let right = left + tab.width as i32;
        let current = self.strip_offset;
        let next = if left < current {
            left
        } else if right > current + strip.width as i32 {
            right - strip.width as i32
        } else {
            return;
        };
        let content_width: i32 = run.iter().map(|rect| rect.width as i32 + TAB_SPACING).sum();
        let max_offset = (content_width - strip.width as i32).max(0);
        self.strip_offset = next.clamp(0, max_offset);
    }

    /// The tab index the selection indicator is currently drawn at, as a fractional value.
    pub fn indicator_position(&self) -> f32 {
        let from = self.indicator_from as f32;
        let to = self.selected_index as f32;
        from + (to - from) * self.indicator.value()
    }

    /// Advances the indicator's slide by `delta_ms`; `true` while it still owes frames.
    pub fn tick(&mut self, delta_ms: u32) -> bool {
        self.indicator.tick(delta_ms)
    }

    /// Whether the indicator is between two tabs -- answers only, never advances.
    pub fn is_animating(&self) -> bool {
        self.indicator.is_moving()
    }

    /// Whether each tab offers a close affordance.
    pub fn closable(&self) -> bool {
        self.closable
    }

    /// Enables or disables the per-tab close affordance.
    ///
    /// The affordance reports intent through [`Self::tab_close_requested`]; it does not remove
    /// the tab itself, because only the host knows whether a dirty document may be discarded.
    pub fn set_closable(&mut self, closable: bool) {
        if self.closable == closable {
            return;
        }
        self.closable = closable;
        self.base.request_redraw();
    }

    /// Whether tabs can be reordered by dragging.
    pub fn movable(&self) -> bool {
        self.movable
    }

    /// Enables or disables drag reordering of tabs.
    pub fn set_movable(&mut self, movable: bool) {
        if self.movable == movable {
            return;
        }
        self.movable = movable;
        if !movable {
            // `drag` and `drag_preview` are two halves of one gesture: clearing only the
            // first left the painted insertion marker on screen forever, because
            // `end_pointer_release` clears the preview only while `drag` is still `Some`.
            self.drag = None;
            self.drag_preview = None;
        }
        self.base.request_redraw();
    }

    /// Whether keyboard navigation between tabs is enabled.
    pub fn keyboard_navigation_enabled(&self) -> bool {
        self.keyboard_navigation_enabled
    }

    /// Enables or disables keyboard navigation between tabs.
    pub fn set_keyboard_navigation_enabled(&mut self, enabled: bool) {
        self.keyboard_navigation_enabled = enabled;
    }

    /// The insertion slot a drag is currently previewing, when one is in flight.
    pub fn drag_preview(&self) -> Option<usize> {
        self.drag_preview
    }

    /// The insertion slot `pos` names while a tab is being dragged.
    ///
    /// A point past a tab's midpoint inserts after it, which is what makes a drop at the end of
    /// the strip reachable; a point before it inserts before that tab.
    fn drag_insertion_at(&self, pos: Point) -> Option<usize> {
        let run = self.visible_tab_run(self.tab_bar_rect());
        if run.is_empty() {
            return None;
        }
        for (index, box_rect) in run.iter().enumerate() {
            if pos.x < box_rect.x + box_rect.width as i32 / 2 {
                return Some(index);
            }
            if pos.x < box_rect.x + box_rect.width as i32 {
                return Some(index + 1);
            }
        }
        Some(run.len())
    }

    /// The x coordinate of insertion slot `index` in the painted strip.
    fn insertion_x(&self, index: usize) -> Option<i32> {
        let run = self.visible_tab_run(self.tab_bar_rect());
        if run.is_empty() {
            return None;
        }
        if index >= run.len() {
            let last = run.last()?;
            return Some(last.x + last.width as i32);
        }
        Some(run[index].x)
    }

    /// Moves the tab at `from` to `to`, keeping the same tab selected.
    ///
    /// Returns whether the order changed.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return false;
        }
        let page = self.tabs.remove(from);
        self.tabs.insert(to, page);
        let badge = self.badges.remove(from);
        self.badges.insert(to, badge);
        // `content_ids` is parallel to `tabs`; reordering only the visible captions left the
        // index-to-content mapping pointing at the wrong page.
        let content = self.content_ids.remove(from);
        self.content_ids.insert(to, content);
        if self.selected_index == from {
            self.selected_index = to;
        } else if from < self.selected_index && to >= self.selected_index {
            self.selected_index -= 1;
        } else if from > self.selected_index && to <= self.selected_index {
            self.selected_index += 1;
        }
        self.indicator_from = self.selected_index;
        self.indicator.jump_to(1.0);
        self.tab_moved.emit((from, to));
        self.base.request_redraw();
        true
    }

    /// Whether the strip scrolls horizontally instead of squeezing its tabs.
    pub fn is_strip_scrollable(&self) -> bool {
        self.scrollable_strip
    }

    /// Enables or disables horizontal strip scrolling (a wheel over the strip moves it).
    ///
    /// Disabled by default, which keeps the historical behaviour of squeezing a crowded run
    /// down to `TAB_MIN_WIDTH` per tab.
    pub fn set_strip_scrollable(&mut self, scrollable: bool) {
        if self.scrollable_strip == scrollable {
            return;
        }
        self.scrollable_strip = scrollable;
        if !scrollable {
            self.strip_offset = 0;
        }
        self.base.request_redraw();
    }

    /// Sets a badge on the tab at `index`, or clears it with `None` (N-10).
    ///
    /// Returns `false` for an index that is not on the strip. The badge is drawn in the same
    /// error-toned capsule the bottom navigation bar uses, which is the family's existing
    /// vocabulary for "attention without a selection".
    pub fn set_tab_badge(&mut self, index: usize, badge: Option<&str>) -> bool {
        let Some(slot) = self.badges.get_mut(index) else {
            return false;
        };
        let badge = badge.filter(|text| !text.is_empty()).map(|text| text.to_string());
        if *slot == badge {
            return true;
        }
        *slot = badge;
        self.base.request_redraw();
        true
    }

    /// Returns the badge on `index`, when there is one.
    pub fn tab_badge(&self, index: usize) -> Option<&str> {
        self.badges.get(index).and_then(|badge| badge.as_deref())
    }

    /// The strip's horizontal scroll offset, in pixels.
    pub fn strip_offset(&self) -> i32 {
        self.strip_offset
    }

    /// Returns the selected tab index, or `None` when there are no tabs.
    pub fn selected_index(&self) -> Option<usize> {
        self.tabs.get(self.selected_index).map(|_| self.selected_index)
    }

    /// Returns the currently selected tab index.
    #[deprecated(note = "use `selected_index` (Option) — WDGT-13")]
    pub fn current_index(&self) -> usize {
        self.selected_index
    }

    /// Returns a reference to the tabs vector.
    pub fn tabs(&self) -> &[TabPage] {
        &self.tabs
    }

    /// Returns a mutable reference to the tabs vector.
    pub fn tabs_mut(&mut self) -> &mut Vec<TabPage> {
        &mut self.tabs
    }

    /// The tab strip's height: 40 (Material's `Tab` height, which is a 14 px line plus the
    /// 48 px touch floor this crate uses for a primary target).
    ///
    /// It is a constant rather than the two `let tab_bar_height: u32 = 40;` declarations it
    /// used to be — one in `draw` and one in `handle_event`. Two copies of one layout fact is
    /// the drift shape this crate keeps paying for: the hit test would keep accepting presses
    /// in a strip the renderer had stopped drawing whenever one of them was edited.
    pub const TAB_BAR_HEIGHT: u32 = 40;

    /// The strip band at the top of the control's own rectangle.
    ///
    /// The single derivation the strip's fill, the indicator, the hit test and the content
    /// area below all read.
    pub fn tab_bar_rect(&self) -> Rect {
        let rect = self.geometry();
        Rect::new(rect.x, rect.y, rect.width, Self::TAB_BAR_HEIGHT.min(rect.height))
    }

    /// The rectangle the selected tab's content occupies: what the strip leaves.
    pub fn content_rect(&self) -> Rect {
        let rect = self.geometry();
        let strip = self.tab_bar_rect();
        let top = strip.y + strip.height as i32;
        Rect::new(rect.x, top, rect.width, (rect.y + rect.height as i32 - top).max(0) as u32)
    }

    /// A stable identity for the font a tab run was measured with.
    ///
    /// The width cache compares the font directly; the run cache needs a scalar key, so this
    /// folds the same fields into one hash. Without it a text-scale change invalidated the widths
    /// but left the cached boxes at the old sizes (G-A05).
    fn font_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let font = effective_font(self.style());
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        font.family().hash(&mut hasher);
        font.size().to_bits().hash(&mut hasher);
        font.weight().hash(&mut hasher);
        font.is_italic().hash(&mut hasher);
        font.letter_spacing().to_bits().hash(&mut hasher);
        font.word_spacing().to_bits().hash(&mut hasher);
        font.line_height().to_bits().hash(&mut hasher);
        hasher.finish()
    }

    /// A hash of the inputs the tab widths depend on: each caption, its icon drawability and
    /// its badge. Kept separate so the run cache can key on it without re-measuring (G-A05).
    fn tab_fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            tab.title.hash(&mut hasher);
            tab.icon
                .as_deref()
                .is_some_and(crate::widget::icon_token_is_drawable)
                .hash(&mut hasher);
            self.badges.get(index).and_then(|badge| badge.as_deref()).hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Each tab's own width, derived from its own label.
    ///
    /// # The defect this replaces
    ///
    /// The strip used to be divided **equally**: `tab_width = rect.width / tab_count`. That
    /// makes a tab's width a fact about its *neighbours' count* rather than about its own
    /// label, with two visible consequences. A short title got a cell far wider than it needed,
    /// and a long one got the same cell as every other — so it was elided by
    /// `draw_text_fitted` even when the strip had room to spare. Adding a fourth tab also
    /// silently narrowed the first three.
    ///
    /// A tab's width is `label_width + TAB_TEXT_PADDING`, clamped into
    /// `TAB_MIN_WIDTH..TAB_MAX_WIDTH` so a one-character tab is still tappable and a long one
    /// does not crowd out its siblings. This is the same derivation `TabWidget::tab_widths`
    /// uses, with the same constants, so the two tab strips in this crate cannot disagree.
    fn tab_widths(&self) -> crate::compat::Rc<crate::compat::Vec<i32>> {
        // Measured with the **effective font** — the same font the caption is painted with — so the
        // tab's reserved width and its ink cannot disagree (D09-STYLE-02).
        let font = effective_font(self.style());
        let fingerprint = self.tab_fingerprint();
        {
            let cache = self.tab_width_cache.borrow();
            if cache.font.as_ref() == Some(font) && cache.fingerprint == fingerprint {
                return crate::compat::Rc::clone(&cache.widths);
            }
        }

        let widths: crate::compat::Vec<i32> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                // The label's width comes from the shared estimate -- the same model the renderer
                // draws with -- rather than from `chars().count() * TAB_CHAR_WIDTH`. The hand-rolled
                // form was a second copy of the advance arithmetic and one that counts *clusters*
                // at a fixed 8 px: a CJK caption measured half its drawn width, so a Chinese tab
                // label overflowed the strip its own width had reserved.
                // A badge reserves its capsule's width too, so the caption cannot paint under it
                // (N-10).
                let badge_allowance = self
                    .badges
                    .get(index)
                    .and_then(|badge| badge.as_deref())
                    .filter(|badge| !badge.is_empty())
                    .map(|badge| {
                        let badge_font = font.with_size((font.size() * TAB_BADGE_SCALE).max(9.0));
                        let badge_height = badge_font.size().max(10.0) as u32 + 4;
                        let badge_width =
                            (estimate_text_width(badge, &badge_font, 1.0) + 8).max(badge_height);
                        badge_width as i32 + TAB_BADGE_GAP
                    })
                    .unwrap_or(0);
                (estimate_text_width(&tab.title, font, 1.0) as i32
                    + TAB_TEXT_PADDING
                    + if tab.icon.as_deref().is_some_and(crate::widget::icon_token_is_drawable) {
                        (TAB_VIEW_ICON_SIDE + TAB_VIEW_ICON_GAP * 2) as i32
                    } else {
                        0
                    }
                    + badge_allowance)
                    .clamp(TAB_MIN_WIDTH, TAB_MAX_WIDTH)
            })
            .collect();
        let widths = crate::compat::Rc::new(widths);

        *self.tab_width_cache.borrow_mut() = TabWidthCache {
            font: Some(font.clone()),
            fingerprint,
            widths: crate::compat::Rc::clone(&widths),
        };
        widths
    }

    /// The tab boxes, in strip order, derived from the measured widths in one pass.
    ///
    /// # Why the run is one pass over the widths
    ///
    /// The draw path used to compute each tab's x as `rect.x + i * tab_width`, and the hit test
    /// re-derived the same expression from a separate bookkeeping run — two accumulators of one
    /// fact. The run was then assembled through
    /// [`CompositeBuilder`](crate::widget::composite::CompositeBuilder), which built a `label`
    /// widget per tab on every call — once per painted tab and once more per pointer event. The
    /// relation itself needs no assembly: [`TabView::tab_sizes`] resolves the widths and this method
    /// walks them, so the paint and the hit test still read one result.
    ///
    /// The returned boxes are in the **strip's own coordinates**, so `strip.x`/`strip.y` are already
    /// applied and the caller has nothing to translate. Both profile shapes read this one function:
    /// the stripped builds used to accumulate from `(0, 0)` instead, which placed every tab at the
    /// control's origin rather than in the strip.
    ///
    /// # Why each tab may be squeezed toward its floor
    ///
    /// A tab's measured width is a *wish*, and [`TAB_MIN_WIDTH`] is the narrowest it may be drawn —
    /// the floor that keeps a one-character caption a tap target. A strip too narrow for the wishes
    /// shares the shortfall between them rather than overhanging the band (an overhanging tab is an
    /// absent tab on a backend that emits absolute coordinates), and when even the floors do not fit
    /// the run is scaled proportionally so no tab is the one that disappears.
    fn tab_run(&self, strip: Rect) -> Rc<crate::compat::Vec<Rect>> {
        self.run_for(strip, 0)
    }

    /// The tab boxes as painted, including the strip's horizontal scroll offset.
    ///
    /// With scrolling disabled the offset is exactly zero, so this is byte-identical to
    /// [`Self::tab_run`]. The paint path and the hit test both read this one answer.
    fn visible_tab_run(&self, strip: Rect) -> Rc<crate::compat::Vec<Rect>> {
        let offset = if self.scrollable_strip { self.strip_offset } else { 0 };
        self.run_for(strip, offset)
    }

    /// The tab boxes for one strip and scroll offset, cached while the inputs hold.
    ///
    /// A press and a release each ask for the boxes twice; the widths were cached but the box
    /// arithmetic and the width clone ran every time (G-A05). Two entries are kept because a
    /// scrollable strip asks for the unscrolled run when revealing a selection and the scrolled
    /// run when drawing, and a single slot would alternate between them.
    fn run_for(&self, strip: Rect, offset: i32) -> Rc<crate::compat::Vec<Rect>> {
        let key = RunKey {
            strip,
            offset,
            closable: self.closable,
            fingerprint: self.tab_fingerprint(),
            font: self.font_fingerprint(),
        };
        if let Some(run) = self
            .run_cache
            .borrow()
            .iter()
            .rev()
            .find(|(cached, _)| *cached == key)
            .map(|(_, run)| Rc::clone(run))
        {
            return run;
        }
        let sizes = self.tab_sizes(strip.width);
        let mut placed: crate::compat::Vec<Rect> = crate::compat::Vec::with_capacity(sizes.len());
        let mut cursor = strip.x - offset;
        for size in sizes {
            placed.push(Rect::new(cursor, strip.y, size, strip.height));
            cursor += size as i32 + TAB_SPACING;
        }
        let run = Rc::new(placed);
        let mut cache = self.run_cache.borrow_mut();
        if cache.len() >= 2 {
            cache.remove(0);
        }
        cache.push((key, Rc::clone(&run)));
        run
    }

    /// The close affordance's box inside `tab_rect`, when the tab is closable.
    fn close_box(&self, tab_rect: Rect) -> Option<Rect> {
        if !self.closable {
            return None;
        }
        let side = 12.min(tab_rect.height.max(1));
        Some(Rect::new(
            tab_rect.x + tab_rect.width as i32 - side as i32 - 4,
            tab_rect.y + (tab_rect.height as i32 - side as i32) / 2,
            side,
            side,
        ))
    }

    /// The drawn width of each tab when the run has `strip_width` to spend.
    ///
    /// Measured widths up to the strip's own room; on a crowded strip the shortfall is shared
    /// equally down to [`TAB_MIN_WIDTH`] per tab, and a strip that cannot even pay the floors scales
    /// the run proportionally (remainder to the leading tabs) so the widths sum to the room exactly
    /// and every tab stays inside the band.
    fn tab_sizes(&self, strip_width: u32) -> crate::compat::Vec<u32> {
        let widths = self.tab_widths();
        let count = widths.len();
        if count == 0 {
            return crate::compat::Vec::new();
        }
        let spacing = TAB_SPACING.max(0);
        let gaps = count.saturating_sub(1) as i32 * spacing;
        let wanted: i32 = widths.iter().sum();
        let budget = (strip_width as i32 - gaps).max(0);
        if wanted <= budget || wanted <= 0 {
            return widths.iter().map(|w| (*w).max(0) as u32).collect();
        }
        // Share the shortfall equally, never below the floor that keeps a tab a tap target.
        let share = ((wanted - budget) as f32 / count as f32).round() as i32;
        let floored: crate::compat::Vec<i32> =
            widths.iter().map(|w| (*w - share).max(TAB_MIN_WIDTH)).collect();
        let floored_total: i32 = floored.iter().sum();
        if floored_total <= budget || floored_total <= 0 {
            return floored.iter().map(|w| (*w).max(0) as u32).collect();
        }
        // The floors themselves do not fit: scale the run so it does, distributing the integer
        // remainder from the leading edge — the same resolution a two-column squeeze uses.
        let mut scaled: crate::compat::Vec<u32> = floored
            .iter()
            .map(|w| (i64::from(*w) * i64::from(budget) / i64::from(floored_total)) as u32)
            .collect();
        let mut short = budget as u32 - scaled.iter().sum::<u32>();
        for size in scaled.iter_mut() {
            if short == 0 {
                break;
            }
            *size += 1;
            short -= 1;
        }
        scaled
    }
}

/// Padding added to a tab's measured label width.
pub(crate) const TAB_TEXT_PADDING: i32 = 24;
/// Narrowest a tab may be drawn, so a one-character caption is still a tap target.
pub(crate) const TAB_MIN_WIDTH: i32 = 40;
/// Widest a tab may be drawn, so one long caption cannot crowd out its siblings.
pub(crate) const TAB_MAX_WIDTH: i32 = 200;
/// Gap between adjacent tabs.
pub(crate) const TAB_SPACING: i32 = 2;
/// Width of the content edge band that arms a page swipe, in pixels.
///
/// A horizontal drag that starts in the middle of the content belongs to that content; only the
/// two edge strips are navigation affordances (N-003).
const TAB_VIEW_SWIPE_EDGE_BAND: i32 = 32;
/// Square side of the leading icon slot a tab reserves when its icon resolves to a glyph.
const TAB_VIEW_ICON_SIDE: u32 = 14;
/// Gap between that icon slot and the caption.
const TAB_VIEW_ICON_GAP: u32 = 3;
/// Scale applied to the caption font for a tab's badge (N-10).
const TAB_BADGE_SCALE: f32 = 0.75;
/// Space between a badge capsule and the caption's reserved band.
const TAB_BADGE_GAP: i32 = 6;

impl Widget for TabView {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    /// Reachable by keyboard: the Ctrl+PageDown/PageUp and Ctrl+Tab switching below is gated on
    /// focus, and `TabView`'s kind is not in `wants_keyboard_focus`, so without this override the
    /// documented navigation can never run (W4-06).
    fn is_focusable(&self) -> bool {
        true
    }
    /// The navigable tab strip scrolls under the wheel (C2-D0).
    fn accepts_wheel(&self) -> bool {
        true
    }
    /// Every child of a tab view is a page, and a page belongs to the content box below the
    /// strip. Without this a page taller than the body painted over the tab titles.
    fn children_clip(&self) -> Option<Rect> {
        Some(self.content_rect())
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(400, 300)
    }

    /// Advances the indicator's slide; `true` while it still owes frames.
    fn tick(&mut self, delta_ms: u32) -> bool {
        TabView::tick(self, delta_ms)
    }

    fn is_animating(&self) -> bool {
        TabView::is_animating(self)
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why this is explicit
    ///
    /// `connect_event` validates a name against the capability table and registers a hub slot; only
    /// `event_signal_dyn` joins that name to the signal the control actually **emits**. Without an
    /// arm a published name is valid and inert, which is the silent failure
    /// `tools/check_event_signal_dyn.sh` exists to make impossible: the arm set is compared against
    /// the capability's published names, so the two cannot drift.
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        match name {
            "tab_changed" => Some(EventSignalRef::mapped("tab_changed", &self.tab_changed, |v| {
                CapabilityValue::UInt(*v as u64)
            })),
            "tab_close_requested" => Some(EventSignalRef::mapped(
                "tab_close_requested",
                &self.tab_close_requested,
                |v| crate::widget::capability::CapabilityValue::UInt(*v as u64),
            )),
            "tab_moved" => Some(EventSignalRef::mapped("tab_moved", &self.tab_moved, |v| {
                crate::widget::capability::CapabilityValue::Tuple(crate::compat::Vec::from([
                    crate::widget::capability::CapabilityValue::Int(v.0 as i64),
                    crate::widget::capability::CapabilityValue::Int(v.1 as i64),
                ]))
            })),
            _ => None,
        }
    }
}

/// `TabView`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch: the published
/// name is `selected_index`, backed by the `current_index` accessors.
impl WidgetProperties for TabView {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "tab_count" => Ok(CapabilityValue::UInt(self.tab_count() as u64)),
            "selected_index" => {
                Ok(CapabilityValue::UInt(self.selected_index().unwrap_or(0) as u64))
            }
            "keyboard_navigation_enabled" => {
                Ok(CapabilityValue::Bool(self.keyboard_navigation_enabled()))
            }
            "closable" => Ok(CapabilityValue::Bool(self.closable())),
            "movable" => Ok(CapabilityValue::Bool(self.movable())),
            "strip_scrollable" => Ok(CapabilityValue::Bool(self.is_strip_scrollable())),
            "current_index" => Ok(CapabilityValue::UInt(self.selected_index().unwrap_or(0) as u64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "selected_index" => {
                self.set_current_index(expect_usize(value)?);
                Ok(())
            }
            // Derived from the tab list.
            "tab_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            "keyboard_navigation_enabled" => {
                let enabled = match value {
                    CapabilityValue::Bool(enabled) => enabled,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_keyboard_navigation_enabled(enabled);
                Ok(())
            }
            "closable" => {
                self.set_closable(expect_bool(value)?);
                Ok(())
            }
            "movable" => {
                self.set_movable(expect_bool(value)?);
                Ok(())
            }
            "strip_scrollable" => {
                self.set_strip_scrollable(expect_bool(value)?);
                Ok(())
            }
            "current_index" => {
                self.set_current_index(crate::widget::capability::coercion::expect_usize(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "tab_count",
            "selected_index",
            "keyboard_navigation_enabled",
            "closable",
            "movable",
            "strip_scrollable",
            "current_index",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl Draw for TabView {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        // The declared (id-based) content is placed and shown for the selected tab before
        // anything is painted, so the tree painter that follows this draw uses fresh bands.
        self.sync_content_id_visibility();
        // The strip and the content area come from the control's own band derivation, so the
        // strip's height, the hit test and the content's top edge cannot disagree.
        let tab_bar_rect = self.tab_bar_rect();
        let tab_bar_height = tab_bar_rect.height;
        let content_rect = self.content_rect();

        // Chrome colours resolve explicit style first, then the theme's resolved
        // style for this control, and only then a literal. The theme step is what
        // makes an appearance switch visible; previously every colour below was a
        // hardcoded literal, so light and dark rendered identically.
        //
        // `resolved_theme_style` takes and releases the global manager's lock
        // internally, so no guard is held across the draw (the mutex is not
        // re-entrant).
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("tab_view");
        // `tab_view` is not a control kind in the role table, so it classifies as
        // `Surface`, whose background is `theme.colors.background` — byte-identical
        // to the window behind it. The content area's fill is therefore a step toward
        // the foreground, so the page reads as a surface of its own.
        let resolved = style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(Color::WHITE);
        let text_color = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::rgb(0, 0, 0));
        let content_background = resolved.blend(&text_color, 0.08);
        // The strip behind the tabs is a further step away, so selected and
        // unselected tabs read as different states of the same chrome.
        let strip_background = content_background.blend(&text_color, 0.08);
        let inactive_tab = content_background.blend(&text_color, 0.05);
        // The selected indicator is a *selection* state, so it reads the theme's
        // primary token rather than a literal blue. The palette read is the cached one, so
        // this does not resolve a second role (G-A01).
        let indicator = crate::style::palette_shared()
            .as_ref()
            .map(|colors| colors.primary)
            .unwrap_or_else(|| content_background.blend(&text_color, 0.6));
        // The selected label used to be the indicator colour itself, i.e. the accent **fill**
        // reused as ink: the default theme's `rgb(33,150,243)` on the content background is about
        // 2.3:1, below even the large-text floor. The accent still paints the 3 px indicator;
        // the label keeps its legibility floor.
        let selected_text = indicator.legible_on(content_background, 4.5);
        let inactive_text = text_color.blend(&content_background, 0.3);
        // The separator under the strip is secondary chrome, derived from the same pair.
        let separator = content_background.blend(&text_color, 0.2);

        // Draw tab bar background
        context.fill_rect(tab_bar_rect, strip_background);

        if self.tabs.is_empty() {
            // Draw empty content area
            context.fill_rect(content_rect, content_background);
            // An empty view still paints its strip and content plane, so a disabled one has to
            // recede here as well (W5-03).
            self.base.paint_disabled_veil(context, rect);
            return;
        }

        // Draw each tab header
        //
        // The boxes come from `tab_run`, the *same* derivation the hit test reads, so the tab a
        // press selects is the tab that was painted.
        //
        // # Why there is no translation here
        //
        // There used to be one (`tab_bar_rect.x + local.x`), because `tab_run` returned boxes in a
        // band built from `(0, 0)`. `tab_run` now derives the boxes **in the strip's own
        // coordinates** — it starts its cursor at `strip.x` and uses the strip's height — so adding
        // `strip.x` again placed every tab at `2 * strip.x`. The hit test below subtracted `strip.x`
        // from the pointer for the same reason and is now consistent with the paint by using the raw
        // position. Both were latent: every tab test used a control at `x = 0`.
        let strip = tab_bar_rect;
        // The **effective font** — the resolved theme/caller font — rather than the fixed 12 px
        // sans-serif this used to build (D09-STYLE-01).
        let font = effective_font(self.style());
        // A scrolling strip paints only the tabs that are visible inside its band.
        if self.scrollable_strip {
            context.push_clip(strip.x, strip.y, strip.width, strip.height);
        }
        let run = self.visible_tab_run(strip);

        // The selection indicator slides between the tab it left and the tab it is heading for.
        // Derived through the same fractional accessor an animation test samples.
        if run.len() > 1 {
            let position = self.indicator_position().clamp(0.0, (run.len() - 1) as f32);
            let lower = position.floor() as usize;
            let upper = position.ceil() as usize;
            let fraction = position - lower as f32;
            let left = run[lower].x as f32 + (run[upper].x as f32 - run[lower].x as f32) * fraction;
            let width = run[lower].width as f32
                + (run[upper].width as f32 - run[lower].width as f32) * fraction;
            let indicator_rect =
                Rect::new(left as i32, strip.y + strip.height as i32 - 3, width.max(1.0) as u32, 3);
            context.fill_rect(indicator_rect, indicator);
        }

        for (i, tab_rect) in run.iter().copied().enumerate() {
            let is_selected = i == self.selected_index;

            // Background
            let bg_color = if is_selected { content_background } else { inactive_tab };
            context.fill_rect(tab_rect, bg_color);

            // Draw tab title (with icon prefix if available)
            let tab = &self.tabs[i];
            let text_color = if is_selected { selected_text } else { inactive_text };

            // ── Icon ──
            //
            // The icon string is resolved as an **icon** first, through the same `draw_icon_named`
            // the navigation bars use, and the caption then carries only the title. The previous
            // form interpolated the raw string into the caption, so a tab declaring
            // `icon: Some("settings")` painted the literal word `settings` before its title instead
            // of the glyph. A string that names no icon keeps that old text-prefix behaviour, which
            // is what lets a host still passing an emoji or symbol keep the result it had.
            let line = context.text_line(tab_rect, font);
            let mut label = tab_rect;
            // Borrowed unless the icon is undrawable and must be spelled out as text. The old
            // form cloned the title on every path, then formatted a second string for the icon
            // fallback; the common (no-icon or drawable-icon) path now allocates nothing, and the
            // fallback reuses one control-owned buffer.
            let mut prefixed = false;
            if let Some(icon_name) = tab.icon.as_deref() {
                let side = TAB_VIEW_ICON_SIDE.min(line.height.max(1));
                let icon_rect = Rect {
                    x: tab_rect.x + TAB_VIEW_ICON_GAP as i32,
                    y: line.y + (line.height.saturating_sub(side) / 2) as i32,
                    width: side,
                    height: side,
                };
                if crate::widget::draw_icon_named(context, icon_rect, text_color, icon_name) {
                    let allowance = TAB_VIEW_ICON_SIDE + TAB_VIEW_ICON_GAP * 2;
                    label.x += allowance as i32;
                    label.width = label.width.saturating_sub(allowance);
                } else {
                    let mut scratch = self.tab_label_scratch.borrow_mut();
                    scratch.clear();
                    let _ = core::fmt::write(
                        &mut *scratch,
                        format_args!("{} {}", icon_name, tab.title),
                    );
                    prefixed = true;
                }
            }
            let scratch_ref;
            let display_text = if prefixed {
                scratch_ref = self.tab_label_scratch.borrow();
                scratch_ref.as_str()
            } else {
                tab.title.as_str()
            };

            // The caption is centred on **both** axes through the shared line box. The previous
            // form computed `rect.y + (tab_bar_height - metrics.height) / 2` by hand and passed
            // it as the glyph box's top edge — and `metrics.height` is the *measurement* height,
            // which is the same number as the line height only for a single-line ASCII label.
            // The line box is what `text_line` derives from the same font, so the caption cannot
            // sit half a line off; `draw_text_fitted` with `Center` then bounds it to the tab, so
            // a long title is elided rather than running over its neighbour.
            context.draw_text_fitted_ellipsis(
                context.text_line(label, font),
                display_text,
                font,
                text_color,
                HorizontalAlignment::Center,
            );

            // Close affordance: a small cross at the tab's trailing edge. It reports intent
            // rather than removing the tab, because only the host knows whether discarding the
            // page is safe.
            if self.closable {
                let side = 12.min(tab_rect.height.max(1));
                let box_rect = Rect::new(
                    tab_rect.x + tab_rect.width as i32 - side as i32 - 4,
                    tab_rect.y + (tab_rect.height as i32 - side as i32) / 2,
                    side,
                    side,
                );
                let inset = 3;
                context.draw_line(
                    Point::new(box_rect.x + inset, box_rect.y + inset),
                    Point::new(
                        box_rect.x + box_rect.width as i32 - inset,
                        box_rect.y + box_rect.height as i32 - inset,
                    ),
                    inactive_text,
                );
                context.draw_line(
                    Point::new(box_rect.x + box_rect.width as i32 - inset, box_rect.y + inset),
                    Point::new(box_rect.x + inset, box_rect.y + box_rect.height as i32 - inset),
                    inactive_text,
                );
            }

            // Badge: the same error-toned capsule the bottom navigation bar uses, placed at the
            // tab's trailing edge inside the width the tab already reserved for it (N-10).
            if let Some(badge) = self.badges.get(i).and_then(|badge| badge.as_deref()) {
                if !badge.is_empty() {
                    let badge_font = font.with_size((font.size() * TAB_BADGE_SCALE).max(9.0));
                    let metrics = crate::widget::base_widgets::measure_cache::measure_text(
                        context,
                        badge,
                        &badge_font,
                    );
                    let height = badge_font.size().max(10.0) as u32 + 4;
                    let width = (metrics.width + 8).max(height);
                    let reserved = if self.closable { 16 } else { 6 };
                    let badge_rect = Rect::new(
                        tab_rect.x + tab_rect.width as i32 - width as i32 - reserved,
                        tab_rect.y + (tab_rect.height as i32 - height as i32) / 2,
                        width,
                        height,
                    );
                    let badge_fill =
                        crate::style::semantic_color(crate::style::SemanticColor::Error)
                            .unwrap_or(indicator);
                    context.fill_rounded_rect(badge_rect, height / 2, badge_fill);
                    context.draw_text(
                        Point::new(badge_rect.x + 4, context.text_line(badge_rect, &badge_font).y),
                        badge,
                        &badge_font,
                        badge_fill.contrast_color(),
                        HorizontalAlignment::Left,
                    );
                }
            }
        }
        // A drag shows where the tab would land before the user commits the drop. Without it the
        // only feedback was the reorder happening on release, which reads as a mis-drop when the
        // target was not the one intended.
        if let Some(preview) = self.drag_preview {
            if let Some(x) = self.insertion_x(preview) {
                context.fill_rect(
                    Rect::new(x.saturating_sub(1), strip.y + 4, 2, strip.height.saturating_sub(8)),
                    indicator,
                );
            }
        }
        if self.scrollable_strip {
            context.pop_clip();
        }

        // Draw separator line below tab bar
        let separator_rect = Rect::new(rect.x, rect.y + tab_bar_height as i32 - 1, rect.width, 1);
        context.fill_rect(separator_rect, separator);

        // Draw selected tab content area. The background is laid down first so a tab whose
        // content widget is a mounted child still paints the surface the strip leaves; the child
        // itself is drawn by the tree painter over it.
        context.fill_rect(content_rect, content_background);

        // The selected tab's content widget.
        //
        // A page declared by id (`add_tab_id`) is a mounted child, so this control owes it the
        // content rectangle and the tree painter owns the pixels. A page whose content is a
        // `Box<dyn Widget>` this control owns is not a mounted child, so it draws itself into the
        // box below; only the **selected** page is drawn, which is what keeps a tab view from
        // stacking every page on top of the others.
        if let Some(widget_id) = self.content_widget_id() {
            place_content_child(Some(widget_id), content_rect);
            if let Some(page) = self.tabs.get_mut(self.selected_index) {
                if let Some(content) = page.content.as_deref_mut() {
                    let origin = content.geometry();
                    if let Some(drawable) = content.as_draw_mut() {
                        context.push_clip(
                            content_rect.x,
                            content_rect.y,
                            content_rect.width,
                            content_rect.height,
                        );
                        context.push_offset(content_rect.x - origin.x, content_rect.y - origin.y);
                        drawable.draw(context);
                        context.pop_offset();
                        context.pop_clip();
                    }
                }
            }
        }

        // The tabs paint their selected and inactive states but nothing answers the pointer over
        // the control itself, so the shared layers carry the hover and the disabled state
        // (W5-04, W5-03).
        self.base.paint_hover_wash(context, rect);
        self.base.paint_disabled_veil(context, rect);
        // The strip selects tabs by keyboard, so the control paints its own focus ring rather
        // than relying on the focused tab header alone (W5-16).
        let ring_radius = self.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring(context, rect, ring_radius);
    }
}

impl EventHandler for TabView {
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } => {
                if *button == 1 {
                    self.begin_pointer_press(*pos);
                }
            }
            Event::MouseMove { pos } => self.move_pointer(*pos),
            Event::MouseRelease { pos, button, .. } => {
                if *button == 1 {
                    self.end_pointer_release(*pos);
                }
            }
            // A swipe is the same gesture whether it arrives as a mouse drag or a touch drag
            // (tablet/mobile parity). Both paths share the same edge gate and helpers.
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => self.begin_pointer_press(*pos),
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, .. } => self.move_pointer(*pos),
            #[cfg(feature = "touch")]
            Event::TouchEnd { pos, .. } => self.end_pointer_release(*pos),
            Event::Wheel { delta, .. } => {
                // A vertical wheel is the common case, so it falls back to `delta.y` rather than
                // being ignored just because a mouse has no horizontal axis.
                let scrolled = if delta.x != 0 { delta.x } else { delta.y };
                if self.scrollable_strip && scrolled != 0 {
                    let strip = self.tab_bar_rect();
                    let content_width: i32 = self
                        .visible_tab_run(strip)
                        .iter()
                        .map(|tab| tab.width as i32 + TAB_SPACING)
                        .sum();
                    let max_offset = (content_width - strip.width as i32).max(0);
                    let before = self.strip_offset;
                    self.strip_offset = (self.strip_offset - scrolled * 24).clamp(0, max_offset);
                    self.base.request_redraw();
                    // C2-D0: a strip at either end does not claim the wheel.
                    crate::widget::claim_wheel_if_moved(&before, &self.strip_offset);
                    return;
                }
                self.base.handle_event(event);
            }
            // Keyboard switching: Ctrl+PageDown/PageUp and Ctrl+Tab / Ctrl+Shift+Tab cycle the
            // tabs, wrapping at the ends the way a tab strip does. The gate is focus, so a
            // TabView in a window that is not using it does not steal these accelerators.
            Event::KeyPress { key, modifiers }
                if self.base.focus_reason().is_some() && self.keyboard_navigation_enabled =>
            {
                use crate::shortcut::Modifiers;
                let mods = Modifiers::from_event_bits(*modifiers);
                let ctrl = mods.contains(Modifiers::CTRL)
                    || crate::shortcut::event_carries_primary(*modifiers);
                if ctrl && self.tabs.len() > 1 {
                    let shift = mods.contains(Modifiers::SHIFT);
                    let forward = match *key {
                        crate::event::key_codes::PAGE_DOWN => true,
                        crate::event::key_codes::PAGE_UP => false,
                        // Ctrl+Tab advances and Ctrl+Shift+Tab retreats, the convention every
                        // tabbed editor uses.
                        crate::event::key_codes::TAB => !shift,
                        crate::event::key_codes::HOME => {
                            self.set_current_index(0);
                            return;
                        }
                        crate::event::key_codes::END => {
                            self.set_current_index(self.tabs.len() - 1);
                            return;
                        }
                        _ => {
                            self.base.handle_event(event);
                            return;
                        }
                    };
                    let next = if forward {
                        (self.selected_index + 1) % self.tabs.len()
                    } else {
                        (self.selected_index + self.tabs.len() - 1) % self.tabs.len()
                    };
                    self.set_current_index(next);
                }
            }
            _ => {
                self.base.handle_event(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Font, Point};
    use crate::widget::svg::render_to_svg;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// How far inside its glyph **box** a glyph's ink may begin and still count as sitting on that
    /// box's own line.
    ///
    /// Two captions on one line share the line box `draw_text` was handed, and under the bitmap
    /// face their ink tops are both that box's top exactly. Under an **outline** face each glyph is
    /// inset by its own shape — `Alpha`'s capital reaches higher than `Beta`'s, so one ink top is a
    /// pixel below the other's — and neither is the box top exactly. Pinning either shape would be
    /// a statement about the typeface, not the layout; the tolerance is tight enough (≤ 2 px of
    /// inset) that a caption placed on the wrong line still fails.
    const INK_INSET_TOLERANCE: i32 = 3;

    fn make_tab_view() -> TabView {
        TabView::new(Rect::new(0, 0, 300, 400))
    }

    #[test]
    fn moving_a_tab_moves_its_declared_content() {
        let mut tv = make_tab_view();
        tv.add_tab_id("A", Some(101), None::<&str>);
        tv.add_tab_id("B", Some(102), None::<&str>);
        assert_eq!(tv.content_widget_id(), Some(101));
        assert!(tv.move_tab(0, 1));
        assert_eq!(
            tv.content_widget_id(),
            Some(101),
            "the selected tab must keep its own content after a reorder"
        );
        tv.clear_tabs();
        assert_eq!(tv.content_widget_id(), None, "cleared tabs must drop their content ids");
    }

    /// The band the renderer draws and the band the hit test accepts are one derivation.
    ///
    /// The strip's height used to be two separate `let tab_bar_height: u32 = 40;` declarations
    /// — one in `draw`, one in `handle_event` — so editing one would leave the control
    /// accepting presses in a strip it had stopped drawing. Both now read
    /// [`TabView::tab_bar_rect`].
    #[test]
    fn the_drawn_strip_and_the_hit_region_are_one_derivation() {
        let tv = make_tab_view();
        let strip = tv.tab_bar_rect();
        let content = tv.content_rect();
        assert_eq!(strip.height, TabView::TAB_BAR_HEIGHT);
        assert_eq!(strip.y, tv.geometry().y);
        // The content area begins exactly where the strip ends — no gap, no overlap.
        assert_eq!(
            content.y,
            strip.y + strip.height as i32,
            "the content area starts at the strip's bottom edge"
        );
        // And together they tile the control's own rectangle.
        assert_eq!(content.height as i32 + strip.height as i32, tv.geometry().height as i32);
    }

    /// One ink box per text `<path>` in document order, as `(left, top, right, bottom)`.
    ///
    /// # Why the ink and not the string
    ///
    /// Text leaves the SVG backend as glyph geometry — one subpath per ink region — so a caption
    /// is not in the document in any form and a test has to locate a run by *where* it is. That is
    /// the stronger check: the old form matched `>Alpha</text>` and read the element's `y`, so a
    /// caption drawn on the wrong line with a correct attribute would have passed it.
    ///
    /// # Why this delegates instead of parsing `d` itself
    ///
    /// The first form read the `font8x8` rectangle spelling directly (`M{x} {y}h{w}v{h}`), which
    /// is the **bitmap** path's grammar and only its grammar, and it read each glyph rectangle as
    /// its own run rather than unioning a `<path>`'s subpaths. An outline face writes
    /// `M17.00 23.84L...Z` with fractional vertices, so that reader took `17` as `x` and `23` as
    /// `y` and, worse, the raw rectangle parse produced overlapping fragments — every caption came
    /// back as many boxes in the wrong places, so the per-tab lookup matched the wrong one. The
    /// crate's own reader knows both grammars and the `data-text` provenance tag; one reader, so
    /// the two cannot drift apart.
    fn text_run_boxes(svg: &str) -> Vec<(i32, i32, i32, i32)> {
        crate::widget::svg::text_ink_boxes(svg)
    }

    /// A tab caption is centred on its tab's own line box, not on a hand-computed pair of axes.
    ///
    /// The previous form derived `text_x` and `text_y` inline from `measure_text(..).height` and
    /// handed both to `draw_text`. The line box is the shared primitive for exactly this, and it
    /// is what makes a caption with a descender ("/g/j") sit the same as one without.
    ///
    /// The captions are located by the **tab they lie in** rather than by the string they spell:
    /// the string is no longer in the document, and a geometric lookup is what the assertion is
    /// about anyway.
    #[test]
    fn a_tab_caption_sits_on_its_tabs_line_box() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = crate::style::theme_test_guard();
        let mut tv = make_tab_view();
        tv.add_tab("Alpha", None, None::<&str>);
        tv.add_tab("Beta", None, None::<&str>);
        let svg = render_to_svg(&mut tv);
        let strip = tv.tab_bar_rect();

        let font = Font::simple("sans-serif", 12.0);
        let mut backend = crate::render::SvgPaintBackend::new(crate::core::Size::new(300, 400));
        let context = crate::render::RenderContext::new(&mut backend);
        let line_h = context.measure_text("M", &font).height as i32;
        let expected_y = strip.y + (strip.height as i32 - line_h) / 2;

        // The boxes come from the control's own derivation, so the test asserts against the
        // *same* geometry the control painted rather than re-deriving a second expectation.
        // `tv.geometry().width / 2` used to stand here, and it pinned the equal division the
        // control has since stopped doing — a test that restated the implementation could not
        // notice the implementation was wrong.
        let strip = tv.tab_bar_rect();
        let boxes = tv.tab_run(strip);
        let runs = text_run_boxes(&svg);
        let caption_of = |index: usize| -> (i32, i32, i32, i32) {
            let local =
                boxes.get(index).copied().unwrap_or_else(|| panic!("tab {index} has no box"));
            let left = strip.x + local.x;
            let right = left + local.width as i32;
            runs.iter()
                .find(|(l, _, r, _)| {
                    let centre = (l + r) / 2;
                    centre >= left && centre < right
                })
                .copied()
                .unwrap_or_else(|| panic!("tab {index} painted no caption in {left}..{right}"))
        };
        let alpha = caption_of(0);
        let beta = caption_of(1);
        // Each caption begins on the strip's line box top (`draw_text`'s `origin.y`), allowing for
        // the outline face's inset; a caption on a different line is off by a whole line and fails.
        assert!(
            (alpha.1 - expected_y).abs() <= INK_INSET_TOLERANCE,
            "a caption belongs on the strip's line box: expected {expected_y}, ink top {}",
            alpha.1
        );
        assert!(
            (beta.1 - expected_y).abs() <= INK_INSET_TOLERANCE,
            "and every caption shares it: expected {expected_y}, ink top {}",
            beta.1
        );
        // The caption is bounded by its own tab, which the attribute assertion could not see: a
        // run centred on the strip but not on its tab would still have had the right `y`.
        for (index, run) in [alpha, beta].into_iter().enumerate() {
            let local = boxes[index];
            let left = strip.x + local.x;
            let right = left + local.width as i32;
            assert!(
                run.0 >= left && run.2 <= right,
                "tab {index}: caption {run:?} must stay inside {left}..{right}"
            );
            assert!(run.2 > run.0, "tab {index}: the caption laid down ink: {run:?}");
        }
        assert!(alpha.0 < beta.0, "the tabs read left to right: {alpha:?} then {beta:?}");
    }

    #[test]
    fn tab_view_default_state() {
        let tv = make_tab_view();
        assert_eq!(tv.tab_count(), 0);
        assert_eq!(tv.selected_index().unwrap_or(0), 0);
        assert_eq!(tv.kind(), WidgetKind::TabView);
    }

    #[test]
    fn tab_view_add_and_select() {
        let mut tv = make_tab_view();
        tv.add_tab("Tab 1", None, None::<&str>);
        tv.add_tab("Tab 2", None, None::<&str>);
        assert_eq!(tv.tab_count(), 2);
        assert_eq!(tv.selected_index().unwrap_or(0), 0);

        tv.set_current_index(1);
        assert_eq!(tv.selected_index().unwrap_or(0), 1);
    }

    #[test]
    fn tab_view_signal_emits() {
        let mut tv = make_tab_view();
        tv.add_tab("First", None, None::<&str>);
        tv.add_tab("Second", None, None::<&str>);

        let captured = Arc::new(AtomicUsize::new(usize::MAX));
        tv.tab_changed.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<usize>| {
                captured.store(*val, Ordering::SeqCst);
            }
        });

        tv.set_current_index(1);
        assert_eq!(captured.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn tab_view_remove_tab() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);
        tv.add_tab("C", None, None::<&str>);
        tv.set_current_index(2);
        tv.remove_tab(2);
        assert_eq!(tv.tab_count(), 2);
        assert_eq!(tv.selected_index().unwrap_or(0), 1);
    }

    /// Removing a tab *before* the selected one keeps the same tab selected.
    ///
    /// Only the "removed the visible tab" direction was covered, which is exactly the
    /// direction that needs no index repair. Deleting an earlier tab shifted the rest
    /// left while the index stayed put, so the control quietly showed a different tab.
    #[test]
    fn tab_view_remove_earlier_tab_keeps_the_selection() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);
        tv.add_tab("C", None, None::<&str>);
        tv.set_current_index(2);
        tv.remove_tab(0);
        assert_eq!(tv.selected_index().unwrap_or(0), 1, "the index follows the tab it pointed at");
        assert_eq!(
            tv.tabs()[tv.selected_index().unwrap_or(0)].title,
            "C",
            "still showing the same tab"
        );
    }

    #[test]
    fn tab_view_clear_tabs() {
        let mut tv = make_tab_view();
        tv.add_tab("X", None, None::<&str>);
        tv.add_tab("Y", None, None::<&str>);
        tv.clear_tabs();
        assert_eq!(tv.tab_count(), 0);
        assert_eq!(tv.selected_index().unwrap_or(0), 0);
    }

    /// Both halves of a drag gesture are cleared when the gesture is abandoned.
    ///
    /// `set_movable(false)` used to clear only `drag`, so the 2 px insertion marker kept
    /// painting: `end_pointer_release` clears the preview only while `drag` is still set.
    #[test]
    fn abandoning_a_drag_clears_the_insertion_marker() {
        let mut tv = make_tab_view();
        tv.set_movable(true);
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);

        tv.handle_event(&Event::MousePress { pos: Point::new(10, 10), button: 1, modifiers: 0 });
        assert_eq!(tv.drag_preview(), Some(0), "a press on a movable tab starts a preview");

        tv.set_movable(false);
        assert_eq!(tv.drag_preview(), None, "disabling moves must not leave a marker painted");

        tv.set_movable(true);
        tv.handle_event(&Event::MousePress { pos: Point::new(10, 10), button: 1, modifiers: 0 });
        assert!(tv.drag_preview().is_some());
        tv.clear_tabs();
        assert_eq!(tv.drag_preview(), None, "clearing the tabs clears the gesture that named one");
    }

    #[test]
    fn tab_view_mouse_click_switches_tab() {
        let mut tv = make_tab_view();
        tv.add_tab("Foo", None, None::<&str>);
        tv.add_tab("Bar", None, None::<&str>);

        // The click point is derived from the second tab's *own* box rather than from the
        // old equal division (`x=150..299`). Tabs are sized by their captions now, so a
        // hardcoded coordinate would be asserting the geometry was divided equally — the
        // thing this control stopped doing — instead of asserting that a press on a tab
        // selects it.
        let strip = tv.tab_bar_rect();
        let boxes = tv.tab_run(strip);
        let second = boxes.get(1).copied().expect("two tabs were added");
        let centre = Point::new(
            strip.x + second.x + second.width as i32 / 2,
            strip.y + second.height as i32 / 2,
        );
        tv.handle_event(&Event::MousePress { pos: centre, button: 1, modifiers: 0 });
        assert_eq!(tv.selected_index().unwrap_or(0), 1, "a press on the second tab selects it");

        // And the first tab's own box still selects the first, so the mapping is not merely
        // "anything selects index 1".
        let first = boxes.first().copied().expect("two tabs were added");
        let centre = Point::new(
            strip.x + first.x + first.width as i32 / 2,
            strip.y + first.height as i32 / 2,
        );
        tv.handle_event(&Event::MousePress { pos: centre, button: 1, modifiers: 0 });
        assert_eq!(tv.selected_index().unwrap_or(0), 0, "a press on the first tab selects it");
    }

    #[test]
    fn a_tab_is_as_wide_as_its_own_caption_needs() {
        // The defect this pins: the strip used to be divided equally by the tab count, so a
        // short caption got a cell far wider than it needed and its neighbour's width changed
        // when a tab was added. A tab's width is now a fact about its own label.
        //
        // # Why the fixture is wider than the default
        //
        // Every assertion below is about a tab's **own** measured width, so the strip has to be
        // roomy enough that squeezing is not in play — otherwise the test would be measuring the
        // layout's compression instead. That is a real distinction the change below introduced:
        // `tab_run` now hands the layout the *strip* rather than a band sized to the tabs' own
        // sum, so a strip that cannot pay for its tabs compresses them (which is what
        // `a_strip_too_narrow_for_its_tabs_keeps_them_inside_it` pins, with a deliberately narrow
        // one). Before that change the band always fit by construction and this fixture's width
        // was irrelevant; it is load-bearing now.
        //
        // 900 px pays for `TAB_MIN_WIDTH + 170 + 200` and the two `TAB_SPACING` gaps with room to
        // spare, so each tab comes back at exactly its own measurement.
        let mut tv = TabView::new(Rect::new(0, 0, 900, 400));
        tv.add_tab("I", None, None::<&str>);
        tv.add_tab("A much longer caption", None, None::<&str>);
        let boxes = tv.tab_run(tv.tab_bar_rect());

        let short = boxes[0].width;
        let long = boxes[1].width;
        assert!(long > short, "a longer caption must ask for a wider tab: {short} vs {long}");

        // A tab is laid out at least as wide as its own measurement, and a one-character caption
        // still gets a tap target. Both are read from the control (`tab_widths`) rather than a
        // constant: the measured width — and therefore whether the floor is even reached — depends
        // on the profile's font, and a roomy strip lays a tab at *least* at its measured size (the
        // layout may pad it by a pixel or two), so equality would be a claim about the layout, not
        // about the tab.
        let widths = tv.tab_widths();
        assert!(
            short >= widths[0] as u32,
            "a tab is at least its own measured width: {short} vs {}",
            widths[0]
        );
        assert!(
            widths[0] >= TAB_MIN_WIDTH,
            "a one-character caption still reaches the tap-target floor: {}",
            widths[0]
        );
        // The longer caption asks for its own measured width and stays under the ceiling (asserted
        // separately below with a caption long enough to reach it).
        let caption = "A much longer caption";
        assert_eq!(caption.chars().count(), 21, "the arithmetic below is stated for 21 clusters");
        assert!(
            long >= widths[1] as u32 && widths[1] <= TAB_MAX_WIDTH,
            "the longer tab asks for its measured width, under the ceiling: {long} / {}",
            widths[1]
        );

        tv.add_tab("A caption far longer than any tab could ever need to be", None, None::<&str>);
        let boxes = tv.tab_run(tv.tab_bar_rect());
        assert_eq!(
            boxes[2].width, TAB_MAX_WIDTH as u32,
            "an over-long caption ceilings at the maximum so it cannot crowd out its siblings"
        );

        // Adding a third tab must not narrow the first two: under equal division this was
        // exactly the silent regression that made a long caption elide.
        assert_eq!(boxes[0].width, short, "an added sibling must not resize tab 0");
        assert_eq!(boxes[1].width, long, "nor tab 1");
    }

    /// A strip too narrow for its tabs **compresses** them instead of painting them past the band.
    ///
    /// # The defect this pins
    ///
    /// [`TabView::tab_run`] used to declare each tab with `add_sized(.., Size::new(width, height),
    /// ..)`, and `add_sized` stores `Hints::fixed(width, height)` — the measured width as `min`,
    /// `pref` *and* `max`. That made the measured width a **floor**, so a strip whose tabs did not
    /// fit had nothing to give: the layout placed the tabs at their full widths, the last one
    /// landed past the control's right edge, and because the SVG backend emits absolute
    /// coordinates it was not clipped — it was simply drawn outside the control, or off the
    /// picture entirely.
    ///
    /// The assertion is the invariant rather than a pixel count: **every tab stays inside the
    /// strip**, and none is dropped. [`TAB_MIN_WIDTH`] is what makes that achievable — it is
    /// documented as "narrowest a tab may be **drawn**", and before this change it was only ever
    /// applied as a *ceiling on the same axis it floors*, in `tab_widths()`'s `clamp`, so it
    /// never reached the layout as a floor at all.
    ///
    /// The second half asserts the strip still *asks* for the room: the caller is told the tabs
    /// want more than they got, which is what lets a container grow. A test asserting only
    /// containment would also pass against a control that had silently shrunk every tab to
    /// nothing.
    #[test]
    fn a_strip_too_narrow_for_its_tabs_keeps_them_inside_it() {
        // Three long captions in a strip far too short for them: 3 x TAB_MAX_WIDTH at
        // TAB_SPACING between is the un-squeezed requirement, and 90 px cannot pay it.
        let mut tv = TabView::new(Rect::new(0, 0, 90, 400));
        for caption in ["Alpha is a long caption", "Beta is a long caption", "Gamma too"] {
            tv.add_tab(caption, None, None::<&str>);
        }
        let strip = tv.tab_bar_rect();
        let boxes = tv.tab_run(strip);
        assert_eq!(boxes.len(), 3, "no tab may be dropped when the strip is crowded");

        let unsqueezed: u32 = tv.tab_widths().iter().map(|w| *w as u32).sum();
        assert!(
            unsqueezed > strip.width,
            "the fixture must actually be over-full, or this test proves nothing: \
             wanted {unsqueezed} in {}",
            strip.width
        );

        for (index, tab) in boxes.iter().enumerate() {
            assert!(tab.width > 0, "a crowded tab is squeezed, not erased: tab {index} is {tab:?}");
            assert!(
                tab.x >= strip.x && tab.x + tab.width as i32 <= strip.x + strip.width as i32,
                "tab {index} must stay inside the strip, or it is painted off the control: \
                 {tab:?} in {strip:?}"
            );
        }
    }

    #[test]
    fn tab_view_svg_output() {
        let mut tv = make_tab_view();
        tv.add_tab("One", None, None::<&str>);
        tv.add_tab("Two", None, None::<&str>);
        let svg = render_to_svg(&mut tv);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
    }

    // ── Tab icons ──────────────────────────────────────────────────────────

    /// A known token draws real geometry, and the caption no longer names it.
    #[test]
    fn a_known_tab_icon_is_drawn_as_geometry_not_as_text() {
        let mut plain = make_tab_view();
        plain.add_tab("One", None, None::<&str>);
        let without = render_to_svg(&mut plain);

        let mut with_icon = make_tab_view();
        with_icon.add_tab("One", None, Some("info"));
        let with = render_to_svg(&mut with_icon);

        // The glyph adds its own outline; the word `info` must not be painted as a caption anymore.
        assert_eq!(
            with.matches("<path").count(),
            without.matches("<path").count() + 1,
            "a known tab icon must be drawn exactly once, as geometry"
        );
    }

    /// An unknown string keeps the old text-prefix behaviour, so a host migrating gradually is not
    /// punished for a symbol or emoji this crate does not ship.
    #[test]
    fn an_unknown_tab_icon_string_still_prefixes_the_caption() {
        let mut tv = make_tab_view();
        tv.add_tab("One", None, Some("\u{2605}")); // ★
        let svg = render_to_svg(&mut tv);

        // ★ resolves to no icon in this crate, so the caption carries it through the text pipeline.
        assert!(
            svg.contains("<path") || svg.contains("<text"),
            "the fallback must still paint the caption: {svg}"
        );
    }

    /// The width a tab reserves and the glyph it paints come from one resolution rule.
    #[test]
    fn a_tab_with_a_drawable_icon_reserves_room_for_it() {
        let mut tv = make_tab_view();
        tv.add_tab("One", None, Some("info"));
        let with_icon = tv.tab_widths();
        let mut plain = make_tab_view();
        plain.add_tab("One", None, None::<&str>);
        let without = plain.tab_widths();

        assert!(
            with_icon[0] > without[0],
            "a tab whose icon resolves to a glyph must reserve the icon's room: {with_icon:?} vs {without:?}"
        );
    }

    #[test]
    fn tab_view_set_current_index_noop_when_empty() {
        let mut tv = make_tab_view();
        tv.set_current_index(5); // no tabs, should not panic
        assert_eq!(tv.selected_index().unwrap_or(0), 0);
    }

    /// A tab's mounted content is addressed by id, and an empty tab exposes none.
    ///
    /// The id is what the tree painter draws and what this control places into
    /// [`Self::content_rect`]; the registry table the test used to set up was never called by
    /// production code and has been retired (issue C2-M2).
    #[test]
    fn the_selected_tabs_content_is_addressed_by_id() {
        let mut tv = make_tab_view();

        let first = crate::widget::base_widgets::label::Label::new(
            "first".to_string(),
            Rect::new(0, 0, 10, 10),
        );
        let first_id = first.id();
        tv.add_tab("A", Some(Box::new(first)), None::<&str>);
        tv.add_tab("B", None, None::<&str>);

        assert_eq!(tv.content_widget_id(), Some(first_id));

        tv.set_current_index(1);
        assert_eq!(tv.content_widget_id(), None, "the empty tab has no content to draw");
    }

    #[test]
    fn the_selection_indicator_slides_between_tabs() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);
        assert_eq!(tv.indicator_position(), 0.0);
        tv.set_current_index(1);
        assert_eq!(tv.indicator_position(), 0.0, "the slide starts from the tab it left");
        assert!(tv.tick(16));
        let mid = tv.indicator_position();
        assert!(mid > 0.0 && mid < 1.0, "the indicator travels rather than teleports: {mid}");
        while tv.tick(16) {}
        assert_eq!(tv.indicator_position(), 1.0);
    }

    #[test]
    fn a_horizontal_swipe_over_the_content_changes_tab() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);
        let rect = tv.content_rect();
        let start = Point::new(rect.x + rect.width as i32 - 30, rect.y + 20);
        tv.handle_event(&Event::MousePress { pos: start, button: 1, modifiers: 0 });
        let end = Point::new(start.x - (rect.width as i32 / 2), start.y);
        tv.handle_event(&Event::MouseRelease { pos: end, button: 1, modifiers: 0 });
        assert_eq!(tv.selected_index(), Some(1));
    }

    #[test]
    fn a_close_affordance_reports_the_tab_it_belongs_to() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);
        tv.set_closable(true);
        let fired = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(usize::MAX));
        let f = fired.clone();
        tv.tab_close_requested.connect(move |index: std::sync::Arc<usize>| {
            f.store(*index, std::sync::atomic::Ordering::SeqCst);
        });
        let run = tv.tab_run(tv.tab_bar_rect());
        let first = run[0];
        let close = tv.close_box(first).expect("closable tabs offer a close box");
        let pos = Point::new(close.x + 2, close.y + 2);
        tv.handle_event(&Event::MousePress { pos, button: 1, modifiers: 0 });
        tv.handle_event(&Event::MouseRelease { pos, button: 1, modifiers: 0 });
        assert_eq!(fired.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[test]
    fn moving_a_tab_keeps_the_selected_tab_selected() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);
        tv.set_current_index(1);
        assert!(tv.move_tab(1, 0));
        assert_eq!(tv.selected_index(), Some(0));
        assert_eq!(tv.tabs()[0].title, "B");
    }

    #[test]
    fn a_tab_can_carry_a_badge() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        let before = tv.tab_run(tv.tab_bar_rect())[0].width;
        assert!(tv.set_tab_badge(0, Some("3")));
        assert_eq!(tv.tab_badge(0), Some("3"));
        let after = tv.tab_run(tv.tab_bar_rect())[0].width;
        assert!(after > before, "the badge reserves its own width: {before} then {after}");
        assert!(tv.set_tab_badge(0, None));
        assert_eq!(tv.tab_badge(0), None);
    }

    /// A touch drag from the content edge changes the tab, the same as a mouse drag.
    #[cfg(feature = "touch")]
    #[test]
    fn a_touch_swipe_from_the_content_edge_changes_tab() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);
        let rect = tv.content_rect();
        let start = Point::new(rect.x + rect.width as i32 - 20, rect.y + 20);
        tv.handle_event(&Event::TouchBegin { pos: start, touch_id: 1 });
        let end = Point::new(start.x - (rect.width as i32 / 2), start.y);
        tv.handle_event(&Event::TouchEnd { pos: end, touch_id: 1 });
        assert_eq!(tv.selected_index(), Some(1));
    }

    /// A touch drag that starts in the middle of the content is the content's, not a swipe.
    #[cfg(feature = "touch")]
    #[test]
    fn a_mid_content_touch_does_not_switch_tabs() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);
        let rect = tv.content_rect();
        let start = Point::new(rect.x + rect.width as i32 / 2, rect.y + 20);
        tv.handle_event(&Event::TouchBegin { pos: start, touch_id: 1 });
        let end = Point::new(start.x - (rect.width as i32 / 2), start.y);
        tv.handle_event(&Event::TouchEnd { pos: end, touch_id: 1 });
        assert_eq!(tv.selected_index(), Some(0));
    }

    /// A declared page is placed at the tab view's content rectangle, through the shared entry.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn a_declared_page_is_placed_at_the_content_rect() {
        use crate::widget::base_widgets::label::Label;

        let id = crate::widget::runtime::register(Box::new(Label::new(
            "page".to_string(),
            Rect::new(0, 0, 10, 10),
        )))
        .expect("the test thread has a widget runtime");
        let mut view = TabView::new(Rect::new(10, 20, 300, 200));
        view.add_tab_id("One".to_string(), Some(id), None::<String>);

        let content = view.content_rect();
        assert_eq!(
            crate::widget_geometry(id),
            Some((content.x, content.y, content.width, content.height))
        );

        crate::widget::runtime::unregister(id);
    }

    /// Tab lands on the view and Ctrl+PageDown switches the page.
    ///
    /// # What this pins
    ///
    /// The documented keyboard navigation is gated on `focus_reason().is_some()`, but the control
    /// did not override `is_focusable` and its kind is not in `wants_keyboard_focus`, so no router
    /// could ever grant that focus: the feature was unreachable dead code (W4-06).
    #[test]
    fn tab_focus_then_ctrl_page_down_switches_the_page() {
        let mut tv = make_tab_view();
        tv.add_tab("A", None, None::<&str>);
        tv.add_tab("B", None, None::<&str>);
        assert!(tv.is_focusable(), "the view must join the tab order");

        // What the focus router delivers when Tab lands here.
        tv.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        assert_eq!(tv.selected_index(), Some(0));

        tv.handle_event(&Event::KeyPress {
            key: crate::event::key_codes::PAGE_DOWN,
            modifiers: crate::shortcut::Modifiers::CTRL.bits() as u32,
        });
        assert_eq!(tv.selected_index(), Some(1), "Ctrl+PageDown advances the page");
    }
}
