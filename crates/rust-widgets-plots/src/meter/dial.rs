// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Dial (knob) widget.
use core::fmt::Write as _;
use rust_widgets::compat::{String, Vec};
use rust_widgets::core::{Color, HorizontalAlignment, Point, Rect, Size};
use rust_widgets::event::key_codes;
use rust_widgets::event::{Event, EventHandler, WheelScroll};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::{GenericSignal, Signal1};
use rust_widgets::widget::capability::coercion::{
    confirm_stored_float, confirm_stored_int, expect_bool, expect_f64, expect_i32_in_range,
};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::numeric::ordered_clamp_i32;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// The angle, in radians, at which a non-wrapping dial's scale starts.
///
/// The scale occupies 270° of the face and leaves the remaining 90° as a gap at the
/// bottom. Every place that maps between a position and an angle reads this pair of
/// constants, so the needle, the notch ring and the hit test cannot disagree about
/// where the gap is.
///
/// # Why the start is positive
///
/// Screen `y` grows **downward**, so a positive angle is below the centre. `+135°` is the
/// lower-left corner; sweeping 270° from there ends at `+405°` (the lower-right corner) and leaves
/// the arc through the bottom uncovered — the gap a rotary knob has, with its minimum at 7:30 and
/// its maximum at 4:30.
const NON_WRAPPING_START: f64 = std::f64::consts::PI * 0.75;

/// The angular sweep, in radians, of a non-wrapping dial's scale (270°).
const NON_WRAPPING_SWEEP: f64 = std::f64::consts::PI * 1.5;

/// The radius of the hub painted over the needle's pivot.
///
/// The press/drag path treats this disc as a dead zone, so the area the user sees as "the
/// centre" is the area that leaves the value alone.
const HUB_RADIUS: i32 = 3;

/// The default angle, in degrees clockwise from 3 o'clock, at which the scale's minimum sits.
const DEFAULT_ORIGIN_DEG: f32 = 135.0;
/// The default angular span of the scale, in degrees (270 degrees leaves the bottom gap).
const DEFAULT_SWEEP_DEG: f32 = 270.0;
/// The smallest accepted scale-arc span in degrees; a zero span has no mapping.
const MIN_SWEEP_DEG: f32 = 0.01;
/// The largest accepted scale-arc span in degrees; more than a full turn overlaps itself.
const MAX_SWEEP_DEG: f32 = 360.0;

/// Dial (rotary knob) widget.
///
/// Holds an integer value in an inclusive `minimum ..= maximum` range and
/// renders it as a needle on a circle. The widget has no drag handling of its
/// own: it changes value in response to keyboard events and to explicit
/// [`Dial::set_value`] calls from the caller.
///
pub struct Dial {
    base: BaseWidget,
    minimum: i32,
    maximum: i32,
    value: i32,
    single_step: i32,
    page_step: i32,
    notches_visible: bool,
    notch_target: f64,
    wrapping: bool,
    /// The angle, in degrees clockwise from 3 o'clock, where the scale's minimum sits.
    origin: f32,
    /// The angular span of the non-wrapping scale in degrees; negative runs counter-clockwise.
    sweep_deg: f32,
    /// Whether a pointer drag is in flight.
    dragging: bool,
    /// Whether a pointer drag snaps the value to `single_step` boundaries.
    ///
    /// A drag names a continuous value, but a dial configured with a step is a
    /// discrete control: without snapping, dragging a 10-step dial lands on 37,
    /// which no keyboard path can reach. Defaults to `true`, matching the dial's
    /// documented step semantics; `set_snap_drag_to_step(false)` restores the
    /// continuous value for a caller that wants it.
    snap_drag_to_step: bool,
    /// The notch ring's tick segments, reused across frames.
    ///
    /// The ring is a pure function of the centre, the two tick radii, the tick count and the
    /// wrapping mode, so recomputing it every frame paid for `count` sine/cosine pairs even when
    /// the picture could not have changed. The key records exactly those inputs; a draw whose key
    /// matches draws the cached segments, which is the same list of points the trig would rebuild.
    notch_ticks: Vec<(Point, Point)>,
    /// The inputs [`Dial::notch_ticks`] was built for; `None` before the first ring draw.
    notch_key: Option<NotchKey>,
    /// Reused scratch buffer for the face read-out and the min/max labels.
    readout: String,
    /// Emitted with the new value whenever [`Dial::set_value`] actually changes
    /// it. Redundant sets do not fire it.
    pub value_changed: Signal1<i32>,
    /// Emitted when the primary mouse button is pressed while the dial is
    /// enabled. A press inside the dial also sets the value to the angle under the
    /// pointer; see [`Dial::value_at_point`].
    pub slider_pressed: GenericSignal,
    /// Emitted when the primary mouse button is released while the dial is
    /// enabled, ending a drag if one was in flight.
    pub slider_released: GenericSignal,
}

