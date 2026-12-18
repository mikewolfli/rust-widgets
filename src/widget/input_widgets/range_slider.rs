// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! RangeSlider widget — a dual-handle slider for selecting a numeric range.
//!
//! The RangeSlider widget provides two draggable handles on a horizontal or
//! vertical track, allowing the user to select a lower and upper bound value
//! within a configurable range. The region between the handles is visually
//! highlighted.

use crate::core::{Color, HorizontalAlignment, Point, Rect};
use crate::event::key_codes;
use crate::event::{Event, EventHandler, WheelScroll};
use crate::render::RenderContext;
use crate::signal::Signal1;
use crate::widget::capability::coercion::{
    expect_bool, expect_f64, expect_text_direction, text_direction_to_str,
};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::numeric::ordered_clamp_f64;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};

/// Orientation of the RangeSlider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RangeSliderOrientation {
    /// Horizontal slider (left-to-right).
    #[default]
    Horizontal,
    /// Vertical slider (bottom-to-top).
    Vertical,
}

/// A dual-handle range slider for selecting a min-max value range.
///
/// The slider has two draggable handles: a lower handle and an upper handle.
/// The lower handle cannot exceed the upper handle, and the range between them
/// respects a configurable minimum range constraint.
pub struct RangeSlider {
    base: BaseWidget,
    min_value: f64,
    max_value: f64,
    lower_value: f64,
    upper_value: f64,
    step: f64,
    orientation: RangeSliderOrientation,
    min_range: f64,
    /// The writing direction the horizontal value axis runs in.
    ///
    /// A range selector's two handles sit on a line, and "the lower value is nearer the start" is a
    /// statement about the *reading* order of that line. In an Arabic or Hebrew interface the line
    /// begins at the right, so the lower handle belongs on the right and dragging toward it means
    /// dragging right — otherwise the handles move the opposite way from the numbers they show.
    ///
    /// The vertical axis is not affected: the block axis runs top-to-bottom in every direction.
    /// Defaults to left-to-right, so a selector that never asks behaves exactly as it did.
    direction: crate::core::TextDirection,
    /// Emitted when the range (lower, upper) changes.
    pub range_changed: Signal1<(f64, f64)>,
    /// Emitted with the active handle's value when a pointer gesture starts.
    ///
    /// The single-thumb slider pairs `slider_pressed` with `slider_released` so a consumer can
    /// defer continuous work until the gesture ends. This control had only `range_changed`, so a
    /// dual-handle drag had no start or end edge to listen for.
    pub slider_pressed: Signal1<f64>,
    /// Emitted with the active handle's value when the pointer gesture that pressed it ends.
    pub slider_released: Signal1<f64>,
    /// Which handle is currently being dragged: None, Some(true) for lower, Some(false) for upper.
    dragging: Option<bool>,
    /// Whether the control owns keyboard focus, which is what a focus ring means.
    focused: bool,
    /// The handle keyboard input acts on. Defaults to the lower handle.
    active_handle: bool,
    /// Whether a Tab press already moved the keyboard target once.
    ///
    /// The first Tab moves between the two handles; the next one lets focus leave the
    /// control through the existing tab-order navigation, so the handles cannot trap it
    /// (I-111).
    tab_cycle_complete: bool,
    /// Spacing of the track's tick marks, or `None` for no ticks (I-108).
    tick_interval: Option<f64>,
    /// Whether numeric labels are painted beside the ticks (I-108).
    tick_labels: bool,
    /// Whether the active handle shows its value while being dragged (I-108).
    /// Whether the value hint above the dragged handle is shown (I-108).
    value_hint_enabled: bool,
    /// The drag hint's formatted value, reused across frames.
    ///
    /// The hint is repainted on every frame of a drag; building it with `format!` allocated a
    /// `String` each time for a number that fits in a few bytes (W6-23).
    hint_text: String,
}

/// The radius of a range slider's handle, in logical pixels.
///
/// # Why this is a named constant and not a local `8`
///
/// The value was spelled four times: in `value_to_pixel`, in `pixel_to_value`, as the drawn radius,
/// and again in the hit test's own `10`. That is the BLUE22 §4.3 defect class — the two conversions
/// and the two drawing paths each deriving one inset from their own literal — and it is what made a
/// click on a handle return a different value from the one the handle was drawn at. One name means
/// the drawn disc, its hit area and both mappings cannot disagree.
pub const RANGE_SLIDER_HANDLE_RADIUS: u32 = 8;

/// How much larger than the handle the clickable area is.
///
/// A touch target may be kinder than the mark it belongs to — that is what
/// `dimensions::TOUCH_TARGET_MIN` is for — but it must be expressed as a **relation to the
/// handle**, not as a second absolute number. `is_handle_hit` used to carry its own `let handle_radius
/// = 10i32`, so widening the drawn handle would silently have narrowed its hit area's margin.
pub const RANGE_SLIDER_HIT_SLOP: u32 = 2;

