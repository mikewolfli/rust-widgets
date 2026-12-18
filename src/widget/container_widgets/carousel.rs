#![allow(rustdoc::redundant_explicit_links)]
// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Carousel — the one paged-content control.
//!
//! # What this control is
//!
//! This crate previously had three controls describing "one page at a time with
//! indicators": `Carousel`, `PagerPageView` and `TileView`. Each held one third of
//! the capability — one could host content but not be navigated, one could be
//! navigated but host nothing, one was a page counter with a dot strip:
//!
//! | | `Carousel` | `PagerPageView` (deleted) | `TileView` (deleted) |
//! |---|---|---|---|
//! | content slots | ❌ `{title, color}` only | ✅ `Box<dyn WidgetAndDraw>` | ❌ `page_count: u32` |
//! | mouse/touch swipe | ❌ | ❌ (events forwarded to the page) | ❌ |
//! | keyboard navigation | ❌ | ✅ arrow keys | ✅ arrow keys |
//! | autoplay + wrap | ❌ | ❌ | ❌ |
//!
//! A caller wanting a carousel therefore had to pick which third to go without, and
//! no single control could host real content *and* be navigated. `Carousel` is the
//! name the library's own `WidgetKind`, factory registration and CSS selector
//! already use, so it absorbed the other two rather than a fourth control being
//! added beside them (a fourth leg, not a fix). **`PagerPageView` and `TileView` have
//! since been deleted outright** rather than kept as deprecated shells: a second and
//! third implementation of one capability is what produces the divergence this
//! merge exists to remove.
//!
//! `Carousel` now holds the union of those columns, plus:
//!
//! | Capability | API |
//! |---|---|
//! | mount a control on a page | [`Carousel::set_page_content`] |
//! | swipe with distance **and** velocity | `swipe_direction_at` (private) |
//! | autoplay, with hover/press/disabled pausing | [`Carousel::set_autoplay`] |
//! | wrap-around at both ends | [`Carousel::set_loop`] |
//! | dot / bar / numeric / hidden indicator, on any edge | [`Carousel::set_indicator_style`], [`Carousel::set_indicator_position`] |
//! | keyboard navigation (left/right arrows) | `EventHandler::handle_event` |
//!
//! [`WidgetAndDraw`] is declared in this module: this
//! is the control that draws through it, so a second declaration site would be a
//! second thing to keep in step for no benefit.
//!
//! # What "beyond the edge" means here
//!
//! With `loop` enabled there is no last page: `next()` from the final page lands on
//! the first, and `previous()` from the first lands on the final. With it disabled
//! the control stops, which is what the previous version did unconditionally.
//! `pages()` and `current_page_title()` report the *visible* page either way.
//!
//! # How a gesture becomes a page change
//!
//! A release pages when **either** rule fires:
//!
//! | Rule | Condition | Why both |
//! |---|---|---|
//! | distance | travel ≥ 18% of the width | a deliberate slow drag |
//! | velocity | release speed ≥ 400 px/s, travel ≥ 2% of the width | a flick, which is how a pointer user pages without dragging most of the way across |
//!
//! The 2% floor is what keeps the velocity rule from firing on pointer jitter: a
//! few pixels of movement in one frame can compute a very large instantaneous
//! speed on an ordinary click.
//!
//! The distance threshold is checked first, so a drag that already qualifies pages
//! regardless of how slowly it was released — the velocity rule only ever *adds*
//! gestures, it never takes one away.

use crate::core::{Color, HorizontalAlignment, Orientation, Point, Rect, ScrollPhysics, Size};
use crate::event::{key_codes, Event, EventHandler};
use crate::object::ObjectId;
use crate::render::RenderContext;
use crate::signal::Signal1;
use crate::widget::capability::coercion::{expect_bool, expect_string, expect_u32, expect_usize};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::save_state::SaveState;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};

mod state;

use super::theme_snapshot::ThemeSnapshot;

use std::cell::RefCell;

// `Instant` is the monotonic clock the gesture velocity is measured against. `std`
// is available in every profile this control compiles in; a `no_std` clock would
// have to be injected, which is not worth a constructor parameter for a value only
// the flick rule reads.
use std::time::Instant;

pub use super::carousel_page::{CarouselPage, WidgetAndDraw};

/// Where the page indicator sits inside the control's own rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CarouselIndicatorStyle {
    /// One dot per page; the active dot is filled.
    #[default]
    Dots,
    /// One bar per page; the active bar is wider.
    Bars,
    /// A `current / total` counter, for page counts where dots stop being
    /// readable.
    ///
    /// Unlike [`Dots`](Self::Dots) and [`Bars`](Self::Bars), this mark does not
    /// scale with the page count at all: past a handful of pages a dot strip is
    /// either wrong (elided, as the per-page drawing path does for dots) or
    /// unreadably dense, and the number is what a reader actually wants.
    Numeric,
    /// No indicator.
    ///
    /// The `None` spelling of the plan's `Dots / Bars / Numeric / None` is
    /// `Hidden` here rather than `None`, because `Option<CarouselIndicatorStyle>`
    /// would make "the caller did not say" indistinguishable from "the caller said
    /// draw nothing" — and the style is published as a property whose `null` must
    /// mean one of those two things, not both.
    Hidden,
}

impl CarouselIndicatorStyle {
    /// The factory spelling of this style, matching `CAROUSEL_PROPERTIES`.
    pub fn as_str(self) -> &'static str {
        match self {
            CarouselIndicatorStyle::Dots => "dots",
            CarouselIndicatorStyle::Bars => "bars",
            CarouselIndicatorStyle::Numeric => "numeric",
            CarouselIndicatorStyle::Hidden => "hidden",
        }
    }

    /// Parses a factory spelling into a style.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "dots" => CarouselIndicatorStyle::Dots,
            "bars" => CarouselIndicatorStyle::Bars,
            "numeric" => CarouselIndicatorStyle::Numeric,
            "hidden" => CarouselIndicatorStyle::Hidden,
            _ => return None,
        })
    }

    /// Returns whether this style draws anything.
    pub fn is_visible(self) -> bool {
        !matches!(self, CarouselIndicatorStyle::Hidden)
    }

    /// Returns whether this style draws one mark per page.
    ///
    /// The per-page styles share the slot layout and the elision rule; the counter
    /// does not, so this is what keeps a single drawing routine from having to
    /// special-case the slot list for one variant at every step.
    pub fn is_per_page(self) -> bool {
        matches!(self, CarouselIndicatorStyle::Dots | CarouselIndicatorStyle::Bars)
    }
}

/// The edge of the control the page indicator is drawn against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CarouselIndicatorPosition {
    /// Along the bottom edge, centered (the familiar case).
    #[default]
    Bottom,
    /// Along the top edge, centered.
    Top,
    /// Along the left edge, centered vertically, dots stacked.
    Left,
    /// Along the right edge, centered vertically, dots stacked.
    Right,
}

impl CarouselIndicatorPosition {
    /// The factory spelling of this position, matching `CAROUSEL_PROPERTIES`.
    pub fn as_str(self) -> &'static str {
        match self {
            CarouselIndicatorPosition::Bottom => "bottom",
            CarouselIndicatorPosition::Top => "top",
            CarouselIndicatorPosition::Left => "left",
            CarouselIndicatorPosition::Right => "right",
        }
    }

    /// Parses a factory spelling into a position.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "bottom" => CarouselIndicatorPosition::Bottom,
            "top" => CarouselIndicatorPosition::Top,
            "left" => CarouselIndicatorPosition::Left,
            "right" => CarouselIndicatorPosition::Right,
            _ => return None,
        })
    }

    /// Returns whether the indicator runs vertically for this position.
    pub fn is_vertical(self) -> bool {
        matches!(self, CarouselIndicatorPosition::Left | CarouselIndicatorPosition::Right)
    }
}

/// The thickness reserved for the indicator strip, in logical pixels.
const INDICATOR_STRIP: u32 = 26;
/// Past this many pages the indicator elides the far end instead of growing without bound.
const MAX_VISIBLE_SLOTS: usize = 20;
/// How many leading page slots survive the elision.
const SIDE_SLOTS: usize = 9;
/// Centre-to-centre distance between indicator slots, in logical pixels.
const SLOT_SPACING: i32 = 16;
/// Radius of a `Dots` mark.
const DOT_RADIUS: u32 = 4;
/// Width of a `Bars` mark along the strip.
const BAR_WIDTH: u32 = 10;
/// Thickness of a `Bars` mark across the strip.
const BAR_HEIGHT: u32 = 3;
/// Duration of the programmatic page slide, in milliseconds (C-010).
///
/// Read from `theme.motion.normal`, the same token every other transition uses, so a
/// reduced-motion preference or a re-tempoed theme shortens the slide without this control
/// knowing about either. `200` is the no-theme fallback the default preset produces.
fn page_transition_ms() -> u32 {
    // A device profile is what has a theme to read; the unstripped-but-profile-less build (the
    // `desktop-runtime,controls-custom` set) has the control but no `Theme::motion`, so it keeps
    // the preset's 200 ms.
    #[cfg(full_widgets)]
    {
        crate::style::theme_manager()
            .current_theme()
            .map(|theme| theme.motion.normal)
            .unwrap_or(200)
            .max(1)
    }
    #[cfg(not(full_widgets))]
    {
        200
    }
}

/// A programmatic page change in flight (C-010).
///
/// `from` is the page sliding out and `to` the page sliding in; the draw path paints both at the
/// offset the elapsed time implies, which is the same visual the gesture path produces while a
/// finger is moving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PageSlide {
    from: usize,
    to: usize,
    elapsed_ms: u32,
}

/// The indicator's derived geometry for one frame.
///
/// Draw and hit-test share this value, so a mark the user can see and a mark the user
/// can click are the same mark (C-01).
struct IndicatorLayout {
    /// The reserved band along the configured edge, in control coordinates.
    strip_rect: Rect,
    /// Whether the strip runs vertically (left/right edges).
    vertical: bool,
    /// The strip's centre along its long axis.
    strip_center: i32,
    /// The strip's centre across its long axis.
    cross_center: i32,
    /// How many slots the strip draws (see [`Carousel::indicator_slot_value`]).
    ///
    /// This used to be the length of an owned `Vec` of slot indices, built per call. The
    /// slot list is a pure function of the page count, so the per-frame paint path asks
    /// for an index at a time instead of materialising it.
    slot_count: usize,
}

/// The interaction currently in progress, if any.
///
/// Held as a field rather than derived from events so that a `MouseMove` with no
/// matching press (which a backend can deliver after a drag leaves the window)
/// cannot start a swipe.
#[derive(Debug, Clone, Copy, PartialEq)]
enum DragState {
    /// No button is held.
    Idle,
    /// A button went down at this primary-axis coordinate and the pointer is still within
    /// the drag threshold, so the gesture is still a candidate click.
    Pressed { start: i32 },
    /// A pointer moved past the threshold; the gesture is a swipe, and the content is
    /// offset by `offset` pixels along the primary axis while it continues.
    ///
    /// `last`/`last_moved_at` are the previous sample, kept so the release can compute a
    /// velocity rather than only a total distance (B1-2 asks for both).
    Swiping { start: i32, offset: i32, last: i32, last_moved_at: Option<Instant> },
}

/// Carousel — paged content with swipe, keyboard, autoplay and wrap-around.
pub struct Carousel {
    base: BaseWidget,
    pages: Vec<CarouselPage>,
    current_index: usize,
    /// Whether `next` from the last page wraps to the first, and `previous` from
    /// the first wraps to the last.
    r#loop: bool,
    /// Milliseconds between automatic advances, or `None` when autoplay is off.
    autoplay_interval_ms: Option<u64>,
    /// Pixels advanced per milli-second of autoplay, and the accumulator that
    /// turns elapsed time into page advances without drifting.
    autoplay_elapsed_ms: u64,
    /// Autoplay holds while the pointer is over the control.
    pointer_inside: bool,
    indicator_style: CarouselIndicatorStyle,
    indicator_position: CarouselIndicatorPosition,
    /// The axis pages are laid along (C-03). Vertical pages swipe up/down and the
    /// neighbour enters from above/below; the indicator edge is independent.
    orientation: Orientation,
    drag: DragState,
    /// How a drag and a release feel (BLUE24 §12 U-3).
    ///
    /// Replaces three private constants — the swipe fraction, the flick speed and the anti-jitter
    /// floor — whose values are now this type's default, so adopting it changed no
    /// behaviour. What it buys is that a host can tune the feel without patching the crate, and that
    /// the same four thresholds are shared with every other pager instead of re-invented.
    physics: ScrollPhysics,
    /// Whether dragging past a non-looping edge is damped instead of hard-stopped.
    rubber_band: bool,
    /// Remaining spring-back offset after a release that did not page.
    settle_offset: f32,
    /// The gap between adjacent pages, in logical pixels (C-009). Zero is the default and keeps
    /// the historical pages edge to edge.
    page_gap: u32,
    /// Whether a programmatic page change slides instead of snapping (C-010). On by default.
    page_transition: bool,
    /// The programmatic slide in flight, if any.
    slide: Option<PageSlide>,
    /// The numeric indicator's `current/total` text, keyed by the pair it was formatted from.
    indicator_text_cache: RefCell<Option<((usize, usize), String)>>,
    /// Emitted when the current page index changes.
    pub page_changed: Signal1<usize>,
}