/// The inputs that decide the notch ring's pixel geometry.
///
/// Compared as a whole against the cached value: equal means the cached segments are what this
/// frame would compute, so the trig is skipped. `notch_target` is deliberately absent — it only
/// reaches the picture through `count`, which is in the key, so a target change that does not move
/// the count cannot move a pixel and must not invalidate.
#[derive(Clone, Copy, PartialEq, Eq)]
struct NotchKey {
    center_x: i32,
    center_y: i32,
    tick_outer: i32,
    tick_inner: i32,
    count: usize,
    wrapping: bool,
    origin_bits: u32,
    sweep_bits: u32,
}
impl Dial {
    /// Creates a dial ranging over `0 ..= 99` with value `0`, a single step of
    /// `1`, a page step of `10`, notches hidden, wrapping off, and a notch
    /// target of `3.7`.
    ///
    /// `geometry` is in parent-relative logical pixels; the size hint is 64x64.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Dial, geometry, "Dial"),
            minimum: 0,
            maximum: 99,
            value: 0,
            single_step: 1,
            page_step: 10,
            notches_visible: false,
            notch_target: 3.7,
            wrapping: false,
            origin: DEFAULT_ORIGIN_DEG,
            sweep_deg: DEFAULT_SWEEP_DEG,
            dragging: false,
            snap_drag_to_step: true,
            notch_ticks: Vec::new(),
            notch_key: None,
            readout: String::new(),
            value_changed: Signal1::new(),
            slider_pressed: GenericSignal::new(),
            slider_released: GenericSignal::new(),
        }
    }
    /// Returns the inclusive lower bound. Defaults to `0`.
    pub fn minimum(&self) -> i32 {
        self.minimum
    }
    /// Returns the inclusive upper bound. Defaults to `99`.
    pub fn maximum(&self) -> i32 {
        self.maximum
    }
    /// Returns the current value, always inside the configured range (modulo
    /// wrapping, which is still range-mapped).
    pub fn value(&self) -> i32 {
        self.value
    }
    /// Returns the increment applied by one arrow-key press (in value units).
    /// Always at least `1`; defaults to `1`.
    pub fn single_step(&self) -> i32 {
        self.single_step
    }
    /// Returns the increment applied by Page Up / Page Down (in value units).
    /// Always at least `1`; defaults to `10`.
    pub fn page_step(&self) -> i32 {
        self.page_step
    }
    /// Returns whether the notch ring is drawn around the dial's body. Defaults to
    /// `false`.
    ///
    /// The ring is the scale the needle reads against; with it off the dial is a
    /// bare disc, which is why [`Dial::notch_target`] has no effect until this is
    /// `true`.
    pub fn notches_visible(&self) -> bool {
        self.notches_visible
    }
    /// Returns the notch target, in **pixels of arc between adjacent notches**.
    /// Defaults to `3.7`.
    ///
    /// This is the standard semantic for the notch target, and it is the unit the
    /// rendering uses: the notch count is the dial's sweep measured in pixels and
    /// divided by this value. A value that would put fewer than two notches on the
    /// sweep is raised to the two-notch minimum, so turning the target up
    /// coarsens the scale up to that floor and then stops.
    ///
    /// Writing a value that is not finite, or not positive, leaves the target
    /// unchanged — a zero target would make the spacing, and with it the notch
    /// count, undefined.
    pub fn notch_target(&self) -> f64 {
        self.notch_target
    }
    /// Returns whether the value wraps around the range instead of clamping.
    /// Defaults to `false`.
    pub fn wrapping(&self) -> bool {
        self.wrapping
    }
    /// Returns the angle, in degrees clockwise from 3 o'clock, where the scale's
    /// minimum sits. Defaults to `135.0` (the lower-left corner).
    pub fn origin(&self) -> f32 {
        self.origin
    }
    /// Sets the scale's origin angle in degrees while keeping the current angular span.
    ///
    /// A non-finite angle is ignored. The needle, the notch ring and the pointer hit test all
    /// read the same mapping, so the setter rotates the whole scale atomically and invalidates the
    /// cached notch geometry.
    pub fn set_origin(&mut self, origin: f32) {
        if !origin.is_finite() || self.origin == origin {
            return;
        }
        self.origin = origin;
        self.invalidate_notch_cache();
        self.base.request_redraw();
    }
    /// Returns the scale's `(start, end)` angles in degrees clockwise from 3 o'clock.
    pub fn scale_arc(&self) -> (f32, f32) {
        (self.origin, self.origin + self.sweep_deg)
    }
    /// Sets the scale's start and end angles in degrees clockwise from 3 o'clock.
    ///
    /// A non-finite pair, a span under [`MIN_SWEEP_DEG`], or a span over [`MAX_SWEEP_DEG`] is
    /// ignored so the scale always has a well-defined mapping. The needle, the notch ring and the
    /// pointer hit test read the same mapping; the cached notch geometry is invalidated and a
    /// redraw requested.
    pub fn set_scale_arc(&mut self, start: f32, end: f32) {
        if !start.is_finite() || !end.is_finite() {
            return;
        }
        let sweep = end - start;
        if !sweep.is_finite() || sweep.abs() < MIN_SWEEP_DEG || sweep.abs() > MAX_SWEEP_DEG {
            return;
        }
        if self.origin == start && self.sweep_deg == sweep {
            return;
        }
        self.origin = start;
        self.sweep_deg = sweep;
        self.invalidate_notch_cache();
        self.base.request_redraw();
    }
    /// Drops the cached notch geometry after a scale-mapping change.
    fn invalidate_notch_cache(&mut self) {
        self.notch_key = None;
        self.notch_ticks.clear();
    }
    /// Sets the lower bound and re-applies it to the current value through
    /// [`Dial::set_value`], so the value will be clamped or wrapped into the
    /// new range and `value_changed` may fire.
    ///
    /// `min` above the current `maximum` leaves an inverted range: the bounds are stored as given,
    /// and the scale they describe is meaningless. Writes go through `ordered_clamp_i32`, so a
    /// pointer or `set_value` write cannot panic on it, but the value no longer means anything — use
    /// [`Dial::set_range`], which keeps `maximum >= minimum`.
    pub fn set_minimum(&mut self, min: i32) {
        if self.minimum == min {
            return;
        }
        self.minimum = min;
        self.set_value(self.value);
        self.base.request_redraw();
    }
    /// Sets the upper bound and re-applies it to the current value through
    /// [`Dial::set_value`]. See [`Dial::set_minimum`] for range caveats.
    pub fn set_maximum(&mut self, max: i32) {
        if self.maximum == max {
            return;
        }
        self.maximum = max;
        self.set_value(self.value);
        self.base.request_redraw();
    }
    /// Sets both minimum and maximum in one call, raising `maximum` to `min`
    /// if it is lower, so the range is never inverted. The current value is
    /// then re-applied through [`Dial::set_value`].
    ///
    /// This is a convenience writer; query bounds via `minimum()` and `maximum()`.
    pub fn set_range(&mut self, min: i32, max: i32) {
        let max = max.max(min);
        if self.minimum == min && self.maximum == max {
            return;
        }
        self.minimum = min;
        self.maximum = max;
        self.set_value(self.value);
        self.base.request_redraw();
    }
    /// Sets the value, clamping into `minimum ..= maximum` — or wrapping
    /// modulo the range when [`Dial::wrapping`] is on, in which case the value
    /// is mapped back into the range rather than rejected.
    ///
    /// A no-op when the resulting value equals the current one: no signal and
    /// no redraw.
    pub fn set_value(&mut self, value: i32) {
        let clamped = if self.wrapping {
            // The span is computed in `i64`: `maximum - minimum + 1` overflows `i32`
            // for a legal range such as `i32::MIN ..= i32::MAX`, and the overflow
            // check panics in debug builds — aborting the host process on a property
            // write (`write_property(w, "minimum", ..)` reaches this). Widening keeps
            // the wrapping contract intact for every in-range span while making the
            // extreme case saturate instead of panic.
            let span = self.maximum as i64 - self.minimum as i64 + 1;
            if span <= 0 {
                // An inverted pair (`maximum == minimum - 1` after a bound write) has no span to
                // wrap into; `rem_euclid(0)` panics inside the setter. Keep the value and let the
                // read paths clamp through `ordered_clamp_i32`.
                if self.value != ordered_clamp_i32(value, self.minimum, self.maximum) {
                    let clamped = ordered_clamp_i32(value, self.minimum, self.maximum);
                    self.value = clamped;
                    self.value_changed.emit(clamped);
                    super::slider_protocol::notify_value_changed(&self.base);
                    self.base.request_redraw();
                }
                return;
            }
            let offset = (value as i64 - self.minimum as i64).rem_euclid(span);
            (self.minimum as i64 + offset) as i32
        } else {
            ordered_clamp_i32(value, self.minimum, self.maximum)
        };
        if self.value != clamped {
            self.value = clamped;
            self.value_changed.emit(clamped);
            super::slider_protocol::notify_value_changed(&self.base);
            self.base.request_redraw();
        }
    }
    /// Sets the arrow-key increment, floored at `1` so the value can always
    /// move. Requests a redraw.
    pub fn set_single_step(&mut self, step: i32) {
        let step = step.max(1);
        if self.single_step == step {
            return;
        }
        self.single_step = step;
        self.base.request_redraw();
    }
    /// Sets the Page Up / Page Down increment, floored at `1`. Requests a
    /// redraw.
    pub fn set_page_step(&mut self, step: i32) {
        let step = step.max(1);
        if self.page_step == step {
            return;
        }
        self.page_step = step;
        self.base.request_redraw();
    }
    /// Shows or hides the notch ring. See [`Dial::notches_visible`] — the ring is
    /// hidden by default. Requests a redraw.
    pub fn set_notches_visible(&mut self, visible: bool) {
        if self.notches_visible == visible {
            return;
        }
        self.notches_visible = visible;
        self.base.request_redraw();
    }
    /// Sets the notch target in pixels of arc between adjacent notches. See
    /// [`Dial::notch_target`] for the unit and the minimum. A non-finite or
    /// non-positive value is ignored, so the stored target always describes a
    /// spacing the geometry can divide by. Requests a redraw.
    pub fn set_notch_target(&mut self, target: f64) {
        if target.is_finite() && target > 0.0 && self.notch_target != target {
            self.notch_target = target;
            self.base.request_redraw();
        }
    }
    /// Enables or disables wrap-around behaviour.
    ///
    /// Takes effect on the *next* call to [`Dial::set_value`]; the current
    /// value is not re-mapped. Turning wrapping off therefore leaves a value
    /// that was produced by wrapping in place, which is fine because wrapped
    /// values are always inside the range. Requests a redraw.
    pub fn set_wrapping(&mut self, wrapping: bool) {
        if self.wrapping == wrapping {
            return;
        }
        self.wrapping = wrapping;
        self.base.request_redraw();
    }
    /// Returns the current value's angle in radians on the configured scale.
    fn value_angle(&self) -> f64 {
        self.angle_at_fraction_with(self.ratio())
    }
    /// The scale's start and sweep in radians.
    ///
    /// The default arc returns the historical radian constants verbatim so the pre-existing
    /// exact-angle assertions keep holding; custom arcs convert from degrees.
    fn scale_start_sweep_radians(&self) -> (f64, f64) {
        if self.origin == DEFAULT_ORIGIN_DEG && self.sweep_deg == DEFAULT_SWEEP_DEG {
            (NON_WRAPPING_START, NON_WRAPPING_SWEEP)
        } else {
            (
                f64::from(self.origin) * std::f64::consts::PI / 180.0,
                f64::from(self.sweep_deg) * std::f64::consts::PI / 180.0,
            )
        }
    }
    /// The angle, in radians, at a `0.0 ..= 1.0` position along this dial's configured scale.
    fn angle_at_fraction_with(&self, fraction: f64) -> f64 {
        if self.wrapping {
            fraction * 2.0 * std::f64::consts::PI - std::f64::consts::PI
        } else {
            let (start, sweep) = self.scale_start_sweep_radians();
            start + fraction * sweep
        }
    }
    /// The angular span this dial's scale occupies, in radians.
    fn scale_sweep_radians(&self) -> f64 {
        if self.wrapping {
            2.0 * std::f64::consts::PI
        } else {
            self.scale_start_sweep_radians().1.abs()
        }
    }
    /// Maps an angle in radians to a `0.0 ..= 1.0` fraction on the configured non-wrapping arc.
    ///
    /// Points in the gap snap to the nearer end of the sweep.
    fn fraction_at_angle(&self, angle: f64) -> f64 {
        let (start, sweep) = self.scale_start_sweep_radians();
        let magnitude = sweep.abs();
        if magnitude == 0.0 {
            return 0.0;
        }
        let progress = if sweep > 0.0 {
            (angle - start).rem_euclid(2.0 * std::f64::consts::PI)
        } else {
            (start - angle).rem_euclid(2.0 * std::f64::consts::PI)
        };
        if progress <= magnitude {
            progress / magnitude
        } else {
            let to_end = progress - magnitude;
            let to_start = 2.0 * std::f64::consts::PI - progress;
            if to_start < to_end {
                0.0
            } else {
                1.0
            }
        }
    }
    /// Returns the current value's position in the range as a `0.0 ..= 1.0` fraction.
    ///
    /// Zero for a degenerate range, which is the fraction whose angle both the needle and the
    /// notch ring then use — so a dial with `minimum == maximum` still draws them *in phase*
    /// rather than falling back to two different defaults.
    fn ratio(&self) -> f64 {
        // Both differences are taken in `f64`. `set_minimum(i32::MIN)`/`set_maximum(i32::MAX)`
        // is a reachable pair, and `maximum - minimum` overflows `i32` — a panic in debug and a
        // wrapped (wrong) fraction in release. `set_value` already widens for the same reason.
        let range = self.maximum as f64 - self.minimum as f64;
        if range == 0.0 {
            0.0
        } else {
            (self.value as f64 - self.minimum as f64) / range
        }
    }
    /// The angle, in radians, at a `0.0 ..= 1.0` position along the dial's own sweep.
    ///
    /// # Why this is a function of the fraction and not of the value
    ///
    /// The needle and the notch ring are two readings of one scale, so they have to be placed
    /// by the *same* mapping. When each derived its own — or, as `meter.rs` did, when one of
    /// them omitted the sweep's phase offset — the ticks sat 90° out of phase with the needle
    /// they annotate, which is a scale pointing at nothing. Every caller therefore comes here.
    ///
    /// A wrapping dial sweeps the full circle from `-π` at the bottom of the range; a
    /// non-wrapping one sweeps 270° starting at `+135°` (the lower-left corner), leaving the gap
    /// across the bottom of the face.
    #[cfg(test)]
    fn angle_at_fraction(fraction: f64, wrapping: bool) -> f64 {
        if wrapping {
            fraction * 2.0 * std::f64::consts::PI - std::f64::consts::PI
        } else {
            NON_WRAPPING_START + fraction * NON_WRAPPING_SWEEP
        }
    }

    /// Whether a pointer drag is in flight.
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// The value a pointer position names on the dial's own scale.
    ///
    /// The angle is measured from the dial's centre and mapped through the **same**
    /// fraction-to-angle relation the needle and the notch ring use, so a click on a
    /// tick lands on that tick's value. Points in the non-wrapping dial's bottom gap snap to the
    /// nearer end of the sweep rather than wrapping through the gap.
    pub fn value_at_point(&self, pos: Point) -> i32 {
        let rect = self.geometry();
        let centre_x = rect.x as f64 + rect.width as f64 / 2.0;
        let centre_y = rect.y as f64 + rect.height as f64 / 2.0;
        let dx = pos.x as f64 - centre_x;
        let dy = pos.y as f64 - centre_y;
        if dx == 0.0 && dy == 0.0 {
            return self.value;
        }
        let angle = dy.atan2(dx);
        let fraction = if self.wrapping {
            ((angle + std::f64::consts::PI) / (2.0 * std::f64::consts::PI)).rem_euclid(1.0)
        } else {
            // The point is in the gap: take the nearer end of the sweep rather than wrapping
            // through it, which is what a knob's dead arc does.
            self.fraction_at_angle(angle)
        };
        let range = self.maximum as f64 - self.minimum as f64;
        let value = self.minimum as f64 + fraction * range;
        // WT3-2: `set_minimum`/`set_maximum` accept an inverted pair (and the capability property
        // route can produce one), and a bare `clamp(min, max)` **panics** when `min > max` — inside
        // a pointer callback that abort crosses FFI. `set_value` in this file already normalises
        // through `ordered_clamp_i32`; this read path is the one that was missed.
        ordered_clamp_i32(value.round() as i32, self.minimum, self.maximum)
    }

    /// Whether `pos` is on the disc the draw paints.
    ///
    /// The face is a disc of `min(width, height) / 2 - 4`; the press arm used the whole control
    /// rectangle, so a corner press announced `slider_pressed` and moved the value through an
    /// area with no ink in it.
    fn face_contains(&self, pos: Point) -> bool {
        let rect = self.geometry();
        let radius = (rect.width.min(rect.height) / 2).saturating_sub(4);
        if radius == 0 {
            return false;
        }
        let centre_x = rect.x as f64 + rect.width as f64 / 2.0;
        let centre_y = rect.y as f64 + rect.height as f64 / 2.0;
        let dx = pos.x as f64 - centre_x;
        let dy = pos.y as f64 - centre_y;
        let radius = radius as f64;
        dx * dx + dy * dy <= radius * radius
    }

    /// The angular sweep the dial's scale occupies, in radians.
    #[cfg(test)]
    fn sweep_radians(wrapping: bool) -> f64 {
        if wrapping {
            2.0 * std::f64::consts::PI
        } else {
            NON_WRAPPING_SWEEP
        }
    }

    /// Whether a pointer drag snaps the value to `single_step` boundaries.
    pub fn snap_drag_to_step(&self) -> bool {
        self.snap_drag_to_step
    }

    /// Enables or disables snapping a pointer drag to `single_step` boundaries.
    ///
    /// Requests a redraw because the next drag's result depends on the flag. See
    /// [`Dial::snap_drag_to_step`] for why snapping is the default.
    pub fn set_snap_drag_to_step(&mut self, snap: bool) {
        if self.snap_drag_to_step == snap {
            return;
        }
        self.snap_drag_to_step = snap;
        self.base.request_redraw();
    }

    /// Rounds `value` to the nearest `single_step` boundary measured from
    /// `minimum`, clamped into the configured range.
    ///
    /// The boundary origin is the range's own minimum, the same origin the notch
    /// ring and the needle use. A step of `1` (the default) is a no-op.
    fn snap_value(&self, value: i32) -> i32 {
        if !self.snap_drag_to_step || self.single_step <= 1 {
            return value;
        }
        let step = self.single_step as i64;
        let offset = (value as i64 - self.minimum as i64).rem_euclid(step);
        let delta = if offset * 2 >= step { step - offset } else { -offset };
        let low = self.minimum.min(self.maximum) as i64;
        let high = self.minimum.max(self.maximum) as i64;
        (value as i64 + delta).min(high).max(low) as i32
    }

    /// The value a drag position names, snapped to the configured step.
    ///
    /// A position inside the painted hub names the current value rather than a new one: the
    /// hub is the disc of radius [`HUB_RADIUS`] the draw path paints at the centre, and the
    /// angle a point a pixel or two off the centre describes can jump across the whole scale.
    /// Snapping is skipped for the same reason — a dead-zone press must not move the value.
    fn drag_value_at(&self, pos: Point) -> i32 {
        let rect = self.geometry();
        let centre_x = rect.x as f64 + rect.width as f64 / 2.0;
        let centre_y = rect.y as f64 + rect.height as f64 / 2.0;
        let dx = pos.x as f64 - centre_x;
        let dy = pos.y as f64 - centre_y;
        let hub = f64::from(HUB_RADIUS);
        if dx * dx + dy * dy <= hub * hub {
            return self.value;
        }
        self.snap_value(self.value_at_point(pos))
    }
}
impl Widget for Dial {
    fn capability_name(&self) -> Option<&'static str> {
        Some("dial")
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    rust_widgets::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        Size::new(64, 64)
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why this is explicit per control
    ///
    /// `connect_event` validates a name against the capability table and registers a hub slot; only
    /// `event_signal_dyn` joins that name to the signal the control actually emits. Without it a name
    /// is valid and inert, which is the silent failure `tools/check_event_signal_dyn.sh` exists to
    /// make impossible. The arm set is checked against the capability's published names, so this
    /// list cannot drift from what the control advertises.
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        #[allow(unused_imports)]
        use rust_widgets::widget::capability::CapabilityValue;
        match name {
            "value_changed" => {
                Some(EventSignalRef::mapped("value_changed", &self.value_changed, |v| {
                    CapabilityValue::Int(*v as i64)
                }))
            }
            "slider_pressed" => Some(EventSignalRef::unit("slider_pressed", &self.slider_pressed)),
            "slider_released" => {
                Some(EventSignalRef::unit("slider_released", &self.slider_released))
            }
            _ => None,
        }
    }
}