impl RangeSlider {
    /// Creates a new RangeSlider with the given geometry.
    ///
    /// Default range is 0.0 to 100.0, step 1.0, min_range 0.0.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::RangeSlider, geometry, "RangeSlider"),
            min_value: 0.0,
            max_value: 100.0,
            lower_value: 25.0,
            upper_value: 75.0,
            step: 1.0,
            orientation: RangeSliderOrientation::default(),
            min_range: 0.0,
            direction: crate::core::TextDirection::default(),
            range_changed: Signal1::new(),
            slider_pressed: Signal1::new(),
            slider_released: Signal1::new(),
            dragging: None,
            focused: false,
            active_handle: true,
            tab_cycle_complete: false,
            tick_interval: None,
            tick_labels: false,
            value_hint_enabled: false,
            hint_text: String::new(),
        }
    }

    /// The track's tick spacing, or `None` for no ticks (I-108).
    pub fn tick_interval(&self) -> Option<f64> {
        self.tick_interval
    }

    /// Sets the track's tick spacing; `None` removes the ticks (I-108).
    pub fn set_tick_interval(&mut self, interval: Option<f64>) {
        let interval = interval.filter(|value| value.is_finite() && *value > 0.0);
        if self.tick_interval == interval {
            return;
        }
        self.tick_interval = interval;
        self.base.request_redraw();
    }

    /// Whether numeric tick labels are painted (I-108).
    pub fn tick_labels(&self) -> bool {
        self.tick_labels
    }

    /// Enables or disables numeric tick labels (I-108).
    pub fn set_tick_labels(&mut self, labels: bool) {
        if self.tick_labels == labels {
            return;
        }
        self.tick_labels = labels;
        self.base.request_redraw();
    }

    /// Whether the dragged handle shows its value (I-108).
    pub fn value_hint_enabled(&self) -> bool {
        self.value_hint_enabled
    }

    /// Enables or disables the dragged-handle value hint (I-108).
    pub fn set_value_hint_enabled(&mut self, enabled: bool) {
        if self.value_hint_enabled == enabled {
            return;
        }
        self.value_hint_enabled = enabled;
        self.base.request_redraw();
    }

    /// Returns the current lower value.
    pub fn lower_value(&self) -> f64 {
        self.lower_value
    }

    /// Returns whether this slider currently has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Sets the focused state, which controls whether the active handle draws a ring.
    pub fn set_focused(&mut self, focused: bool) {
        if self.focused == focused {
            return;
        }
        self.focused = focused;
        if focused {
            self.base.focus_gained.emit();
        } else {
            self.base.focus_lost.emit();
        }
        self.base.request_redraw();
    }

    /// The handle keyboard input acts on: `true` for the lower handle, `false` for the upper one.
    pub fn active_handle(&self) -> bool {
        self.active_handle
    }

    /// Chooses the handle keyboard input acts on.
    ///
    /// The choice is also what the focus ring marks, so a caller that moves focus
    /// programmatically can say which of the two handles it means.
    pub fn set_active_handle(&mut self, lower: bool) {
        if self.active_handle == lower {
            return;
        }
        self.active_handle = lower;
        self.base.request_redraw();
    }

    /// Moves the active handle by `steps` grid steps.
    ///
    /// Returns whether the range changed. The lower handle is bounded above by the upper
    /// handle (and `min_range`), and the upper one below by the lower handle, so both
    /// constraints stay in force through the ordinary setters.
    pub fn step_active_handle(&mut self, steps: f64) -> bool {
        // An arrow press is a new keyboard interaction, so the next Tab starts the
        // handle cycle again rather than leaving the control immediately.
        self.tab_cycle_complete = false;
        let before = (self.lower_value, self.upper_value);
        if self.active_handle {
            self.set_lower_value(self.lower_value + steps * self.step);
        } else {
            self.set_upper_value(self.upper_value + steps * self.step);
        }
        before != (self.lower_value, self.upper_value)
    }

    /// The largest `min_range` the current `[min, max]` span can honour.
    ///
    /// A minimum spacing wider than the selectable span has no solution: no pair of handles can be
    /// both inside `[min, max]` and `min_range` apart. The nearest satisfiable requirement is the
    /// **full width of the span**, so that is the value this returns. Computing it in one place is
    /// what stops `set_min_range` and every setter from each deciding the cap differently.
    fn max_min_range(&self) -> f64 {
        (self.max_value - self.min_value).max(0.0)
    }

    /// Forces `min_value <= max_value` and `0 <= min_range <= max - min`.
    ///
    /// # Why the three constraints cannot be clamped one field at a time
    ///
    /// `min_range` is not independent of the bounds: it is bounded by the *width* of `[min, max]`.
    /// The earlier code clamped `min_range` with `.max(0.0)` only, so `set_min_range(200)` on the
    /// default `[0, 100]` was accepted verbatim; every later setter then computed
    /// `upper - min_range = -100`, and the invariant `min <= lower <= upper <= max` collapsed — the
    /// lower handle could be driven *below* `min`. Reconciling the whole set here, before any handle
    /// is placed, is what makes the invariant hold rather than being re-derived (and mis-derived) at
    /// each call site.
    fn reconcile_bounds(&mut self) {
        if self.max_value < self.min_value {
            self.max_value = self.min_value;
        }
        self.min_range = self.min_range.clamp(0.0, self.max_min_range());
    }

    /// Rounds `value` to the nearest step multiple that lies within `[lo, hi]`.
    ///
    /// A `NaN` input has no nearest value; it is treated as `lo`, the low end of the asked-for
    /// interval, matching `ordered_clamp_f64`'s rule that `NaN` never escapes as a coord.
    fn snap_into(&self, value: f64, lo: f64, hi: f64) -> f64 {
        if hi < lo {
            return lo;
        }
        let base = if value.is_finite() { value } else { lo };
        let stepped = (base / self.step).round() * self.step;
        ordered_clamp_f64(stepped, lo, hi)
    }

    /// Sets the lower value, clamping it to be within bounds and respecting min_range.
    /// Emits `range_changed` if the value changes.
    pub fn set_lower_value(&mut self, value: f64) {
        self.reconcile_bounds();
        // The upper handle is fixed while the lower moves, so the allowed ceiling is
        // `upper - min_range`. `reconcile_bounds` guarantees that ceiling is at least `min_value`.
        let ceiling = self.upper_value - self.min_range;
        let new_value = self.snap_into(value, self.min_value, ceiling.max(self.min_value));
        if (new_value - self.lower_value).abs() > f64::EPSILON {
            self.lower_value = new_value;
            self.emit_range_changed();
            self.base.request_redraw();
        }
    }

    /// Returns the current upper value.
    pub fn upper_value(&self) -> f64 {
        self.upper_value
    }

    /// Returns whether a handle is currently being dragged.
    ///
    /// # Why this is public
    ///
    /// It is the fact the draw path emphasises a handle with, and a host that owns its own input
    /// layer — a touch backend, a test, a designer previewing a state — needs to ask it the same way
    /// it can ask a [`Slider`](crate::widget::display_widgets::slider::Slider). Without it the
    /// dragged appearance was reachable only by synthesising a press.
    pub fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }

    /// Sets the upper value, clamping it to be within bounds and respecting min_range.
    /// Emits `range_changed` if the value changes.
    pub fn set_upper_value(&mut self, value: f64) {
        self.reconcile_bounds();
        // The lower handle is fixed while the upper moves, so the allowed floor is
        // `lower + min_range`. `reconcile_bounds` guarantees that floor is at most `max_value`.
        let floor = self.lower_value + self.min_range;
        let new_value = self.snap_into(value, floor.min(self.max_value), self.max_value);
        if (new_value - self.upper_value).abs() > f64::EPSILON {
            self.upper_value = new_value;
            self.emit_range_changed();
            self.base.request_redraw();
        }
    }

    /// Sets both lower and upper values simultaneously, respecting all constraints.
    ///
    /// Both handles are placed against the **same** reconciled bounds, so the pair always satisfies
    /// `min <= lower <= upper <= max` and `upper - lower >= min_range`.
    ///
    /// # The order and the floors (BLUE-issue W-03)
    ///
    /// The upper handle is snapped first, but with a **floor** of `min_value + min_range`: an upper
    /// below that cannot be paired with any legal lower, and snapping it only against `[min, max]`
    /// left `upper - lower` able to fall short of `min_range`. The lower handle is then snapped
    /// against `upper - min_range`, the same rule the two single-handle setters use, so this method
    /// cannot disagree with them. The floor is bounded by `max_value`, so a request whose span is
    /// too narrow to hold `min_range` still produces a well-ordered pair rather than an inversion.
    pub fn set_range(&mut self, lower: f64, upper: f64) {
        self.reconcile_bounds();
        // `min_range` is already capped at `max - min` by `reconcile_bounds`, so this floor is always
        // `<= max_value`.
        let upper_floor = (self.min_value + self.min_range).min(self.max_value);
        let upper_stepped = self.snap_into(upper, upper_floor, self.max_value);
        let lower_ceiling = (upper_stepped - self.min_range).max(self.min_value);
        let lower_stepped = self.snap_into(lower, self.min_value, lower_ceiling);

        if (lower_stepped - self.lower_value).abs() > f64::EPSILON
            || (upper_stepped - self.upper_value).abs() > f64::EPSILON
        {
            self.lower_value = lower_stepped;
            self.upper_value = upper_stepped;
            self.emit_range_changed();
            self.base.request_redraw();
        }
    }

    /// Returns the minimum possible value.
    pub fn min_value(&self) -> f64 {
        self.min_value
    }

    /// Returns the maximum possible value.
    pub fn max_value(&self) -> f64 {
        self.max_value
    }

    /// Sets the minimum possible value, keeping the range well formed.
    ///
    /// The upper bound is pulled down first when it would otherwise sit below
    /// the new minimum, so `min_value <= max_value` always holds and the current
    /// handles stay inside the bounds.
    pub fn set_min_value(&mut self, min_value: f64) {
        if !min_value.is_finite() || min_value == self.min_value {
            return;
        }
        self.min_value = min_value;
        if self.max_value < self.min_value {
            self.max_value = self.min_value;
        }
        // The bounds just narrowed, so a previously legal `min_range` may no longer fit. Reconciling
        // here — rather than leaving the stale value for the next setter to trip over — is what keeps
        // the invariant true immediately after the bounds change, not merely after a handle moves.
        self.reconcile_bounds();
        self.lower_value = ordered_clamp_f64(self.lower_value, self.min_value, self.max_value);
        self.upper_value = ordered_clamp_f64(
            self.upper_value,
            (self.lower_value + self.min_range).min(self.max_value),
            self.max_value,
        );
        self.emit_range_changed();
        self.base.request_redraw();
    }

    /// Sets the maximum possible value, keeping the range well formed.
    ///
    /// The lower bound is pushed up first when it would otherwise sit above the
    /// new maximum, so `min_value <= max_value` always holds and the current
    /// handles stay inside the bounds.
    pub fn set_max_value(&mut self, max_value: f64) {
        if !max_value.is_finite() || max_value == self.max_value {
            return;
        }
        self.max_value = max_value;
        if self.min_value > self.max_value {
            self.min_value = self.max_value;
        }
        // Same reasoning as `set_min_value`: the span may have shrunk below `min_range`.
        self.reconcile_bounds();
        self.lower_value = ordered_clamp_f64(self.lower_value, self.min_value, self.max_value);
        self.upper_value = ordered_clamp_f64(
            self.upper_value,
            (self.lower_value + self.min_range).min(self.max_value),
            self.max_value,
        );
        self.emit_range_changed();
        self.base.request_redraw();
    }

    /// Returns the current step increment.
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Sets the step increment for handle movement.
    pub fn set_step(&mut self, step: f64) {
        let step = step.max(0.001);
        if self.step == step {
            return;
        }
        self.step = step;
        self.base.request_redraw();
    }

    /// Returns the minimum allowed range (distance between lower and upper).
    pub fn min_range(&self) -> f64 {
        self.min_range
    }

    /// Returns the writing direction the horizontal value axis runs in.
    pub fn direction(&self) -> crate::core::TextDirection {
        self.direction
    }

    /// Returns the axis the selector's track runs along.
    pub fn orientation(&self) -> RangeSliderOrientation {
        self.orientation
    }

    /// Sets the axis the selector's track runs along, and repaints.
    ///
    /// # Why this exists
    ///
    /// The field was constructible only through the default, so a vertical range selector was
    /// unreachable from the public API even though `draw`, both coordinate mappings and the hit test
    /// all had a vertical arm. That is the "declared but unreachable" shape principle #22 forbids, and
    /// it is why the vertical arm had no test: nothing could put the control in that state.
    pub fn set_orientation(&mut self, orientation: RangeSliderOrientation) {
        if self.orientation == orientation {
            return;
        }
        self.orientation = orientation;
        self.base.request_redraw();
    }

    /// Sets the writing direction the horizontal value axis runs in, and repaints.
    ///
    /// A right-to-left selector places the *lower* value at the right edge, because that is where its
    /// line begins — so both the handles' positions and the mapping from a click's x-coordinate flip
    /// together. They flip through the same inset
    /// (`RangeSlider::track_begin_and_length` plus [`crate::core::TextDirection`]), which is the
    /// property that stops a click on a handle from returning a different value from the one drawn.
    pub fn set_direction(&mut self, direction: crate::core::TextDirection) {
        if self.direction == direction {
            return;
        }
        self.direction = direction;
        self.base.request_redraw();
    }

    /// Sets the minimum allowed range between handles.
    ///
    /// # The invariant this restores
    ///
    /// `min_range` is capped at the width of `[min, max]` (see `Self::reconcile_bounds`). Without
    /// that cap a request wider than the span was stored verbatim, and because every setter derives
    /// its allowed interval from `upper ± min_range`, the handles were then driven outside `[min, max]`
    /// — `set_min_range(200)` on a 100-wide selector followed by `set_lower_value(_)` produced a
    /// negative lower bound. The handles are re-placed against the capped value immediately, so the
    /// spacing the caller asked for (bounded by what is physically possible) holds at once rather
    /// than only after the next move.
    pub fn set_min_range(&mut self, min_range: f64) {
        if !min_range.is_finite() {
            return;
        }
        self.min_range = min_range.max(0.0);
        self.reconcile_bounds();
        // Widen the range from the lower handle when the current spacing is too narrow. The lower
        // handle is the one held still (the user's other handle is the reference), matching
        // `set_upper_value`'s rule that closing the gap never moves the lower end down.
        if self.upper_value - self.lower_value < self.min_range {
            let floor = (self.lower_value + self.min_range).min(self.max_value);
            if floor > self.upper_value {
                self.upper_value = floor;
                self.emit_range_changed();
            }
        }
        self.base.request_redraw();
    }

    /// Emits the range_changed signal.
    fn emit_range_changed(&self) {
        self.range_changed.emit((self.lower_value, self.upper_value));
    }

    /// Converts a value to pixel position on the track.
    ///
    /// # Why the two directions share one derivation
    ///
    /// This and [`Self::pixel_to_value`] are inverses, so they must measure the track from the same
    /// inset — the handle's own radius, because a handle is a disc and its centre must never travel
    /// closer than that to either end. Both used to spell the inset as a local `8i32`, and `draw` and
    /// `is_handle_hit` spell it a third and fourth time; BLUE22 §4.3 records the same defect in
    /// `slider` (half a handle one way, a full width the other, so a click on the handle returned a
    /// different value from the one drawn). The two conversions are therefore expressed **through one
    /// pair of helpers**, and the inset has one name.
    fn value_to_pixel(&self, value: f64, rect: &Rect) -> i32 {
        let (begin, length) = self.track_begin_and_length(rect);
        if (self.max_value - self.min_value).abs() < f64::EPSILON {
            return begin;
        }
        let ratio = (value - self.min_value) / (self.max_value - self.min_value);
        // The horizontal axis runs in **reading order**: a value is placed from the beginning of the
        // line, which is the right edge in an RTL locale. `TextDirection` is the one conversion
        // between "a fraction along the line" and "a fraction from the left edge".
        match self.orientation {
            RangeSliderOrientation::Horizontal => {
                let left_ratio = self.direction.begin_fraction_to_left_fraction(ratio as f32);
                begin + (length as f64 * left_ratio as f64) as i32
            }
            // The block axis is not a reading direction, so the vertical arm does not consult the
            // direction at all — the same rule `slider` and `progress_bar` apply.
            RangeSliderOrientation::Vertical => begin + length - (length as f64 * ratio) as i32,
        }
    }

    /// Converts a pixel position to a value on the track (the inverse of [`Self::value_to_pixel`]).
    fn pixel_to_value(&self, pos: i32, rect: &Rect) -> f64 {
        let (begin, length) = self.track_begin_and_length(rect);
        if length <= 0 {
            return self.min_value;
        }
        let end = begin + length;
        let clamped = pos.clamp(begin.min(end), begin.max(end));
        let begin_ratio = match self.orientation {
            RangeSliderOrientation::Horizontal => {
                let left_ratio = (clamped - begin) as f64 / length as f64;
                self.direction.left_fraction_to_begin_fraction(left_ratio as f32) as f64
            }
            RangeSliderOrientation::Vertical => (end - clamped) as f64 / length as f64,
        };
        self.min_value + begin_ratio * (self.max_value - self.min_value)
    }

    /// The track's **beginning** and its usable length, in pixels along its axis.
    ///
    /// The beginning is the coordinate the *minimum value* sits at when the direction is
    /// left-to-right and the axis is horizontal; for the vertical axis it is the **top** edge, which
    /// is where the maximum sits — the vertical arm's own value-to-position mapping accounts for that,
    /// so both conversions can share one origin and one length without either re-deriving the inset.
    ///
    /// The inset is the handle's own radius at both ends, so the disc never overhangs the track — the
    /// property §4.3 says the two conversions must agree about.
    fn track_begin_and_length(&self, rect: &Rect) -> (i32, i32) {
        let r = RANGE_SLIDER_HANDLE_RADIUS as i32;
        match self.orientation {
            RangeSliderOrientation::Horizontal => {
                let begin = rect.x + r;
                let end = rect.x + rect.width as i32 - r;
                (begin, (end - begin).max(0))
            }
            RangeSliderOrientation::Vertical => {
                let begin = rect.y + r;
                let end = rect.y + rect.height as i32 - r;
                (begin, (end - begin).max(0))
            }
        }
    }

    /// Checks if a point is within a handle's hit area.
    ///
    /// The centre comes from [`Self::value_to_pixel`] — the same function the paint path uses — so a
    /// click is answered by the handle that was *drawn*, not by a second derivation of where it ought
    /// to be. The radius is the drawn radius plus [`RANGE_SLIDER_HIT_SLOP`], which is how a touch
    /// target is widened here: a relation to the mark, so changing the mark cannot silently shrink the
    /// margin.
    fn is_handle_hit(&self, pos: Point, rect: &Rect, is_lower: bool) -> bool {
        let value = if is_lower { self.lower_value } else { self.upper_value };
        let handle_radius = (RANGE_SLIDER_HANDLE_RADIUS + RANGE_SLIDER_HIT_SLOP) as i32;
        let cx = self.value_to_pixel(value, rect);
        let cy = if self.orientation == RangeSliderOrientation::Horizontal {
            rect.y + rect.height as i32 / 2
        } else {
            rect.x + rect.width as i32 / 2
        };

        let handle_center = if self.orientation == RangeSliderOrientation::Horizontal {
            Point::new(cx, cy)
        } else {
            Point::new(cy, cx)
        };

        let dx = pos.x - handle_center.x;
        let dy = pos.y - handle_center.y;
        (dx * dx + dy * dy) <= (handle_radius * handle_radius)
    }
}

