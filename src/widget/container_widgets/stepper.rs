// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Stepper widget — a numeric increment/decrement control with +/- buttons.
//!
//! The Stepper widget displays a numeric value with minus (-) and plus (+)
//! buttons on either side for incrementing or decrementing the value.
//! It supports configurable minimum, maximum, step size, and emits a
//! `value_changed` signal whenever the value changes.
//!
//! # Not a toolkit's `Stepper` (BLUE22 · F-8)
//!
//! The name collides across toolkits, so the distinction is stated here rather than left for a
//! reader to infer from a build error:
//!
//! | this crate | the shared table | what it is |
//! |---|---|---|
//! | `Stepper` (this file) | `SpinBox` / `NumberPicker` | a **numeric** spinner: a value plus −/+ buttons |
//! | [`WizardDialog`](crate::widget::dialog::WizardDialog) | `Stepper` | a **multi-step flow**: numbered step indicator, Back/Next/Finish |
//!
//! The multi-step control therefore exists — it is `WizardDialog`, in `dialog/wizard.rs` — so
//! there is no missing control and no rename to make. Renaming either one would only trade a
//! collision with the shared table's vocabulary for one with this crate's own history; naming both here
//! removes the ambiguity at the point of search instead.

use core::fmt::Write as _;

use crate::core::{Color, HorizontalAlignment, Rect, Size};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::Signal1;
use crate::widget::base_widgets::AutoRepeat;
use crate::widget::capability::coercion::expect_i32_saturating;
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::metrics::{dimensions, ControlMetrics};
use crate::widget::numeric::ordered_clamp_i32;
use crate::widget::{BaseWidget, Draw, IconName, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};

use super::theme_snapshot::ThemeSnapshot;

/// Stepper widget for numeric increment/decrement with +/- buttons.
pub struct Stepper {
    base: BaseWidget,
    value: i32,
    min: i32,
    max: i32,
    step: i32,
    /// Whether stepping past a bound wraps to the other bound instead of clamping.
    wrapping: bool,
    /// The button currently held, if any (C-021).
    hold: Option<HoldDirection>,
    /// The shared auto-repeat timer, the same one `CheckBox` uses (C-021).
    auto_repeat: AutoRepeat,
    /// The painted value label and the value it was built for (C-P10); a still repaint reuses
    /// the buffer instead of allocating a `String` per frame.
    value_label: (i32, String),
    /// Emitted when the value changes.
    pub value_changed: Signal1<i32>,
}

/// Which button a hold is repeating (C-021).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoldDirection {
    /// The plus button.
    Increment,
    /// The minus button.
    Decrement,
}