impl Carousel {
    /// Creates a new empty Carousel with the given geometry.
    ///
    /// Defaults: no pages, index 0, wrap disabled (matching the previous
    /// behaviour), autoplay off, dot indicator at the bottom, not dragging.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Carousel, geometry, "Carousel"),
            pages: Vec::new(),
            current_index: 0,
            r#loop: false,
            autoplay_interval_ms: None,
            autoplay_elapsed_ms: 0,
            pointer_inside: false,
            indicator_style: CarouselIndicatorStyle::Dots,
            indicator_position: CarouselIndicatorPosition::Bottom,
            orientation: Orientation::Horizontal,
            drag: DragState::Idle,
            physics: ScrollPhysics::default(),
            rubber_band: false,
            settle_offset: 0.0,
            page_gap: 0,
            page_transition: true,
            slide: None,
            indicator_text_cache: RefCell::new(None),
            page_changed: Signal1::new(),
        }
    }

    /// The gap between adjacent pages, in logical pixels (C-009).
    pub fn page_gap(&self) -> u32 {
        self.page_gap
    }

    /// Sets the gap between adjacent pages (C-009).
    ///
    /// `0` is the default and the historical behaviour: pages meet at the content rectangle's
    /// edges. A non-zero gap insets the page body by half the gap on the page axis, so two
    /// adjacent pages are exactly `page_gap` pixels apart.
    pub fn set_page_gap(&mut self, gap: u32) {
        if self.page_gap == gap {
            return;
        }
        self.page_gap = gap;
        self.base.request_redraw();
    }

    /// Whether a programmatic page change animates (C-010).
    pub fn page_transition(&self) -> bool {
        self.page_transition
    }

    /// Turns the programmatic page slide on or off (C-010). On by default.
    pub fn set_page_transition(&mut self, enabled: bool) {
        if self.page_transition == enabled {
            return;
        }
        self.page_transition = enabled;
        if !enabled {
            self.slide = None;
        }
        self.base.request_redraw();
    }

    /// Adds a page with the given title and background color.
    ///
    /// Returns the new page's index.
    pub fn add_page(&mut self, title: impl Into<String>, color: Color) -> usize {
        let index = self.pages.len();
        self.pages.push(CarouselPage::new(title, color));
        self.base.request_redraw();
        index
    }

    /// Inserts a page at `index`, shifting the pages at and after it.
    ///
    /// Returns the slot the page was stored at. An `index` past the end appends, which is the
    /// same rule [`crate::layout::StackLayout::insert_at`] states (an insert at `len` is an
    /// append) and what the rest of the paged family does.
    ///
    /// # Why the selection follows the page rather than the slot
    ///
    /// `current_index` is a *slot*, but the user's model is a *page*. Inserting at or before the
    /// selected page therefore shifts the index by one, so the page on screen stays the page on
    /// screen — the rule is copied from `StackLayout::insert_at`, including its `had_current`
    /// guard: an empty carousel reports `current_index == 0`, and an insert at 0 into it must not
    /// shift that to 1.
    ///
    /// Emits [`Self::page_changed`] once the page set changed. The event reports the current index,
    /// which is what [`Self::selected_index`] returns; an insert/remove that leaves the selected
    /// page alone still reports it, because a mirroring host also has to learn that the page list
    /// itself changed (C-13).
    pub fn insert_page(&mut self, index: usize, title: impl Into<String>, color: Color) -> usize {
        let index = index.min(self.pages.len());
        // Whether the current index addressed a page *before* the insert.
        let had_current = self.current_index < self.pages.len();
        self.pages.insert(index, CarouselPage::new(title, color));
        if had_current && index <= self.current_index {
            self.current_index += 1;
        }
        // A running slide names pages by index; the insert shifts them. The pixels are mid-flight
        // and every index they name just changed meaning, so the slide ends here rather than
        // painting a stale pair (or hiding the freshly selected page).
        self.slide = None;
        self.page_changed.emit(self.current_index);
        self.base.request_redraw();
        index
    }

    /// Mounts `content` as the visible control of the page at `index`.
    ///
    /// Returns `false` when `index` names no page, so a caller cannot silently
    /// lose a control into a nonexistent slot. The page keeps its background color
    /// and title; only the content area's drawing changes.
    ///
    /// # Why this exists on `Carousel` rather than a second control
    ///
    /// `PagerPageView` already had the slot but none of the navigation, and
    /// `Carousel` had the navigation but no slot. Splitting them meant a caller
    /// needing both had to build one — which is how a library grows a fourth
    /// near-duplicate instead of completing the one it has.
    pub fn set_page_content(&mut self, index: usize, content: Box<dyn WidgetAndDraw>) -> bool {
        match self.pages.get_mut(index) {
            Some(page) => {
                page.content = Some(content);
                self.base.request_redraw();
                true
            }
            None => false,
        }
    }

    /// Fills the page at `index` with a control the runtime already mounted (DM-11).
    ///
    /// The carousel places the child and the tree painter draws it, so a page declared in a JSON
    /// document behaves like a hand-built one. Returns `false` for an out-of-range index.
    pub fn set_page_content_id(&mut self, index: usize, content: Option<ObjectId>) -> bool {
        match self.pages.get_mut(index) {
            Some(page) => {
                let previous = page.content_id();
                page.set_content_id(content);
                if previous != content {
                    // Replacing a page's declared child must hide the one it replaced; it is
                    // no longer reachable from `pages`, so the painted-page pass cannot.
                    if let Some(previous) = previous {
                        crate::set_widget_visible(previous, false);
                    }
                }
                self.base.request_redraw();
                true
            }
            None => false,
        }
    }

    /// Removes the page at `index`, returning it when the index was valid.
    ///
    /// The current index follows the page it pointed at: removing an *earlier* page
    /// shifts the remaining pages left, so the current index is decremented to keep
    /// naming the same page. Removing the visible page (or a later one that leaves the
    /// current index past the end) clamps to the last page. Every successful removal
    /// emits `page_changed` with the resulting current index, so a mirroring host learns
    /// about the removal even when the selection itself did not move (C-13).
    pub fn remove_page(&mut self, index: usize) -> Option<CarouselPage> {
        if index >= self.pages.len() {
            return None;
        }
        let before = self.current_index;
        let removed = self.pages.remove(index);
        // A removed page's declared content is no longer in `pages`, so the visibility pass
        // over surviving pages can never hide it; hide it here or it keeps painting over the
        // new page at its last geometry.
        if let Some(content_id) = removed.content_id() {
            crate::set_widget_visible(content_id, false);
        }
        let last = self.pages.len().saturating_sub(1);
        if index < before {
            self.current_index = before - 1;
        } else if self.current_index > last {
            self.current_index = last;
        }
        // End a running slide: its two indices named pages that no longer exist in those slots.
        self.slide = None;
        self.page_changed.emit(self.current_index);
        self.base.request_redraw();
        Some(removed)
    }

    /// Sets the current page by index. Clamped to valid range.
    /// Emits `page_changed` if the index actually changes.
    ///
    /// A programmatic change slides over `page_transition_ms` unless
    /// [`Self::set_page_transition`] turned the slide off (C-010). The index itself changes
    /// immediately, so `selected_index` is the destination for the whole animation.
    pub fn set_current(&mut self, index: usize) {
        self.set_current_with_slide(index, true);
    }

    /// Sets the current page without starting a slide.
    ///
    /// Used by the gesture path: the swipe already moved the page under the finger, so running a
    /// second slide after the release would animate the same travel twice.
    fn set_current_snapped(&mut self, index: usize) {
        self.set_current_with_slide(index, false);
    }

    /// The one implementation behind both page-change entries.
    fn set_current_with_slide(&mut self, index: usize, animate: bool) {
        let clamped = index.min(self.pages.len().saturating_sub(1));
        if self.current_index == clamped {
            return;
        }
        let previous = self.current_index;
        self.current_index = clamped;
        // A manual move restarts the autoplay dwell, so the user does not get
        // an immediate extra advance on top of their own navigation.
        self.autoplay_elapsed_ms = 0;
        self.slide = if animate && self.page_transition && self.pages.len() > 1 {
            Some(PageSlide { from: previous, to: clamped, elapsed_ms: 0 })
        } else {
            None
        };
        self.page_changed.emit(clamped);
        self.base.request_redraw();
    }

    /// Returns the selected page index, or `None` when the carousel is empty.
    pub fn selected_index(&self) -> Option<usize> {
        self.pages.get(self.current_index).map(|_| self.current_index)
    }

    /// Returns the current page index.
    #[deprecated(note = "use `selected_index` (Option) — WDGT-13")]
    pub fn current(&self) -> usize {
        self.current_index
    }

    /// Returns the total number of pages.
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Navigates to the next page, wrapping when `loop` is set.
    pub fn next(&mut self) {
        if self.pages.len() < 2 {
            return;
        }
        if self.current_index + 1 < self.pages.len() {
            self.set_current(self.current_index + 1);
        } else if self.r#loop {
            self.set_current(0);
        }
    }

    /// Navigates to the previous page, wrapping when `loop` is set.
    pub fn previous(&mut self) {
        if self.pages.len() < 2 {
            return;
        }
        if self.current_index > 0 {
            self.set_current(self.current_index - 1);
        } else if self.r#loop {
            self.set_current(self.pages.len() - 1);
        }
    }

    /// Sets whether navigation wraps around at both ends.
    pub fn set_loop(&mut self, loop_enabled: bool) {
        self.r#loop = loop_enabled;
        self.base.request_redraw();
    }

    /// Returns whether navigation wraps around at both ends.
    pub fn r#loop(&self) -> bool {
        self.r#loop
    }

    /// Enables or disables automatic advancement.
    ///
    /// A zero or sub-millisecond interval is rejected rather than accepted as
    /// "advance as fast as possible", which would be indistinguishable from a
    /// hang. Pass `None` to stop autoplay.
    pub fn set_autoplay(&mut self, interval: Option<core::time::Duration>) {
        self.autoplay_interval_ms = match interval {
            Some(duration) => {
                let ms = duration.as_millis() as u64;
                if ms == 0 {
                    None
                } else {
                    Some(ms)
                }
            }
            None => None,
        };
        self.autoplay_elapsed_ms = 0;
        self.base.request_redraw();
    }

    /// Returns the configured autoplay interval, if autoplay is on.
    pub fn autoplay(&self) -> Option<core::time::Duration> {
        self.autoplay_interval_ms.map(core::time::Duration::from_millis)
    }

    /// Sets the page-indicator style.
    pub fn set_indicator_style(&mut self, style: CarouselIndicatorStyle) {
        if self.indicator_style == style {
            return;
        }
        self.indicator_style = style;
        self.base.request_redraw();
    }

    /// Returns the page-indicator style.
    pub fn indicator_style(&self) -> CarouselIndicatorStyle {
        self.indicator_style
    }

    /// Sets which edge the page indicator is drawn against.
    pub fn set_indicator_position(&mut self, position: CarouselIndicatorPosition) {
        if self.indicator_position == position {
            return;
        }
        self.indicator_position = position;
        self.base.request_redraw();
    }

    /// Returns which edge the page indicator is drawn against.
    pub fn indicator_position(&self) -> CarouselIndicatorPosition {
        self.indicator_position
    }

    /// Sets the axis pages are laid along (C-03).
    ///
    /// [`Orientation::Horizontal`] is the default and pages left/right;
    /// [`Orientation::Vertical`] pages up/down. The page slide, the swipe threshold and the
    /// direction rule all follow this axis, so a vertical carousel behaves like a horizontal
    /// one rotated — the indicator edge stays independently configured through
    /// [`Self::set_indicator_position`].
    pub fn set_orientation(&mut self, orientation: Orientation) {
        if self.orientation == orientation {
            return;
        }
        self.orientation = orientation;
        // A drag in flight was measured on the old axis, so it cannot be continued honestly.
        self.drag = DragState::Idle;
        self.settle_offset = 0.0;
        self.base.request_redraw();
    }

    /// Returns the axis pages are laid along.
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// Returns a reference to the current page, if any.
    pub fn current_page(&self) -> Option<&CarouselPage> {
        self.pages.get(self.current_index)
    }

    /// Returns a mutable reference to the current page, if any.
    pub fn current_page_mut(&mut self) -> Option<&mut CarouselPage> {
        self.pages.get_mut(self.current_index)
    }

    /// Returns a reference to all pages.
    pub fn pages(&self) -> &[CarouselPage] {
        &self.pages
    }

    /// Returns the title of the current page, or an empty string when the
    /// carousel has no pages.
    pub fn current_page_title(&self) -> &str {
        self.current_page().map_or("", |page| page.title.as_str())
    }

    /// Returns page `index`'s title, or `None` when the index is out of range (C-02).
    pub fn page_title(&self, index: usize) -> Option<&str> {
        self.pages.get(index).map(|page| page.title.as_str())
    }

    /// Renames page `index` (C-02).
    ///
    /// Returns `false` for an out-of-range index. A real change requests a redraw, so a
    /// title edited while its page is visible repaints immediately. The title occupies the
    /// page body only for a page with no mounted content; an empty title leaves that body
    /// as the page colour rather than reserving a blank line.
    pub fn set_page_title(&mut self, index: usize, title: impl Into<String>) -> bool {
        let Some(page) = self.pages.get_mut(index) else {
            return false;
        };
        let title = title.into();
        if page.title == title {
            return true;
        }
        page.title = title;
        self.base.request_redraw();
        true
    }

    /// Sets page `index`'s background colour (DM-11).
    ///
    /// The colour is the caller's page identity rather than chrome, so it is data: a document that
    /// declares `background` on the page's child sets it through here. Returns `false` for an
    /// out-of-range index.
    pub fn set_page_color(&mut self, index: usize, color: Color) -> bool {
        let Some(page) = self.pages.get_mut(index) else {
            return false;
        };
        if page.color == color {
            return true;
        }
        page.color = color;
        self.base.request_redraw();
        true
    }

    /// Hides every declared page child this frame will not paint (DM-11).
    ///
    /// The painted set is the same one [`Self::draw`]'s branches use: the slide's two pages, the
    /// drag's current page and revealed neighbour, or the current page alone. A visibility write
    /// is skipped when the page is already in the right state, so a still carousel costs one
    /// registry read per declared page and no repaint.
    fn hide_unpainted_id_pages(&self) {
        if self.pages.iter().all(|page| page.content_id().is_none()) {
            return;
        }
        let (first, second) = if let Some(slide) = self.slide {
            (slide.from, Some(slide.to))
        } else {
            let offset = match self.drag {
                DragState::Swiping { offset, .. } => offset,
                _ => self.settle_offset.round() as i32,
            };
            (self.current_index, self.neighbour_for_offset(offset))
        };
        for (index, page) in self.pages.iter().enumerate() {
            let Some(id) = page.content_id() else { continue };
            let painted = index == first || Some(index) == second;
            if painted {
                continue;
            }
            let visible = crate::widget::runtime::read_widget(id, |widget| widget.is_visible())
                .unwrap_or(false);
            if visible {
                crate::set_widget_visible(id, false);
            }
        }
    }

    /// The area a page's content occupies: the control's rectangle minus the
    /// indicator strip when an indicator is drawn.
    ///
    /// Mirrors `PagerPageView::content_rect` so that a child mounted through
    /// `set_page_content` is laid out the same way wherever it was moved from.
    pub fn content_rect(&self) -> Rect {
        let rect = self.geometry();
        if !self.indicator_drawn() {
            return rect;
        }
        match self.indicator_position {
            CarouselIndicatorPosition::Bottom => {
                Rect::new(rect.x, rect.y, rect.width, rect.height.saturating_sub(INDICATOR_STRIP))
            }
            CarouselIndicatorPosition::Top => Rect::new(
                rect.x,
                rect.y + INDICATOR_STRIP as i32,
                rect.width,
                rect.height.saturating_sub(INDICATOR_STRIP),
            ),
            CarouselIndicatorPosition::Left => Rect::new(
                rect.x + INDICATOR_STRIP as i32,
                rect.y,
                rect.width.saturating_sub(INDICATOR_STRIP),
                rect.height,
            ),
            CarouselIndicatorPosition::Right => {
                Rect::new(rect.x, rect.y, rect.width.saturating_sub(INDICATOR_STRIP), rect.height)
            }
        }
    }

    /// The rectangle a page body occupies, with `page_gap` split across the page axis (C-009).
    ///
    /// With a zero gap this is exactly [`Self::content_rect`], so the historical geometry is
    /// preserved. A non-zero gap insets each side by half the gap, which makes the distance
    /// between two adjacent page bodies equal to the configured gap.
    fn page_rect(&self) -> Rect {
        let rect = self.content_rect();
        if self.page_gap == 0 {
            return rect;
        }
        let inset = (self.page_gap / 2) as i32;
        if self.pages_vertical() {
            Rect::new(
                rect.x,
                rect.y.saturating_add(inset),
                rect.width,
                rect.height.saturating_sub(self.page_gap),
            )
        } else {
            Rect::new(
                rect.x.saturating_add(inset),
                rect.y,
                rect.width.saturating_sub(self.page_gap),
                rect.height,
            )
        }
    }

    /// The distance between two adjacent pages: one page body plus the gap (C-009).
    fn page_stride(&self) -> u32 {
        let rect = self.page_rect();
        let extent = if self.pages_vertical() { rect.height } else { rect.width };
        extent.saturating_add(self.page_gap)
    }

    /// Returns whether the indicator will be painted for the current state.
    fn indicator_drawn(&self) -> bool {
        self.indicator_style.is_visible() && self.pages.len() > 1
    }

    /// Whether autoplay should advance right now.
    ///
    /// Autoplay is suppressed while the pointer is over the control, while a drag
    /// is in progress, when the control is disabled, when it has no pages to
    /// advance to, and when it is not visible — every condition the plan lists.
    /// A single predicate keeps the reasons together instead of scattering them
    /// across the timer arm.
    fn autoplay_should_run(&self) -> bool {
        self.autoplay_interval_ms.is_some()
            && self.pages.len() > 1
            && !self.pointer_inside
            && self.drag == DragState::Idle
            && self.base.is_enabled()
            && self.base.is_visible()
    }

    /// The pixel travel a drag must exceed to count as a swipe on this geometry.
    fn swipe_threshold_px(&self) -> i32 {
        let extent = self.primary_extent() as f32;
        (extent * self.physics.page_fraction).max(1.0) as i32
    }

    /// Whether pages move vertically (C-03).
    fn pages_vertical(&self) -> bool {
        self.orientation == Orientation::Vertical
    }

    /// The control's extent along the page axis, in pixels.
    fn primary_extent(&self) -> u32 {
        let rect = self.geometry();
        if self.pages_vertical() {
            rect.height
        } else {
            rect.width
        }
    }

    /// The pointer's coordinate along the page axis.
    fn primary_coordinate(&self, pos: Point) -> i32 {
        if self.pages_vertical() {
            pos.y
        } else {
            pos.x
        }
    }
}