impl Widget for RangeSlider {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::RANGE_SLIDER_DEFAULT_WIDTH,
            crate::widget::metrics::dimensions::RANGE_SLIDER_DEFAULT_HEIGHT,
        )
    }

    /// A two-thumb track may shrink to the same draggable floor as the single-thumb slider while
    /// keeping its row height (W5-41).
    fn minimum_size_hint(&self) -> crate::core::Size {
        let extent = crate::widget::metrics::dimensions::BAR_MIN_EXTENT;
        let thickness = crate::widget::metrics::dimensions::RANGE_SLIDER_DEFAULT_HEIGHT;
        match self.orientation() {
            RangeSliderOrientation::Horizontal => crate::core::Size::new(extent, thickness),
            RangeSliderOrientation::Vertical => crate::core::Size::new(thickness, extent),
        }
    }

    /// A range control absorbs the free room on the parent's major axis (W5-41).
    fn default_layout_params(&self) -> crate::layout::LayoutParams {
        crate::layout::LayoutParams::filled()
    }

    /// Announces **both** handles, because a range has two values.
    ///
    /// # Why this control needs its own answer
    ///
    /// The trait default reads a property from a fixed list — `value` / `progress` / `rating` /
    /// `level` — and this control publishes neither handle under any of those names, so a screen
    /// reader was told nothing about where the range sits. It cannot be fixed by renaming a
    /// property: `lower` and `upper` *are* the contract, and picking one to announce would be worse
    /// than silence, because a reader would then report half a range as if it were the value.
    ///
    /// Each half is announced through [`CapabilityValue::to_announcement_string`], which is the one
    /// place that decides how a float is spoken (an integral value is announced as its integer).
    /// Spelling that rule again here would let the two drift. The ends are joined with an en dash,
    /// matching how a range is written wherever one is printed, so the announcement reads as one
    /// quantity rather than two sentences.
    fn accessible_value(&self) -> String {
        let lower = CapabilityValue::Float(self.lower_value()).to_announcement_string();
        let upper = CapabilityValue::Float(self.upper_value()).to_announcement_string();
        let mut text = lower;
        text.push('–');
        text.push_str(&upper);
        text
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why the field is named per arm
    ///
    /// The published name and the Rust field name are not always the same (`find_next` is backed by
    /// `find_next_signal`, `dismissed` by a `Signal1<()>` field). `connect_event` validates a name
    /// against the capability table and registers a hub slot; only `event_signal_dyn` joins that
    /// name to the signal the control actually **emits**. A wrong arm is worse than no arm, because
    /// it reports a wire as live and never fires it, so each field is named explicitly here rather
    /// than derived from the published name.
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        match name {
            "range_changed" => {
                Some(EventSignalRef::mapped("range_changed", &self.range_changed, |v| {
                    // The declared shape is `Tuple2` of `Float`, so the payload is delivered as a real
                    // two-float tuple rather than its `Debug` spelling — a subscriber that read the
                    // schema can read the two ends as numbers.
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::Float(v.0),
                        CapabilityValue::Float(v.1),
                    ])
                }))
            }
            "slider_pressed" => {
                Some(EventSignalRef::mapped("slider_pressed", &self.slider_pressed, |v| {
                    CapabilityValue::Float(*v)
                }))
            }
            "slider_released" => {
                Some(EventSignalRef::mapped("slider_released", &self.slider_released, |v| {
                    CapabilityValue::Float(*v)
                }))
            }
            _ => None,
        }
    }
}