impl Stepper {
    /// Creates a new Stepper widget with the given geometry.
    /// Default value is 0, min=0, max=100, step=1.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Stepper, geometry, "Stepper"),
            value: 0,
            min: 0,
            max: 100,
            step: 1,
            wrapping: false,
            hold: None,
            auto_repeat: {
                let mut timer = AutoRepeat::new();
                timer.set_enabled(true);
                timer
            },
            value_label: (0, String::from("0")),
            value_changed: Signal1::new(),
        }
    }

    /// Whether holding a button repeats the step (C-021).
    pub fn auto_repeat(&self) -> bool {
        self.auto_repeat.is_enabled()
    }

    /// Enables or disables hold-to-repeat (C-021).
    pub fn set_auto_repeat(&mut self, enabled: bool) {
        self.auto_repeat.set_enabled(enabled);
        if !enabled {
            self.hold = None;
            self.auto_repeat.reset();
        }
    }

    /// The delay before the first repeat, in milliseconds.
    pub fn auto_repeat_delay(&self) -> u32 {
        self.auto_repeat.delay_ms()
    }

    /// Sets the delay before the first repeat.
    pub fn set_auto_repeat_delay(&mut self, delay_ms: u32) {
        self.auto_repeat.set_delay_ms(delay_ms);
    }

    /// The gap between repeats, in milliseconds.
    pub fn auto_repeat_interval(&self) -> u32 {
        self.auto_repeat.interval_ms()
    }

    /// Sets the gap between repeats.
    pub fn set_auto_repeat_interval(&mut self, interval_ms: u32) {
        self.auto_repeat.set_interval_ms(interval_ms);
    }

    /// Applies one repeat in the held direction.
    fn repeat_hold(&mut self) {
        match self.hold {
            Some(HoldDirection::Increment) => self.increment(),
            Some(HoldDirection::Decrement) => self.decrement(),
            None => {}
        }
    }

    /// Sets the current value, clamped to [min, max].
    /// Emits `value_changed` signal if the value actually changes.
    pub fn set_value(&mut self, value: i32) {
        let clamped = ordered_clamp_i32(value, self.min, self.max);
        if self.value != clamped {
            self.value = clamped;
            self.value_changed.emit(clamped);
            self.base.request_redraw();
        }
    }

    /// Returns the current value.
    pub fn value(&self) -> i32 {
        self.value
    }

    /// Sets the minimum value (inclusive).
    pub fn set_min(&mut self, min: i32) {
        self.min = min.min(self.max);
        // Re-clamp current value to new bounds
        self.set_value(self.value);
    }

    /// Sets the maximum value (inclusive).
    pub fn set_max(&mut self, max: i32) {
        self.max = max.max(self.min);
        // Re-clamp current value to new bounds
        self.set_value(self.value);
    }

    /// Returns the minimum value (inclusive).
    pub fn min(&self) -> i32 {
        self.min
    }

    /// Returns the maximum value (inclusive).
    pub fn max(&self) -> i32 {
        self.max
    }

    /// Sets the step increment/decrement amount.
    pub fn set_step(&mut self, step: i32) {
        self.step = step.max(1);
    }

    /// Returns the step increment/decrement amount.
    pub fn step(&self) -> i32 {
        self.step
    }

    /// Whether stepping past a bound wraps to the other bound.
    pub fn wrapping(&self) -> bool {
        self.wrapping
    }

    /// Enables or disables wrapping. Off by default, which clamps at the bounds.
    pub fn set_wrapping(&mut self, wrapping: bool) {
        if self.wrapping == wrapping {
            return;
        }
        self.wrapping = wrapping;
        self.base.request_redraw();
    }

    /// Moves the value by `delta`, wrapping inside `[min, max]` when enabled.
    fn advance(&mut self, delta: i64) {
        let target = self.value as i64 + delta;
        if self.wrapping {
            // The span is inclusive: `min..=max` has `max - min + 1` values.
            let span = (self.max as i64 - self.min as i64).saturating_add(1);
            if span <= 0 {
                self.set_value(self.min);
                return;
            }
            let offset = (target - self.min as i64).rem_euclid(span);
            self.set_value((self.min as i64 + offset) as i32);
        } else {
            self.set_value(target.clamp(self.min as i64, self.max as i64) as i32);
        }
    }

    /// Increments the value by the step amount, wrapping or clamping at the bounds.
    pub fn increment(&mut self) {
        self.advance(self.step as i64);
    }

    /// Decrements the value by the step amount, wrapping or clamping at the bounds.
    pub fn decrement(&mut self) {
        self.advance(-(self.step as i64));
    }

    /// The band the whole control is drawn in: full width, one button tall, centred.
    ///
    /// # Why the control is not its own rectangle
    ///
    /// A stepper is **one row of chrome**: a minus button, a value, a plus button.
    /// Every piece of it used to be measured from `rect`, so the 240x120 census cell
    /// drew a 240x120 pill two **118 px** buttons wide and a number floating between
    /// them — a column shaped like a stepper rather than a stepper. The band is centred
    /// and clamped to the control, so a stepper in a 30 px form row and one in a 120 px
    /// cell are the same object, and nothing is ever painted outside the given area.
    fn row_band(&self) -> Rect {
        ControlMetrics::full_width_band(self.geometry(), dimensions::STEPPER_ROW_HEIGHT)
    }

    /// The minus button: the leading edge of the row band.
    fn minus_rect(&self) -> Rect {
        let band = self.row_band();
        let width = dimensions::STEPPER_BUTTON_WIDTH.min(band.width);
        let height = band.height.saturating_sub(dimensions::STEPPER_PADDING * 2);
        Rect::new(
            band.x + dimensions::STEPPER_PADDING as i32,
            band.y + dimensions::STEPPER_PADDING as i32,
            width,
            height,
        )
    }

    /// The plus button: the trailing edge of the row band.
    ///
    /// Derived from the same band as [`Self::minus_rect`], so the two cannot drift
    /// apart — they used to be two independent `rect.width - btn_width - 1`
    /// expressions in `draw` and again in the hit test.
    fn plus_rect(&self) -> Rect {
        let band = self.row_band();
        let width = dimensions::STEPPER_BUTTON_WIDTH.min(band.width);
        let height = band.height.saturating_sub(dimensions::STEPPER_PADDING * 2);
        Rect::new(
            band.x + band.width as i32 - width as i32 - dimensions::STEPPER_PADDING as i32,
            band.y + dimensions::STEPPER_PADDING as i32,
            width,
            height,
        )
    }
}