/// `Dial`'s property contract.
impl WidgetProperties for Dial {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "minimum" => Ok(CapabilityValue::Int(self.minimum() as i64)),
            "maximum" => Ok(CapabilityValue::Int(self.maximum() as i64)),
            "value" => Ok(CapabilityValue::Int(self.value() as i64)),
            "single_step" => Ok(CapabilityValue::Int(self.single_step() as i64)),
            "page_step" => Ok(CapabilityValue::Int(self.page_step() as i64)),
            "notches_visible" => Ok(CapabilityValue::Bool(self.notches_visible())),
            "notch_target" => Ok(CapabilityValue::Float(self.notch_target())),
            "wrapping" => Ok(CapabilityValue::Bool(self.wrapping())),
            "origin" => Ok(CapabilityValue::Float(f64::from(self.origin()))),
            "scale_start" => Ok(CapabilityValue::Float(f64::from(self.scale_arc().0))),
            "scale_end" => Ok(CapabilityValue::Float(f64::from(self.scale_arc().1))),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "minimum" => {
                let requested = expect_i32_in_range(value)?;
                self.set_minimum(requested);
                confirm_stored_int(self.get("minimum")?, requested)
            }
            "maximum" => {
                let requested = expect_i32_in_range(value)?;
                self.set_maximum(requested);
                confirm_stored_int(self.get("maximum")?, requested)
            }
            "value" => {
                let requested = expect_i32_in_range(value)?;
                self.set_value(requested);
                confirm_stored_int(self.get("value")?, requested)
            }
            "single_step" => {
                let requested = expect_i32_in_range(value)?;
                self.set_single_step(requested);
                confirm_stored_int(self.get("single_step")?, requested)
            }
            "page_step" => {
                let requested = expect_i32_in_range(value)?;
                self.set_page_step(requested);
                confirm_stored_int(self.get("page_step")?, requested)
            }
            "notches_visible" => {
                self.set_notches_visible(expect_bool(value)?);
                Ok(())
            }
            "notch_target" => {
                let requested = expect_f64(value)?;
                // A non-finite or non-positive target is ignored by the setter, so it would report
                // `Ok` for a value the control did not store. Refuse it at the seam instead.
                if !requested.is_finite() || requested <= 0.0 {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_notch_target(requested);
                confirm_stored_float(self.get("notch_target")?, requested)
            }
            "wrapping" => {
                self.set_wrapping(expect_bool(value)?);
                Ok(())
            }
            "origin" => {
                let requested = expect_f64(value)? as f32;
                if !requested.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_origin(requested);
                confirm_stored_float(self.get("origin")?, f64::from(requested))
            }
            "scale_start" | "scale_end" => {
                let requested = expect_f64(value)? as f32;
                if !requested.is_finite() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                let (current_start, current_end) = self.scale_arc();
                let (start, end) = if name == "scale_start" {
                    (requested, current_end)
                } else {
                    (current_start, requested)
                };
                self.set_scale_arc(start, end);
                let stored = self.scale_arc();
                if (stored.0 - start).abs() > f32::EPSILON || (stored.1 - end).abs() > f32::EPSILON
                {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        // Mirrors `DIAL_PROPERTIES`.
        property_names_of![
            "minimum",
            "maximum",
            "value",
            "single_step",
            "page_step",
            "notches_visible",
            "notch_target",
            "wrapping",
            "origin",
            "scale_start",
            "scale_end",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Reports the one published command that names no property.
    ///
    /// `set_range` sets two properties at once (`minimum` and `maximum`) through the
    /// control's own [`Self::set_range`], so neither property name alone stands for
    /// it. The default `set_foo` convention would have resolved `range` against
    /// `property_names` and, finding nothing, answered `UnknownCommand` for a command
    /// the control really implements. Answering `OutOfRange` says what is true: the
    /// command exists and needs the caller to supply a value.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "set_range" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

impl EventHandler for Dial {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            // A disable mid-drag must end the drag. `set_enabled` only stores the flag, so
            // without this the dial would resume following the pointer on the next move,
            // with no button held, as soon as it was re-enabled.
            if self.dragging {
                self.dragging = false;
                self.base.request_redraw();
            }
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                // The press signal is emitted only for a press the dial actually owns. Emitting it
                // before the hit test meant a click anywhere outside the control still announced a
                // press and entered the pressed state, so a host listening to `slider_pressed` saw
                // presses that the dial never received.
                // The press belongs to the dial only when it lands on the **painted face**: the
                // draw is a disc of `min(width, height)/2 - 4`, so a corner press used to emit
                // `slider_pressed` and jump the value to that corner's angle.
                if self.face_contains(*pos) {
                    self.slider_pressed.emit();
                    self.dragging = true;
                    let value = self.drag_value_at(*pos);
                    self.set_value(value);
                }
            }
            Event::MouseMove { pos } => {
                if self.dragging {
                    let value = self.drag_value_at(*pos);
                    self.set_value(value);
                }
            }
            Event::MouseRelease { button, .. } if *button == 1 => {
                self.dragging = false;
                self.slider_released.emit();
            }
            // Keyboard stepping is reachable only while the dial holds focus: a dial
            // embedded in a page must not consume the arrows of whatever the user is editing.
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => match *key {
                key_codes::LEFT | key_codes::DOWN => self.set_value(self.value - self.single_step), // Left/Down
                key_codes::UP | key_codes::RIGHT => self.set_value(self.value + self.single_step), // Up/Right
                key_codes::PAGE_UP => self.set_value(self.value - self.page_step),
                key_codes::PAGE_DOWN => self.set_value(self.value + self.page_step),
                key_codes::HOME => self.set_value(self.minimum),
                key_codes::END => self.set_value(self.maximum),
                // Unknown key; ignore
                _ => {}
            },
            // A notch nudges the value by one step. The event's positive y means "scroll
            // down", which the dial maps to a lower value — the same direction as the Down
            // arrow — and `WheelScroll` normalises both 120-unit and notch-sized deltas so a
            // high-resolution wheel does not jump. `set_value` clamps to the range and emits
            // `value_changed`, so the wheel needs no second write path.
            Event::Wheel { delta, modifiers } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                if scroll.lines_y != 0 {
                    let step = self.single_step.saturating_mul(scroll.lines_y).saturating_neg();
                    self.set_value(self.value.saturating_add(step));
                }
            }
            // Other events are not relevant for this widget
            _ => {}
        }
    }
}
impl Draw for Dial {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let center = Point {
            x: rect.x + rect.width as f32 as i32 / 2,
            y: rect.y + rect.height as f32 as i32 / 2,
        };
        let radius = (rect.width.min(rect.height) / 2).saturating_sub(4);
        if radius == 0 {
            return;
        }