/// `RangeSlider`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_input.in.rs` / `access_write_input.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before. `lower` and `upper` keep the
/// clamp-and-snap the widget already applied; `min_value` and `max_value` stay
/// consistent with each other and with the handles.
impl WidgetProperties for RangeSlider {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "min_value" => Ok(CapabilityValue::Float(self.min_value())),
            "max_value" => Ok(CapabilityValue::Float(self.max_value())),
            "lower" => Ok(CapabilityValue::Float(self.lower_value())),
            "upper" => Ok(CapabilityValue::Float(self.upper_value())),
            // I-107: the step and minimum gap are real constraints, so the property route
            // must expose them like every other numeric input.
            "step" => Ok(CapabilityValue::Float(self.step())),
            "min_range" => Ok(CapabilityValue::Float(self.min_range())),
            // I-108: tick and hint configuration.
            "tick_interval" => match self.tick_interval() {
                Some(interval) => Ok(CapabilityValue::Float(interval)),
                None => Ok(CapabilityValue::Null),
            },
            "tick_labels" => Ok(CapabilityValue::Bool(self.tick_labels())),
            "value_hint_enabled" => Ok(CapabilityValue::Bool(self.value_hint_enabled())),
            "orientation" => Ok(CapabilityValue::String(
                match self.orientation() {
                    RangeSliderOrientation::Horizontal => "horizontal",
                    RangeSliderOrientation::Vertical => "vertical",
                }
                .to_string(),
            )),
            "direction" => {
                Ok(CapabilityValue::String(text_direction_to_str(self.direction()).to_string()))
            }
            "active_handle" => Ok(CapabilityValue::Bool(self.active_handle())),
            "lower_value" => Ok(CapabilityValue::Float(self.lower_value() as f64)),
            "upper_value" => Ok(CapabilityValue::Float(self.upper_value() as f64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "min_value" => {
                self.set_min_value(expect_f64(value)?);
                Ok(())
            }
            "max_value" => {
                self.set_max_value(expect_f64(value)?);
                Ok(())
            }
            "lower" => {
                self.set_lower_value(expect_f64(value)?);
                Ok(())
            }
            "upper" => {
                self.set_upper_value(expect_f64(value)?);
                Ok(())
            }
            "step" => {
                self.set_step(expect_f64(value)?);
                Ok(())
            }
            "min_range" => {
                self.set_min_range(expect_f64(value)?);
                Ok(())
            }
            "tick_interval" => {
                let interval = match value {
                    CapabilityValue::Null => None,
                    other => Some(expect_f64(other)?),
                };
                self.set_tick_interval(interval);
                Ok(())
            }
            "tick_labels" => {
                self.set_tick_labels(expect_bool(value)?);
                Ok(())
            }
            "value_hint_enabled" => {
                self.set_value_hint_enabled(expect_bool(value)?);
                Ok(())
            }
            "orientation" => {
                let token = match value {
                    CapabilityValue::String(ref v) => crate::compat::String::to_string(v),
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                // Matched here rather than through `expect_orientation`, because the range
                // selector has its own orientation enum: sharing the parser would force a
                // conversion at every call site and one more place for the two to drift.
                match crate::widget::capability::coercion::normalize_key(&token).as_str() {
                    "horizontal" => self.set_orientation(RangeSliderOrientation::Horizontal),
                    "vertical" => self.set_orientation(RangeSliderOrientation::Vertical),
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                }
                Ok(())
            }
            "direction" => {
                self.set_direction(expect_text_direction(value)?);
                Ok(())
            }
            "active_handle" => {
                self.set_active_handle(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "lower_value" => {
                self.set_lower_value(crate::widget::capability::coercion::expect_f64(value)?);
                Ok(())
            }
            "upper_value" => {
                self.set_upper_value(crate::widget::capability::coercion::expect_f64(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "min_value",
            "max_value",
            "lower",
            "upper",
            "step",
            "min_range",
            "tick_interval",
            "tick_labels",
            "value_hint_enabled",
            "orientation",
            "direction",
            "active_handle",
            "lower_value",
            "upper_value",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `range_slider` publishes.
    ///
    /// `set_lower` and `set_upper` name a handle and a value, and `set_range` names
    /// both bounds: every one of them needs a payload, so the whole set is answered
    /// through the property route.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "set_lower" | "set_upper" | "set_range" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

impl Draw for RangeSlider {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        let is_enabled = self.base.is_enabled();
        // The drawn radius is the same constant both conversions and the hit test measure their inset
        // from, so the disc, the track's ends and a click's answer are one derivation.
        let handle_radius = RANGE_SLIDER_HANDLE_RADIUS;

        // A rectangle no larger than the two handle insets has no track to draw: the `u32`
        // subtraction below would underflow (panic in debug, a ~4-billion-pixel rect in
        // release). Degenerate geometry draws nothing, so leave before the arithmetic (RB-01).
        if rect.width <= handle_radius * 2 || rect.height <= handle_radius * 2 {
            return;
        }

        // Chrome colours resolve the explicit style first, then the theme's resolved style for
        // this control, and only then fall back to a literal. Every colour below used to be a
        // literal, so a light/dark switch left the track, the selected run and both handles
        // unchanged — the rendering census reported the control as theme-blind.
        //
        // The theme read is a separate manager lock, taken and released inside
        // `resolved_theme_style`, so it is not held across the draw — the global manager's mutex
        // is not re-entrant.
        let style = self.base.style();
        let font = crate::widget::metrics::effective_font(style);
        // `range_slider` is not in the role table, so it classifies as `Surface` and its resolved
        // background is the window fill itself; the empty track below therefore derives its own
        // distinct colour rather than painting the window's.
        // I-P68: one theme read for every colour; the draw used to take the manager lock twice.
        let (window_fill, foreground, primary, muted, disabled) = {
            match crate::style::palette_shared() {
                Some(colors) => (
                    colors.background,
                    colors.foreground,
                    colors.primary,
                    colors.secondary,
                    colors.disabled,
                ),
                None => (
                    Color::rgb(240, 240, 240),
                    Color::BLACK,
                    Color::rgb(33, 150, 243),
                    Color::rgb(158, 158, 158),
                    Color::rgb(200, 200, 200),
                ),
            }
        };

        let ink = style.text_color.unwrap_or(foreground);
        // The empty run of the track: one step from the window fill toward the text colour, so it
        // is visible on either appearance rather than being the window's own colour. The filter is
        // on the **resolved** value, not only on the theme's: a control classified as `Surface`
        // already carries the window fill, so letting it through unfiltered is exactly the
        // invisible-track defect this guards against. A caller's own colour still wins.
        let track_from_theme = window_fill.blend(&ink, 0.14);
        let track_surface = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => track_from_theme,
        };
        // The empty run recedes when the control is disabled, and the filled run — the control's
        // value indicator — carries the theme's primary rather than a fixed blue.
        let track_color =
            if is_enabled { track_surface } else { track_surface.blend(&disabled, 0.50) };
        let range_color = if is_enabled { primary } else { disabled };
        // The handles sit *on* the track, so each is built from it: a light disc on a light track
        // and a dark one on a dark track, with a border one visible step out.
        let handle_color = if is_enabled {
            if track_color.is_dark() {
                track_color.blend(&Color::WHITE, 0.30)
            } else {
                track_color.blend(&Color::WHITE, 0.85)
            }
        } else {
            track_color.blend(&Color::WHITE, 0.55)
        };
        let handle_border =
            style.border_color.filter(|resolved| *resolved != handle_color).unwrap_or_else(|| {
                if is_enabled {
                    range_color
                } else {
                    handle_color.blend(&muted, 0.40)
                }
            });

        // Track background
        let track_thickness = 6u32;

        if self.orientation == RangeSliderOrientation::Horizontal {
            let track_y = rect.center().y - track_thickness as i32 / 2;
            let track_rect = Rect::new(
                rect.x + handle_radius as i32,
                track_y,
                rect.width - handle_radius * 2,
                track_thickness,
            );
            context.fill_rounded_rect(track_rect, track_thickness / 2, track_color);

            // Highlighted range between handles
            let lower_x = self.value_to_pixel(self.lower_value, &rect);
            let upper_x = self.value_to_pixel(self.upper_value, &rect);
            if upper_x > lower_x {
                let range_rect =
                    Rect::new(lower_x, track_y, (upper_x - lower_x) as u32, track_thickness);
                context.fill_rounded_rect(range_rect, track_thickness / 2, range_color);
            }

            // I-108: ticks make the step visible; labels name the values.
            if let Some(interval) = self.tick_interval {
                let span = self.max_value - self.min_value;
                let count = ((span / interval).floor() as usize).min(64);
                // One label buffer for the whole tick strip: `format!` inside the loop allocated a
                // fresh `String` per tick, which is up to 65 allocations on every frame a
                // labelled slider was visible.
                let mut tick_label = String::with_capacity(8);
                for index in 0..=count {
                    let value = self.min_value + interval * index as f64;
                    let x = self.value_to_pixel(value, &rect);
                    context.draw_line(
                        Point::new(x, track_y + track_thickness as i32 + 2),
                        Point::new(x, track_y + track_thickness as i32 + 6),
                        muted,
                    );
                    if self.tick_labels {
                        tick_label.clear();
                        let _ = core::fmt::Write::write_fmt(
                            &mut tick_label,
                            format_args!("{value:.0}"),
                        );
                        context.draw_text(
                            Point::new(x, track_y + track_thickness as i32 + 8),
                            &tick_label,
                            font,
                            muted,
                            HorizontalAlignment::Center,
                        );
                    }
                }
            }

            // Draw handles
            let center_y = rect.center().y;

            for (index, &value) in [self.lower_value, self.upper_value].iter().enumerate() {
                let cx = self.value_to_pixel(value, &rect);
                let is_lower = index == 0;
                Self::draw_handle(
                    context,
                    Point::new(cx, center_y),
                    self.handle_state(is_lower),
                    handle_radius,
                    handle_color,
                    handle_border,
                );
            }
            // I-108: the value hint follows the handle that is actually being dragged.
            if self.value_hint_enabled {
                if let Some(is_lower) = self.dragging {
                    let value = if is_lower { self.lower_value } else { self.upper_value };
                    let x = self.value_to_pixel(value, &rect);
                    self.hint_text.clear();
                    let _ =
                        core::fmt::Write::write_fmt(&mut self.hint_text, format_args!("{value}"));
                    context.draw_text(
                        Point::new(x, rect.y.saturating_sub(font.effective_line_height() as i32)),
                        &self.hint_text,
                        font,
                        ink,
                        HorizontalAlignment::Center,
                    );
                }
            }
        } else {
            // Vertical
            let track_x = rect.x + rect.width as i32 / 2 - track_thickness as i32 / 2;
            let track_rect = Rect::new(
                track_x,
                rect.y + handle_radius as i32,
                track_thickness,
                rect.height - handle_radius * 2,
            );
            context.fill_rounded_rect(track_rect, track_thickness / 2, track_color);

            // Highlighted range
            let lower_y = self.value_to_pixel(self.lower_value, &rect);
            let upper_y = self.value_to_pixel(self.upper_value, &rect);
            if upper_y < lower_y {
                let range_rect =
                    Rect::new(track_x, upper_y, track_thickness, (lower_y - upper_y) as u32);
                context.fill_rounded_rect(range_rect, track_thickness / 2, range_color);
            }

            // Draw handles
            let center_x = rect.x + rect.width as i32 / 2;

            for (index, &value) in [self.lower_value, self.upper_value].iter().enumerate() {
                let cy = self.value_to_pixel(value, &rect);
                let is_lower = index == 0;
                Self::draw_handle(
                    context,
                    Point::new(center_x, cy),
                    self.handle_state(is_lower),
                    handle_radius,
                    handle_color,
                    handle_border,
                );
            }
        }
    }
}

/// How a range handle is being interacted with, which is the whole of what its emphasis encodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandleInteraction {
    /// The pointer is not on this handle.
    Resting,
    /// The pointer is over the control, but not on this handle.
    Idle,
    /// This handle is the keyboard's active handle, marked by a focus ring.
    Focused,
    /// This handle is the one being dragged.
    Dragging,
}

impl RangeSlider {
    /// Which emphasis one of the two handles is drawn with.
    ///
    /// # The defect this pins
    ///
    /// `dragging` was stored, set and cleared correctly — and **never drawn**. A user who grabbed a
    /// handle saw exactly the frame they saw before they touched it, so the only feedback about
    /// "which of these two overlapping discs am I holding" was the value moving afterwards. The
    /// same shape as the bezier handles, `audio_visualizer` and `data_grid`; the reading is derived
    /// from the same field the hit-routing uses, so the two cannot disagree about which is held.
    fn handle_state(&self, is_lower: bool) -> HandleInteraction {
        if self.dragging == Some(is_lower) {
            HandleInteraction::Dragging
        } else if self.focused && self.active_handle == is_lower && self.base.draws_focus_ring() {
            // Keyboard focus marks one handle so the arrow keys have a visible target. Without
            // it the pair looked identical whether or not the control had focus, and a user
            // navigating by keyboard could not tell which bound would move.
            HandleInteraction::Focused
        } else if self.base.is_hovered() {
            // The pointer being over the control at all is enough to say "these are grabbable":
            // which of the two it is over is already answered by the hover value, and making the
            // emphasis depend on that would make it flicker as the pointer crosses the gap between
            // two handles that are near each other.
            HandleInteraction::Idle
        } else {
            HandleInteraction::Resting
        }
    }

    /// Draws one handle, emphasising the one being dragged.
    ///
    /// The two weights are the pair the theme's own state overlays use (a hover step and a press
    /// step of the same accent), so a handle does not invent a third visual language, and the drag
    /// weight is the stronger of the two because "you are holding this" is a stronger statement
    /// than "the pointer is somewhere over this control".
    fn draw_handle(
        context: &mut RenderContext,
        center: Point,
        interaction: HandleInteraction,
        radius: u32,
        fill: Color,
        border: Color,
    ) {
        match interaction {
            HandleInteraction::Dragging => {
                // A halo *and* a larger disc: the halo says "held", the size says "this is the one".
                context.fill_circle(center, radius + 4, fill.with_alpha(56));
                context.fill_circle(center, radius + 2, fill);
                context.draw_circle_stroke(center, radius + 2, border, 2);
            }
            HandleInteraction::Idle => {
                context.fill_circle(center, radius + 1, fill.with_alpha(28));
                context.fill_circle(center, radius, fill);
                context.draw_circle_stroke(center, radius, border, 2);
            }
            HandleInteraction::Focused => {
                context.fill_circle(center, radius, fill);
                context.draw_circle_stroke(center, radius, border, 2);
                // One step outside the disc, so the ring reads as focus rather than as a
                // thicker handle outline.
                context.draw_circle_stroke(center, radius + 3, border.with_alpha(160), 1);
            }
            HandleInteraction::Resting => {
                context.fill_circle(center, radius, fill);
                context.draw_circle_stroke(center, radius, border, 2);
            }
        }
    }
}

impl RangeSlider {
    /// Starts the pointer gesture at `pos`, grabbing the nearer handle (or the one under the
    /// pointer) and committing a trough click to it.
    fn press_at(&mut self, pos: Point) {
        let rect = self.geometry();
        // A press inside the track commits the nearest handle to that point and starts
        // dragging it. Without this arm a click away from a handle did nothing, so the
        // control had no way to jump a bound to a position — every move required
        // grabbing an 8 px disc first.
        if self.is_handle_hit(pos, &rect, false) {
            self.dragging = Some(false); // upper handle
            self.set_active_handle(false);
        } else if self.is_handle_hit(pos, &rect, true) {
            self.dragging = Some(true); // lower handle
            self.set_active_handle(true);
        } else {
            let pixel = match self.orientation {
                RangeSliderOrientation::Horizontal => pos.x,
                RangeSliderOrientation::Vertical => pos.y,
            };
            let raw_value = self.pixel_to_value(pixel, &rect);
            let lower_distance = (raw_value - self.lower_value).abs();
            let upper_distance = (raw_value - self.upper_value).abs();
            let lower = lower_distance <= upper_distance;
            // The handle that is nearer is the one a user means, and it is the one the
            // subsequent drag moves.
            if lower {
                self.set_lower_value(raw_value);
            } else {
                self.set_upper_value(raw_value);
            }
            self.set_active_handle(lower);
            self.dragging = Some(lower);
        }
        self.set_focused(true);
        // Announced only once the grab (or the trough commit) has settled, so the payload is the
        // value the gesture actually starts at rather than the pre-press one.
        self.slider_pressed.emit(self.gesture_value());
    }

    /// The value of the handle the current gesture acts on.
    fn gesture_value(&self) -> f64 {
        if self.dragging == Some(false) {
            self.upper_value
        } else {
            self.lower_value
        }
    }

    /// Ends a gesture: the next pointer move no longer drags a handle.
    ///
    /// A release with no press in flight announces nothing, matching the single-thumb slider's
    /// guard: a button released over this control after a press that began elsewhere is not the
    /// end of a gesture here.
    fn release_handles(&mut self) {
        let value = self.gesture_value();
        if self.dragging.take().is_some() {
            self.slider_released.emit(value);
        }
    }
}

impl EventHandler for RangeSlider {
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                self.press_at(*pos);
            }
            Event::MouseRelease { pos: _, button, .. } if *button == 1 => {
                self.release_handles();
            }
            // Touch drives the same handle grab and release without a translated mouse gesture.
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => {
                self.press_at(*pos);
            }
            #[cfg(feature = "touch")]
            event if crate::event::translator::is_touch_cancel(event) => {
                self.release_handles();
            }
            #[cfg(feature = "touch")]
            Event::Tap { .. } => {
                self.release_handles();
            }
            // A press whose release lands outside the widget never reaches the arm
            // above: the runtime's hit-test returns `None` for a point outside every
            // control, so no `MouseRelease` is delivered. Without this arm `dragging`
            // stayed set and the next hover kept moving a handle with no button held.
            Event::MouseLeave { .. } if self.dragging.is_some() => {
                self.release_handles();
            }
            Event::MouseMove { pos } => {
                if let Some(is_lower) = self.dragging {
                    let rect = self.geometry();
                    // The drag reads the pointer along the *track's* axis (D09-VIEW-02): a vertical
                    // selector moves with y, a horizontal one with x. Reading x unconditionally made
                    // a vertical drag depend on the pointer's horizontal position, so the handle
                    // jumped to an end whenever x was outside the narrow track. This is the same
                    // axis selection the base `Slider` applies, and it keeps the drag, the hit test
                    // and the two pixel mappings on one axis.
                    let pixel = match self.orientation {
                        RangeSliderOrientation::Horizontal => pos.x,
                        RangeSliderOrientation::Vertical => pos.y,
                    };
                    let raw_value = self.pixel_to_value(pixel, &rect);
                    if is_lower {
                        self.set_lower_value(raw_value);
                    } else {
                        self.set_upper_value(raw_value);
                    }
                }
            }
            Event::FocusGained { .. } => {
                self.base.handle_event(event);
                self.set_focused(true);
            }
            Event::FocusLost => {
                self.base.handle_event(event);
                self.set_focused(false);
            }
            Event::KeyPress { key, modifiers } => {
                // Tab moves the keyboard target between the two handles; the arrow keys then act
                // on the marked one. A modifier-held arrow is a different binding elsewhere in the
                // crate, so it is left alone here.
                if *modifiers == 0 {
                    match *key {
                        key_codes::TAB => {
                            if self.tab_cycle_complete {
                                // Both handles have been visited; the next Tab belongs to
                                // the host's focus navigation (I-111).
                                self.tab_cycle_complete = false;
                                #[cfg(not(alloc_frugal))]
                                {
                                    let _ = crate::widget::runtime::focus_next(true);
                                }
                            } else {
                                let next = !self.active_handle;
                                self.set_active_handle(next);
                                self.tab_cycle_complete = true;
                            }
                        }
                        // Left / Down.
                        37 | 40 => {
                            let forward = match self.orientation {
                                RangeSliderOrientation::Horizontal => {
                                    self.direction == crate::core::TextDirection::LeftToRight
                                }
                                RangeSliderOrientation::Vertical => false,
                            };
                            let steps = if forward { -1.0 } else { 1.0 };
                            self.step_active_handle(steps);
                        }
                        // Right / Up.
                        38 | 39 => {
                            let forward = match self.orientation {
                                RangeSliderOrientation::Horizontal => {
                                    self.direction == crate::core::TextDirection::LeftToRight
                                }
                                RangeSliderOrientation::Vertical => true,
                            };
                            let steps = if forward { 1.0 } else { -1.0 };
                            self.step_active_handle(steps);
                        }
                        33 => {
                            self.step_active_handle(10.0);
                        }
                        34 => {
                            self.step_active_handle(-10.0);
                        }
                        36 => {
                            if self.active_handle {
                                self.set_lower_value(self.min_value);
                            } else {
                                self.set_upper_value(self.min_value);
                            }
                        }
                        35 => {
                            if self.active_handle {
                                self.set_lower_value(self.max_value);
                            } else {
                                self.set_upper_value(self.max_value);
                            }
                        }
                        _ => self.base.handle_event(event),
                    }
                } else {
                    self.base.handle_event(event);
                }
            }
            // A notch moves the active handle by one step, matching the arrows. The event's
            // positive y reveals lower values, hence the negation.
            Event::Wheel { delta, modifiers } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                self.step_active_handle(-(scroll.lines_y as f64));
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
    use crate::widget::svg::render_to_svg;

    #[test]
    fn degenerate_geometry_draws_without_underflow() {
        // The track subtracts two handle insets from `rect.width`/`height`; anything at or
        // below that floor used to underflow `u32` (RB-01). Drawing must simply produce an
        // empty picture instead.
        for rect in [Rect::new(0, 0, 16, 40), Rect::new(0, 0, 40, 16), Rect::new(0, 0, 0, 0)] {
            let mut rs = RangeSlider::new(rect);
            let svg = render_to_svg(&mut rs);
            assert!(svg.contains("<svg"), "the degenerate rect still produces a document");
        }
    }

    #[test]
    fn range_slider_default_creation() {
        let rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        assert_eq!(rs.kind(), WidgetKind::RangeSlider);
        assert!((rs.lower_value() - 25.0).abs() < f64::EPSILON);
        assert!((rs.upper_value() - 75.0).abs() < f64::EPSILON);
        assert!((rs.min_value() - 0.0).abs() < f64::EPSILON);
        assert!((rs.max_value() - 100.0).abs() < f64::EPSILON);
        assert!((rs.step() - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn range_slider_set_lower_value_respects_bounds() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        rs.set_lower_value(30.0);
        assert!((rs.lower_value() - 30.0).abs() < f64::EPSILON);

        // Cannot exceed upper_value
        rs.set_lower_value(80.0);
        assert!((rs.lower_value() - 75.0).abs() < f64::EPSILON); // clamped to upper - min_range

        // Cannot go below min_value
        rs.set_lower_value(-10.0);
        assert!((rs.lower_value() - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn range_slider_set_upper_value_respects_bounds() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        rs.set_upper_value(90.0);
        assert!((rs.upper_value() - 90.0).abs() < f64::EPSILON);

        // Cannot go below lower_value
        rs.set_upper_value(10.0);
        assert!((rs.upper_value() - 25.0).abs() < f64::EPSILON); // clamped to lower + min_range

        // Cannot exceed max_value
        rs.set_upper_value(200.0);
        assert!((rs.upper_value() - 100.0).abs() < f64::EPSILON);
    }

    #[test]
    fn range_slider_set_range() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        rs.set_range(10.0, 50.0);
        assert!((rs.lower_value() - 10.0).abs() < f64::EPSILON);
        assert!((rs.upper_value() - 50.0).abs() < f64::EPSILON);
    }

    #[test]
    fn range_slider_step_respected() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        rs.set_step(5.0);

        rs.set_lower_value(12.0);
        assert!((rs.lower_value() - 10.0).abs() < f64::EPSILON); // rounds to nearest step (10)

        rs.set_lower_value(13.0);
        assert!((rs.lower_value() - 15.0).abs() < f64::EPSILON); // rounds to nearest step (15)
    }

    #[test]
    fn range_slider_min_range() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        rs.set_min_range(20.0);
        assert!((rs.min_range() - 20.0).abs() < f64::EPSILON);

        // Enforce min_range
        rs.set_lower_value(80.0);
        assert!((rs.lower_value() - 55.0).abs() < f64::EPSILON); // 75 - 20 = 55
    }

    /// `min_range` can never invert the hard bounds, however the callers combine.
    ///
    /// # What this pins
    ///
    /// `set_min_range` used to be clamped only at zero. Setting it wider than the `[min, max]` span
    /// then made every setter compute `upper - min_range`, which was negative — so a later
    /// `set_lower_value` drove the lower handle **below** `min`. The invariant is restored by
    /// capping `min_range` at the span width and reconciling the handles against it.
    #[test]
    fn a_min_range_wider_than_the_span_cannot_break_the_bounds() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        // Default span is [0, 100]; ask for a 200-wide minimum spacing.
        rs.set_min_range(200.0);
        assert!(
            rs.min_range() <= rs.max_value() - rs.min_value(),
            "min_range must be capped at the selectable width, got {}",
            rs.min_range()
        );

        rs.set_lower_value(50.0);
        assert!(
            rs.lower_value() >= rs.min_value(),
            "the lower handle must never fall below min_value, got {}",
            rs.lower_value()
        );
        assert!(rs.lower_value() <= rs.upper_value());
        assert!(rs.upper_value() <= rs.max_value());
    }

    /// Shrinking the span below the current `min_range` reconciles instead of leaving a stale value.
    #[test]
    fn shrinking_the_span_reconciles_a_now_too_wide_min_range() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        rs.set_min_range(60.0);
        // Collapse the span to 20 wide; the 60-wide minimum spacing no longer fits.
        rs.set_max_value(20.0);
        assert!(rs.min_range() <= rs.max_value() - rs.min_value());
        assert!(rs.lower_value() >= rs.min_value());
        assert!(rs.lower_value() <= rs.upper_value());
        assert!(rs.upper_value() <= rs.max_value());
        // A subsequent move must keep the invariant too.
        rs.set_lower_value(-100.0);
        rs.set_upper_value(999.0);
        assert!(rs.lower_value() >= rs.min_value());
        assert!(rs.lower_value() <= rs.upper_value());
        assert!(rs.upper_value() <= rs.max_value());
    }

    /// The full invariant holds from an arbitrary state under adversarial setter orders.
    #[test]
    fn the_range_invariant_holds_across_arbitrary_setter_orders() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        for min in [0.0, -50.0, 30.0, 100.0] {
            rs.set_min_value(min);
            for max in [200.0, 10.0, -5.0, 100.0] {
                rs.set_max_value(max);
                for min_range in [0.0, 500.0, -3.0, 40.0] {
                    rs.set_min_range(min_range);
                    for value in [f64::NAN, -1e9, 0.0, 1e9, 42.0] {
                        rs.set_lower_value(value);
                        rs.set_upper_value(value);
                        rs.set_range(value, value);
                        assert!(rs.min_value() <= rs.max_value());
                        assert!(rs.min_value() <= rs.lower_value());
                        assert!(rs.lower_value() <= rs.upper_value());
                        assert!(rs.upper_value() <= rs.max_value());
                        assert!(rs.lower_value().is_finite());
                        assert!(rs.upper_value().is_finite());
                        // The spacing invariant W-01/W-03 both concern: the handles must be at least
                        // `min_range` apart whenever the span can hold it. The earlier test asserted
                        // only ordering, which is how W-03 (a too-small gap) slipped through.
                        let span = rs.upper_value() - rs.lower_value();
                        let achievable = rs.min_range().min(rs.max_value() - rs.min_value());
                        assert!(
                            span + 1e-9 >= achievable,
                            "the handles must be at least min_range apart: span={span} min_range={} \
                             bounds=[{}, {}]",
                            rs.min_range(),
                            rs.min_value(),
                            rs.max_value()
                        );
                    }
                }
            }
        }
    }

    /// `set_range` must not produce a pair closer together than `min_range`.
    ///
    /// # The defect this pins (BLUE-issue W-03)
    ///
    /// `set_range` snapped the upper handle only against `[min, max]`, so an upper below
    /// `min + min_range` was accepted; the lower handle's ceiling was then pulled back to `min`, and
    /// the resulting pair had a gap smaller than `min_range` \u2014 which was then emitted to
    /// `range_changed` subscribers. W-01 fixed the out-of-bounds case but not this one.
    #[test]
    fn set_range_cannot_produce_a_gap_smaller_than_min_range() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        rs.set_min_range(20.0);
        // The exact reproduction: an upper far below `min + min_range`.
        rs.set_range(0.0, 5.0);
        assert!(
            rs.upper_value() - rs.lower_value() >= 20.0 - 1e-9,
            "the pair must be at least min_range apart, got lower={} upper={}",
            rs.lower_value(),
            rs.upper_value()
        );
        assert!(rs.min_value() <= rs.lower_value() && rs.upper_value() <= rs.max_value());

        // A reversed request must also hold the invariant, not invert the handles.
        rs.set_range(90.0, 10.0);
        assert!(rs.lower_value() <= rs.upper_value());
        assert!(rs.upper_value() - rs.lower_value() >= 20.0 - 1e-9);
    }

    #[test]
    fn range_slider_range_changed_signal() {
        use std::sync::{Arc, Mutex};
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        let captured = Arc::new(Mutex::new(None::<(f64, f64)>));
        rs.range_changed.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<(f64, f64)>| {
                *captured.lock().unwrap() = Some(*val);
            }
        });

        rs.set_lower_value(40.0);
        let result = captured.lock().unwrap();
        let (lower, upper) = result.unwrap();
        assert!((lower - 40.0).abs() < f64::EPSILON);
        assert!((upper - 75.0).abs() < f64::EPSILON);
    }