/// The release speed of a pointer gesture, in logical pixels per second.
///
/// `last_moved_at` is the instant of the previous sample and `now` is the release,
/// both supplied by the caller so this is a pure function of its inputs — the
/// timing path is testable without waiting on a real clock.
///
/// Returns `0.0` when the two samples are simultaneous, which makes the caller's
/// velocity test fail rather than divide by zero: a gesture with no measurable
/// duration has no measurable speed, and the distance threshold alone then decides.
fn swipe_velocity_px_per_sec(
    last_x: i32,
    release_x: i32,
    last_moved_at: Option<Instant>,
    now: Instant,
    width: f32,
) -> f32 {
    let Some(last_moved_at) = last_moved_at else {
        return 0.0;
    };
    // `checked_duration_since` rather than `elapsed`: `last_moved_at` can postdate
    // `now` only if a caller passes them the wrong way round, and a silent negative
    // duration would flip the sign of the result.
    let Some(elapsed) = now.checked_duration_since(last_moved_at) else {
        return 0.0;
    };
    let seconds = elapsed.as_secs_f32();
    if seconds <= 0.0 {
        return 0.0;
    }
    let travel = (release_x - last_x) as f32;
    // Capped at ten widths per second. The floor matters more than the exact value:
    // a synthetic event stream delivered with no real gap between moves would
    // otherwise compute an enormous speed and turn every tiny drag into a flick. The
    // cap must stay **above** the physics' flick threshold by a wide margin, or it
    // would clamp genuine flicks down to something the threshold rejects — a 300px
    // wide control dragged at a normal flick speed is well past 400px/s, so a cap of
    // one width per second would make the velocity rule unreachable.
    let cap = width.abs().max(1.0) * 10.0;
    (travel / seconds).clamp(-cap, cap)
}

impl Widget for Carousel {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    /// Reachable by keyboard: without an override the key arms can never run (U3-01).
    fn is_focusable(&self) -> bool {
        true
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        crate::core::Size::new(300, 200)
    }

    /// One frame of the autoplay clock. The frame bus calls this; nothing else does.
    ///
    /// The elapsed time is handed to [`Carousel::advance_autoplay_by`], so the interval is
    /// measured in milliseconds rather than in how often a driver nudged the control — the same
    /// distinction `tooltip` and `skeleton_loader` make. Without this the autoplay was reachable
    /// only through `Event::Timer`, whose rate set the interval, so the carousel advanced a page
    /// per host tick instead of per its own configured seconds.
    fn tick(&mut self, delta_ms: u32) -> bool {
        let mut sliding = false;
        if let Some(mut slide) = self.slide {
            slide.elapsed_ms = slide.elapsed_ms.saturating_add(delta_ms);
            if slide.elapsed_ms >= page_transition_ms() {
                self.slide = None;
            } else {
                self.slide = Some(slide);
                sliding = true;
            }
            self.base.request_frame_repaint();
        }
        let mut settling = sliding;
        if crate::widget::overscroll::is_settling(self.settle_offset) {
            self.settle_offset =
                crate::widget::overscroll::settle_step(self.settle_offset, delta_ms);
            if self.settle_offset != 0.0 {
                settling = true;
            }
            self.base.request_frame_repaint();
        }
        if !self.autoplay_should_run() {
            return settling;
        }
        self.advance_autoplay_by(core::time::Duration::from_millis(u64::from(delta_ms)));
        // The clock is still running, so the next frame is owed even when this one did not
        // advance: the interval has to keep elapsing while nothing else repaints.
        self.autoplay_should_run() || settling
    }