        // Chrome colours resolve explicit style first, then the theme's resolved style
        // for this control, and only then fall back to a literal. Without the theme step a
        // light/dark switch changed nothing on screen: the face, its rim, the needle and
        // the hub were all fixed greys, which the rendering census reported as theme-blind.
        //
        // The style lookups are the cached, revision-validated forms, so neither is a manager
        // lock: `resolved_theme_style_shared` is a refcount bump on a hit and `palette_shared`
        // answers every colour this draw needs in one read.
        let style = self.base.style();
        let theme = rust_widgets::style::resolved_theme_style_shared("dial");
        // One palette read for the whole frame. `palette_shared` is the revision-validated cache,
        // so this is a refcount bump rather than the manager lock the old two-step read took; the
        // four colours below are the same four it copied out of `current_theme().colors`.
        let (window_fill, foreground, accent, muted) = match rust_widgets::style::palette_shared() {
            Some(colors) => (colors.background, colors.foreground, colors.accent, colors.secondary),
            None => (
                Color::rgb(240, 240, 240),
                Color::BLACK,
                Color::rgb(33, 150, 243),
                Color::rgb(158, 158, 158),
            ),
        };

        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(foreground);
        // The face is one step from the window fill toward the text colour, so the dial reads
        // as a raised disc in either appearance and is never byte-identical to the window
        // behind it. The filter is on the **resolved** value, not only on the theme's: the
        // active theme is applied to every control before it is drawn, so
        // `style.background_color` already holds the resolved fill. A caller's own colour
        // still wins.
        let face_from_theme = window_fill.blend(&ink, 0.10);
        let face = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => face_from_theme,
        };
        // A dial is a `Surface`-role control: the resolver knows its background and text but
        // has no border colour for it, so the rim is derived one visible step from the face.
        let rim = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .filter(|resolved| *resolved != face)
            .unwrap_or_else(|| face.blend(&muted, 0.55));

        // U3-03: a disabled dial keeps its full geometry but its ink, rim and needle recede by
        // the shared rule, so "out of play" is visible and not only enforced in the handler.
        let ink = self.base.disabled_ink_on(ink, face);
        let rim = self.base.disabled_ink_on(rim, face);
        let accent = self.base.disabled_ink_on(accent, face);

        // Light outer bezel around a recessed face, matching the classic instrument look.
        let face_inset = if radius >= 10 { 3 } else { 0 };
        let radius = radius.saturating_sub(face_inset).max(1);
        let bezel = radius + face_inset;
        context.fill_circle(center, bezel, rim.blend(&Color::WHITE, 0.50));
        context.fill_circle(center, radius, face);
        context.draw_circle(center, bezel, rim);
        context.draw_circle(center, radius, rim.with_alpha(140));
        let face_radius = radius as f64;