impl Widget for Stepper {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        // One row of chrome: the two buttons and the value between them, at the row's
        // own fixed height. Reporting anything else would let a layout hand the control
        // a box its buttons do not fit in.
        Size::new(
            dimensions::STEPPER_BUTTON_WIDTH * 2 + dimensions::STEPPER_PADDING * 2,
            dimensions::STEPPER_ROW_HEIGHT,
        )
    }

    /// Repeats the held button (C-021).
    ///
    /// The shared `AutoRepeat` owns the delay/interval arithmetic; this method only turns each
    /// due repeat into one step in the held direction.
    fn tick(&mut self, delta_ms: u32) -> bool {
        let held = self.base.is_enabled() && self.hold.is_some();
        let repeats = self.auto_repeat.advance(delta_ms, held);
        for _ in 0..repeats {
            self.repeat_hold();
        }
        held
    }

    fn is_animating(&self) -> bool {
        self.base.is_enabled() && self.hold.is_some() && self.auto_repeat.is_enabled()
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
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        #[allow(unused_imports)]
        use crate::widget::capability::CapabilityValue;
        match name {
            "value_changed" => {
                Some(EventSignalRef::mapped("value_changed", &self.value_changed, |v| {
                    CapabilityValue::Int(*v as i64)
                }))
            }
            _ => None,
        }
    }
}