    #[test]
    fn range_slider_svg_output() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 300, 40));
        let svg = render_to_svg(&mut rs);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
    }

    /// A drag announces its start and end with the active handle's value (W5-27).
    ///
    /// The control published only `range_changed`, so a consumer could see every intermediate
    /// value but had no gesture edge to defer expensive work to. This drives the real pointer
    /// path and pins both payloads: the press reports the value the gesture grabbed, and the
    /// release reports the value it ended on.
    #[test]
    fn a_gesture_announces_the_value_it_pressed_and_released_at() {
        use std::sync::{Arc, Mutex};

        let _theme = crate::style::theme_test_guard();
        let mut rs = RangeSlider::new(Rect::new(0, 0, 200, 28));
        rs.set_range(0.0, 100.0);
        rs.set_lower_value(20.0);
        rs.set_upper_value(70.0);

        let pressed = Arc::new(Mutex::new(None::<f64>));
        let released = Arc::new(Mutex::new(None::<f64>));
        rs.slider_pressed.connect({
            let sink = Arc::clone(&pressed);
            move |value: Arc<f64>| *sink.lock().expect("press sink") = Some(*value)
        });
        rs.slider_released.connect({
            let sink = Arc::clone(&released);
            move |value: Arc<f64>| *sink.lock().expect("release sink") = Some(*value)
        });

        let rect = rs.geometry();
        let lower =
            Point::new(rs.value_to_pixel(rs.lower_value(), &rect), rect.y + rect.height as i32 / 2);
        rs.handle_event(&Event::MousePress { pos: lower, button: 1, modifiers: 0 });
        let grabbed = rs.lower_value();
        let announced = pressed.lock().expect("press sink").expect("a press is announced");
        assert!((announced - grabbed).abs() < 1e-9, "press reports {grabbed}, got {announced}");
        assert!(released.lock().expect("release sink").is_none(), "the gesture has not ended yet");

        let moved = Point::new(lower.x + 20, lower.y);
        rs.handle_event(&Event::MouseMove { pos: moved });
        let ended_at = rs.lower_value();
        assert!(ended_at > grabbed, "the drag moved the lower handle");

        rs.handle_event(&Event::MouseRelease { pos: moved, button: 1, modifiers: 0 });
        let announced = released.lock().expect("release sink").expect("a release is announced");
        assert!((announced - ended_at).abs() < 1e-9, "release reports {ended_at}, got {announced}");
    }

    /// A right-to-left selector puts the lower value at the **right** edge.
    ///
    /// # What this pins
    ///
    /// BLUE22 · F-4. A range selector's two handles sit on a line, and "the lower value is nearer the
    /// start" is a statement about that line's reading order. In an Arabic or Hebrew locale the line
    /// begins at the right, so the lower handle belongs on the right; without this the handles moved
    /// the opposite way from the numbers they show, which is not a translation defect but a wrong
    /// reading of the same control.
    #[test]
    fn a_right_to_left_selector_mirrors_its_handles() {
        let rect = Rect::new(0, 0, 300, 40);
        let mut ltr = RangeSlider::new(rect);
        ltr.set_range(0.0, 100.0);
        ltr.set_lower_value(25.0);
        ltr.set_upper_value(75.0);
        let (ltr_lower, ltr_upper) =
            (ltr.value_to_pixel(25.0, &rect), ltr.value_to_pixel(75.0, &rect));

        let mut rtl = RangeSlider::new(rect);
        rtl.set_direction(crate::core::TextDirection::RightToLeft);
        let (rtl_lower, rtl_upper) =
            (rtl.value_to_pixel(25.0, &rect), rtl.value_to_pixel(75.0, &rect));

        assert!(ltr_lower < ltr_upper, "LTR puts the lower value on the left");
        assert!(rtl_lower > rtl_upper, "RTL puts it on the right: {rtl_lower} vs {rtl_upper}");
        // The mirror is exact: the two frames are reflections about the track's centre, so a value
        // keeps its *distance from its own beginning*.
        let (begin, length) = ltr.track_begin_and_length(&rect);
        assert_eq!(ltr_lower - begin, (begin + length) - rtl_lower);
        assert_eq!(ltr_upper - begin, (begin + length) - rtl_upper);
    }

    /// The two mappings are inverses in **both** directions, using one inset.
    ///
    /// # Why this is the important test
    ///
    /// BLUE22 §4.3 records the defect this guards: `slider`'s `value_to_pixel` inset by half a handle
    /// while its `pixel_to_value` used the full width, so the two were not inverses and a click on a
    /// handle returned a different value from the one the handle was drawn at. `range_slider` was
    /// right at the time because both of its arms happened to spell the same `8`; `value_to_pixel` and
    /// `pixel_to_value` now share [`RangeSlider::track_begin_and_length`] outright, so the relation is
    /// a property of the code rather than of two literals agreeing.
    ///
    /// The round trip is checked in both directions and at the extremes, where an off-by-one inset is
    /// most visible.
    #[test]
    fn the_two_mappings_round_trip_in_both_directions() {
        let rect = Rect::new(0, 0, 300, 40);
        for direction in
            [crate::core::TextDirection::LeftToRight, crate::core::TextDirection::RightToLeft]
        {
            let mut rs = RangeSlider::new(rect);
            rs.set_direction(direction);
            rs.set_range(0.0, 100.0);
            for value in [0.0, 1.0, 25.0, 50.0, 99.0, 100.0] {
                let pixel = rs.value_to_pixel(value, &rect);
                let back = rs.pixel_to_value(pixel, &rect);
                assert!(
                    (back - value).abs() <= 1.0,
                    "{direction:?}: value {value} -> x {pixel} -> {back}"
                );
            }
        }
    }

    /// The vertical axis is not mirrored, so the two orientations of one value agree on which end
    /// the minimum sits at.
    ///
    /// The block axis runs top-to-bottom in every direction — the same rule `slider` and
    /// `progress_bar` state — so a vertical selector must ignore the direction entirely rather than
    /// flipping its values upside down in an RTL locale.
    #[test]
    fn the_vertical_axis_ignores_direction() {
        let rect = Rect::new(0, 0, 40, 300);
        let mut rtl = RangeSlider::new(rect);
        rtl.set_orientation(RangeSliderOrientation::Vertical);
        rtl.set_direction(crate::core::TextDirection::RightToLeft);
        rtl.set_range(0.0, 100.0);
        let mut ltr = RangeSlider::new(rect);
        ltr.set_orientation(RangeSliderOrientation::Vertical);
        ltr.set_range(0.0, 100.0);
        for value in [0.0, 50.0, 100.0] {
            assert_eq!(
                rtl.value_to_pixel(value, &rect),
                ltr.value_to_pixel(value, &rect),
                "value {value} must land at the same row either way"
            );
        }
        // And the minimum is still at the **bottom**, which is the reading the horizontal arm's
        // left-to-right case gives at the left edge.
        assert!(ltr.value_to_pixel(0.0, &rect) > ltr.value_to_pixel(100.0, &rect));
    }

    /// A click on a handle returns the value the handle was drawn at.
    ///
    /// The end-to-end form of the round-trip test above, driven through the hit test the event
    /// handler uses: the point at a handle's own drawn centre must resolve to *that* handle, in both
    /// directions. This is what a user experiences as "dragging works", and it is the property §4.3
    /// says the two mappings must share one inset to have.
    #[test]
    fn clicking_a_handle_finds_that_handle_in_both_directions() {
        let rect = Rect::new(0, 0, 300, 40);
        for direction in
            [crate::core::TextDirection::LeftToRight, crate::core::TextDirection::RightToLeft]
        {
            let mut rs = RangeSlider::new(rect);
            rs.set_direction(direction);
            rs.set_range(0.0, 100.0);
            rs.set_lower_value(20.0);
            rs.set_upper_value(80.0);
            let centre_y = rect.y + rect.height as i32 / 2;
            let lower_centre = Point::new(rs.value_to_pixel(20.0, &rect), centre_y);
            let upper_centre = Point::new(rs.value_to_pixel(80.0, &rect), centre_y);
            assert!(
                rs.is_handle_hit(lower_centre, &rect, true),
                "{direction:?}: the lower handle's own centre must hit the lower handle"
            );
            assert!(
                rs.is_handle_hit(upper_centre, &rect, false),
                "{direction:?}: the upper handle's own centre must hit the upper handle"
            );
            // Each handle's centre is the *other* handle's answer only when the two coincide, which
            // they do not here — so a hit test that ignored the argument would be caught.
            assert!(!rs.is_handle_hit(lower_centre, &rect, false));
            assert!(!rs.is_handle_hit(upper_centre, &rect, true));
        }
    }

    /// A screen reader is told the range, not silence and not half of it.
    ///
    /// # The defect this pins
    ///
    /// `Widget::accessible_value`'s default reads a value property from a fixed list -- `value` /
    /// `progress` / `rating` / `level` -- and `range_slider` publishes `lower` / `upper` instead, so
    /// it announced **nothing** about where the range sat. Renaming a property is not the fix: two
    /// handles are the contract, and announcing one would report half a range as if it were the
    /// value.
    ///
    /// The assertion names both ends, so an implementation that silently announced only `lower`
    /// (the tempting shortcut) fails.
    #[test]
    fn the_range_is_announced_with_both_handles() {
        let mut rs = RangeSlider::new(Rect::new(0, 0, 200, 28));
        rs.set_range(0.0, 100.0);
        rs.set_lower_value(20.0);
        rs.set_upper_value(70.0);

        let announced = rs.accessible_value();
        assert!(announced.contains("20"), "the lower handle must be announced, got {announced:?}");
        assert!(announced.contains("70"), "and the upper handle too, got {announced:?}");
        assert!(
            announced.contains('\u{2013}'),
            "the two ends must read as one range rather than two sentences, got {announced:?}"
        );

        // An integral float is announced as its integer, which is the one formatting rule the
        // capability layer already owns -- asserted here so this control cannot grow a second one.
        assert_eq!(announced, "20\u{2013}70");
    }

    /// The handle being dragged is drawn larger than a resting one.
    ///
    /// # The defect this pins
    ///
    /// `dragging` was stored, set and cleared correctly, and **never painted**: grabbing a handle
    /// showed the frame the user had seen before touching it, so the only feedback about which of
    /// two overlapping discs was held came from the value moving afterwards. The assertion compares
    /// two *renders* driven through the real event path, so a draw that ignores the drag fails
    /// however correct the field is — the model-versus-pixels pair this crate keeps re-learning.
    #[test]
    fn the_dragged_handle_is_drawn_larger() {
        // The test compares three SVG renders of one control, and `render_to_svg` resolves its
        // style against the **process-wide** theme. A concurrent test that switches the active
        // theme changes what the second render resolves, so `released == resting` failed
        // intermittently under the full suite while passing in isolation. The theme guard is the
        // established serialisation point for exactly this (see `theme_test_guard`).
        let _theme = crate::style::theme_test_guard();
        let mut rs = RangeSlider::new(Rect::new(0, 0, 200, 28));
        rs.set_range(0.0, 100.0);
        rs.set_lower_value(20.0);
        rs.set_upper_value(70.0);

        let resting = crate::widget::svg::render_to_svg(&mut rs);
        assert!(!rs.is_dragging());

        // Press on the lower handle's own centre. `value_to_pixel` is the same mapping the draw
        // uses, so the press lands exactly where that handle was painted.
        let rect = rs.geometry();
        let lower_centre = crate::core::Point::new(
            rs.value_to_pixel(rs.lower_value(), &rect),
            rect.y + rect.height as i32 / 2,
        );
        rs.handle_event(&Event::MousePress { pos: lower_centre, button: 1, modifiers: 0 });
        assert!(rs.is_dragging(), "a press on a handle must arm the drag");

        let dragged = crate::widget::svg::render_to_svg(&mut rs);
        assert_ne!(resting, dragged, "a held handle must not paint like a resting one");

        // Releasing returns the handle to its resting size, so the emphasis is not latched.
        rs.handle_event(&Event::MouseRelease { pos: lower_centre, button: 1, modifiers: 0 });
        assert!(!rs.is_dragging());
        let released = crate::widget::svg::render_to_svg(&mut rs);
        assert_eq!(released, resting, "releasing must restore the resting frame");
    }

    // ── D09-VIEW-02: the drag reads the pointer along the track's own axis ──

    /// A vertical drag must track the pointer's **y**, not its x.
    ///
    /// # The defect this pins
    ///
    /// The `MouseMove` arm always called `pixel_to_value(pos.x, ..)`, so a vertical selector's value
    /// followed the pointer's horizontal position. In a narrow, tall control x is almost always
    /// outside the track, so `pixel_to_value` clamped it and the handle snapped to an end. The drag
    /// now selects the axis by orientation, like the base `Slider`.
    #[test]
    fn a_vertical_drag_follows_the_pointer_y_not_x() {
        let rect = Rect::new(0, 0, 40, 300);
        let mut rs = RangeSlider::new(rect);
        rs.set_orientation(RangeSliderOrientation::Vertical);
        rs.set_range(0.0, 100.0);
        rs.set_lower_value(50.0);
        rs.set_upper_value(80.0);

        // Press the lower handle at its own drawn centre.
        let lower_centre =
            Point::new(rect.x + rect.width as i32 / 2, rs.value_to_pixel(50.0, &rect));
        rs.handle_event(&Event::MousePress { pos: lower_centre, button: 1, modifiers: 0 });
        assert!(rs.is_dragging(), "a press on the lower handle must arm the drag");

        // Moving along the track (y) changes the value; the vertical axis puts the maximum at the
        // top (small y) and the minimum at the bottom (large y). Each move must land on the value
        // whose own drawn y the pointer is given, so the drag and the paint agree. The lower handle
        // is capped by the upper one (80), so the sampled values stay at or below that.
        for fraction in [0.75_f64, 0.5, 0.25, 0.6] {
            let value = 80.0 * fraction;
            let y = rs.value_to_pixel(value, &rect);
            rs.handle_event(&Event::MouseMove { pos: Point::new(lower_centre.x, y) });
            let decoded = rs.pixel_to_value(y, &rect);
            assert!(
                (rs.lower_value() - decoded).abs() <= 1.0,
                "a vertical drag must decode y into the same value the handle would be drawn at: \
                 requested {value}, y {y}, got {} vs {decoded}",
                rs.lower_value()
            );
        }

        // Monotonic: moving the pointer *up* the track (smaller y) cannot lower the value. The
        // sweep starts from the bottom-most sample so the sequence is genuinely increasing.
        rs.handle_event(&Event::MouseMove {
            pos: Point::new(lower_centre.x, rs.value_to_pixel(80.0 * 0.25, &rect)),
        });
        let mut previous = rs.lower_value();
        for fraction in [0.5_f64, 0.75] {
            let y = rs.value_to_pixel(80.0 * fraction, &rect);
            rs.handle_event(&Event::MouseMove { pos: Point::new(lower_centre.x, y) });
            let now = rs.lower_value();
            assert!(
                now >= previous,
                "moving the pointer up the track must not decrease the value: {previous} -> {now}"
            );
            previous = now;
        }

        // Changing x while y is fixed must not change the value at all.
        let y = rs.value_to_pixel(30.0, &rect);
        rs.handle_event(&Event::MouseMove { pos: Point::new(lower_centre.x, y) });
        let stable = rs.lower_value();
        for x in [-500, -1, 0, 5, 20, 39, 5000] {
            rs.handle_event(&Event::MouseMove { pos: Point::new(x, y) });
            assert!(
                (rs.lower_value() - stable).abs() < f64::EPSILON,
                "x={x} must not change a vertical drag's value (was {stable}, now {})",
                rs.lower_value()
            );
        }

        rs.handle_event(&Event::MouseRelease { pos: lower_centre, button: 1, modifiers: 0 });
        assert!(!rs.is_dragging());
    }

    /// The vertical drag's endpoints land on the range ends, and x is irrelevant, in both writing
    /// directions (the vertical axis ignores direction).
    #[test]
    fn a_vertical_drag_reaches_both_ends_ignoring_direction() {
        let rect = Rect::new(0, 0, 40, 300);
        for direction in
            [crate::core::TextDirection::LeftToRight, crate::core::TextDirection::RightToLeft]
        {
            let mut rs = RangeSlider::new(rect);
            rs.set_orientation(RangeSliderOrientation::Vertical);
            rs.set_direction(direction);
            rs.set_range(0.0, 100.0);
            rs.set_lower_value(50.0);
            rs.set_upper_value(80.0);

            // Grab the **upper** handle (which keeps its own value while dragging).
            let upper_centre =
                Point::new(rect.x + rect.width as i32 / 2, rs.value_to_pixel(80.0, &rect));
            rs.handle_event(&Event::MousePress { pos: upper_centre, button: 1, modifiers: 0 });
            assert!(rs.is_dragging());

            // Drag to the very top (minimum y) with an off-track x: the value must reach the maximum.
            let top = rs.value_to_pixel(100.0, &rect);
            rs.handle_event(&Event::MouseMove { pos: Point::new(-1000, top) });
            assert!(
                (rs.upper_value() - 100.0).abs() < f64::EPSILON,
                "{direction:?}: dragging to the top must reach the maximum, got {}",
                rs.upper_value()
            );

            // Drag to the very bottom: the value must reach the lower floor (lower + min_range = 50).
            let bottom = rs.value_to_pixel(0.0, &rect);
            rs.handle_event(&Event::MouseMove { pos: Point::new(1000, bottom) });
            assert!(
                (rs.upper_value() - 50.0).abs() < f64::EPSILON,
                "{direction:?}: dragging to the bottom must reach the lower floor, got {}",
                rs.upper_value()
            );
            rs.handle_event(&Event::MouseRelease { pos: upper_centre, button: 1, modifiers: 0 });
        }
    }

    /// A horizontal drag follows x, in both directions, and ignores y.
    #[test]
    fn a_horizontal_drag_follows_x_in_both_directions() {
        let rect = Rect::new(0, 0, 300, 40);
        for direction in
            [crate::core::TextDirection::LeftToRight, crate::core::TextDirection::RightToLeft]
        {
            let mut rs = RangeSlider::new(rect);
            rs.set_direction(direction);
            rs.set_range(0.0, 100.0);
            rs.set_lower_value(20.0);
            rs.set_upper_value(80.0);

            let lower_centre =
                Point::new(rs.value_to_pixel(20.0, &rect), rect.y + rect.height as i32 / 2);
            rs.handle_event(&Event::MousePress { pos: lower_centre, button: 1, modifiers: 0 });
            assert!(rs.is_dragging());

            // The value at an x is the value `pixel_to_value` gives; the drag must agree with it.
            let target_x = rs.value_to_pixel(50.0, &rect);
            rs.handle_event(&Event::MouseMove { pos: Point::new(target_x, lower_centre.y) });
            let expected = rs.pixel_to_value(target_x, &rect);
            assert!(
                (rs.lower_value() - expected).abs() < 1.0,
                "{direction:?}: a horizontal drag must track x, got {} vs {expected}",
                rs.lower_value()
            );

            // Changing y while x is fixed must not change the value.
            let stable = rs.lower_value();
            for y in [-500, 0, 20, 39, 5000] {
                rs.handle_event(&Event::MouseMove { pos: Point::new(target_x, y) });
                assert!(
                    (rs.lower_value() - stable).abs() < f64::EPSILON,
                    "{direction:?}: y={y} must not change a horizontal drag's value"
                );
            }
            rs.handle_event(&Event::MouseRelease { pos: lower_centre, button: 1, modifiers: 0 });
        }
    }

    /// Keyboard, wheel and track-jump give the control a non-pointer path.
    ///
    /// The control used to ignore every key and the wheel, and a press away from a handle was
    /// dropped: a bound could only be moved by grabbing an 8 px disc.
    #[test]
    fn keyboard_wheel_and_track_jump_move_the_active_handle() {
        let rect = Rect::new(0, 0, 200, 40);
        let mut rs = RangeSlider::new(rect);
        rs.set_active_handle(true);

        // Right raises the lower bound by one step.
        rs.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        rs.handle_event(&Event::KeyPress { key: 39, modifiers: 0 });
        assert!((rs.lower_value() - 26.0).abs() < f64::EPSILON);

        // Tab moves the keyboard target to the upper handle.
        rs.handle_event(&Event::KeyPress { key: 9, modifiers: 0 });
        assert!(!rs.active_handle());
        rs.handle_event(&Event::KeyPress { key: 39, modifiers: 0 });
        assert!((rs.upper_value() - 76.0).abs() < f64::EPSILON);

        // Home / End jump the active handle to the bounds.
        rs.handle_event(&Event::KeyPress { key: 36, modifiers: 0 });
        assert!((rs.upper_value() - 26.0).abs() < f64::EPSILON);

        // The wheel steps the active handle.
        let before = rs.upper_value();
        rs.handle_event(&Event::Wheel { delta: Point::new(0, -1), modifiers: 0 });
        assert_ne!(rs.upper_value(), before, "a wheel notch steps the active handle");

        // A press on the track moves the nearer handle there and arms the drag.
        let mut fresh = RangeSlider::new(rect);
        fresh.set_lower_value(20.0);
        fresh.set_upper_value(80.0);
        let target = fresh.value_to_pixel(60.0, &rect);
        fresh.handle_event(&Event::MousePress {
            pos: Point::new(target, 20),
            button: 1,
            modifiers: 0,
        });
        assert!(fresh.is_dragging(), "a track press arms a drag");
        assert!(!fresh.active_handle(), "the nearer (upper) handle was chosen");
        assert!((fresh.upper_value() - 60.0).abs() < 1.5);
    }

    /// The handle cycle ends after both handles, so the control does not trap the tab key.
    #[test]
    fn a_second_tab_press_stops_cycling_the_handles() {
        let rect = Rect::new(0, 0, 200, 40);
        let mut rs = RangeSlider::new(rect);
        rs.set_active_handle(true);

        rs.handle_event(&Event::KeyPress { key: 9, modifiers: 0 });
        assert!(!rs.active_handle(), "the first Tab reaches the other handle");

        rs.handle_event(&Event::KeyPress { key: 9, modifiers: 0 });
        assert!(!rs.active_handle(), "the next Tab is left to focus navigation");
        assert!(!rs.tab_cycle_complete);
    }

    /// Focus marks the active handle so the keyboard target is visible.
    #[test]
    fn focus_marks_the_active_handle() {
        let rect = Rect::new(0, 0, 200, 40);
        let mut rs = RangeSlider::new(rect);
        let resting = crate::widget::svg::render_to_svg(&mut rs);
        rs.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        let focused = crate::widget::svg::render_to_svg(&mut rs);
        assert!(rs.is_focused());
        assert_ne!(focused, resting, "a focused slider must mark its keyboard handle");

        rs.handle_event(&Event::FocusLost);
        assert!(!rs.is_focused());
    }
}