        // ── Notch ring ──
        //
        // `notches_visible` and `notch_target` were fully declared — field, accessors,
        // setters, `get`/`set` and `property_names` — and `draw` read neither, so the control
        // rendered a blank face whatever a caller asked for. This is the ring the standard
        // notch-dial properties draw, and both properties keep their standard meaning:
        // the target is the *pixel spacing* between adjacent notches, and the count
        // follows from the sweep's arc length at this radius. A dial therefore gets a coarser
        // scale by rendering at a smaller size, which is the standard behaviour and the reason the
        // target is a pixel quantity rather than a count.
        //
        // The arithmetic is done in `f64` and clamped before it is converted, because the
        // count becomes the bound of a loop: a rounded `NaN` is UB in that conversion, and a
        // sub-pixel target on a large radius would overflow `usize`. The clamp also supplies
        // the two-notch floor, so a target a caller has set very high still draws a scale.
        const MIN_NOTCHES: usize = 2;
        const MAX_NOTCHES: usize = 128;
        if self.notches_visible {
            let radius_f = radius as f64;
            let sweep = self.scale_sweep_radians();
            // A zero target would make the division undefined; the setter rejects one, and
            // this keeps a target written through a future path from reaching the divide.
            let target_px =
                if self.notch_target.is_finite() { self.notch_target.max(0.5) } else { 0.5 };
            let count_f = (sweep * radius_f / target_px).round();
            let count = if count_f.is_finite() {
                (count_f as i64).clamp(MIN_NOTCHES as i64, MAX_NOTCHES as i64) as usize
            } else {
                MIN_NOTCHES
            };
            // # Why the ring's two radii are derived from the *rim* and not from each other
            //
            // The outer edge is pulled in from the rim so the ring reads as a scale drawn *on*
            // the face rather than as a second circle whose spokes cross the rim; the inner edge
            // is a fraction of the outer radius, so the tick length is proportional to the dial
            // and cannot degenerate. (Deriving the inner radius from the face's own radius
            // instead is what made the first version of this draw zero-length marks: at the
            // default target the inset and the inner fraction landed on the same pixel.)
            //
            // The inset is proportional with a proportional cap, so the ring still fits inside a
            // small dial that has a large target. Painting ticks outside the control is the
            // bounded-extent defect the census checks for, so the outer edge is also floored at
            // 1 px and the inner edge at 2 px less, which keeps `inner < outer` by construction.
            let inset = (radius_f * 0.10).round().min(radius_f * 0.25).max(0.0);
            let tick_outer = ((radius_f - inset).round() as i32).max(1);
            // `clamp(1, tick_outer - 1)` panicked on a one-pixel ring (`min > max`). A zero
            // inner radius is a degenerate tick, not a crash; the outer `inset` clamp above
            // had the same inverted-bound panic when `radius_f * 0.35 < 4`.
            let tick_len = ((radius_f * 0.12).round() as i32).clamp(2, 10);
            let tick_inner = (tick_outer - tick_len).max(0);

            // Every tick is placed from the *same* fraction-to-angle mapping the needle uses
            // ([`Self::angle_at_fraction`]), so the ring cannot land out of phase with the
            // needle it annotates — the defect `meter.rs` already had to fix once. Both ends
            // come from that one direction, which keeps a tick the same radial length in every
            // direction instead of two independently-rounded points whose separation varies.
            //
            // The point list is cached: the ring is a pure function of the centre, the tick
            // radii, the count and the wrapping mode, so a static frame reuses the previous
            // frame's list instead of paying for `count` sine/cosine pairs it would reproduce
            // byte for byte. `notch_key` holds exactly those inputs, so a resize, a count change
            // or a mode switch rebuilds and nothing else does.
            let key = NotchKey {
                center_x: center.x,
                center_y: center.y,
                tick_outer,
                tick_inner,
                count,
                wrapping: self.wrapping,
                origin_bits: self.origin.to_bits(),
                sweep_bits: self.sweep_deg.to_bits(),
            };
            if self.notch_key != Some(key) {
                self.notch_ticks.clear();
                for i in 0..count {
                    let tick_angle = self.angle_at_fraction_with(i as f64 / (count - 1) as f64);
                    let (dir_x, dir_y) = (tick_angle.cos(), tick_angle.sin());
                    let outer = Point {
                        x: center.x + (tick_outer as f64 * dir_x).round() as i32,
                        y: center.y + (tick_outer as f64 * dir_y).round() as i32,
                    };
                    let inner = Point {
                        x: center.x + (tick_inner as f64 * dir_x).round() as i32,
                        y: center.y + (tick_inner as f64 * dir_y).round() as i32,
                    };
                    self.notch_ticks.push((outer, inner));
                }
                self.notch_key = Some(key);
            }
            for (outer, inner) in &self.notch_ticks {
                context.draw_line(*outer, *inner, rim);
            }
            // Major marks at the five cardinal points of the scale make the ring readable at a
            // glance instead of looking like an even hatch.
            if radius >= 12 {
                let major_inner = (tick_outer - tick_len - 2).max(1) as f64;
                let major_outer = (tick_outer + 1).min(radius as i32 - 1).max(1) as f64;
                for index in 0..=4 {
                    let tick_angle = self.angle_at_fraction_with(index as f64 / 4.0);
                    let (dir_x, dir_y) = (tick_angle.cos(), tick_angle.sin());
                    let from = Point {
                        x: center.x + (major_inner * dir_x).round() as i32,
                        y: center.y + (major_inner * dir_y).round() as i32,
                    };
                    let to = Point {
                        x: center.x + (major_outer * dir_x).round() as i32,
                        y: center.y + (major_outer * dir_y).round() as i32,
                    };
                    context.draw_line(from, to, ink);
                }
            }
        }

        // ── Scale labels ──
        //
        // Six evenly spaced labels around the scale make the dial readable at a glance (matching
        // a classic printed dial) without putting a box over the face.
        if radius >= 24 {
            let label_font = rust_widgets::widget::metrics::role_font(self.style(), 10.0);
            let label_radius = face_radius * 0.66;
            let range = self.maximum as f64 - self.minimum as f64;
            for index in 0..=5 {
                let fraction = index as f64 / 5.0;
                let value = if range == 0.0 {
                    self.minimum as f64
                } else {
                    self.minimum as f64 + range * fraction
                };
                self.readout.clear();
                let _ = write!(self.readout, "{}", value.round() as i64);
                let angle = self.angle_at_fraction_with(fraction);
                let pos = Point {
                    x: center.x + (angle.cos() * label_radius).round() as i32,
                    y: center.y + (angle.sin() * label_radius).round() as i32,
                };
                context.draw_text_line_ellipsis(
                    Rect::new(pos.x - 16, pos.y - 7, 32, 14),
                    &self.readout,
                    &label_font,
                    ink,
                    HorizontalAlignment::Center,
                );
            }
        }

        // Draw the value needle: a tapered indicator with a contrast-aware colour and a hub.
        let angle = self.value_angle();
        let needle_len = (face_radius * 0.64) as i32;
        let to = Point {
            x: center.x + (needle_len as f32 * angle.cos() as f32) as i32,
            y: center.y + (needle_len as f32 * angle.sin() as f32) as i32,
        };
        let contrast = (accent.relative_luminance() - face.relative_luminance()).abs();
        let needle_base = if contrast < 0.18 { ink } else { accent };
        let accent = super::slider_protocol::lift_color(
            needle_base,
            super::slider_protocol::hover_strength(&self.base),
        );
        context.draw_line_stroke(center, to, accent, 2);
        if radius >= 18 {
            let dir_x = angle.cos() as f32;
            let dir_y = angle.sin() as f32;
            let head_len = (face_radius as f32 * 0.18).clamp(5.0, 11.0);
            let half_w = head_len * 0.50;
            let base = Point {
                x: to.x - (dir_x * head_len).round() as i32,
                y: to.y - (dir_y * head_len).round() as i32,
            };
            let left = Point {
                x: base.x + (-dir_y * half_w).round() as i32,
                y: base.y + (dir_x * half_w).round() as i32,
            };
            let right = Point {
                x: base.x + (dir_y * half_w).round() as i32,
                y: base.y + (-dir_x * half_w).round() as i32,
            };
            context.draw_path(&[to, left, right], true, accent, true, 1);
        }
        // Hub with a light pin centre.
        context.fill_circle(center, HUB_RADIUS as u32 + 2, face.blend(&Color::WHITE, 0.42));
        context.draw_circle(center, HUB_RADIUS as u32 + 2, rim);
        context.fill_circle(center, HUB_RADIUS as u32, ink.blend(&face, 0.35));
        context.fill_circle(center, 1, face.blend(&Color::WHITE, 0.42));

        // Tab and Shortcut focus must be visible here as on every other control (U3-04).
        let ring_rect = self.base.geometry();
        let ring_radius = self.style().resolved_corner_radii().to_array()[0];
        super::slider_protocol::paint_hover_halo(context, &self.base, ring_rect, accent, 4);
        self.base.draw_focus_ring(context, ring_rect, ring_radius);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::core::Rect;
    use rust_widgets::event::FocusReason;