/// `Stepper`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_dialog.in.rs` / `access_write_dialog.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before, including the `i32`
/// truncation and the `min`/`max` clamping the setters perform.
impl WidgetProperties for Stepper {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "value" => Ok(CapabilityValue::Int(self.value() as i64)),
            "minimum" => Ok(CapabilityValue::Int(self.min() as i64)),
            "maximum" => Ok(CapabilityValue::Int(self.max() as i64)),
            "step" => Ok(CapabilityValue::Int(self.step() as i64)),
            "auto_repeat" => Ok(CapabilityValue::Bool(self.auto_repeat())),
            "auto_repeat_delay" => Ok(CapabilityValue::UInt(self.auto_repeat_delay() as u64)),
            "auto_repeat_interval" => Ok(CapabilityValue::UInt(self.auto_repeat_interval() as u64)),
            "max" => Ok(CapabilityValue::Int(self.max() as i64)),
            "min" => Ok(CapabilityValue::Int(self.min() as i64)),
            "wrapping" => Ok(CapabilityValue::Bool(self.wrapping())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "value" => {
                self.set_value(expect_i32_saturating(value)?);
                Ok(())
            }
            "minimum" => {
                self.set_min(expect_i32_saturating(value)?);
                Ok(())
            }
            "maximum" => {
                self.set_max(expect_i32_saturating(value)?);
                Ok(())
            }
            "step" => {
                self.set_step(expect_i32_saturating(value)?);
                Ok(())
            }
            "auto_repeat" => {
                self.set_auto_repeat(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "auto_repeat_delay" => {
                self.set_auto_repeat_delay(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "auto_repeat_interval" => {
                self.set_auto_repeat_interval(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "max" => {
                self.set_max(crate::widget::capability::coercion::expect_i32_in_range(value)?);
                Ok(())
            }
            "min" => {
                self.set_min(crate::widget::capability::coercion::expect_i32_in_range(value)?);
                Ok(())
            }
            "wrapping" => {
                self.set_wrapping(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["value", "minimum", "maximum", "step",  "auto_repeat", "auto_repeat_delay", "auto_repeat_interval", "max", "min", "wrapping",BASE_PROPERTY_NAMES]
    }
}

impl Draw for Stepper {
    fn draw(&mut self, context: &mut RenderContext) {
        let is_enabled = self.base.is_enabled();
        // The label is rebuilt only when the value it spells changes; `set_value` is the only
        // writer of `value`, so a still frame reads what the cache already holds.
        if self.value_label.0 != self.value {
            self.value_label.0 = self.value;
            self.value_label.1.clear();
            let _ = write!(self.value_label.1, "{}", self.value);
        }
        let value_text = self.value_label.1.as_str();
        let font = crate::core::Font::default_ui();

        // Chrome colours resolve explicit style first, then the theme's resolved
        // style for this control, and only then a literal. The theme step is what
        // makes an appearance switch visible; previously every colour below was a
        // hardcoded literal, so light and dark rendered identically.
        //
        // `resolved_theme_style` takes and releases the global manager's lock
        // internally, so no guard is held across the draw (the mutex is not
        // re-entrant). `ThemeSnapshot` folds the resolved style and the palette read into
        // one manager visit for the frame (C-P01).
        let theme = ThemeSnapshot::capture("stepper");
        let style = self.base.style();
        let background = style
            .background_color
            .or_else(|| theme.style.as_ref().and_then(|t| t.background_color))
            .unwrap_or(Color::WHITE);
        let border = style
            .border_color
            .or_else(|| theme.style.as_ref().and_then(|t| t.border_color))
            .unwrap_or_else(|| crate::core::Color::border_of(background));
        let text_color = style
            .text_color
            .or_else(|| theme.style.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::BLACK);
        // A disabled control is a chrome state, so it reads a dimmed pair derived
        // from the resolved colours rather than a second literal grey.
        let bg_color = if !is_enabled { background.blend(&text_color, 0.06) } else { background };
        // A hovered stepper lifts its two buttons a step toward the ink, so the control answers
        // the pointer even when the theme declares no `stepper:hover` fill. At rest the weight is
        // the historical 0.08, so the default picture is unchanged.
        let hovered = is_enabled && self.base.is_hovered();
        let button_color = background.blend(&text_color, if hovered { 0.16 } else { 0.08 });
        let disabled_button = button_color.blend(&background, 0.6);
        // Derived from the stepper's own fill by the shared weight. It read
        // `text_color.blend(&background, 0.5)` -- the ink walked half-way to the surface it sits
        // on, which is the lowest-contrast point between them and read as near-invisible on both
        // appearances.
        let disabled_text = self.base.disabled_ink_on(text_color, background);

        // ── The row band actually painted ──
        //
        // `rect` is the area the control was *given*; a stepper's own chrome is one row
        // of a fixed height. Painting the surface across the whole rectangle made a
        // 240x120 census cell a full-bleed pill whose buttons stood the control's full
        // height — the defect this replaces — and left the value sitting in empty space
        // between them. The band is the single derivation the surface and both buttons
        // are placed from, and the hit test reads the same buttons.
        let band = self.row_band();
        context.fill_rounded_rect(band, 4, bg_color);
        context.draw_rounded_rect_stroke(band, 4, border, 1);
        // A band too thin for buttons has no button row to paint: emitting a zero-height
        // button would be an invisible element rather than a small one.
        if band.height <= dimensions::STEPPER_PADDING * 2 {
            return;
        }

        // --- Minus button (left) ---
        let minus_rect = self.minus_rect();
        let minus_color = if !is_enabled { disabled_button } else { button_color };
        context.fill_rounded_rect(minus_rect, 3, minus_color);
        context.draw_rounded_rect_stroke(minus_rect, 3, border, 1);
        // The `−`/`+` marks are `Minus`/`Plus` **icon outlines**, not text glyphs. The typographic
        // minus (U+2212) is covered by no bundled face, so it drew as an 8x8 bitmap while the ASCII
        // plus beside it drew as a real vector — two paired buttons rendering in two different
        // technologies. Both are icons of this control, so both are drawn the same way.
        let inset = (minus_rect.width.min(minus_rect.height) / 4) as i32;
        let minus_mark = Rect::new(
            minus_rect.x + inset,
            minus_rect.y + inset,
            minus_rect.width.saturating_sub(inset as u32 * 2),
            minus_rect.height.saturating_sub(inset as u32 * 2),
        );
        crate::widget::draw_icon_at(
            context,
            minus_mark,
            if !is_enabled { disabled_text } else { text_color },
            IconName::Minus,
        );

        // --- Plus button (right) ---
        let plus_rect = self.plus_rect();
        let plus_color = if !is_enabled { disabled_button } else { button_color };
        context.fill_rounded_rect(plus_rect, 3, plus_color);
        context.draw_rounded_rect_stroke(plus_rect, 3, border, 1);
        // The same mark, the same inset, so the two buttons are mirror images rather than two
        // independently-placed glyphs.
        let plus_mark = Rect::new(
            plus_rect.x + inset,
            plus_rect.y + inset,
            plus_rect.width.saturating_sub(inset as u32 * 2),
            plus_rect.height.saturating_sub(inset as u32 * 2),
        );
        crate::widget::draw_icon_at(
            context,
            plus_mark,
            if !is_enabled { disabled_text } else { text_color },
            IconName::Plus,
        );

        // --- Value text (centred in the gap between the two buttons) ---
        //
        // The old centre of the whole band coincided with the gap's centre only while the
        // value was narrow; a wide one ran underneath both buttons. The minus and plus
        // buttons are mirror images, so for a fitting value the position is unchanged.
        let gap_left = (minus_rect.x + minus_rect.width as i32 + 2).max(band.x);
        let gap_right = plus_rect.x - 2;
        let gap_width = ((gap_right - gap_left).max(0)) as u32;
        let value_line = context.text_line(band, &font);
        let value_color = if !is_enabled { disabled_text } else { text_color };
        context.draw_text_fitted_ellipsis(
            Rect::new(gap_left, value_line.y, gap_width.max(1), value_line.height.max(1)),
            value_text,
            &font,
            value_color,
            HorizontalAlignment::Center,
        );

        // Tab and Shortcut focus must be visible here as on every other control (U3-04).
        let ring_rect = self.base.geometry();
        let ring_radius = self.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring(context, ring_rect, ring_radius);
    }
}

impl EventHandler for Stepper {
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }
        match event {
            // The buttons change their fill while the pointer is over the control, so the entry
            // and exit transitions own a repaint (they only set the base flag otherwise).
            Event::MouseEnter { .. } | Event::MouseLeave { .. } => {
                self.base.handle_event(event);
                self.base.request_redraw();
            }
            Event::MousePress { pos, button, .. } => {
                if *button != 1 {
                    return;
                }
                // The hit test reads the **drawn** buttons. It used to re-derive them
                // from `rect` with its own copy of the arithmetic, so the clickable area
                // and the painted one could — and did — describe different controls.
                if self.minus_rect().contains(*pos) {
                    self.decrement();
                    self.hold = Some(HoldDirection::Decrement);
                    self.auto_repeat.reset();
                } else if self.plus_rect().contains(*pos) {
                    self.increment();
                    self.hold = Some(HoldDirection::Increment);
                    self.auto_repeat.reset();
                }
            }
            Event::MouseRelease { .. } => {
                // C-021: releasing (anywhere) ends the hold; the next press starts its delay
                // from zero.
                self.hold = None;
                self.auto_repeat.reset();
                self.base.handle_event(event);
            }
            Event::KeyPress { key, .. } => {
                // C-24: an unfocused stepper must not swallow arrow keys that belong to
                // whatever control *is* focused. The mouse path is unaffected because a
                // click on this control is unambiguous.
                if self.base.focus_reason().is_none() {
                    self.base.handle_event(event);
                    return;
                }
                match *key {
                    crate::event::key_codes::UP | crate::event::key_codes::RIGHT => {
                        self.increment()
                    }
                    crate::event::key_codes::DOWN | crate::event::key_codes::LEFT => {
                        self.decrement()
                    }
                    crate::event::key_codes::PAGE_UP => self.advance(self.step as i64 * 10),
                    crate::event::key_codes::PAGE_DOWN => self.advance(-(self.step as i64 * 10)),
                    crate::event::key_codes::HOME => self.set_value(self.min),
                    crate::event::key_codes::END => self.set_value(self.max),
                    _ => self.base.handle_event(event),
                }
            }
            _ => {
                self.base.handle_event(event);
            }
        }
    }
}

#[cfg(all(test, full_widgets))]
mod tests {
    use super::*;
    use crate::core::Point;
    use std::sync::{Arc, Mutex};

    #[test]
    fn stepper_default_values() {
        let s = Stepper::new(Rect::new(0, 0, 120, 30));
        assert_eq!(s.value(), 0);
        assert_eq!(s.kind(), WidgetKind::Stepper);
    }

    /// Pointer entry and exit change what the stepper paints.
    #[test]
    fn hovering_changes_the_painted_buttons() {
        let _theme_guard = crate::style::theme_test_guard();
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        let rest = crate::widget::svg::render_to_svg(&mut s);

        s.handle_event(&Event::MouseEnter { pos: Point::new(5, 5) });
        assert!(s.base.is_hovered(), "MouseEnter sets the hover state");
        let hovered = crate::widget::svg::render_to_svg(&mut s);
        assert_ne!(rest, hovered, "a hovered stepper paints different button fills");

        s.handle_event(&Event::MouseLeave { pos: Point::new(500, 500) });
        assert!(!s.base.is_hovered(), "MouseLeave clears the hover state");
        assert_eq!(
            crate::widget::svg::render_to_svg(&mut s),
            rest,
            "leaving restores the resting picture"
        );
    }

    #[test]
    fn stepper_set_value_clamps_to_min() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        s.set_value(-10);
        assert_eq!(s.value(), 0); // clamped to min=0
    }

    #[test]
    fn stepper_set_value_clamps_to_max() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        s.set_value(200);
        assert_eq!(s.value(), 100); // clamped to max=100
    }

    #[test]
    fn stepper_set_value_emits_signal() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        let captured = Arc::new(Mutex::new(None));
        s.value_changed.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<i32>| {
                *captured.lock().unwrap() = Some(*val);
            }
        });

        s.set_value(42);
        assert_eq!(s.value(), 42);
        assert_eq!(*captured.lock().unwrap(), Some(42));
    }

    #[test]
    fn stepper_increment_decrement() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        s.increment();
        assert_eq!(s.value(), 1);
        s.increment();
        assert_eq!(s.value(), 2);
        s.decrement();
        assert_eq!(s.value(), 1);
    }