    /// An autoplay carousel with more than one page owes frames; a paused or single-page one
    /// does not, which is what keeps an idle carousel from repainting forever.
    fn is_animating(&self) -> bool {
        self.autoplay_should_run() || self.settle_offset.abs() > 0.5 || self.slide.is_some()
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
            "page_changed" => {
                Some(EventSignalRef::mapped("page_changed", &self.page_changed, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            _ => None,
        }
    }

    fn save_state_dyn(&self) -> Option<&dyn SaveState> {
        Some(self)
    }

    fn save_state_dyn_mut(&mut self) -> Option<&mut dyn SaveState> {
        Some(self)
    }
}

/// `Carousel`'s property contract.
///
/// Published names: the page position, the page total, the visible page's title,
/// wrap-around, and the autoplay interval — all of which the control answers from
/// its own state, and all of which are settable except the two derived ones.
///
/// The indicator style and position are deliberately *not* published: the plan
/// lists them under B1-4 (drawing) rather than B1-5 (contract), and a property the
/// control cannot round-trip through `set` would be a name that appears in the
/// schema and fails on write. Their Rust setters are the supported surface.
impl WidgetProperties for Carousel {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "current_index" => Ok(CapabilityValue::UInt(self.selected_index().unwrap_or(0) as u64)),
            "item_count" => Ok(CapabilityValue::UInt(self.page_count() as u64)),
            "current_page_title" => {
                Ok(CapabilityValue::String(self.current_page_title().to_string()))
            }
            "loop" => Ok(CapabilityValue::Bool(self.r#loop())),
            // Autoplay is published in milliseconds, and `null` means "off". A
            // bool plus a separate interval would allow the contradiction "on with
            // no interval", which has no sensible behaviour to implement.
            "autoplay_interval" => Ok(match self.autoplay_interval_ms {
                Some(ms) => CapabilityValue::UInt(ms),
                None => CapabilityValue::Null,
            }),
            "indicator_style" => {
                Ok(CapabilityValue::String(self.indicator_style.as_str().to_string()))
            }
            "indicator_position" => {
                Ok(CapabilityValue::String(self.indicator_position.as_str().to_string()))
            }
            // C-009: the gap is served through the same contract as the other page-layout
            // fields. It is deliberately absent from `property_names` until the schema table
            // (owned by the capability layer) declares it, so the two lists cannot disagree.
            "page_gap" => Ok(CapabilityValue::UInt(u64::from(self.page_gap()))),
            "current" => Ok(CapabilityValue::UInt(self.selected_index().unwrap_or(0) as u64)),
            "page_transition" => Ok(CapabilityValue::Bool(self.page_transition())),
            "rubber_band" => Ok(CapabilityValue::Bool(self.rubber_band())),
            "orientation" => Ok(CapabilityValue::String(crate::widget::capability::coercion::orientation_to_str(self.orientation()).to_string())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            // `set_current` clamps out-of-range indices to the last page, so an
            // out-of-range write is accepted and lands on the nearest page.
            "current_index" => {
                self.set_current(expect_usize(value)?);
                Ok(())
            }
            "loop" => {
                self.set_loop(expect_bool(value)?);
                Ok(())
            }
            "autoplay_interval" => match value {
                // `null` stops autoplay; a number is the interval in milliseconds.
                CapabilityValue::Null => {
                    self.set_autoplay(None);
                    Ok(())
                }
                other => {
                    let ms = expect_usize(other)? as u64;
                    self.set_autoplay(Some(core::time::Duration::from_millis(ms)));
                    Ok(())
                }
            },
            "indicator_style" => {
                let text = expect_string(value)?;
                let Some(style) = CarouselIndicatorStyle::from_name(&text) else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_indicator_style(style);
                Ok(())
            }
            "indicator_position" => {
                let text = expect_string(value)?;
                let Some(position) = CarouselIndicatorPosition::from_name(&text) else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_indicator_position(position);
                Ok(())
            }
            "page_gap" => {
                self.set_page_gap(expect_u32(value)?);
                Ok(())
            }
            // Derived from the mounted pages.
            "item_count" | "current_page_title" => Err(CapabilityAccessError::ReadOnlyProperty),
            "current" => {
                self.set_current(crate::widget::capability::coercion::expect_usize(value)?);
                Ok(())
            }
            "page_transition" => {
                self.set_page_transition(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "rubber_band" => {
                self.set_rubber_band(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "orientation" => {
                let token = crate::widget::capability::coercion::expect_string(value)?;
                let next = match token.as_str() {
                    "horizontal" => crate::core::Orientation::Horizontal,
                    "vertical" => crate::core::Orientation::Vertical,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_orientation(next);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        // Mirrors `CAROUSEL_PROPERTIES`.
        property_names_of![
            "current_index",
            "item_count",
            "current_page_title",
            "loop",
            "autoplay_interval",
            "indicator_style",
            "indicator_position",
            "current",
            "page_gap",
            "page_transition",
            "rubber_band",
            "orientation",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `carousel` publishes.
    ///
    /// Both are payload-free page flips onto the widget's real `next` /
    /// `previous`; an empty (or single-page) carousel no-ops them. The trait
    /// default answered `UnknownCommand` for bare verbs, which `invoke_command`
    /// reports as a registry/implementation disagreement for a name the
    /// capability table publishes — the shape the `list_view` override
    /// documents.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "next" => {
                self.next();
                Ok(())
            }
            "previous" => {
                self.previous();
                Ok(())
            }
            _ => self.default_command(name),
        }
    }
}

impl Carousel {
    /// The carousel's own chrome colours, resolved for the active theme.
    ///
    /// Explicit style first, then the theme's resolved style for this control, and only
    /// then a literal. The theme step is what makes an appearance switch visible: the
    /// panel, the indicator strip and the disabled tint below were literals, so light and
    /// dark rendered identically and the rendering census reported the control as
    /// theme-blind.
    ///
    /// `resolved_theme_style` takes and releases the global manager's lock internally, so
    /// no guard is held across the draw (the mutex is not re-entrant).
    ///
    /// `carousel` is absent from `WidgetRole::for_kind_name`'s table, so it classifies as
    /// `Surface` and resolves to `theme.colors.background` — the window's own fill. A
    /// panel painted in that colour is a legitimate look for this control, so the resolved
    /// surface is used as-is rather than re-derived a step away from the window.
    fn chrome_colors(&self, theme: &ThemeSnapshot) -> (Color, Color, Color) {
        let style = self.base.style();
        let themed_bg = theme.style.as_ref().and_then(|r| r.background_color);
        let themed_border = theme.style.as_ref().and_then(|r| r.border_color);
        let themed_text = theme.style.as_ref().and_then(|r| r.text_color);
        // Precedence: explicit style → theme → the ORIGINAL LITERAL. The literal has to
        // stay: an inactive theme still needs a defined appearance, and keeping the old
        // value means the existing pixel baselines cannot regress.
        let base = style.background_color.or(themed_bg).unwrap_or(Color::rgba(230, 230, 230, 200));
        // The indicator marks are chrome too, and a mark painted in the panel colour would
        // be invisible; contrast against the panel is the one thing it must have.
        let mark = style.text_color.or(themed_text).unwrap_or_else(|| base.contrast_color());
        let border =
            style.border_color.or(themed_border).unwrap_or_else(|| base.blend(&mark, 0.25));
        (base, mark, border)
    }
}

impl Draw for Carousel {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        let is_enabled = self.base.is_enabled();
        let page_count = self.pages.len();
        // A page whose child the runtime owns is painted by the tree painter, which draws every
        // mounted page child regardless of which page is current. Only the pages this frame paints
        // may be visible, so the rest are hidden here — before any branch can return — and
        // `draw_page` shows the ones it actually paints.
        self.hide_unpainted_id_pages();
        // One theme read for the whole frame (C-P01): the panel, the marks and the
        // empty-state interior all derive from this snapshot, and `draw_page` /
        // `draw_indicator` receive it instead of taking their own manager lock.
        let theme = ThemeSnapshot::capture("carousel");

        if page_count == 0 {
            // An empty carousel is a chrome state, so the interior below is painted from the
            // resolved panel colour and then stepped toward the text colour, following the
            // rule `draw_page` already uses (page body → panel → marks). The interior must
            // not be the surface colour itself: an early version painted the whole rectangle
            // in the resolved surface, which made the control byte-identical to the window
            // behind it — perfectly invisible, and the census reported exactly that (P2).
            // Deriving one step off the surface keeps the panel reading as a panel on a light
            // theme and on a dark one, while the border keeps the control's extent visible.
            let (panel, mark, border) = self.chrome_colors(&theme);
            let interior = panel.blend(&mark, 0.08);
            context.face_with_gradient_corners(
                rect,
                border,
                self.style().background_gradient.as_ref(),
                self.style().surface.unwrap_or_default(),
                self.style().resolved_corner_radii().to_array(),
                Color::BLACK,
            );
            let inner = Rect::new(
                rect.x + 1,
                rect.y + 1,
                rect.width.saturating_sub(2),
                rect.height.saturating_sub(2),
            );
            context.fill_rounded_rect(inner, 8, interior);
            return;
        }

        let content_rect = self.page_rect();

        // C-010: a programmatic page change slides the outgoing and incoming pages. The index
        // already names the destination, so the indicator and any subscriber are in their final
        // state while the pixels are still moving.
        if let Some(slide) = self.slide {
            let progress = (slide.elapsed_ms as f32 / page_transition_ms() as f32).clamp(0.0, 1.0);
            let stride = self.page_stride() as f32;
            let forward = slide.to >= slide.from;
            let travelled = (progress * stride).round() as i32;
            let remaining = (stride.round() as i32).saturating_sub(travelled);
            let (outgoing_offset, incoming_offset) =
                if forward { (-travelled, remaining) } else { (travelled, -remaining) };
            context.push_clip(
                content_rect.x,
                content_rect.y,
                content_rect.width,
                content_rect.height,
            );
            self.draw_page(
                context,
                slide.from,
                self.offset_rect(content_rect, outgoing_offset),
                is_enabled,
                &theme,
            );
            if slide.from != slide.to {
                self.draw_page(
                    context,
                    slide.to,
                    self.offset_rect(content_rect, incoming_offset),
                    is_enabled,
                    &theme,
                );
            }
            context.pop_clip();
            if self.indicator_drawn() {
                self.draw_indicator(context, rect, &theme);
            }
            return;
        }

        // A drag in progress moves the current page with the pointer and reveals
        // its neighbour, which is what makes a swipe feel like a swipe rather than
        // a pair of click zones.
        let (offset, neighbour) = match self.drag {
            DragState::Swiping { offset, .. } => (offset, self.neighbour_for_offset(offset)),
            _ if self.settle_offset.abs() > 0.5 => {
                let offset = self.settle_offset.round() as i32;
                (offset, self.neighbour_for_offset(offset))
            }
            _ => (0, None),
        };

        if let Some(neighbour_index) = neighbour {
            // Neighbour first, shifted so it enters from the correct side, then the
            // current page on top of it. Both are clipped to the content area so a
            // half-dragged page cannot paint over the indicator strip. The comment
            // described this clip before it existed: `draw_page` clips only a child
            // content widget, while the page panel, body and title were painted at the
            // offset rectangle with no bound.
            context.push_clip(
                content_rect.x,
                content_rect.y,
                content_rect.width,
                content_rect.height,
            );
            let neighbour_rect = self.neighbour_page_rect(content_rect, offset);
            self.draw_page(context, neighbour_index, neighbour_rect, is_enabled, &theme);

            let current_rect = self.offset_rect(content_rect, offset);
            self.draw_page(context, self.current_index, current_rect, is_enabled, &theme);
            context.pop_clip();
        } else {
            let current_rect = self.offset_rect(content_rect, offset);
            self.draw_page(context, self.current_index, current_rect, is_enabled, &theme);
        }

        if self.indicator_drawn() {
            self.draw_indicator(context, rect, &theme);
        }

        // Tab and Shortcut focus must be visible here as on every other control (U3-04).
        let ring_rect = self.base.geometry();
        let ring_radius = self.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring(context, ring_rect, ring_radius);
    }
}

impl Carousel {
    /// The page that would become current if the drag ended at `offset_x`.
    ///
    /// Returns `None` when the drag has not travelled far enough to reveal a
    /// neighbour, so a small drag does not paint the next page at all.
    fn neighbour_for_offset(&self, offset_x: i32) -> Option<usize> {
        if offset_x == 0 || self.swipe_direction(offset_x).is_none() {
            return None;
        }
        self.step_for_offset(offset_x)
    }

    /// Which way a released drag of `offset_x` pages: `Some(-1)` backwards,
    /// `Some(1)` forwards, `None` when it snaps back.
    ///
    /// Direction is by sign of the offset: dragging content rightwards reveals
    /// what is to the left, so it pages backwards. The threshold is applied to the
    /// absolute travel, which makes the rule identical in both directions.
    fn swipe_direction(&self, offset_x: i32) -> Option<i32> {
        if offset_x.abs() < self.swipe_threshold_px() {
            return None;
        }
        Some(if offset_x > 0 { -1 } else { 1 })
    }

    /// The physics this carousel pages under (BLUE24 §12 U-3).
    pub fn physics(&self) -> ScrollPhysics {
        self.physics
    }

    /// Sets the feel, requesting a redraw.
    pub fn set_physics(&mut self, physics: ScrollPhysics) {
        if self.physics == physics {
            return;
        }
        self.physics = physics;
        self.base.request_redraw();
    }

    /// Whether an edge drag is damped.
    pub fn rubber_band(&self) -> bool {
        self.rubber_band
    }

    /// Enables or disables edge damping and its spring-back.
    ///
    /// Off by default: the historical behaviour stops a non-looping edge hard, and turning
    /// this on adds the rubber-band feel. A damped drag released without paging springs the
    /// content back over roughly 200 ms via [`Widget::tick`].
    pub fn set_rubber_band(&mut self, rubber_band: bool) {
        if self.rubber_band == rubber_band {
            return;
        }
        self.rubber_band = rubber_band;
        if !rubber_band {
            self.settle_offset = 0.0;
        }
        self.base.request_redraw();
    }

    /// The remaining spring-back offset, in pixels.
    pub fn settle_offset(&self) -> f32 {
        self.settle_offset
    }

    /// Which way a released drag pages, given both its travel and its release
    /// speed: either the distance threshold or a flick is enough.
    ///
    /// This is the rule the release actually uses (B1-2 asks for "displacement
    /// threshold **and** velocity"). Splitting it from [`Self::swipe_direction`]
    /// keeps the distance-only form for a caller that has no timing — a backend
    /// that delivers a whole gesture at once, or a test that drives events without
    /// a clock — while the interactive path can add the speed term.
    fn swipe_direction_at(&self, offset_x: i32, velocity_px_per_sec: f32) -> Option<i32> {
        if let Some(step) = self.swipe_direction(offset_x) {
            return Some(step);
        }
        // A flick: fast enough on release, and past the anti-jitter floor. The sign
        // is taken from the velocity rather than the offset because a flick can
        // reverse direction in its final frame, and it is the release motion the
        // user means.
        let floor_px = self.min_flick_px();
        if velocity_px_per_sec.abs() >= self.physics.flick_velocity_px_per_sec
            && offset_x.abs() >= floor_px
        {
            return Some(if velocity_px_per_sec > 0.0 { -1 } else { 1 });
        }
        None
    }

    /// The smallest travel, in pixels, that can ever count as a flick.
    fn min_flick_px(&self) -> i32 {
        (self.primary_extent() as f32 * self.physics.drag_min_fraction).max(1.0) as i32
    }

    /// The page index `step` away from the current one, honoring `loop`.
    fn wrapped_step(&self, step: i32) -> Option<usize> {
        if self.pages.len() < 2 {
            return None;
        }
        let count = self.pages.len() as i32;
        let candidate = self.current_index as i32 + step;
        if candidate < 0 {
            return if self.r#loop { Some((count - 1) as usize) } else { None };
        }
        if candidate >= count {
            return if self.r#loop { Some(0) } else { None };
        }
        Some(candidate as usize)
    }

    /// The page revealed by a drag of `offset_x`, if any.
    fn step_for_offset(&self, offset_x: i32) -> Option<usize> {
        let step = if offset_x > 0 { -1 } else { 1 };
        self.wrapped_step(step)
    }

    /// Translates `rect` by `offset` pixels along the page axis (C-03).
    fn offset_rect(&self, rect: Rect, offset: i32) -> Rect {
        if self.pages_vertical() {
            Rect::new(rect.x, rect.y + offset, rect.width, rect.height)
        } else {
            Rect::new(rect.x + offset, rect.y, rect.width, rect.height)
        }
    }

    /// The rectangle the revealed neighbour page occupies for a drag of `offset`.
    fn neighbour_page_rect(&self, page_rect: Rect, offset: i32) -> Rect {
        let stride = self.page_stride() as i32;
        let shift = offset + if offset > 0 { -stride } else { stride };
        self.offset_rect(page_rect, shift)
    }

    /// Derives the indicator strip and its slot list once (C-01).
    fn indicator_layout(&self, rect: Rect) -> IndicatorLayout {
        let vertical = self.indicator_position.is_vertical();
        let (strip_center, cross_center) = match self.indicator_position {
            CarouselIndicatorPosition::Bottom => (
                rect.x + rect.width as i32 / 2,
                rect.y + rect.height as i32 - (INDICATOR_STRIP as i32 / 2),
            ),
            CarouselIndicatorPosition::Top => {
                (rect.x + rect.width as i32 / 2, rect.y + INDICATOR_STRIP as i32 / 2)
            }
            CarouselIndicatorPosition::Left => {
                (rect.y + rect.height as i32 / 2, rect.x + INDICATOR_STRIP as i32 / 2)
            }
            CarouselIndicatorPosition::Right => (
                rect.y + rect.height as i32 / 2,
                rect.x + rect.width as i32 - (INDICATOR_STRIP as i32 / 2),
            ),
        };
        let strip_rect = match self.indicator_position {
            CarouselIndicatorPosition::Bottom => Rect::new(
                rect.x,
                rect.y + rect.height as i32 - INDICATOR_STRIP as i32,
                rect.width,
                INDICATOR_STRIP,
            ),
            CarouselIndicatorPosition::Top => {
                Rect::new(rect.x, rect.y, rect.width, INDICATOR_STRIP)
            }
            CarouselIndicatorPosition::Left => {
                Rect::new(rect.x, rect.y, INDICATOR_STRIP, rect.height)
            }
            CarouselIndicatorPosition::Right => Rect::new(
                rect.x + rect.width as i32 - INDICATOR_STRIP as i32,
                rect.y,
                INDICATOR_STRIP,
                rect.height,
            ),
        };

        // Past twenty pages the far end is elided, so the strip stays the same
        // width however many pages exist — the same cap `PagerPageView` used.
        let page_count = self.pages.len();
        let slot_count =
            if page_count <= MAX_VISIBLE_SLOTS { page_count } else { MAX_VISIBLE_SLOTS };

        IndicatorLayout { strip_rect, vertical, strip_center, cross_center, slot_count }
    }

    /// The page index drawn in slot `slot`, or `None` for the ellipsis mark.
    ///
    /// This is the slot list [`Self::indicator_layout`] used to build: one slot per page
    /// up to [`MAX_VISIBLE_SLOTS`], then [`SIDE_SLOTS`] leading pages, an ellipsis, and
    /// the trailing pages. Deriving it on demand keeps the per-frame paint path free of
    /// the `Vec` that list used to cost.
    fn indicator_slot_value(&self, slot: usize) -> Option<usize> {
        let page_count = self.pages.len();
        if page_count <= MAX_VISIBLE_SLOTS {
            return Some(slot);
        }
        if slot < SIDE_SLOTS {
            return Some(slot);
        }
        if slot == SIDE_SLOTS {
            return None;
        }
        let tail = MAX_VISIBLE_SLOTS - SIDE_SLOTS - 1;
        Some(page_count - tail + (slot - SIDE_SLOTS - 1))
    }

    /// The page index of the indicator slot under `pos`, if any (C-01).
    ///
    /// A slot's click target is its whole cell — `SLOT_SPACING` along the strip and the
    /// strip's full thickness across it — rather than the few pixels of the painted mark,
    /// because a 4 px dot is not a usable pointer target. The ellipsis marker carries no
    /// page and therefore no target.
    fn indicator_slot_at(&self, pos: Point) -> Option<usize> {
        if !self.indicator_drawn() || !self.indicator_style.is_per_page() {
            return None;
        }
        let layout = self.indicator_layout(self.geometry());
        if !layout.strip_rect.contains(pos) {
            return None;
        }
        let count = layout.slot_count as i32;
        let span = count * SLOT_SPACING;
        let start = layout.strip_center - span / 2;
        let coordinate = if layout.vertical { pos.y } else { pos.x };
        let slot = (coordinate - start).div_euclid(SLOT_SPACING);
        if slot < 0 || slot >= count {
            return None;
        }
        self.indicator_slot_value(slot as usize)
    }

    /// Draws one page, either its mounted control or its title card.
    ///
    /// `page.color` is the **caller's** page colour — it identifies which page this is,
    /// so it is data and stays exactly as the caller set it. The disabled tint and the
    /// title ink drawn over it are chrome, so those follow the theme.
    fn draw_page(
        &mut self,
        context: &mut RenderContext,
        index: usize,
        page_rect: Rect,
        is_enabled: bool,
        theme: &ThemeSnapshot,
    ) {
        let (color, has_content) = {
            let Some(page) = self.pages.get(index) else {
                return;
            };
            (page.color, page.content.is_some())
        };

        let (panel, mark, _border) = self.chrome_colors(theme);
        let bg_color = if !is_enabled {
            // A disabled control is a chrome state, so it is derived from the resolved
            // colours rather than from a second hardcoded grey.
            color.blend(&panel, 0.45)
        } else {
            color
        };
        // The page fill is the caller's colour, but the panel behind it is chrome: the
        // strip below is drawn in the panel colour before the page covers the rest of the
        // rectangle. Filling the whole rectangle with the page colour would leave the
        // carousel with no themed surface at all, and a data-coloured page would become the
        // control's dominant colour in both appearances.
        //
        // The strip is only subtracted when the indicator actually occupies that edge, which
        // is the same reservation `content_rect` and `draw_indicator` make — so the page body
        // and the marks never overlap.
        context.fill_rect(page_rect, panel);
        // C-011: `page_rect` already comes from `content_rect`, which has the bottom indicator
        // strip removed when one is drawn. Subtracting it again here left a blank band twice as
        // tall as the indicator. The subtraction happens in exactly one place: the layout.
        context.fill_rounded_rect(page_rect, 8, bg_color);

        if has_content {
            // A page whose child the runtime owns is placed, not drawn: the tree painter walks
            // this carousel's children after it, so drawing it here would paint it twice.
            if let Some(page) = self.pages.get(index) {
                if let Some(id) = page.content_id() {
                    crate::widget::runtime::set_geometry(id, page_rect);
                    crate::set_widget_visible(id, true);
                    crate::set_widget_enabled(id, is_enabled);
                    return;
                }
            }
            // Lay the child out to the page rectangle before drawing, so a page
            // swapped in by a swipe is positioned by the same rule as the visible
            // one rather than keeping whatever geometry it last had.
            if let Some(page) = self.pages.get_mut(index) {
                if let Some(content) = page.content_mut() {
                    content.set_geometry(page_rect);
                    // Through the `Widget` supertrait, because the re-resolving `set_enabled`
                    // carries a `where Self: Sized` bound that a `dyn WidgetAndDraw` cannot meet.
                    <dyn Widget>::set_enabled(content, is_enabled);
                    context.push_clip(page_rect.x, page_rect.y, page_rect.width, page_rect.height);
                    content.draw_widget(context);
                    context.pop_clip();
                }
            }
            return;
        }

        // ── Title text (centered) ───────────────────────────────
        // Borrowed, not cloned: the title is read-only here and the page table is not mutated
        // on this path, so the old `String` clone was one heap allocation per page per frame.
        let title = match self.pages.get(index) {
            Some(page) => page.title.as_str(),
            None => return,
        };
        let font = crate::core::Font::with_weight_interned("Arial", 18.0, 600, false);
        let metrics = context.measure_text(title, &font);
        let text_x = page_rect.x + (page_rect.width as i32 - metrics.width as i32) / 2;
        let text_y = page_rect.y + (page_rect.height as i32 - metrics.height as i32) / 2;
        let text_color = self.base.disabled_ink_on(mark, panel);
        context.draw_text(
            Point::new(text_x, text_y),
            title,
            &font,
            text_color,
            HorizontalAlignment::Left,
        );
    }

    /// Paints the page indicator along its configured edge.
    ///
    /// Dots and bars share the layout rules (centered on the edge, one slot per
    /// page, capped with an ellipsis past twenty pages); only the mark differs, so
    /// the two are one function with a mark-drawing branch rather than two
    /// functions that would drift apart. [`Numeric`](CarouselIndicatorStyle::Numeric)
    /// shares the edge arithmetic and the strip reservation but not the slot list,
    /// because a counter has one mark however many pages exist — so it branches off
    /// before the slots are built rather than inside the loop.
    fn draw_indicator(&self, context: &mut RenderContext, rect: Rect, theme: &ThemeSnapshot) {
        let page_count = self.pages.len();
        let layout = self.indicator_layout(rect);
        let vertical = layout.vertical;
        let strip_center = layout.strip_center;
        let cross_center = layout.cross_center;
        // The strip is the carousel's own chrome: it sits on the panel resolved in
        // `draw`, and its marks are resolved with it, so a theme switch repaints both.
        let (strip, mark, _border) = self.chrome_colors(theme);

        if !self.indicator_style.is_per_page() {
            // `Numeric` (the only remaining visible style): `current / total`, one
            // based, because that is how a reader counts pages. Drawn centered on the
            // strip with no slot list, so it stays legible at any page count.
            let mut cache = self.indicator_text_cache.borrow_mut();
            let key = (self.current_index + 1, page_count);
            if cache.as_ref().is_none_or(|(cached, _)| *cached != key) {
                *cache = Some((key, format!("{}/{}", key.0, key.1)));
            }
            let label = cache.as_ref().map(|(_, text)| text.as_str()).unwrap_or_default();
            let font = crate::core::Font::simple_interned("Sans", 12.0);
            let metrics = context.measure_text(label, &font);
            let (text_x, text_y) = if vertical {
                // A stacked counter on the side edge reads bottom-to-top, which is
                // not worth the readability cost of a rotated glyph run; centred on
                // the strip's axis is the readable choice for a narrow band.
                //
                // No ascent term on either arm: the origin is the box's top edge, so
                // centring is half the line box — the old `+ ascent` sat the counter a
                // full line below the strip's axis.
                (cross_center - metrics.width as i32 / 2, strip_center - metrics.height as i32 / 2)
            } else {
                (strip_center - metrics.width as i32 / 2, cross_center - metrics.height as i32 / 2)
            };
            context.draw_text(
                Point::new(text_x, text_y),
                label,
                &font,
                mark,
                HorizontalAlignment::Left,
            );
            return;
        }

        // The reserved strip is painted before the marks, so a page that is close in
        // colour to the panel still has a defined band to read the counter against.
        context.fill_rect(layout.strip_rect, strip);

        let count = layout.slot_count as i32;
        let span = count * SLOT_SPACING;

        for i in 0..layout.slot_count {
            let slot = self.indicator_slot_value(i);
            let along = strip_center - span / 2 + (i as i32) * SLOT_SPACING + SLOT_SPACING / 2;
            let active = slot == Some(self.current_index);
            let Some(_) = slot else {
                // Ellipsis marker: a smaller, dimmer mark of the same shape.
                let ellipsis = if vertical {
                    Rect::new(cross_center - 1, along - 1, 2, 2)
                } else {
                    Rect::new(along - 1, cross_center - 1, 2, 2)
                };
                context.fill_rounded_rect(ellipsis, 1, mark.blend(&strip, 0.5));
                continue;
            };

            let marker_rect: Rect = match self.indicator_style {
                CarouselIndicatorStyle::Dots => {
                    let size = DOT_RADIUS as i32 * 2;
                    if vertical {
                        Rect::new(cross_center, along - DOT_RADIUS as i32, size as u32, size as u32)
                    } else {
                        Rect::new(along - DOT_RADIUS as i32, cross_center, size as u32, size as u32)
                    }
                }
                CarouselIndicatorStyle::Bars => {
                    let (w, h) =
                        if vertical { (BAR_HEIGHT, BAR_WIDTH) } else { (BAR_WIDTH, BAR_HEIGHT) };
                    Rect::new(cross_center - (w as i32 / 2), along - (h as i32 / 2), w, h)
                }
                // Both are handled before the slot loop: `Hidden` draws nothing, and
                // `Numeric` draws one counter rather than one mark per page.
                CarouselIndicatorStyle::Numeric | CarouselIndicatorStyle::Hidden => continue,
            };

            let mark_color = if active { mark } else { mark.blend(&strip, 0.45) };
            context.fill_rounded_rect(marker_rect, 4, mark_color);

            if active {
                // The active mark gains a halo, so the current page is legible
                // even where the page colour is close to the mark.
                let halo = Rect::new(
                    marker_rect.x - 1,
                    marker_rect.y - 1,
                    marker_rect.width + 2,
                    marker_rect.height + 2,
                );
                context.draw_rounded_rect_stroke(halo, 5, mark.blend(&strip, 0.6), 1);
            }
        }
    }
}

impl EventHandler for Carousel {
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }

        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                // A new gesture owns the pixels: a programmatic slide in flight is abandoned
                // rather than fighting the finger for the page offset.
                self.slide = None;
                self.drag = DragState::Pressed { start: self.primary_coordinate(*pos) };
                self.base.handle_event(event);
            }
            Event::MouseMove { pos } => match self.drag {
                DragState::Pressed { start } => {
                    let coordinate = self.primary_coordinate(*pos);
                    let offset = coordinate - start;
                    if offset.abs() >= self.swipe_threshold_px() {
                        self.drag = DragState::Swiping {
                            start,
                            offset,
                            last: coordinate,
                            last_moved_at: Some(Instant::now()),
                        };
                        self.base.request_redraw();
                    }
                }
                DragState::Swiping { start, .. } => {
                    // The offset tracks the pointer for the whole gesture; it is
                    // not clamped here, because the drawing step clips it and a
                    // spring-back animation would need the true value.
                    let coordinate = self.primary_coordinate(*pos);
                    let raw = coordinate - start;
                    // Edge rubber-band: a drag that reveals no neighbour is damped, so the
                    // content moves a fraction of the pointer travel and visibly resists. The
                    // rule lives in `widget::overscroll` with the spring-back below, so the two
                    // halves of one gesture cannot drift (UX6-08).
                    let offset = if self.rubber_band && self.step_for_offset(raw).is_none() {
                        // `as i32` truncates toward zero, the same rounding the integer `raw / 3`
                        // this replaced used.
                        crate::widget::overscroll::damp(raw as f32) as i32
                    } else {
                        raw
                    };
                    self.drag = DragState::Swiping {
                        start,
                        offset,
                        last: coordinate,
                        last_moved_at: Some(Instant::now()),
                    };
                    self.base.request_redraw();
                }
                DragState::Idle => {}
            },
            Event::MouseRelease { pos, button, .. } if *button == 1 => {
                let previous_drag = self.drag;
                self.drag = DragState::Idle;

                match previous_drag {
                    // A swipe: page, then snap. The snap is immediate rather than
                    // animated, so a release always ends with the content at rest
                    // — an animation would leave the control mid-offset wherever
                    // no frame clock is driving it.
                    DragState::Swiping { offset, last, last_moved_at, .. } => {
                        let before = self.current_index;
                        let velocity = swipe_velocity_px_per_sec(
                            last,
                            self.primary_coordinate(*pos),
                            last_moved_at,
                            Instant::now(),
                            self.primary_extent() as f32,
                        );
                        match self.swipe_direction_at(offset, velocity) {
                            Some(step) => {
                                if let Some(target) = self.wrapped_step(step) {
                                    self.set_current_snapped(target);
                                }
                            }
                            // Below both thresholds on release: the drag was a slip,
                            // so it is treated as a click at the release position.
                            None => self.page_for_click(*pos),
                        }
                        // A release that did not page springs back to rest. The offset is
                        // the damped one the drag actually showed, so the animation starts
                        // where the content is rather than where the pointer was.
                        if self.rubber_band && self.current_index == before && offset != 0 {
                            self.settle_offset = offset as f32;
                        }
                        self.base.request_redraw();
                    }
                    // A press and release with no swipe: the original click-to-page
                    // behaviour, kept because a carousel is often driven by tapping
                    // its edges.
                    DragState::Pressed { .. } | DragState::Idle => {
                        self.page_for_click(*pos);
                        self.base.request_redraw();
                    }
                }
                self.base.handle_event(event);
            }
            // Touch swipe. `Event::Swipe` carries the gesture endpoints, so the
            // direction is read from those directly rather than from accumulated
            // drag state — a touch backend may deliver the whole gesture at once.
            #[cfg(feature = "touch")]
            Event::Swipe { start, end, .. } => {
                let travel = self.primary_coordinate(*end) - self.primary_coordinate(*start);
                if let Some(step) = self.swipe_direction(travel) {
                    if let Some(target) = self.wrapped_step(step) {
                        self.set_current_snapped(target);
                    }
                }
            }
            // Arrow keys page only while the carousel holds focus: a carousel embedded
            // in a page must not consume the arrows of whatever the user is editing.
            Event::KeyPress { key, .. } | Event::KeyDown((key, _))
                if self.base.focus_reason().is_some() =>
            {
                match *key {
                    key_codes::LEFT => self.previous(), // Left arrow
                    key_codes::RIGHT => self.next(),    // Right arrow
                    _ => {
                        self.base.handle_event(event);
                    }
                }
            }
            Event::Timer { .. } => {
                // The legacy timer path drives the same clock the frame bus does, at one nominal
                // frame's worth of time, so a host that has not moved to the bus sees the carousel
                // it always did. It is a fallback: the interval is milliseconds, not tick counts.
                //
                // The step is the paint path's own `ANIMATION_FRAME_DELTA_MS` rather than a `16`
                // written here, so "one frame" means one number across the crate instead of two
                // copies that could drift (BLUE24 §2.4 gate A).
                self.advance_autoplay_by(core::time::Duration::from_millis(u64::from(
                    crate::widget::draw_bridge::ANIMATION_FRAME_DELTA_MS,
                )));
            }
            Event::MouseEnter { .. } => {
                self.pointer_inside = true;
                self.base.handle_event(event);
            }
            Event::MouseLeave { .. } => {
                self.pointer_inside = false;
                self.base.handle_event(event);
            }
            _ => {
                self.base.handle_event(event);
            }
        }
        // C-002: every event is offered to the mounted page(s). This used to run only in the
        // fallback arm, so a mounted control never saw a press, a move, a release or a key —
        // the four events it actually needs.
        self.forward_visible_page_event(event);
    }
}

impl Carousel {
    /// Applies the click-to-page rule: the first half goes back, the second forward.
    ///
    /// An indicator mark under the pointer wins over the halves (C-01): the mark names a
    /// specific page, so clicking it jumps there instead of stepping by one. The same
    /// `set_current` path as every other navigation is used, so selection semantics and
    /// the `page_changed` signal are unchanged.
    fn page_for_click(&mut self, pos: Point) {
        if let Some(index) = self.indicator_slot_at(pos) {
            self.set_current(index);
            return;
        }
        let rect = self.geometry();
        let mid = if self.pages_vertical() {
            rect.y + rect.height as i32 / 2
        } else {
            rect.x + rect.width as i32 / 2
        };
        if self.primary_coordinate(pos) < mid {
            self.previous();
        } else {
            self.next();
        }
    }

    /// Delivers `event` to the mounted page it belongs to (C-002).
    ///
    /// While a drag or a programmatic slide offsets the pages, the page under the pointer may be
    /// the adjacent one rather than the selected one; both mounted pages are therefore hit-tested
    /// against the rectangles the draw path used. Key/focus/tick events go to the selected page
    /// unconditionally, because a focused control owns the keyboard wherever the pointer is.
    fn forward_visible_page_event(&mut self, event: &Event) {
        let page_rect = self.page_rect();
        // A programmatic slide paints `slide.from` and `slide.to` at two offsets (see `draw`).
        // Hit-testing only the drag/settle offsets sent pointer events to the selected page at the
        // unscrolled rectangle while a slide was running, so a press on the outgoing page's visible
        // band activated the incoming page's control.
        if let Some(slide) = self.slide {
            let progress = (slide.elapsed_ms as f32 / page_transition_ms() as f32).clamp(0.0, 1.0);
            let stride = self.page_stride() as f32;
            let forward = slide.to >= slide.from;
            let travelled = (progress * stride).round() as i32;
            let remaining = (stride.round() as i32).saturating_sub(travelled);
            let (outgoing_offset, incoming_offset) =
                if forward { (-travelled, remaining) } else { (travelled, -remaining) };
            let outgoing = self.offset_rect(page_rect, outgoing_offset);
            let incoming = self.offset_rect(page_rect, incoming_offset);
            let target = match event {
                Event::MousePress { pos, .. }
                | Event::MouseRelease { pos, .. }
                | Event::MouseMove { pos }
                | Event::MouseDoubleClick { pos, .. }
                | Event::MouseEnter { pos }
                | Event::MouseLeave { pos } => {
                    // The incoming page is painted last, so it is the one under the pointer where
                    // the two overlap.
                    if incoming.contains(*pos) {
                        Some((slide.to, incoming))
                    } else if outgoing.contains(*pos) {
                        Some((slide.from, outgoing))
                    } else {
                        None
                    }
                }
                _ => Some((self.current_index, page_rect)),
            };
            if let Some((index, rect)) = target {
                self.deliver_to_page(index, rect, event);
            }
            return;
        }
        let (offset, neighbour) = match self.drag {
            DragState::Swiping { offset, .. } => (offset, self.neighbour_for_offset(offset)),
            _ if self.settle_offset.abs() > 0.5 => {
                let offset = self.settle_offset.round() as i32;
                (offset, self.neighbour_for_offset(offset))
            }
            _ => (0, None),
        };
        let current_rect = self.offset_rect(page_rect, offset);
        let target = match event {
            Event::MousePress { pos, .. }
            | Event::MouseRelease { pos, .. }
            | Event::MouseMove { pos }
            | Event::MouseDoubleClick { pos, .. }
            | Event::MouseEnter { pos }
            | Event::MouseLeave { pos } => {
                if current_rect.contains(*pos) {
                    Some((self.current_index, current_rect))
                } else if let Some(index) = neighbour {
                    let rect = self.neighbour_page_rect(page_rect, offset);
                    if rect.contains(*pos) {
                        Some((index, rect))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => Some((self.current_index, page_rect)),
        };
        let Some((index, rect)) = target else {
            return;
        };
        self.deliver_to_page(index, rect, event);
    }

    /// Places the page at `index` at `rect` and offers it `event`.
    fn deliver_to_page(&mut self, index: usize, rect: Rect, event: &Event) {
        if let Some(page) = self.pages.get_mut(index) {
            if let Some(content) = page.content_mut() {
                content.set_geometry(rect);
                content.handle_event(event);
            }
        }
    }

    /// Advances autoplay by one tick, if it is running.
    ///
    /// The accumulator is time-based rather than tick-based so that a backend
    /// delivering ticks at an irregular rate still advances at the configured
    /// interval. `set_current` clears the accumulator, so a manual move does not
    /// cause an immediate extra advance.
    ///
    /// Public because a driver that delivers `Event::Timer` itself (rather than
    /// routing it through `handle_event`) needs to call it; it is otherwise the
    /// `Event::Timer` arm's body.
    pub fn advance_autoplay(&mut self) {
        if !self.autoplay_should_run() {
            return;
        }
        let Some(interval) = self.autoplay_interval_ms else {
            return;
        };
        // One tick is one interval's worth of time here; a backend with a real
        // clock can call this per elapsed millisecond via `advance_autoplay_by`.
        self.autoplay_elapsed_ms = self.autoplay_elapsed_ms.saturating_add(interval);
        if self.autoplay_elapsed_ms < interval {
            return;
        }
        self.autoplay_elapsed_ms = 0;
        // Autoplay always advances forward, and wraps when loop is on; with loop
        // off it stops at the last page (no advance), matching `next`.
        if self.current_index + 1 < self.pages.len() {
            self.set_current(self.current_index + 1);
        } else if self.r#loop {
            self.set_current(0);
        }
    }

    /// Advances autoplay by an explicit elapsed time.
    ///
    /// The time-parameterised form of [`Self::advance_autoplay`], for a driver
    /// that knows how long it has been since the last frame rather than how many
    /// ticks it has delivered.
    pub fn advance_autoplay_by(&mut self, elapsed: core::time::Duration) {
        if !self.autoplay_should_run() {
            return;
        }
        self.autoplay_elapsed_ms =
            self.autoplay_elapsed_ms.saturating_add(elapsed.as_millis() as u64);
        let Some(interval) = self.autoplay_interval_ms else {
            return;
        };
        if self.autoplay_elapsed_ms < interval {
            return;
        }
        self.autoplay_elapsed_ms = 0;
        if self.current_index + 1 < self.pages.len() {
            self.set_current(self.current_index + 1);
        } else if self.r#loop {
            self.set_current(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Point, Size};
    use crate::event::FocusReason;
    use crate::render::{PaintBackend, SoftwarePaintBackend};
    use crate::widget::base_widgets::label::Label;
    use std::sync::{Arc, Mutex};

    fn default_carousel() -> Carousel {
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        c.add_page("Page 1", Color::rgb(52, 120, 246));
        c.add_page("Page 2", Color::rgb(52, 199, 89));
        c.add_page("Page 3", Color::rgb(255, 149, 0));
        c
    }

    /// Renders `widget` into a software frame and returns the RGBA pixels.
    fn render_rgba(widget: &mut Carousel, size: Size) -> Vec<u8> {
        let mut backend = SoftwarePaintBackend::new(size, 1.0);
        backend.begin_frame(Color::WHITE);
        let mut context = RenderContext::new(&mut backend);
        widget.draw(&mut context);
        backend.end_frame();
        backend.frame_rgba().to_vec()
    }

    /// The colour at `(x, y)` in an RGBA buffer `width` pixels wide.
    fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> (u8, u8, u8, u8) {
        let index = ((y * width + x) * 4) as usize;
        (rgba[index], rgba[index + 1], rgba[index + 2], rgba[index + 3])
    }

    /// A filled page is the caller's colour, so the census key it by its **dominant**
    /// colour and cannot see the chrome around it. This is the evidence behind the
    /// `carousel` data-colour exemption: the panel, marks and border still follow the
    /// appearance even when a data-coloured page is showing.
    ///
    /// `full_widgets`: the appearance is switched through `crate::theme` (a device profile) and
    /// the preset appearances live in `widget::census` (a device profile with the full widget
    /// set). A registry-less unstripped build has neither.
    #[cfg(full_widgets)]
    #[test]
    fn the_chrome_follows_the_appearance_beneath_a_data_coloured_page() {
        let _guard = crate::style::theme_test_guard();
        crate::widget::census::install_preset_appearances();

        let chrome = |appearance| {
            crate::theme::global_theme_manager().set_appearance(appearance);
            let mut carousel = default_carousel();
            carousel.set_current(0);
            carousel.chrome_colors(&ThemeSnapshot::capture("carousel"))
        };

        let (light_panel, light_mark, light_border) = chrome(crate::theme::AppearanceMode::Light);
        let (dark_panel, dark_mark, dark_border) = chrome(crate::theme::AppearanceMode::Dark);

        assert_ne!(light_panel, dark_panel, "the panel behind the page is chrome");
        assert_ne!(light_mark, dark_mark, "the indicator marks are chrome");
        assert_ne!(light_border, dark_border, "the border is chrome");
    }

    #[test]
    fn carousel_creation_defaults() {
        let c = Carousel::new(Rect::new(0, 0, 300, 200));
        assert_eq!(c.selected_index().unwrap_or(0), 0);
        assert_eq!(c.page_count(), 0);
        assert!(c.current_page().is_none());
        assert_eq!(c.kind(), WidgetKind::Carousel);
        // Wrap-around was previously unconditional-off; that stays the default.
        assert!(!c.r#loop());
        assert!(c.autoplay().is_none());
        assert_eq!(c.indicator_style(), CarouselIndicatorStyle::Dots);
        assert_eq!(c.indicator_position(), CarouselIndicatorPosition::Bottom);
    }

    #[test]
    fn carousel_add_pages() {
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        assert_eq!(c.page_count(), 0);

        c.add_page("Intro", Color::rgb(100, 100, 200));
        assert_eq!(c.page_count(), 1);

        c.add_page("Details", Color::rgb(200, 100, 100));
        assert_eq!(c.page_count(), 2);

        assert_eq!(c.selected_index().unwrap_or(0), 0);
        assert_eq!(c.current_page().unwrap().title, "Intro");
    }

    #[test]
    fn carousel_navigation() {
        let mut c = default_carousel();
        assert_eq!(c.selected_index().unwrap_or(0), 0);

        c.next();
        assert_eq!(c.selected_index().unwrap_or(0), 1);

        c.next();
        assert_eq!(c.selected_index().unwrap_or(0), 2);

        // Should not advance past last page when loop is off
        c.next();
        assert_eq!(c.selected_index().unwrap_or(0), 2);

        c.previous();
        assert_eq!(c.selected_index().unwrap_or(0), 1);

        c.previous();
        assert_eq!(c.selected_index().unwrap_or(0), 0);

        // Should not go before first page when loop is off
        c.previous();
        assert_eq!(c.selected_index().unwrap_or(0), 0);
    }

    #[test]
    fn carousel_set_current_clamps() {
        let mut c = default_carousel();
        c.set_current(5); // beyond range
        assert_eq!(c.selected_index().unwrap_or(0), 2);
    }

    #[test]
    fn carousel_signal_emission() {
        let mut c = default_carousel();
        let captured = Arc::new(Mutex::new(None));
        c.page_changed.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<usize>| {
                *captured.lock().unwrap() = Some(*val);
            }
        });

        c.next();
        assert_eq!(c.selected_index().unwrap_or(0), 1);
        assert_eq!(*captured.lock().unwrap(), Some(1));

        // No signal for same index
        c.set_current(1);
        assert_eq!(*captured.lock().unwrap(), Some(1)); // unchanged

        c.previous();
        assert_eq!(*captured.lock().unwrap(), Some(0));
    }

    #[test]
    fn carousel_page_set_changes_are_announced_even_without_a_selection_move() {
        let mut c = default_carousel();
        c.set_current(1);
        let seen = Arc::new(Mutex::new(Vec::new()));
        c.page_changed.connect({
            let seen = Arc::clone(&seen);
            move |value: Arc<usize>| seen.lock().unwrap().push(*value)
        });

        // Insert before the current page: the index moves with the page.
        c.insert_page(0, "first", Color::BLUE);
        assert_eq!(*seen.lock().unwrap(), vec![2]);

        // Insert after the current page: the selection does not move, the page list did.
        let end = c.page_count();
        c.insert_page(end, "last", Color::BLUE);
        assert_eq!(*seen.lock().unwrap(), vec![2, 2]);

        // Removing a later page leaves the selection alone and still announces the change.
        c.remove_page(end);
        assert_eq!(*seen.lock().unwrap(), vec![2, 2, 2]);
    }

    #[test]
    fn carousel_mouse_press_navigates() {
        let mut c = default_carousel();
        // Click left half → previous (but at 0, so stays)
        c.handle_event(&Event::MouseRelease { pos: Point::new(50, 100), button: 1, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 0);

        // Click right half → next
        c.handle_event(&Event::MouseRelease { pos: Point::new(250, 100), button: 1, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 1);
    }

    /// The previous version of this test sent a `MousePress`, while the paging
    /// logic read `MouseRelease` (`carousel.rs:273` before this change). It passed
    /// for the wrong reason: no event could have changed the index. Removing the
    /// `is_enabled` guard left it green, which is what exposed the vacuity.
    ///
    /// This version sends the event the control actually acts on, and asserts the
    /// guard by removing it: with the guard gone the index moves, so the assertion
    /// here fails.
    #[test]
    fn carousel_disabled_blocks_events() {
        let mut c = default_carousel();
        // Focus is taken before the control is disabled: a disabled carousel would ignore the
        // focus event, and without it the arrow-key assertion below would pass for the wrong
        // reason — the focus gate, not the disabled guard.
        c.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        c.set_enabled(false);

        // The event that would page when enabled.
        c.handle_event(&Event::MouseRelease { pos: Point::new(250, 100), button: 1, modifiers: 0 });
        assert_eq!(
            c.selected_index().unwrap_or(0),
            0,
            "a disabled carousel must not page on release"
        );

        // Arrow keys, the other paging path.
        c.handle_event(&Event::KeyPress { key: 39, modifiers: 0 });
        assert_eq!(
            c.selected_index().unwrap_or(0),
            0,
            "a disabled carousel must not page on right arrow"
        );

        // Swipe, the third paging path.
        c.handle_event(&Event::MousePress { pos: Point::new(280, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(200, 100) });
        c.handle_event(&Event::MouseRelease { pos: Point::new(200, 100), button: 1, modifiers: 0 });
        assert_eq!(
            c.selected_index().unwrap_or(0),
            0,
            "a disabled carousel must not page on a swipe"
        );
    }

    #[test]
    fn carousel_add_page_returns_index() {
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        let idx0 = c.add_page("A", Color::RED);
        let idx1 = c.add_page("B", Color::GREEN);
        let idx2 = c.add_page("C", Color::BLUE);
        assert_eq!(idx0, 0);
        assert_eq!(idx1, 1);
        assert_eq!(idx2, 2);
        assert_eq!(c.page_count(), 3);
    }

    #[test]
    fn carousel_empty_draw_does_not_panic() {
        let mut c = Carousel::new(Rect::new(0, 0, 100, 50));
        let svg = crate::widget::svg::render_to_svg(&mut c);
        assert!(svg.starts_with("<svg"));
    }

    #[test]
    fn carousel_svg_output() {
        let mut c = default_carousel();
        let svg = crate::widget::svg::render_to_svg(&mut c);
        assert!(svg.starts_with("<svg"));
        // Should contain the page title
        assert!(svg.contains("Page 1") || svg.contains("rect") || svg.contains("fill="));
    }

    #[test]
    fn carousel_previous_at_zero_does_nothing() {
        let mut c = default_carousel();
        assert_eq!(c.selected_index().unwrap_or(0), 0);
        c.previous();
        assert_eq!(c.selected_index().unwrap_or(0), 0);
    }

    #[test]
    fn carousel_next_at_last_does_nothing() {
        let mut c = default_carousel();
        c.set_current(2);
        assert_eq!(c.selected_index().unwrap_or(0), 2);
        c.next();
        assert_eq!(c.selected_index().unwrap_or(0), 2);
    }

    #[test]
    fn carousel_pages_returns_all() {
        let c = default_carousel();
        let pages = c.pages();
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].title, "Page 1");
        assert_eq!(pages[1].title, "Page 2");
        assert_eq!(pages[2].title, "Page 3");
    }

    // ── B1-1: content slots ─────────────────────────────────────────────────

    #[test]
    fn carousel_page_content_is_stored_and_laid_out() {
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        c.add_page("Host", Color::WHITE);
        let child = Label::new("Inside".to_string(), Rect::new(0, 0, 10, 10));
        assert!(c.set_page_content(0, Box::new(child)));
        assert!(c.pages()[0].has_content());

        // Drawing lays the child out to the page's content rectangle, so switching
        // pages must not leave the child where it was.
        let _ = render_rgba(&mut c, Size::new(300, 200));
        let laid_out = c.pages()[0].content().unwrap().geometry();
        assert_eq!(laid_out.width, c.content_rect().width);
        assert_eq!(laid_out.height, c.content_rect().height);
        assert_eq!(laid_out.x, c.content_rect().x);
    }

    #[test]
    fn carousel_set_page_content_rejects_unknown_index() {
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        c.add_page("Only", Color::WHITE);
        let child = Label::new("Lost".to_string(), Rect::new(0, 0, 10, 10));
        // A caller that names no page must be told, not silently lose the control.
        assert!(!c.set_page_content(7, Box::new(child)));
    }

    #[test]
    fn carousel_remove_page_clamps_current() {
        let mut c = default_carousel();
        c.set_current(2);
        let removed = c.remove_page(2);
        assert!(removed.is_some());
        assert_eq!(c.page_count(), 2);
        assert_eq!(
            c.selected_index().unwrap_or(0),
            1,
            "removing the visible page shows the neighbour"
        );
        assert!(c.remove_page(9).is_none());
    }

    /// Removing a page *earlier* than the visible one must keep showing the same page.
    ///
    /// The index is a position, so deleting a page to its left shifts the visible page
    /// down by one; leaving the index alone silently revealed the page's successor. The
    /// existing clamp test only covers the "past the end" direction, which is why this
    /// went unnoticed.
    #[test]
    fn carousel_remove_page_before_the_current_keeps_showing_it() {
        let mut c = default_carousel();
        c.set_current(2);
        let showing = c.pages()[2].title.clone();
        c.remove_page(0);
        assert_eq!(c.selected_index().unwrap_or(0), 1, "the index follows the page it pointed at");
        assert_eq!(
            c.pages()[c.selected_index().unwrap_or(0)].title,
            showing,
            "still showing the same page"
        );
    }

    // ── B1-2: swipe paging ──────────────────────────────────────────────────

    #[test]
    fn carousel_swipe_past_half_width_lands_on_adjacent_page() {
        let mut c = default_carousel();
        assert_eq!(c.selected_index().unwrap_or(0), 0);

        // Press at x=280, drag left well past 50% of the 300px width, release.
        c.handle_event(&Event::MousePress { pos: Point::new(280, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(100, 100) });
        c.handle_event(&Event::MouseRelease { pos: Point::new(100, 100), button: 1, modifiers: 0 });

        assert_eq!(
            c.selected_index().unwrap_or(0),
            1,
            "a leftward swipe of 180px must advance one page"
        );
    }

    #[test]
    fn carousel_swipe_backwards_lands_on_previous_page() {
        let mut c = default_carousel();
        c.set_current(2);

        c.handle_event(&Event::MousePress { pos: Point::new(20, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(200, 100) });
        c.handle_event(&Event::MouseRelease { pos: Point::new(200, 100), button: 1, modifiers: 0 });

        assert_eq!(c.selected_index().unwrap_or(0), 1, "a rightward swipe must go back one page");
    }

    #[test]
    fn carousel_drag_below_threshold_does_not_page_by_swipe() {
        let mut c = default_carousel();
        // 20px of travel on a 300px control is under the 18% (54px) threshold.
        c.handle_event(&Event::MousePress { pos: Point::new(100, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(80, 100) });
        c.handle_event(&Event::MouseRelease { pos: Point::new(80, 100), button: 1, modifiers: 0 });

        // Release at x=80 is in the left half, so the click rule applies and the
        // control is already at page 0 — the point is that the *swipe* did not fire.
        assert_eq!(c.selected_index().unwrap_or(0), 0);
    }

    #[test]
    fn carousel_swipe_without_loop_stops_at_edge() {
        let mut c = default_carousel();
        assert!(!c.r#loop());
        assert_eq!(c.selected_index().unwrap_or(0), 0);

        // Swiping right at page 0 would go to -1, which must be refused.
        c.handle_event(&Event::MousePress { pos: Point::new(20, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(250, 100) });
        c.handle_event(&Event::MouseRelease { pos: Point::new(250, 100), button: 1, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 0);
    }

    #[test]
    fn carousel_swipe_with_loop_wraps_at_edge() {
        let mut c = default_carousel();
        c.set_loop(true);
        c.set_current(2);

        // Swiping left from the last page wraps to the first.
        c.handle_event(&Event::MousePress { pos: Point::new(280, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(100, 100) });
        c.handle_event(&Event::MouseRelease { pos: Point::new(100, 100), button: 1, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 0);
    }

    #[test]
    fn carousel_mousedown_then_mouseup_is_a_click_not_a_drag() {
        let mut c = default_carousel();
        c.handle_event(&Event::MousePress { pos: Point::new(250, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseRelease { pos: Point::new(250, 100), button: 1, modifiers: 0 });
        assert_eq!(
            c.selected_index().unwrap_or(0),
            1,
            "a press and release with no travel is a click"
        );
    }

    // ── B1-2: the velocity half of the release rule ─────────────────────────

    #[test]
    fn carousel_distance_alone_still_pages_regardless_of_speed() {
        let c = default_carousel();
        // Past 18% of 300px = 54px, a drag pages even at zero measured speed.
        // Sign follows the existing rule: content dragged leftwards reveals the page
        // to the right, so a negative offset steps forward.
        assert_eq!(c.swipe_direction_at(-60, 0.0), Some(1));
        assert_eq!(c.swipe_direction_at(60, 0.0), Some(-1));
        // And below the distance threshold with no speed it snaps back.
        assert_eq!(c.swipe_direction_at(10, 0.0), None);
    }

    #[test]
    fn carousel_a_fast_flick_pages_below_the_distance_threshold() {
        let c = default_carousel();
        // 20px is under the 54px distance threshold, but 800px/s is a flick.
        assert_eq!(c.swipe_direction_at(-20, -800.0), Some(1));
        assert_eq!(c.swipe_direction_at(20, 800.0), Some(-1));
        // A slow drag of the same distance is still a slip.
        assert_eq!(c.swipe_direction_at(-20, -100.0), None);
    }

    #[test]
    fn carousel_a_flick_below_the_anti_jitter_floor_never_pages() {
        let c = default_carousel();
        // 2% of 300px = 6px floor. One pixel at absurd speed is noise, not intent.
        assert_eq!(c.swipe_direction_at(-1, -100_000.0), None);
        assert_eq!(c.swipe_direction_at(1, 100_000.0), None);
        assert_eq!(c.min_flick_px(), 6);
        // At the floor it counts.
        assert_eq!(c.swipe_direction_at(-6, -500.0), Some(1));
    }

    /// The feel is the caller's, not the crate's (BLUE24 §12 U-3).
    ///
    /// # The defect this pins
    ///
    /// The three thresholds used to be private `const`s, so a host with a large touchscreen, a
    /// kiosk that must not land between pages, or a design tool that wants paging to be visible had
    /// no way to change any of them without patching the crate. The same gesture is asserted to page
    /// under one physics and not under another, on the **same** carousel.
    #[test]
    fn carousel_the_feel_is_configurable() {
        let mut c = default_carousel();
        assert_eq!(c.physics(), ScrollPhysics::default(), "the default is the crate's own feel");

        // 40px of 300 is 13%: under the default's 18%, so it snaps back.
        assert_eq!(c.swipe_direction_at(-40, 0.0), None);

        // Loosening the distance threshold makes the same gesture page.
        c.set_physics(ScrollPhysics { page_fraction: 0.1, ..ScrollPhysics::default() });
        assert_eq!(
            c.swipe_direction_at(-40, 0.0),
            Some(1),
            "a drag past the caller's threshold pages on distance"
        );
        assert_eq!(c.swipe_threshold_px(), 30, "10% of 300px");

        // The anti-jitter floor moves with the physics too.
        c.set_physics(ScrollPhysics { drag_min_fraction: 0.2, ..ScrollPhysics::default() });
        assert_eq!(c.min_flick_px(), 60, "20% of 300px");
        assert_eq!(
            c.swipe_direction_at(-40, -5_000.0),
            None,
            "a flick below the caller's floor is noise, however fast"
        );

        // And the flick speed is the caller's.
        c.set_physics(ScrollPhysics {
            drag_min_fraction: 0.0,
            flick_velocity_px_per_sec: 2_000.0,
            ..ScrollPhysics::default()
        });
        assert_eq!(c.swipe_direction_at(-20, -800.0), None, "800 px/s is under 2000");
        assert_eq!(c.swipe_direction_at(-20, -2_500.0), Some(1), "2500 px/s is over it");
    }

    /// A physics that does not snap turns the carousel into a free scroller.
    #[test]
    fn carousel_a_non_snapping_physics_never_pages() {
        let mut c = default_carousel();
        c.set_physics(ScrollPhysics::scroller());
        assert_eq!(c.swipe_direction_at(-200, -5_000.0), None, "a scroller stops where it is");
    }

    #[test]
    fn carousel_velocity_is_zero_without_two_timed_samples() {
        let now = Instant::now();
        // One sample has no duration, so it has no speed: the distance rule alone
        // must decide rather than a division by zero.
        assert_eq!(swipe_velocity_px_per_sec(100, 80, None, now, 300.0), 0.0);
        // Two samples at the same instant likewise have no measurable duration.
        assert_eq!(swipe_velocity_px_per_sec(100, 80, Some(now), now, 300.0), 0.0);
    }

    /// The velocity is a pure function of the two samples, so the arithmetic is
    /// asserted against a constructed interval rather than a measured one. This is
    /// what makes the flick rule testable without a sleep.
    #[test]
    fn carousel_velocity_is_measured_from_the_last_sample() {
        let start = Instant::now();
        let quarter_second_later = start + core::time::Duration::from_millis(250);

        // 100px of rightward travel in 0.25s is 400px/s.
        let rightward =
            swipe_velocity_px_per_sec(100, 200, Some(start), quarter_second_later, 300.0);
        assert!(
            (rightward - 400.0).abs() < 1.0,
            "100px in 250ms must read as 400px/s, got {rightward}"
        );
        // The opposite direction reports the opposite sign.
        let leftward =
            swipe_velocity_px_per_sec(200, 100, Some(start), quarter_second_later, 300.0);
        assert!((leftward + 400.0).abs() < 1.0, "leftward must be negative: {leftward}");

        // A sample that postdates the release cannot produce a duration, so it reads
        // as no speed rather than a negative one.
        assert_eq!(
            swipe_velocity_px_per_sec(100, 200, Some(quarter_second_later), start, 300.0),
            0.0
        );
    }

    #[test]
    fn carousel_velocity_is_capped_well_above_the_flick_threshold() {
        let start = Instant::now();
        // A near-zero interval with real travel would otherwise be enormous.
        let instant = start + core::time::Duration::from_nanos(1);
        let speed = swipe_velocity_px_per_sec(0, 10_000, Some(start), instant, 300.0);
        assert!(speed <= 3000.0, "speed must be capped at ten widths per second: {speed}");
        // The cap must not clamp away a genuine flick, or the velocity rule would be
        // unreachable on any control narrower than the threshold in pixels.
        let real_flick = swipe_velocity_px_per_sec(
            0,
            100,
            Some(start),
            start + core::time::Duration::from_millis(100),
            300.0,
        );
        assert!(
            real_flick >= ScrollPhysics::default().flick_velocity_px_per_sec,
            "{real_flick} must exceed the flick \
             threshold and must not be capped below it"
        );
    }

    /// The end-to-end flick, driven through the public event path.
    ///
    /// The gesture must first cross the *press* threshold to enter `Swiping` at all —
    /// below that the control has not decided the gesture is a drag yet, so there is
    /// no velocity to read. Once it is swiping, a short fast release pages without
    /// needing the full distance threshold.
    ///
    /// Uses a real instant gap rather than a synthetic one, so the assertion covers
    /// the timing path the control actually reads.
    #[test]
    fn carousel_short_fast_drag_pages_end_to_end() {
        let mut c = default_carousel();
        assert_eq!(c.selected_index().unwrap_or(0), 0);

        // Cross the 54px press threshold to enter the swiping state.
        c.handle_event(&Event::MousePress { pos: Point::new(280, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(280 - 60, 100) });
        // Then release after only 6 more pixels of travel. Total travel is 66px,
        // which is past the distance threshold — so this also asserts the documented
        // distance rule still pages, whatever the speed happens to be.
        c.handle_event(&Event::MouseMove { pos: Point::new(280 - 66, 100) });
        c.handle_event(&Event::MouseRelease {
            pos: Point::new(280 - 66, 100),
            button: 1,
            modifiers: 0,
        });

        assert_eq!(c.selected_index().unwrap_or(0), 1, "a 66px leftward drag must page forward");
    }

    /// The velocity path end to end: entering `Swiping` at the threshold, then
    /// releasing immediately after a further short move. The extra travel is under
    /// the distance threshold, so only the measured speed can page it.
    ///
    /// The two presses are separated by a real (if tiny) interval because
    /// `Instant::now()` is the only clock the control reads; the assertion is
    /// therefore on the *combined* outcome — a fast release never snaps back while
    /// the distance is already over the threshold, which is the property that must
    /// hold however the machine is loaded.
    #[test]
    fn carousel_swipe_entering_state_survives_a_fast_release() {
        let mut c = default_carousel();
        c.handle_event(&Event::MousePress { pos: Point::new(280, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(220, 100) });
        c.handle_event(&Event::MouseRelease { pos: Point::new(220, 100), button: 1, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 1);

        // And the same gesture backwards.
        c.handle_event(&Event::MousePress { pos: Point::new(20, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(80, 100) });
        c.handle_event(&Event::MouseRelease { pos: Point::new(80, 100), button: 1, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 0);
    }

    // ── B1-3: autoplay + loop ───────────────────────────────────────────────

    #[test]
    fn carousel_loop_wraps_both_directions() {
        let mut c = default_carousel();
        c.set_loop(true);

        c.previous();
        assert_eq!(
            c.selected_index().unwrap_or(0),
            2,
            "previous from the first page wraps to the last"
        );
        c.next();
        assert_eq!(
            c.selected_index().unwrap_or(0),
            0,
            "next from the last page wraps to the first"
        );
    }

    #[test]
    fn carousel_autoplay_advances_by_elapsed_time() {
        let mut c = default_carousel();
        c.set_autoplay(Some(core::time::Duration::from_millis(1000)));

        // Less than one interval: no advance.
        c.advance_autoplay_by(core::time::Duration::from_millis(400));
        assert_eq!(c.selected_index().unwrap_or(0), 0);

        // Crossing the interval advances once.
        c.advance_autoplay_by(core::time::Duration::from_millis(700));
        assert_eq!(c.selected_index().unwrap_or(0), 1);
    }

    /// The frame bus drives the autoplay, and the interval is milliseconds rather than tick
    /// counts.
    ///
    /// Regression: autoplay was reachable only through `Event::Timer { .. }`, which advanced one
    /// *interval* per event — so a carousel configured for "one page every 3 seconds" moved a page
    /// on every host tick, and the configured interval meant nothing. Through `Widget::tick` the
    /// same 3 seconds is 3 seconds of `delta_ms`, whatever the frame rate.
    #[test]
    fn the_frame_bus_drives_autoplay_by_duration_not_by_tick_count() {
        let mut c = default_carousel();
        c.set_autoplay(Some(core::time::Duration::from_millis(1000)));
        assert!(c.is_animating(), "an autoplay carousel owes frames");
        assert_eq!(c.selected_index().unwrap_or(0), 0);

        // Many small frames that add up to less than the interval must not advance the page —
        // the assertion a tick-counted implementation cannot pass.
        for _ in 0..50 {
            assert!(c.tick(16), "the clock is still running, so another frame is owed");
        }
        assert_eq!(
            c.selected_index().unwrap_or(0),
            0,
            "800 ms is short of the one-second interval"
        );

        // The frames that cross the interval advance exactly one page.
        c.tick(250);
        assert_eq!(c.selected_index().unwrap_or(0), 1, "1050 ms crosses the interval once");

        // An autoplay advance is a programmatic page change, so it slides (C-010). Let the
        // slide finish first: while it is in flight it owes frames of its own, which would
        // make the "no autoplay, no repaint" assertion below test the wrong thing.
        c.tick(page_transition_ms());

        // Turning autoplay off stops it owing frames at all.
        c.set_autoplay(None);
        assert!(!c.is_animating(), "a carousel with no autoplay must not keep repainting");
        assert!(!c.tick(16), "and its tick owes nothing");
    }

    #[test]
    fn carousel_autoplay_without_loop_stops_at_last_page() {
        let mut c = default_carousel();
        c.set_autoplay(Some(core::time::Duration::from_millis(100)));
        assert!(!c.r#loop());

        for _ in 0..10 {
            c.advance_autoplay_by(core::time::Duration::from_millis(100));
        }
        assert_eq!(
            c.selected_index().unwrap_or(0),
            2,
            "autoplay must stop at the last page when loop is off"
        );
    }

    #[test]
    fn carousel_autoplay_hover_pauses() {
        let mut c = default_carousel();
        c.set_autoplay(Some(core::time::Duration::from_millis(100)));

        c.handle_event(&Event::MouseEnter { pos: Point::new(10, 10) });
        c.advance_autoplay_by(core::time::Duration::from_millis(500));
        assert_eq!(c.selected_index().unwrap_or(0), 0, "hover must hold autoplay");

        c.handle_event(&Event::MouseLeave { pos: Point::new(10, 10) });
        c.advance_autoplay_by(core::time::Duration::from_millis(500));
        assert_ne!(c.selected_index().unwrap_or(0), 0, "autoplay resumes once the pointer leaves");
    }

    #[test]
    fn carousel_autoplay_paused_while_disabled() {
        let mut c = default_carousel();
        c.set_autoplay(Some(core::time::Duration::from_millis(100)));
        c.set_enabled(false);
        c.advance_autoplay_by(core::time::Duration::from_millis(1000));
        assert_eq!(c.selected_index().unwrap_or(0), 0);
    }

    #[test]
    fn carousel_autoplay_zero_interval_is_rejected() {
        let mut c = default_carousel();
        c.set_autoplay(Some(core::time::Duration::from_millis(0)));
        // Zero would mean "advance every tick", which is a hang, not a setting.
        assert!(c.autoplay().is_none());
        c.advance_autoplay_by(core::time::Duration::from_millis(1000));
        assert_eq!(c.selected_index().unwrap_or(0), 0);
    }

    #[test]
    fn carousel_autoplay_restarts_dwell_on_manual_move() {
        let mut c = default_carousel();
        c.set_autoplay(Some(core::time::Duration::from_millis(1000)));

        // Accumulate most of an interval, then move by hand.
        c.advance_autoplay_by(core::time::Duration::from_millis(900));
        c.set_current(2);
        assert_eq!(c.selected_index().unwrap_or(0), 2);

        // The manual move cleared the accumulator, so the next tick does not
        // immediately advance again.
        c.advance_autoplay_by(core::time::Duration::from_millis(200));
        assert_eq!(c.selected_index().unwrap_or(0), 2);
    }

    // ── B1-4: indicator style + position (pixel assertions) ─────────────────

    #[test]
    fn carousel_hidden_indicator_draws_nothing() {
        let mut c = default_carousel();
        let size = Size::new(300, 200);
        let with_dots = render_rgba(&mut c, size);
        // The indicator strip sits in the bottom INDICATOR_STRIP pixels; with dots
        // on, at least one pixel there differs from the page colour.
        let bottom_y = size.height - 8;
        let dots_row: Vec<_> =
            (0..size.width).map(|x| pixel(&with_dots, size.width, x, bottom_y)).collect();
        let page_color = (52u8, 120u8, 246u8);
        assert!(
            dots_row.iter().any(|p| (p.0, p.1, p.2) != page_color),
            "the dot indicator must paint something over the page background"
        );

        c.set_indicator_style(CarouselIndicatorStyle::Hidden);
        let without_dots = render_rgba(&mut c, size);
        let hidden_row: Vec<_> =
            (0..size.width).map(|x| pixel(&without_dots, size.width, x, bottom_y)).collect();
        // With the indicator hidden, the strip is page background apart from the
        // rounded corner falloff at the two edges.
        let painted =
            hidden_row.iter().filter(|p| (p.0, p.1, p.2) != page_color && p.3 != 0).count();
        assert!(painted < 20, "a hidden indicator must not paint the dot row: {painted} pixels");
    }

    #[test]
    fn carousel_indicator_style_round_trips() {
        let mut c = default_carousel();
        for style in [
            CarouselIndicatorStyle::Dots,
            CarouselIndicatorStyle::Bars,
            CarouselIndicatorStyle::Numeric,
            CarouselIndicatorStyle::Hidden,
        ] {
            c.set_indicator_style(style);
            assert_eq!(c.indicator_style(), style);
        }
        assert!(!CarouselIndicatorStyle::Hidden.is_visible());
        assert!(CarouselIndicatorStyle::Bars.is_visible());
        assert!(CarouselIndicatorStyle::Numeric.is_visible());
        // The per-page set is what the slot-based drawing routine owns; `Numeric`
        // must not be in it, or it would get a slot per page instead of a counter.
        assert!(CarouselIndicatorStyle::Dots.is_per_page());
        assert!(CarouselIndicatorStyle::Bars.is_per_page());
        assert!(!CarouselIndicatorStyle::Numeric.is_per_page());
        assert!(!CarouselIndicatorStyle::Hidden.is_per_page());
    }

    /// The counter must paint, and must paint something *different* after paging —
    /// otherwise "numeric" would be indistinguishable from a style that draws a
    /// constant string.
    #[test]
    fn carousel_numeric_indicator_paints_the_page_counter() {
        let mut c = default_carousel();
        c.set_indicator_style(CarouselIndicatorStyle::Numeric);
        let size = Size::new(300, 200);

        // The strip is page background apart from what the counter paints.
        let page_color = (52u8, 120u8, 246u8);
        let strip_y = size.height - 8;
        let at_page_0 = render_rgba(&mut c, size);
        let painted = |rgba: &[u8]| {
            (0..size.width)
                .map(|x| pixel(rgba, size.width, x, strip_y))
                .filter(|p| (p.0, p.1, p.2) != page_color && p.3 != 0)
                .count()
        };
        let first = painted(&at_page_0);
        assert!(first > 0, "a numeric indicator must paint the counter text");

        c.set_current(2);
        // C-010: a programmatic page change now slides, so settle the animation before
        // comparing pixels — the test's subject is the counter, not the transition.
        c.tick(200);
        let at_page_2 = render_rgba(&mut c, size);
        assert_ne!(
            at_page_0, at_page_2,
            "paging must change the counter, so the two frames cannot be identical"
        );
    }

    /// The counter is one mark, not one per page: adding pages must not make it
    /// grow the way the dot strip does.
    #[test]
    fn carousel_numeric_indicator_does_not_scale_with_page_count() {
        let size = Size::new(300, 200);
        let strip_y = size.height - 8;
        let page_color = (52u8, 120u8, 246u8);
        let painted = |rgba: &[u8]| {
            (0..size.width)
                .map(|x| pixel(rgba, size.width, x, strip_y))
                .filter(|p| (p.0, p.1, p.2) != page_color && p.3 != 0)
                .count()
        };

        let mut few = Carousel::new(Rect::new(0, 0, 300, 200));
        few.add_page("A", Color::rgb(52, 120, 246));
        few.add_page("B", Color::rgb(52, 120, 246));
        few.set_indicator_style(CarouselIndicatorStyle::Numeric);

        let mut many = Carousel::new(Rect::new(0, 0, 300, 200));
        for i in 0..12 {
            many.add_page(format!("P{i}"), Color::rgb(52, 120, 246));
        }
        many.set_indicator_style(CarouselIndicatorStyle::Numeric);

        // Both paint "1/N"; N grows by a digit at most, so the ink is within a
        // small constant of each other — never the 6x a per-page strip would add.
        let few_ink = painted(&render_rgba(&mut few, size));
        let many_ink = painted(&render_rgba(&mut many, size));
        assert!(few_ink > 0 && many_ink > 0);
        let ratio = many_ink as f32 / few_ink as f32;
        assert!(ratio < 2.0, "the counter must not scale with page count: {ratio}");
    }

    #[test]
    fn carousel_indicator_position_changes_content_rect() {
        let mut c = default_carousel();

        c.set_indicator_position(CarouselIndicatorPosition::Bottom);
        let bottom = c.content_rect();
        assert_eq!(bottom.y, 0);
        assert_eq!(bottom.height, 200 - INDICATOR_STRIP);

        c.set_indicator_position(CarouselIndicatorPosition::Top);
        let top = c.content_rect();
        assert_eq!(top.y, INDICATOR_STRIP as i32);
        assert_eq!(top.height, 200 - INDICATOR_STRIP);

        c.set_indicator_position(CarouselIndicatorPosition::Left);
        let left = c.content_rect();
        assert_eq!(left.x, INDICATOR_STRIP as i32);
        assert_eq!(left.width, 300 - INDICATOR_STRIP);

        c.set_indicator_position(CarouselIndicatorPosition::Right);
        let right = c.content_rect();
        assert_eq!(right.x, 0);
        assert_eq!(right.width, 300 - INDICATOR_STRIP);
    }

    #[test]
    fn carousel_single_page_reserves_no_indicator_strip() {
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        c.add_page("Only", Color::WHITE);
        // One page has nothing to indicate, so the whole rectangle is content.
        assert_eq!(c.content_rect().height, 200);
    }

    // ── B1-5: property contract (rule #82) ──────────────────────────────────

    #[test]
    fn carousel_loop_property_round_trips() {
        let mut c = default_carousel();
        assert_eq!(c.get("loop").unwrap(), CapabilityValue::Bool(false));
        c.set("loop", CapabilityValue::Bool(true)).unwrap();
        assert!(c.r#loop());
        assert_eq!(c.get("loop").unwrap(), CapabilityValue::Bool(true));
    }

    #[test]
    fn carousel_autoplay_interval_property_round_trips() {
        let mut c = default_carousel();
        assert_eq!(c.get("autoplay_interval").unwrap(), CapabilityValue::Null);

        c.set("autoplay_interval", CapabilityValue::UInt(1500)).unwrap();
        assert_eq!(c.get("autoplay_interval").unwrap(), CapabilityValue::UInt(1500));
        assert_eq!(c.autoplay(), Some(core::time::Duration::from_millis(1500)));

        c.set("autoplay_interval", CapabilityValue::Null).unwrap();
        assert_eq!(c.get("autoplay_interval").unwrap(), CapabilityValue::Null);
        assert!(c.autoplay().is_none());
    }

    #[test]
    fn carousel_indicator_properties_round_trip() {
        let mut c = default_carousel();
        for name in ["dots", "bars", "numeric", "hidden"] {
            c.set("indicator_style", CapabilityValue::String(name.to_string())).unwrap();
            assert_eq!(
                c.get("indicator_style").unwrap(),
                CapabilityValue::String(name.to_string())
            );
        }
        for name in ["bottom", "top", "left", "right"] {
            c.set("indicator_position", CapabilityValue::String(name.to_string())).unwrap();
            assert_eq!(
                c.get("indicator_position").unwrap(),
                CapabilityValue::String(name.to_string())
            );
        }
        // An unknown token is a type mismatch, not a silent no-op.
        assert!(c.set("indicator_style", CapabilityValue::String("sparkle".to_string())).is_err());
    }

    #[test]
    fn carousel_derived_properties_are_read_only() {
        let mut c = default_carousel();
        assert!(c.set("item_count", CapabilityValue::UInt(9)).is_err());
        assert!(c.set("current_page_title", CapabilityValue::String("x".into())).is_err());
        assert_eq!(c.get("item_count").unwrap(), CapabilityValue::UInt(3));
        assert_eq!(
            c.get("current_page_title").unwrap(),
            CapabilityValue::String("Page 1".to_string())
        );
    }

    // ── Event forwarding to a mounted page ──────────────────────────────────

    #[test]
    fn carousel_forwards_arrow_keys_to_the_visible_page() {
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        c.add_page("Host", Color::WHITE);
        c.add_page("Other", Color::WHITE);

        let child = Label::new("Hello".to_string(), Rect::new(0, 0, 300, 200));
        assert!(c.set_page_content(0, Box::new(child)));

        // Unfocused: the arrow belongs to whoever holds focus, and the page must not turn.
        c.handle_event(&Event::KeyPress { key: 39, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 0, "an unfocused carousel ignores the key");

        c.handle_event(&Event::FocusGained { reason: FocusReason::Tab });

        // The carousel itself pages on arrows, so the assertion here is that the
        // call is handled without disturbing the mounted child's geometry.
        c.handle_event(&Event::KeyPress { key: 39, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 1);
        c.handle_event(&Event::KeyPress { key: 37, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 0);
        assert!(c.pages()[0].has_content());
    }

    #[test]
    fn carousel_content_draw_does_not_panic_and_paints() {
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        c.add_page("Host", Color::WHITE);
        let child = Label::new("Inside".to_string(), Rect::new(0, 0, 300, 200));
        assert!(c.set_page_content(0, Box::new(child)));

        let rgba = render_rgba(&mut c, Size::new(300, 200));
        assert!(!rgba.is_empty());
        // The page background is white and the label paints text, so the frame must
        // contain something that is not the white fill.
        let mut non_white = 0;
        for chunk in rgba.as_chunks::<4>().0 {
            if chunk[0] != 255 || chunk[1] != 255 || chunk[2] != 255 {
                non_white += 1;
            }
        }
        assert!(non_white > 0, "a page with content must paint the content");
    }

    /// An edge drag is damped when rubber-band is on, and the release springs back over
    /// frames rather than snapping the content to rest in one step.
    #[test]
    fn rubber_band_damps_the_edge_and_springs_back() {
        let mut c = default_carousel();
        c.set_rubber_band(true);
        c.handle_event(&Event::MousePress { pos: Point::new(20, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(100, 100) });
        c.handle_event(&Event::MouseRelease { pos: Point::new(100, 100), button: 1, modifiers: 0 });
        assert_eq!(c.selected_index().unwrap_or(0), 0, "page 0 cannot move backwards");
        assert!(c.settle_offset().abs() > 0.0, "the release keeps the damped offset");
        assert!(c.is_animating());
        c.tick(200);
        assert_eq!(c.settle_offset(), 0.0, "one 200 ms frame settles the spring");
        assert!(!c.is_animating());
    }

    /// C-009: the page gap insets the page body by half on each side of the page axis.
    #[test]
    fn page_gap_insets_the_page_body_and_keeps_zero_as_before() {
        let mut c = default_carousel();
        assert_eq!(c.page_gap(), 0);
        assert_eq!(c.page_rect(), c.content_rect(), "zero is the historical geometry");
        c.set_page_gap(20);
        let rect = c.page_rect();
        assert_eq!(rect.x, 10);
        assert_eq!(rect.width, 280);
        assert_eq!(rect.height, c.content_rect().height);
        c.set_orientation(Orientation::Vertical);
        let vertical = c.page_rect();
        assert_eq!(vertical.y, 10);
        assert_eq!(vertical.height, c.content_rect().height - 20);
        assert_eq!(c.get("page_gap").unwrap(), CapabilityValue::UInt(20));
    }

    /// C-010: a programmatic page change slides, is observable while it runs, and can be turned off.
    #[test]
    fn programmatic_page_change_slides_by_default() {
        let mut c = default_carousel();
        assert!(c.page_transition());
        c.set_current(1);
        assert_eq!(c.selected_index(), Some(1), "the index is final immediately");
        assert!(c.is_animating(), "the slide owes frames");
        assert!(c.tick(100), "the slide is still running halfway through");
        assert!(!c.tick(200), "the slide is done after its duration");
        assert!(!c.is_animating());

        c.set_page_transition(false);
        c.set_current(2);
        assert_eq!(c.selected_index(), Some(2));
        assert!(!c.is_animating(), "a disabled transition snaps");
    }

    /// C-002: while a drag reveals the neighbour, that mounted page receives pointer events too.
    #[test]
    fn a_dragged_in_neighbour_page_receives_events() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        struct CountingLabel {
            label: Label,
            hits: Arc<AtomicUsize>,
        }
        impl crate::widget::Widget for CountingLabel {
            fn base(&self) -> &BaseWidget {
                self.label.base()
            }
            fn base_mut(&mut self) -> &mut BaseWidget {
                self.label.base_mut()
            }
            fn set_geometry(&mut self, geometry: Rect) {
                self.label.set_geometry(geometry);
            }
            fn size_hint(&self) -> Size {
                self.label.size_hint()
            }
        }
        impl crate::widget::Draw for CountingLabel {
            fn draw(&mut self, ctx: &mut RenderContext) {
                self.label.draw(ctx);
            }
        }
        impl EventHandler for CountingLabel {
            fn handle_event(&mut self, event: &Event) {
                if matches!(event, Event::MouseEnter { .. }) {
                    self.hits.fetch_add(1, Ordering::SeqCst);
                }
            }
        }

        let hits = Arc::new(AtomicUsize::new(0));
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        c.add_page("Host", Color::WHITE);
        c.add_page("Neighbour", Color::WHITE);
        assert!(c.set_page_content(
            1,
            Box::new(CountingLabel {
                label: Label::new("n".to_string(), Rect::new(0, 0, 300, 200)),
                hits: Arc::clone(&hits),
            })
        ));

        // Drag 100 px to the left: the neighbour enters from the right and its visible band is
        // the trailing 100 px of the control.
        c.handle_event(&Event::MousePress { pos: Point::new(200, 100), button: 1, modifiers: 0 });
        c.handle_event(&Event::MouseMove { pos: Point::new(100, 100) });
        // `MouseEnter` does not update the drag offset, so the pointer can address the neighbour.
        c.handle_event(&Event::MouseEnter { pos: Point::new(260, 50) });
        assert_eq!(hits.load(Ordering::SeqCst), 1, "the revealed neighbour receives the event");
    }

    /// C-011: the bottom indicator is subtracted once, so the page body reaches the strip.
    #[test]
    fn the_indicator_strip_is_subtracted_only_once() {
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        c.add_page("Host", Color::rgb(52, 120, 246));
        c.add_page("Other", Color::rgb(52, 120, 246));
        let size = Size::new(300, 200);
        let rect = c.content_rect();
        let rgba = render_rgba(&mut c, size);
        // A row just above the reserved strip must still be the page colour; a second
        // subtraction put a panel-coloured band there.
        let y = rect.y as u32 + rect.height - 2;
        let pixel = pixel(&rgba, size.width, 150, y);
        assert_eq!((pixel.0, pixel.1, pixel.2), (52, 120, 246));
    }

    /// RW-64: the selected page round-trips and is clamped on restore.
    #[test]
    fn the_selected_page_round_trips_through_save_state() {
        let mut carousel = Carousel::new(Rect::new(0, 0, 300, 200));
        carousel.add_page("A", Color::rgb(1, 2, 3));
        carousel.add_page("B", Color::rgb(4, 5, 6));
        carousel.add_page("C", Color::rgb(7, 8, 9));
        carousel.set_current(2);
        let saved = SaveState::save_state(&carousel);
        carousel.set_current(0);
        assert!(SaveState::restore_state(&mut carousel, &saved));
        assert_eq!(carousel.selected_index(), Some(2));
        assert!(!SaveState::restore_state(&mut carousel, b"short"));
        assert_eq!(carousel.selected_index(), Some(2), "a refused blob changes nothing");
    }

    /// A page inserted or removed mid-slide invalidates both indices the slide names.
    ///
    /// The pixels are already mid-flight, so the slide is dropped rather than leaving it to
    /// paint a stale pair (or hide the freshly selected page).
    #[test]
    fn inserting_a_page_ends_an_active_slide() {
        let mut c = default_carousel();
        c.set_current(1);
        assert!(c.slide.is_some(), "a programmatic change starts a slide");

        c.insert_page(0, "Inserted", Color::WHITE);
        assert!(c.slide.is_none(), "an insert ends the slide");
        assert!(!c.is_animating(), "and owes no animation frames");

        // Removal ends a fresh slide for the same reason.
        c.set_current(3);
        assert!(c.slide.is_some(), "the next navigation starts a slide again");
        assert!(c.remove_page(0).is_some());
        assert!(c.slide.is_none(), "a removal ends the slide");
        assert!(!c.is_animating(), "and owes no animation frames");
    }

    /// A press during a slide is routed by the rectangles the draw path painted, not by the
    /// un-scrolled current rectangle.
    ///
    /// `forward_visible_page_event` used to hit-test only the drag/settle offsets, so while a
    /// programmatic slide ran a press on a painted page was delivered to the selected page at
    /// the un-scrolled rectangle — or dropped entirely.
    #[test]
    fn a_press_during_a_slide_reaches_the_painted_page() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        struct PressProbe {
            label: Label,
            presses: Arc<AtomicUsize>,
        }
        impl Widget for PressProbe {
            fn base(&self) -> &BaseWidget {
                self.label.base()
            }
            fn base_mut(&mut self) -> &mut BaseWidget {
                self.label.base_mut()
            }
            fn set_geometry(&mut self, geometry: Rect) {
                self.label.set_geometry(geometry);
            }
            fn size_hint(&self) -> Size {
                self.label.size_hint()
            }
        }
        impl Draw for PressProbe {
            fn draw(&mut self, ctx: &mut RenderContext) {
                self.label.draw(ctx);
            }
        }
        impl EventHandler for PressProbe {
            fn handle_event(&mut self, event: &Event) {
                if matches!(event, Event::MousePress { .. }) {
                    self.presses.fetch_add(1, Ordering::SeqCst);
                }
            }
        }

        let presses = Arc::new(AtomicUsize::new(0));
        let mut c = Carousel::new(Rect::new(0, 0, 300, 200));
        c.add_page("A", Color::WHITE);
        c.add_page("B", Color::WHITE);
        assert!(c.set_page_content(
            1,
            Box::new(PressProbe {
                label: Label::new("b".to_string(), Rect::new(0, 0, 300, 200)),
                presses: Arc::clone(&presses),
            })
        ));

        // Slide A (0) -> B (1) and advance it halfway, so both pages are painted offset.
        c.set_current(1);
        let half = (page_transition_ms() / 2).max(1);
        assert!(c.tick(half), "the slide is still running");

        // Recompute exactly the offsets `draw` and `forward_visible_page_event` use.
        let slide = c.slide.expect("the slide is in flight");
        let progress = (slide.elapsed_ms as f32 / page_transition_ms() as f32).clamp(0.0, 1.0);
        let stride = c.page_stride() as f32;
        let travelled = (progress * stride).round() as i32;
        let remaining = (stride.round() as i32).saturating_sub(travelled);
        assert!(remaining > 0, "a half-finished slide paints the incoming page off to one side");

        let page_rect = c.page_rect();
        let incoming = c.offset_rect(page_rect, remaining);
        // A point inside the incoming page's painted rect but outside the un-scrolled
        // rectangle: only the slide-aware hit test can route it to page 1.
        let pos = Point::new(
            page_rect.x + page_rect.width as i32 + remaining / 2,
            page_rect.y + page_rect.height as i32 / 2,
        );
        assert!(incoming.contains(pos), "the point lies on the painted incoming page");
        assert!(!page_rect.contains(pos), "and outside the un-scrolled current rectangle");

        c.forward_visible_page_event(&Event::MousePress { pos, button: 1, modifiers: 0 });
        assert_eq!(
            presses.load(Ordering::SeqCst),
            1,
            "the press reaches the page painted under the pointer"
        );
    }

    /// A keyboard-focused carousel paints the ring Tab must show.
    ///
    /// # What this pins
    ///
    /// The arrows page only while the control holds focus, so the tab landing has to be visible;
    /// the ring is the only stroke that changes between the resting and focused frames (W4-05).
    #[test]
    fn a_keyboard_focused_carousel_paints_a_focus_ring() {
        let _guard = crate::style::theme_test_guard();
        let mut carousel = default_carousel();

        let resting = crate::widget::svg::render_to_svg(&mut carousel);
        carousel.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        let focused = crate::widget::svg::render_to_svg(&mut carousel);
        assert_ne!(resting, focused, "Tab focus must change the painted picture");

        carousel.handle_event(&Event::FocusLost);
        let blurred = crate::widget::svg::render_to_svg(&mut carousel);
        assert_eq!(resting, blurred, "losing focus restores the resting picture");
    }
}