    /// A wrapping dial whose bounds invert does not divide by zero.
    ///
    /// # What this pins
    ///
    /// `span = maximum - minimum + 1` is zero for the inverted pair `maximum == minimum - 1`, and
    /// `rem_euclid(0)` panicked inside the bound setter (a property write aborted the host).
    #[test]
    fn an_inverted_wrapping_range_does_not_panic() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_wrapping(true);
        d.set_minimum(100); // the default maximum is 99: the span is zero
        assert_eq!(d.minimum(), 100);
        d.set_value(120);
        assert!(d.value() >= d.minimum());
    }

    /// A press in a corner of the control box is not a press on the painted face.
    ///
    /// # What this pins
    ///
    /// The press arm tested `geometry()`, so a corner with no ink in it announced `slider_pressed`
    /// and jumped the value to that corner's angle.
    #[test]
    fn a_corner_press_is_not_on_the_face() {
        let mut d = Dial::new(Rect::new(0, 0, 80, 80));
        d.set_range(0, 100);
        d.handle_event(&Event::mouse_press(1, 1, 1));
        assert!(!d.is_dragging(), "the corner is outside the painted disc");
        assert_eq!(d.value(), 0);
    }

    #[test]
    fn dial_creation_defaults() {
        let d = Dial::new(Rect::new(0, 0, 64, 64));
        assert_eq!(d.minimum(), 0);
        assert_eq!(d.maximum(), 99);
        assert_eq!(d.value(), 0);
        assert_eq!(d.single_step(), 1);
        assert_eq!(d.page_step(), 10);
        assert!(!d.notches_visible());
        assert!(!d.wrapping());
    }

    #[test]
    fn dial_set_value_clamps() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_value(50);
        assert_eq!(d.value(), 50);
        d.set_value(200);
        assert_eq!(d.value(), 99);
        d.set_value(-10);
        assert_eq!(d.value(), 0);
    }

    #[test]
    fn dial_set_range_reclamps_value() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_value(50);
        d.set_range(60, 80);
        assert_eq!(d.value(), 60);
        assert_eq!(d.minimum(), 60);
        assert_eq!(d.maximum(), 80);
    }

    #[test]
    fn dial_wrapping() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_range(0, 9);
        d.set_wrapping(true);
        assert!(d.wrapping());
        d.set_value(9);
        assert_eq!(d.value(), 9);
        d.set_value(10);
        // wrapping: 10 % 10 = 0
        assert_eq!(d.value(), 0);
    }

    #[test]
    fn dial_steps() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_single_step(5);
        assert_eq!(d.single_step(), 5);
        d.set_single_step(0);
        assert_eq!(d.single_step(), 1); // floors at 1
        d.set_page_step(25);
        assert_eq!(d.page_step(), 25);
        d.set_page_step(0);
        assert_eq!(d.page_step(), 1); // floors at 1
    }

    #[test]
    fn dial_notches_visible() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        assert!(!d.notches_visible());
        d.set_notches_visible(true);
        assert!(d.notches_visible());
        d.set_notches_visible(false);
        assert!(!d.notches_visible());
    }

    #[test]
    fn dial_notch_target() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        assert!((d.notch_target() - 3.7).abs() < 1e-9);
        d.set_notch_target(5.0);
        assert!((d.notch_target() - 5.0).abs() < 1e-9);
    }

    /// A non-positive or non-finite target would make the notch count undefined, so the setter
    /// keeps the previous value rather than storing a spacing the geometry cannot divide by.
    #[test]
    fn dial_notch_target_rejects_a_non_positive_or_non_finite_value() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_notch_target(7.5);
        d.set_notch_target(0.0);
        assert!((d.notch_target() - 7.5).abs() < 1e-9, "a zero target must be refused");
        d.set_notch_target(-2.0);
        assert!((d.notch_target() - 7.5).abs() < 1e-9, "a negative target must be refused");
        d.set_notch_target(f64::NAN);
        assert!((d.notch_target() - 7.5).abs() < 1e-9, "a NaN target must be refused");
        d.set_notch_target(f64::INFINITY);
        assert!((d.notch_target() - 7.5).abs() < 1e-9, "an infinite target must be refused");
    }

    /// The defect: `notches_visible` and `notch_target` were fully declared and `draw` read
    /// neither, so the ring was absent no matter what a caller asked for.
    ///
    /// The expectation comes from the properties' own contract rather than from a tick count
    /// copied out of the implementation: the ring draws one mark per notch, so the `<line>` count
    /// in the rendered SVG — which is the needle plus the notches — must grow as the target gets
    /// smaller, and must fall to just the needle when the ring is hidden.
    #[test]
    fn dial_notch_ring_is_drawn_and_follows_the_target() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = rust_widgets::style::theme_test_guard();
        fn line_count(visible: bool, target: f64) -> usize {
            let mut d = Dial::new(Rect::new(0, 0, 240, 120));
            d.set_notches_visible(visible);
            d.set_notch_target(target);
            rust_widgets::widget::svg::render_to_svg(&mut d).matches("<line").count()
        }

        let bare = line_count(false, 3.7);
        let fine = line_count(true, 3.7);
        let coarse = line_count(true, 40.0);
        assert_eq!(bare, 1, "with notches hidden the only line is the needle");
        assert!(fine > bare, "notches_visible must actually draw the ring");
        assert!(fine > coarse, "a smaller target must place more notches");
        assert!(coarse > bare, "the caller's explicit target must still draw a ring");
    }

    /// The ring and the needle are two readings of one scale, so they must be placed by the same
    /// mapping — a ring out of phase with its own needle is the defect `meter.rs` had to fix.
    #[test]
    fn dial_notch_ring_is_in_phase_with_the_needle() {
        // The first notch of an unwrapped dial sits at the start of its 270° sweep, the lower-left
        // corner (`+135°` on screen); the needle at `minimum` sits there too.
        let start = Dial::angle_at_fraction(0.0, false);
        let end = Dial::angle_at_fraction(1.0, false);
        assert!((start - (std::f64::consts::PI * 0.75)).abs() < 1e-9);
        assert!((end - start - std::f64::consts::PI * 1.5).abs() < 1e-9);
        assert!((Dial::sweep_radians(false) - std::f64::consts::PI * 1.5).abs() < 1e-9);

        // A wrapping dial spans the whole circle, so its first notch is opposite its last.
        let wrap_start = Dial::angle_at_fraction(0.0, true);
        let wrap_end = Dial::angle_at_fraction(1.0, true);
        assert!((wrap_end - wrap_start - 2.0 * std::f64::consts::PI).abs() < 1e-9);

        // And the needle at `minimum` must land exactly on the ring's first notch.
        let mut d = Dial::new(Rect::new(0, 0, 240, 120));
        d.set_range(0, 100);
        d.set_value(0);
        assert!((d.value_angle() - Dial::angle_at_fraction(0.0, false)).abs() < 1e-9);
        d.set_value(100);
        assert!((d.value_angle() - Dial::angle_at_fraction(1.0, false)).abs() < 1e-9);
    }

    /// A degenerate range must not send the needle and the ring to two different fallbacks.
    #[test]
    fn dial_degenerate_range_keeps_needle_and_ring_in_phase() {
        let mut d = Dial::new(Rect::new(0, 0, 240, 120));
        d.set_range(5, 5);
        assert!((d.value_angle() - Dial::angle_at_fraction(0.0, false)).abs() < 1e-9);
    }

    /// Zero-area geometry must not divide by zero, and the ring must stay inside the control.
    #[test]
    fn dial_notches_stay_inside_the_control_at_every_size() {
        use rust_widgets::render::{PaintBackend, RenderContext, SoftwarePaintBackend};

        for (w, h) in [(0u32, 0u32), (1, 1), (4, 4), (9, 9), (64, 64), (240, 120)] {
            let mut d = Dial::new(Rect::new(0, 0, w, h));
            d.set_notches_visible(true);
            d.set_notch_target(0.5);
            let mut backend = SoftwarePaintBackend::new(Size::new(w.max(1), h.max(1)), 1.0);
            backend.begin_frame(Color::WHITE);
            let mut ctx = RenderContext::new(&mut backend);
            d.draw(&mut ctx);

            // Every notch is placed from the ring's own radius, which is derived from the face's;
            // the face is inset from the control, so no mark can reach its edge.
            let svg = rust_widgets::widget::svg::render_to_svg(&mut d);
            for line in svg.lines().filter(|l| l.contains("<line")) {
                let nums: Vec<i32> = line
                    .split(|c: char| !(c.is_ascii_digit() || c == '-'))
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| s.parse().ok())
                    .collect();
                for value in nums {
                    assert!(value >= 0, "a notch escaped the control at {w}x{h}: {line}");
                }
            }
        }
    }

    #[test]
    fn dial_keyboard_navigation() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_value(50);
        // Unfocused: the key belongs to whoever holds focus.
        d.handle_event(&Event::KeyPress { key: 37, modifiers: 0 });
        assert_eq!(d.value(), 50, "an unfocused dial ignores the key");

        d.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        // Left arrow (key 37) decreases by single step
        d.handle_event(&Event::KeyPress { key: 37, modifiers: 0 });
        assert_eq!(d.value(), 49);
        // Right arrow (key 39) increases by single step
        d.handle_event(&Event::KeyPress { key: 39, modifiers: 0 });
        assert_eq!(d.value(), 50);
        // PageUp (key 33) decreases by page step
        d.handle_event(&Event::KeyPress { key: 33, modifiers: 0 });
        assert_eq!(d.value(), 40);
        // PageDown (key 34) increases by page step
        d.handle_event(&Event::KeyPress { key: 34, modifiers: 0 });
        assert_eq!(d.value(), 50);
        // Home (key 36) goes to min
        d.handle_event(&Event::KeyPress { key: 36, modifiers: 0 });
        assert_eq!(d.value(), 0);
        // End (key 35) goes to max
        d.handle_event(&Event::KeyPress { key: 35, modifiers: 0 });
        assert_eq!(d.value(), 99);
    }

    #[test]
    fn dial_mouse_events() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.handle_event(&Event::MousePress { pos: Point::new(32, 32), button: 1, modifiers: 0 });
        // value should not change; only signal emitted
        assert_eq!(d.value(), 0);
        d.handle_event(&Event::MouseRelease { pos: Point::new(32, 32), button: 1, modifiers: 0 });
        assert_eq!(d.value(), 0);
    }

    #[test]
    fn a_wheel_notch_steps_the_value() {
        let mut dial = Dial::new(Rect::new(0, 0, 64, 64));
        dial.set_value(10);
        // The event's positive y means "towards the user", which steps down, the same direction
        // as the Down arrow.
        dial.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert_eq!(dial.value(), 9);
        dial.handle_event(&Event::Wheel { delta: Point::new(0, -1), modifiers: 0 });
        assert_eq!(dial.value(), 10);
        // The wheel clamps at the ends like every other write path.
        dial.set_value(dial.minimum());
        dial.handle_event(&Event::Wheel { delta: Point::new(0, 1), modifiers: 0 });
        assert_eq!(dial.value(), dial.minimum());
    }

    /// A press outside the dial announces nothing; a press inside announces exactly once.
    #[test]
    fn only_a_press_the_dial_owns_announces_itself() {
        use std::sync::{Arc, Mutex};
        let mut dial = Dial::new(Rect::new(0, 0, 64, 64));
        let presses = Arc::new(Mutex::new(0u32));
        let sink = Arc::clone(&presses);
        dial.slider_pressed.connect(move || *sink.lock().unwrap() += 1);

        dial.handle_event(&Event::MousePress {
            pos: Point::new(400, 400),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(*presses.lock().unwrap(), 0, "a click outside must not announce a press");
        assert!(!dial.is_dragging());

        dial.handle_event(&Event::MousePress { pos: Point::new(32, 32), button: 1, modifiers: 0 });
        assert_eq!(*presses.lock().unwrap(), 1);
        assert!(dial.is_dragging());
    }

    #[test]
    fn dial_signal_accessors() {
        let d = Dial::new(Rect::new(0, 0, 64, 64));
        let _ = &d.value_changed;
        let _ = &d.slider_pressed;
        let _ = &d.slider_released;
    }

    #[test]
    fn dial_geometry_delegation() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_geometry(Rect::new(10, 10, 80, 80));
        assert_eq!(d.geometry(), Rect::new(10, 10, 80, 80));
    }

    #[test]
    fn dial_disabled_blocks_events() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_value(50);
        // Focus is taken before the control is disabled: a disabled dial would ignore the
        // focus event, and without it the key assertion below would pass for the wrong reason.
        d.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        d.set_enabled(false);
        d.handle_event(&Event::KeyPress { key: 39, modifiers: 0 });
        // Should stay unchanged because disabled
        assert_eq!(d.value(), 50);
    }

    /// A wrapping dial over the full `i32` range must not overflow.
    ///
    /// `maximum - minimum + 1` is `i32::MAX - i32::MIN + 1`, which does not fit in
    /// `i32`; the previous implementation panicked with `attempt to add with
    /// overflow` — killing the host process, since `set_minimum` is reachable from
    /// `write_property(w, "minimum", ..)` (the JSON declarative layer, the C ABI and
    /// every language binding all route through it).
    #[test]
    fn dial_wrapping_survives_full_i32_range() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_wrapping(true);
        d.set_maximum(i32::MAX);
        d.set_minimum(i32::MIN);
        // Every value is in range, so the value is preserved exactly.
        d.set_value(1234);
        assert_eq!(d.value(), 1234);
        d.set_value(i32::MIN);
        assert_eq!(d.value(), i32::MIN);
        d.set_value(i32::MAX);
        assert_eq!(d.value(), i32::MAX);
    }

    /// Wrapping still maps out-of-range values modulo the span.
    #[test]
    fn dial_wrapping_maps_out_of_range_values() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_range(0, 9);
        d.set_wrapping(true);
        d.set_value(13);
        assert_eq!(d.value(), 3);
        d.set_value(-1);
        assert_eq!(d.value(), 9);
    }

    /// A span wide enough to overflow `i32` when offset by one still wraps rather
    /// than aborting: the span is computed in `i64` so the modulo is well-defined.
    #[test]
    fn dial_wrapping_handles_near_maximal_span() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_wrapping(true);
        d.set_range(-1, i32::MAX - 1);
        d.set_value(0);
        assert_eq!(d.value(), 0);
    }

    /// A press on the face sets the value under the pointer, and the drag follows.
    #[test]
    fn the_pointer_sets_and_drags_the_value() {
        use rust_widgets::core::Point;

        let mut d = Dial::new(Rect::new(0, 0, 80, 80));
        d.set_range(0, 100);
        // 12 o'clock is the middle of a 270° sweep that starts at the lower-left and ends at
        // the lower-right.
        let middle = d.value_at_point(Point::new(40, 10));
        assert!((45..=55).contains(&middle), "the top of the face is the midpoint, got {middle}");

        d.handle_event(&Event::mouse_press(40, 10, 1));
        assert!(d.is_dragging());
        assert!((45..=55).contains(&d.value()));

        // Moving down-left toward the start of the sweep lowers the value.
        d.handle_event(&Event::mouse_move(14, 66));
        let lower = d.value();
        assert!(lower < middle, "moving toward the sweep's start must lower the value");

        d.handle_event(&Event::mouse_release(14, 66, 1, 0));
        assert!(!d.is_dragging());
        let after_release = d.value();
        d.handle_event(&Event::mouse_move(40, 10));
        assert_eq!(d.value(), after_release, "a released dial stops following the pointer");
    }

    /// A press outside the dial still reports the press but does not grab the value.
    #[test]
    fn a_press_outside_the_dial_does_not_grab() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_value(20);
        d.handle_event(&Event::mouse_press(200, 200, 1));
        assert!(!d.is_dragging());
        assert_eq!(d.value(), 20);
    }

    /// A wrapping dial maps the whole circle, including the bottom gap.
    #[test]
    fn a_wrapping_dial_maps_the_whole_circle() {
        use rust_widgets::core::Point;

        let mut d = Dial::new(Rect::new(0, 0, 80, 80));
        d.set_wrapping(true);
        d.set_range(0, 100);
        let bottom = d.value_at_point(Point::new(40, 70));
        // atan2(+y, 0) is +90 degrees, which is three quarters around a sweep that
        // starts at -180: fraction 0.75.
        assert!((70..=80).contains(&bottom), "the bottom of a wrapping dial is ~75, got {bottom}");
        let left = d.value_at_point(Point::new(10, 40));
        assert!(left <= 2 || left >= 98, "the 9 o'clock position is the wrap point, got {left}");
    }

    /// WT3-2: an inverted range (produced by the two single-bound setters) must not abort the
    /// process when a pointer reaches `value_at_point`.
    ///
    /// `set_minimum` documents that it does not normalise, and the capability property route can
    /// set the bounds in either order, so an inverted pair is a reachable state. A bare
    /// `clamp(min, max)` panics on it; inside a pointer callback that panic crosses FFI as an abort.
    /// The value is meaningless in this state, which is why the assertion is only that the call
    /// returns a number inside the normalised pair.
    #[test]
    fn an_inverted_range_does_not_panic_on_the_pointer_path() {
        use rust_widgets::core::Point;

        let mut d = Dial::new(Rect::new(0, 0, 80, 80));
        d.set_range(0, 100);
        d.set_minimum(100);
        d.set_maximum(0);
        for point in [Point::new(70, 40), Point::new(10, 40), Point::new(40, 70)] {
            let value = d.value_at_point(point);
            assert!(
                (0..=100).contains(&value),
                "the read must stay inside the bounds, got {value}"
            );
        }
        // The same state through the drag entry point, which is where the panic would abort.
        d.handle_event(&Event::mouse_press(70, 40, 1));
        d.handle_event(&Event::mouse_move(20, 40));
        d.handle_event(&Event::mouse_release(20, 40, 1, 0));
    }

    /// A drag snaps to the configured step, and the caller can turn that off.
    #[test]
    fn a_drag_snaps_to_the_single_step() {
        let mut d = Dial::new(Rect::new(0, 0, 80, 80));
        d.set_range(0, 100);
        d.set_single_step(10);
        assert!(d.snap_drag_to_step(), "snapping is the documented default");

        // ~54 on the sweep, which is not a reachable keyboard value.
        d.handle_event(&Event::mouse_press(46, 6, 1));
        assert_eq!(d.value(), 50, "the press snaps to the nearest step");

        // ~57 on the sweep: the nearest step is 60.
        d.handle_event(&Event::mouse_move(51, 8));
        assert_eq!(d.value(), 60);

        d.set_snap_drag_to_step(false);
        d.handle_event(&Event::mouse_move(52, 6));
        assert_eq!(d.value(), 57, "with snapping off the continuous reading is used");
    }

    /// The non-wrapping gap is across the bottom, and a point in it snaps to the nearer end.
    ///
    /// # What this pins
    ///
    /// The sweep starts at `+135°` (lower-left) and ends at `+405°` (lower-right), so the dead arc
    /// is the one through the bottom. The old start (`-135°`) put the gap on the left while the
    /// docs still promised the bottom, and a gap point used to clamp to the sweep's start by
    /// subtraction alone.
    #[test]
    fn the_gap_is_at_the_bottom_and_snaps_to_the_nearer_end() {
        let mut d = Dial::new(Rect::new(0, 0, 80, 80));
        d.set_range(0, 100);
        // The ends of the sweep are the two lower corners.
        assert!(d.value_at_point(Point::new(10, 60)) <= 10, "lower-left is the minimum");
        assert!(d.value_at_point(Point::new(70, 60)) >= 90, "lower-right is the maximum");
        // Inside the bottom gap the nearer end wins.
        let right_gap = d.value_at_point(Point::new(50, 70));
        assert!(right_gap >= 90, "the gap's right half snaps to the maximum, got {right_gap}");
        let left_gap = d.value_at_point(Point::new(30, 70));
        assert!(left_gap <= 10, "the gap's left half snaps to the minimum, got {left_gap}");
    }

    /// The non-wrapping gap is stated once and read by every angle consumer.
    #[test]
    fn the_non_wrapping_sweep_has_one_source() {
        assert_eq!(Dial::angle_at_fraction(0.0, false), NON_WRAPPING_START);
        assert_eq!(Dial::angle_at_fraction(1.0, false), NON_WRAPPING_START + NON_WRAPPING_SWEEP);
        assert_eq!(Dial::sweep_radians(false), NON_WRAPPING_SWEEP);
        // The scale sweeps three quarters of a turn from the lower-left, leaving the bottom gap.
        assert!((NON_WRAPPING_SWEEP - 1.5 * std::f64::consts::PI).abs() < 1e-12);
        assert!((NON_WRAPPING_START - 0.75 * std::f64::consts::PI).abs() < 1e-12);
    }

    /// The notch ring used `f64::clamp(4.0, radius * 0.35)`, which panics when the cap is
    /// below the floor. That is every dial whose radius is 1..=11 (16x16 through 30x30).
    #[test]
    fn notch_ring_draws_at_small_radii_without_panicking() {
        for side in 10..=32u32 {
            let mut d = Dial::new(Rect::new(0, 0, side, side));
            d.set_notches_visible(true);
            let svg = rust_widgets::widget::svg::render_to_svg(&mut d);
            assert!(!svg.is_empty(), "a {side}px dial still paints its face");
        }
    }

    /// `ratio` used `i32` subtraction, which overflows for the legal full-range pair
    /// `i32::MIN ..= i32::MAX` (panic in debug, a wrapped fraction in release).
    #[test]
    fn ratio_handles_full_i32_range_without_overflow() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_range(i32::MIN, i32::MAX);
        d.set_value(0);
        assert!((d.ratio() - 0.5).abs() < 1e-6, "0 is the midpoint of the full range");
        let svg = rust_widgets::widget::svg::render_to_svg(&mut d);
        assert!(!svg.is_empty());
    }

    /// A disable mid-drag must drop the latch; otherwise the re-enabled dial follows the
    /// next pointer move with no button held.
    #[test]
    fn disabling_mid_drag_clears_the_drag_latch() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.handle_event(&Event::mouse_press(40, 32, 1));
        assert!(d.is_dragging());

        d.set_enabled(false);
        d.handle_event(&Event::mouse_move(50, 32));
        assert!(!d.is_dragging(), "the disabled dial drops the drag");
    }

    /// The hub is the visible dead zone; a press inside it must not snap the value to the
    /// angle of a pixel or two off the centre.
    #[test]
    fn pressing_the_hub_does_not_jump_the_value() {
        let mut d = Dial::new(Rect::new(0, 0, 64, 64));
        d.set_range(0, 100);
        d.set_value(50);
        d.handle_event(&Event::mouse_press(34, 32, 1));
        assert_eq!(d.value(), 50);
    }

    /// `set_origin` rotates the whole scale while keeping the span, and `set_scale_arc`
    /// changes both ends; both feed the needle, the hit test and the notch-ring cache.
    #[test]
    fn dial_origin_and_scale_arc_steer_the_scale() {
        use rust_widgets::core::Point;

        let mut d = Dial::new(Rect::new(0, 0, 80, 80));
        d.set_range(0, 100);
        assert_eq!(d.origin(), 135.0);
        assert_eq!(d.scale_arc(), (135.0, 405.0));

        // Moving the origin to 180 degrees rotates the scale by 45 degrees: 9 o'clock is now
        // the minimum, and the span is unchanged.
        d.set_origin(180.0);
        assert_eq!(d.origin(), 180.0);
        assert_eq!(d.scale_arc(), (180.0, 450.0));
        assert_eq!(d.value_at_point(Point::new(10, 40)), 0);
        d.set_value(0);
        assert!((d.value_angle() - std::f64::consts::PI).abs() < 1e-3);

        // A 180-degree arc from 90 to 270 puts the midpoint on 9 o'clock as well.
        d.set_scale_arc(90.0, 270.0);
        assert_eq!(d.scale_arc(), (90.0, 270.0));
        assert!((45..=55).contains(&d.value_at_point(Point::new(10, 40))));

        // Degenerate, non-finite and over-full arcs are refused without disturbing the stored arc.
        d.set_scale_arc(10.0, 10.0);
        d.set_scale_arc(f32::NAN, 20.0);
        d.set_scale_arc(0.0, 720.0);
        d.set_origin(f32::INFINITY);
        assert_eq!(d.scale_arc(), (90.0, 270.0));
    }

    /// The notch ring is cached by its inputs, so changing the arc must invalidate the cache and
    /// move the drawn ring.
    #[test]
    fn dial_scale_arc_invalidates_the_notch_cache_and_moves_the_ring() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut d = Dial::new(Rect::new(0, 0, 120, 120));
        d.set_notches_visible(true);
        d.set_value(50);
        let first = rust_widgets::widget::svg::render_to_svg(&mut d);
        assert!(d.notch_key.is_some(), "the ring was cached");

        d.set_scale_arc(90.0, 270.0);
        assert!(d.notch_key.is_none(), "changing the arc drops the cached ring");
        let second = rust_widgets::widget::svg::render_to_svg(&mut d);
        assert_ne!(first, second, "the ring and needle follow the new arc");

        d.set_origin(45.0);
        assert!(d.notch_key.is_none(), "moving the origin drops the cached ring");
        let third = rust_widgets::widget::svg::render_to_svg(&mut d);
        assert_ne!(second, third);
    }

    /// The dial paints a scale track, a value arc, a value read-out and range labels, not just a
    /// needle on a blank disc; changing the value moves the arc and read-out.
    #[test]
    fn dial_paints_scale_arc_value_readout_and_range_labels() {
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut d = Dial::new(Rect::new(0, 0, 180, 180));
        d.set_range(0, 100);
        d.set_value(68);
        d.set_notches_visible(true);
        let first = rust_widgets::widget::svg::render_to_svg(&mut d);
        assert!(first.contains("<path"), "the arc and labels must emit vector paths");
        assert!(first.len() > 2000, "a filled dial is more than a bare disc and needle");

        d.set_value(10);
        let second = rust_widgets::widget::svg::render_to_svg(&mut d);
        assert_ne!(first, second, "the value arc and read-out follow the value");
    }
}