    #[test]
    fn stepper_increment_clamped_to_max() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        s.set_value(100);
        s.increment();
        assert_eq!(s.value(), 100);
    }

    #[test]
    fn stepper_decrement_clamped_to_min() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        s.set_value(0);
        s.decrement();
        assert_eq!(s.value(), 0);
    }

    #[test]
    fn stepper_set_min_max() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        s.set_min(10);
        s.set_max(50);
        // Current value should be re-clamped
        assert_eq!(s.value(), 10);
        s.set_value(30);
        assert_eq!(s.value(), 30);
        s.set_value(5);
        assert_eq!(s.value(), 10);
        s.set_value(100);
        assert_eq!(s.value(), 50);
    }

    #[test]
    fn stepper_set_step() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        s.set_step(5);
        s.increment();
        assert_eq!(s.value(), 5);
        s.increment();
        assert_eq!(s.value(), 10);
        s.decrement();
        assert_eq!(s.value(), 5);
    }

    #[test]
    fn stepper_mouse_press_minus_decrements() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        // Set value to 5 first, then click in minus area (left side)
        s.set_value(5);
        // The press is placed from the drawn button, because that is what hit-tests.
        let minus = s.minus_rect();
        s.handle_event(&Event::MousePress {
            pos: Point::new(minus.x + minus.width as i32 / 2, minus.y + minus.height as i32 / 2),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(s.value(), 4);
    }

    #[test]
    fn stepper_mouse_press_plus_increments() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        // The plus button is the trailing edge of the row band. `TOUCH_TARGET_MIN` is 48
        // and the band is 48 tall, so the buttons are 48 wide in this 120 px control.
        let plus = s.plus_rect();
        assert_eq!(plus.x, 120 - dimensions::STEPPER_BUTTON_WIDTH as i32 - 2);
        s.handle_event(&Event::MousePress {
            pos: Point::new(plus.x + plus.width as i32 / 2, plus.y + plus.height as i32 / 2),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(s.value(), 1);
    }

    #[test]
    fn stepper_disabled_blocks_events() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        s.set_enabled(false);
        let plus = s.plus_rect();
        s.handle_event(&Event::MousePress {
            pos: Point::new(plus.x + plus.width as i32 / 2, plus.y + plus.height as i32 / 2),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(s.value(), 0);
    }

    #[test]
    fn stepper_svg_output() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        let svg = crate::widget::svg::render_to_svg(&mut s);
        assert!(svg.starts_with("<svg"));
    }

    /// A stepper's buttons are a fixed height, not the control's.
    ///
    /// This pins the defect the fix removes: `btn_width` was
    /// `rect.height.min(rect.width / 3).max(20)` and the button's height was the
    /// control's own `rect.height - 2`, so the 240x120 census cell drew two **118 px**
    /// buttons in a 240x120 pill while a stepper in a 30 px form row drew 28 px ones —
    /// the same control at two sizes. The row band is now `STEPPER_ROW_HEIGHT` tall
    /// whenever the control has room for it.
    #[test]
    fn the_stepper_keeps_its_row_height_in_any_rectangle() {
        for height in [48u32, 120, 300] {
            let s = Stepper::new(Rect::new(0, 0, 240, height));
            let band = s.row_band();
            assert_eq!(band.height, dimensions::STEPPER_ROW_HEIGHT, "at control height {height}");
            assert_eq!(band.width, 240, "the row spans the control's width");
            // Centred, so the row sits on the control's middle line.
            assert_eq!(band.y, (height - band.height) as i32 / 2, "at control height {height}");
            // The buttons are a fixed width and sit inside the band once padded, so they
            // are never taller than the row that holds them.
            let minus = s.minus_rect();
            let plus = s.plus_rect();
            assert_eq!(
                minus.height,
                dimensions::STEPPER_ROW_HEIGHT - dimensions::STEPPER_PADDING * 2
            );
            assert_eq!(plus.height, minus.height);
            assert_eq!(minus.width, dimensions::STEPPER_BUTTON_WIDTH);
            assert!(minus.y >= band.y && plus.y >= band.y);
            assert!(
                minus.y + minus.height as i32 <= band.y + band.height as i32,
                "the minus button stays in the row"
            );
        }
        // A control shorter than the row clamps it rather than painting outside.
        let short = Stepper::new(Rect::new(0, 0, 240, 20));
        assert_eq!(short.row_band().height, 20);
        assert_eq!(short.row_band().y, 0, "a clamped band starts at the control's edge");
    }

    /// The buttons are the hit area, so a press outside them changes nothing.
    #[test]
    fn a_press_outside_the_buttons_changes_nothing() {
        let mut s = Stepper::new(Rect::new(0, 0, 240, 120));
        s.set_value(50);
        let band = s.row_band();
        // Above the row band, still inside the control's rectangle.
        assert!(band.y > 0, "the row is centred, so there is empty space above it");
        s.handle_event(&Event::MousePress {
            pos: Point::new(band.x + 4, band.y - 5),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(s.value(), 50, "a press above the row must not step");
        // On the value between the two buttons.
        s.handle_event(&Event::MousePress {
            pos: Point::new(band.x + band.width as i32 / 2, band.y + band.height as i32 / 2),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(s.value(), 50, "a press on the value must not step");
    }

    /// The emitted fills are the row band and its buttons, not a full-canvas slab.
    #[test]
    fn the_stepper_paints_a_row_rather_than_a_panel() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = crate::style::theme_test_guard();
        let mut s = Stepper::new(crate::widget::census::CENSUS_RECT);
        let svg = crate::widget::svg::render_to_svg(&mut s);
        let band = s.row_band();
        assert_eq!(band.height, dimensions::STEPPER_ROW_HEIGHT);
        assert_eq!(band.y, 36, "a 48 px row centred in the 120 px cell");
        assert!(
            svg.contains(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"4\" ry=\"4\"",
                band.x, band.y, band.width, band.height
            )),
            "the row band is the control's own surface: {svg}"
        );
        // The defect's signature: a surface the control's own height. The 120 px cell
        // must not emit a 120 px-tall fill.
        assert!(
            !svg.contains(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"120\"",
                band.x, band.y, band.width
            )),
            "the control's own height would mean a panel fill: {svg}"
        );
        // Both buttons are one padding in from the row's top and bottom edges.
        let minus = s.minus_rect();
        assert!(
            svg.contains(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" ry=\"3\"",
                minus.x, minus.y, minus.width, minus.height
            )),
            "the minus button is a fixed-size button on the row: {svg}"
        );
    }

    /// C-24: an unfocused stepper ignores the keyboard, so it cannot steal another control's keys.
    #[test]
    fn an_unfocused_stepper_ignores_arrow_keys() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        let before = s.value();
        s.handle_event(&Event::KeyPress { key: crate::event::key_codes::UP, modifiers: 0 });
        assert_eq!(s.value(), before, "no focus, no keyboard step");
    }

    /// C-021: holding the plus button repeats through the shared auto-repeat timer.
    #[test]
    fn holding_a_button_repeats_through_the_shared_timer() {
        let mut s = Stepper::new(Rect::new(0, 0, 120, 30));
        assert!(s.auto_repeat());
        // One repeat per interval, spelled out so the assertion below is about the timer and
        // not about the default interval's value.
        s.set_auto_repeat_interval(100);
        let plus = s.plus_rect();
        let pos = Point::new(plus.x + plus.width as i32 / 2, plus.y + plus.height as i32 / 2);
        s.handle_event(&Event::MousePress { pos, button: 1, modifiers: 0 });
        assert_eq!(s.value(), 1, "the press itself steps once");
        assert!(s.is_animating(), "a held button owes frames");
        assert!(s.tick(16), "the hold still owes frames while the delay runs");
        assert!(s.tick(500), "the hold is still active after the delay");
        assert_eq!(s.value(), 2, "the first repeat arrives after the delay");
        assert!(s.tick(100));
        assert_eq!(s.value(), 3, "subsequent repeats follow the interval");

        s.handle_event(&Event::MouseRelease { pos, button: 1, modifiers: 0 });
        assert!(!s.is_animating(), "the release ends the hold");
        assert!(!s.tick(500), "no timer is owed after release");
        assert_eq!(s.value(), 3);
    }
}
