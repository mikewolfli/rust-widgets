// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

use crate::core::{Color, Point, Rect};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::{GenericSignal, Signal1};
use crate::widget::capability::coercion::{
    expect_bool, expect_f64, expect_i32_saturating, expect_lcd_mode, expect_segment_style,
    lcd_mode_to_str, segment_style_to_str,
};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::numeric::ordered_clamp_f64;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
use std::cell::{Ref, RefCell};
/// LCD number display mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LCDNumberMode {
    /// Display hexadecimal numbers.
    Hex,
    /// Display decimal numbers.
    Dec,
    /// Display octal numbers.
    Oct,
    /// Display binary numbers.
    Bin,
}
/// LCD segment style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentStyle {
    /// Outline style.
    Outline,
    /// Filled style.
    Filled,
    /// Flat style.
    Flat,
}
/// LCD number widget.
///
/// Displays a single floating-point or integer value in a segmented style, in
/// one of four radices. The widget holds the number; the base-2/8/16 rendering
/// truncates the value to an `i64`, so fractional parts are dropped — and, for
/// values outside the `i64` range, the cast saturates rather than wrapping.
///
pub struct LCDNumber {
    base: BaseWidget,
    value: f64,
    min_value: f64,
    max_value: f64,
    num_digits: i32,
    small_decimal_point: bool,
    mode: LCDNumberMode,
    segment_style: SegmentStyle,
    /// Whether a sunken bezel is painted around the digit area.
    ///
    /// Off by default, so a display that never asks for it keeps its historic
    /// flat panel.
    bezel: bool,
    /// Set when the most recent [`LCDNumber::set_value`] call received a value
    /// outside `min_value ..= max_value`; cleared by the next in-range set.
    /// Mirrors [`LCDNumber::check_overflow`].
    overflowed: bool,
    /// Emitted with the new value whenever [`LCDNumber::set_value`] actually
    /// changes it. Emits the *clamped* value, not the argument.
    pub value_changed: Signal1<f64>,
    /// Emitted when a value supplied to [`LCDNumber::set_value`] lies outside
    /// `min_value ..= max_value` (an overflow attempt). The stored value is
    /// still clamped into range; this signal notifies listeners that the
    /// requested magnitude could not be represented.
    pub overflow: GenericSignal,
    /// The last formatted readout, keyed by the three inputs it is derived from.
    ///
    /// `draw` asks for the readout every frame, and formatting it built a `String` (plus a
    /// `" ".repeat` fill) each time. The text is a pure function of `(value, mode, num_digits)`,
    /// so those three are the key; any setter that changes one of them makes the next call
    /// rebuild (WDGT-06).
    display_cache: RefCell<Option<DisplayCache>>,
}

/// Memoised output of [`LCDNumber::display_text`].
struct DisplayCache {
    value_bits: u64,
    mode: LCDNumberMode,
    num_digits: i32,
    text: String,
}
impl LCDNumber {
    /// Creates a decimal display showing `0.0`, with the range
    /// `-999999.0 ..= 999999.0`, six digits, a normal-size decimal point, and
    /// the filled segment style.
    ///
    /// `geometry` is in parent-relative logical pixels; the size hint is 80x30.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::LCDNumber, geometry, "LCDNumber"),
            value: 0.0,
            min_value: -999999.0,
            max_value: 999999.0,
            num_digits: 6,
            small_decimal_point: false,
            mode: LCDNumberMode::Dec,
            segment_style: SegmentStyle::Filled,
            bezel: false,
            overflowed: false,
            value_changed: Signal1::new(),
            overflow: GenericSignal::new(),
            display_cache: RefCell::new(None),
        }
    }
    /// Returns the displayed value, always inside `min_value ..= max_value`.
    pub fn value(&self) -> f64 {
        self.value
    }
    /// Returns the lower display bound. Defaults to `-999999.0`.
    pub fn min_value(&self) -> f64 {
        self.min_value
    }
    /// Returns the upper display bound. Defaults to `999999.0`.
    pub fn max_value(&self) -> f64 {
        self.max_value
    }
    /// Returns the configured digit count, used to size the display. Always at
    /// least `1`; defaults to `6`.
    pub fn num_digits(&self) -> i32 {
        self.num_digits
    }
    /// Returns whether a reduced-size decimal point is used. Defaults to
    /// `false`.
    ///
    /// `true` draws the point at a third of its cell's width and `false` at half — see
    /// `LCDNumber::draw_decimal_point`, which is the only reader. The choice matters because a
    /// point is a mark rather than a glyph: at full cell width it reads as a bar between two digits.
    pub fn is_small_decimal_point(&self) -> bool {
        self.small_decimal_point
    }
    /// Returns the display radix. Defaults to [`LCDNumberMode::Dec`].
    pub fn mode(&self) -> LCDNumberMode {
        self.mode
    }
    /// Returns the segment rendering style. Defaults to
    /// [`SegmentStyle::Filled`].
    pub fn segment_style(&self) -> SegmentStyle {
        self.segment_style
    }
    /// Returns whether a sunken bezel is painted around the digit area.
    ///
    /// Defaults to `false`.
    pub fn bezel(&self) -> bool {
        self.bezel
    }
    /// Draws a 1px sunken bezel around the digit area when `bezel` is `true`.
    ///
    /// The bezel is dark on the top and left edges and light on the bottom and
    /// right edges, the conventional way a recessed well is shaded. It is
    /// opt-in; the default panel stays flat.
    pub fn set_bezel(&mut self, bezel: bool) {
        if self.bezel == bezel {
            return;
        }
        self.bezel = bezel;
        self.base.request_redraw();
    }
    /// Sets the displayed value, clamped into `min_value ..= max_value`.
    ///
    /// When `value` is outside that range the stored value is clamped, the
    /// `overflow` signal is emitted, and [`LCDNumber::check_overflow`] reports
    /// `true` until the next in-range set clears it. When the clamped value is
    /// unchanged from the current value this is a no-op (no signal, no redraw).
    ///
    /// Both `overflow` and `value_changed` are deliberately not gated by `enabled`:
    /// `overflow` is a *diagnostic* about data that arrived from outside the control, and
    /// suppressing it while disabled would hide exactly the condition a host most needs to
    /// see. This control handles no input of its own.
    pub fn set_value(&mut self, value: f64) {
        let out_of_range = value.is_nan() || value < self.min_value || value > self.max_value;
        let clamped = ordered_clamp_f64(value, self.min_value, self.max_value);
        let value_changed = self.value != clamped;
        let overflow_changed = self.overflowed != out_of_range;
        if out_of_range {
            self.overflowed = true;
            self.overflow.emit();
        } else {
            self.overflowed = false;
        }
        if value_changed {
            self.value = clamped;
            self.value_changed.emit(clamped);
            #[cfg(not(alloc_frugal))]
            if let Some(id) = crate::widget::runtime::registry_id_of(self.base.id()) {
                crate::widget::a11y_submit::submit_value_changed(id);
            }
        }
        // A same-value display update is a no-op; this is written once per progress tick.
        if value_changed || overflow_changed {
            self.base.request_redraw();
        }
    }
    /// Sets the lower bound, adjusting the upper bound if necessary to keep `min <= max`,
    /// and re-applies it to the current value through [`LCDNumber::set_value`].
    pub fn set_min_value(&mut self, min: f64) {
        if min.is_nan() {
            return;
        }
        self.min_value = min;
        if self.max_value < self.min_value {
            self.max_value = self.min_value;
        }
        self.set_value(self.value);
    }
    /// Sets the upper bound, adjusting the lower bound if necessary to keep `min <= max`,
    /// and re-applies it to the current value through [`LCDNumber::set_value`].
    pub fn set_max_value(&mut self, max: f64) {
        if max.is_nan() {
            return;
        }
        self.max_value = max;
        if self.min_value > self.max_value {
            self.min_value = self.max_value;
        }
        self.set_value(self.value);
    }
    /// Sets both bounds in one call, ensuring `min_value <= max_value`.
    pub fn set_range(&mut self, min: f64, max: f64) {
        if min.is_nan() || max.is_nan() {
            return;
        }
        self.min_value = min.min(max);
        self.max_value = min.max(max);
        self.set_value(self.value);
    }
    /// Sets the digit count, floored at `1` so the display is never zero-width.
    /// Requests a redraw. The value itself is not re-clamped or truncated.
    pub fn set_num_digits(&mut self, digits: i32) {
        let digits = digits.max(1);
        if self.num_digits == digits {
            return;
        }
        self.num_digits = digits;
        self.base.request_redraw();
    }
    /// Chooses between a reduced-size and a normal-size decimal point.
    /// Requests a redraw.
    pub fn set_small_decimal_point(&mut self, small: bool) {
        if self.small_decimal_point == small {
            return;
        }
        self.small_decimal_point = small;
        self.base.request_redraw();
    }
    /// Sets the display radix. Requests a redraw. Changing the mode does not
    /// change the stored value, only how it is rendered.
    pub fn set_mode(&mut self, mode: LCDNumberMode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.base.request_redraw();
    }
    /// Sets the segment rendering style. Requests a redraw.
    pub fn set_segment_style(&mut self, style: SegmentStyle) {
        if self.segment_style == style {
            return;
        }
        self.segment_style = style;
        self.base.request_redraw();
    }
    /// Returns whether the most recent value supplied to
    /// [`LCDNumber::set_value`] overflowed `min_value ..= max_value`.
    ///
    /// This is sticky: it stays `true` after an out-of-range set until an
    /// in-range set clears it. It is the same state the `overflow` signal
    /// announces and that [`LCDNumber::draw`] renders as an overflow indicator.
    pub fn check_overflow(&self) -> bool {
        self.overflowed
    }
    /// Renders the value as text for the current mode, without any size or
    /// digit-count padding.
    ///
    /// [`LCDNumberMode::Dec`] uses the `Display` representation of the `f64`
    /// (so very large or small magnitudes may appear in exponential notation),
    /// and always includes a fractional part (for example `"3"` renders as
    /// `"3"` but `3.5` as `"3.5"`). The other three modes truncate to `i64`
    /// first, dropping any fraction.
    /// The string this display shows, **padded to `num_digits`**.
    ///
    /// # Why the padding is not cosmetic
    ///
    /// `num_digits` is the configured digit count, and the contract is that the display
    /// renders *that many* digit positions, right-aligned and blank-filled: it is the shape of the
    /// readout, which is why a caller sets it at all. This method returned the bare value instead,
    /// so `num_digits = 6` laid out six digit widths and then drew one character in the middle of
    /// them — the snapshot showed `A–F` segments lit for a single `0` in a six-wide panel. Reading
    /// `num_digits` therefore changed nothing about what a user saw except the cell size.
    ///
    /// The padding is on the **left**, matching that contract (a readout grows leftward as its value grows),
    /// and it is applied only to the decimal/hex/octal/binary digit runs — never to a sign or a
    /// decimal point, which occupy a position each but are not digits.
    ///
    /// # Why the value is formatted as an integer
    ///
    /// `Dec` used `format!("{}", self.value)` on an `f64`, which is inconsistent with the other
    /// three modes in two ways: it produces a decimal point the seven-segment renderer has no
    /// glyph for (so `3.5` drew as `35`), and it produces an exponent for large magnitudes (so
    /// `1e20` drew as the literal characters `1`, `e`, `2`, `0`). The value field is an `f64`
    /// because the property is published as `Float`, but an LCD readout shows integers; truncating
    /// toward zero makes `Dec` agree with `Hex`/`Oct`/`Bin` about what a value looks like.
    ///
    /// # The decimal point
    ///
    /// Truncating was the right call for a panel with no glyph for a point, and that was the
    /// state this file recorded: `3.5` drew as `35`, which is not a rounding choice a reader can
    /// see. `Self::draw_decimal_point` is now that glyph, so a fractional value in `Dec` mode
    /// shows its point rather than dropping it, and `Self::small_decimal_point` chooses the
    /// point's size -- which is the whole reason the property exists.
    ///
    /// The point is a *position*, not a digit: it is charged against the digit budget the same
    /// way a sign is, and the integer part keeps pad-to-the-left so the panel's shape still
    /// follows `num_digits`.
    pub fn display_text(&self) -> String {
        let magnitude = self.value.abs() as i64;
        let sign = if self.value < 0.0 { "-" } else { "" };
        let digits = match self.mode {
            LCDNumberMode::Hex => format!("{magnitude:X}"),
            LCDNumberMode::Dec => format!("{magnitude}"),
            LCDNumberMode::Oct => format!("{magnitude:o}"),
            LCDNumberMode::Bin => format!("{magnitude:b}"),
        };
        // A fractional value in `Dec` mode keeps its point. The other three modes are positional
        // numerals (base 16/8/2), where a point has no meaning and the fraction is truncated --
        // which is why this is a `Dec`-only branch rather than a property of `value`.
        let point = if self.mode == LCDNumberMode::Dec && self.has_fraction() { "." } else { "" };
        // `num_digits` counts positions, so the sign and the point are each charged against the
        // budget and the fill goes **before** the sign, not between the sign and the digits: a
        // readout is `"  -42"`, never `"-  42"`. A value wider than the budget is shown in full
        // rather than truncated — a readout that silently loses its most significant digits is
        // worse than one that overflows its own cell.
        let budget = (self.num_digits.max(1) as usize).saturating_sub(sign.len() + point.len());
        let fill = budget.saturating_sub(digits.chars().count());
        format!("{}{sign}{digits}{point}", " ".repeat(fill))
    }

    /// The cached readout, recomputed only when one of its three inputs changes.
    ///
    /// The returned `Ref` borrows the cache, so the paint path can pass it to `draw_text`/`chars`
    /// without cloning. `display_text` remains the public value-returning form.
    fn display_text_cached(&self) -> Ref<'_, str> {
        let value_bits = self.value.to_bits();
        let stale = match self.display_cache.borrow().as_ref() {
            Some(cache) => {
                cache.value_bits != value_bits
                    || cache.mode != self.mode
                    || cache.num_digits != self.num_digits
            }
            None => true,
        };
        if stale {
            let text = self.display_text();
            *self.display_cache.borrow_mut() = Some(DisplayCache {
                value_bits,
                mode: self.mode,
                num_digits: self.num_digits,
                text,
            });
        }
        Ref::map(self.display_cache.borrow(), |cache| {
            cache
                .as_ref()
                .expect("the LCD value cache must be filled before this read; it is assigned immediately above")
                .text
                .as_str()
        })
    }

    /// Whether the value carries a fractional part that the `Dec` readout should show.
    ///
    /// A float's `fract()` is exact for the halves and quarters a hand-entered value has, but a
    /// computed one carries representation noise, so "has a fraction" is a tolerance rather than a
    /// comparison: a value within a ten-thousandth of an integer is an integer, and painting a point
    /// for it would show a fraction the caller never asked for.
    fn has_fraction(&self) -> bool {
        (self.value - self.value.trunc()).abs() > 0.0001
    }
}
impl Widget for LCDNumber {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::LCD_NUMBER_DEFAULT_WIDTH,
            crate::widget::metrics::dimensions::LCD_NUMBER_DEFAULT_HEIGHT,
        )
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
            "value_changed" => {
                Some(EventSignalRef::mapped("value_changed", &self.value_changed, |v| {
                    CapabilityValue::Float(*v)
                }))
            }
            "overflow" => Some(EventSignalRef::unit("overflow", &self.overflow)),
            _ => None,
        }
    }
}

/// `LCDNumber`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch, including
/// the `Int`/`Float` value shapes and the `i32` truncation `num_digits`
/// performed.
impl WidgetProperties for LCDNumber {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "value" => Ok(CapabilityValue::Float(self.value())),
            "min_value" => Ok(CapabilityValue::Float(self.min_value())),
            "max_value" => Ok(CapabilityValue::Float(self.max_value())),
            "num_digits" => Ok(CapabilityValue::Int(self.num_digits() as i64)),
            "small_decimal_point" => Ok(CapabilityValue::Bool(self.is_small_decimal_point())),
            "mode" => Ok(CapabilityValue::String(lcd_mode_to_str(self.mode()).to_string())),
            "segment_style" => {
                Ok(CapabilityValue::String(segment_style_to_str(self.segment_style()).to_string()))
            }
            "bezel" => Ok(CapabilityValue::Bool(self.bezel())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "value" => {
                self.set_value(expect_f64(value)?);
                Ok(())
            }
            "min_value" => {
                self.set_min_value(expect_f64(value)?);
                Ok(())
            }
            "max_value" => {
                self.set_max_value(expect_f64(value)?);
                Ok(())
            }
            "num_digits" => {
                self.set_num_digits(expect_i32_saturating(value)?);
                Ok(())
            }
            "small_decimal_point" => {
                self.set_small_decimal_point(expect_bool(value)?);
                Ok(())
            }
            "mode" => {
                self.set_mode(expect_lcd_mode(value)?);
                Ok(())
            }
            "segment_style" => {
                self.set_segment_style(expect_segment_style(value)?);
                Ok(())
            }
            "bezel" => {
                self.set_bezel(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "value",
            "min_value",
            "max_value",
            "num_digits",
            "small_decimal_point",
            "mode",
            "segment_style",
            "bezel",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `lcd_number` publishes.
    ///
    /// All three assign state — a number, a display mode and a segment style — so
    /// each needs an argument a command carries none of. They are refused as
    /// [`CapabilityAccessError::OutOfRange`] (use the property route
    /// `set("value", ..)` / `set("mode", ..)` / `set("segment_style", ..)`) rather
    /// than reported unknown.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "set_value" | "set_mode" | "set_segment_style" => {
                Err(CapabilityAccessError::OutOfRange)
            }
            _ => self.default_command(name),
        }
    }
}
impl EventHandler for LCDNumber {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
    }
}
impl Draw for LCDNumber {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();

        // The panel and its lit segments resolve explicit style first, then the
        // theme's resolved style for this control, and only then a literal. The
        // theme step is what makes an appearance switch visible; previously the
        // panel fell back to a hardcoded black and the segments to a hardcoded red,
        // so light and dark rendered identically.
        //
        // An LCD kind classifies as `Text` in the role table, and `Text` resolves
        // with `background_color: None` — a text role has no surface of its own. So
        // the panel falls back to the *theme's* background rather than to a literal,
        // which is what makes the panel follow the appearance.
        //
        // `resolved_theme_style` and `current_theme` each take and release the global
        // manager's lock internally, so no guard is held across either call or the
        // draw (the mutex is not re-entrant).
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("lcd_number");
        let theme_background =
            crate::style::palette_shared().map(|theme| theme.background).unwrap_or(Color::BLACK);
        let resolved = style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(theme_background);
        let fg_color = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::rgb(255, 0, 0));
        // The panel is inset from the window's own colour: a bare `Text` role has no
        // surface, so an untinted fallback to `theme.colors.background` would be
        // byte-identical to the frame behind it and the panel would be invisible.
        let bg_color = resolved.blend(&fg_color, 0.08);
        context.face_with_gradient_corners(
            rect,
            bg_color,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        let display_text = self.display_text_cached();
        // The panel is `num_digits` cells wide, always — that is what the property means. It used
        // to be sized by the *text* (`display_text.len()`), so the digit cells shrank and grew as
        // the value changed length and the readout's shape bore no relation to `num_digits` except
        // in the divisor. `display_text` now pads to the budget, so the two agree by construction:
        // the string is exactly `num_digits` cells (or more, for a value too wide to fit, in which
        // case the panel follows it rather than clipping its leading digits).
        let cells = (self.num_digits.max(1) as usize).max(display_text.chars().count());
        let metrics = self.digit_metrics(cells, rect);
        let digit_height = rect.height * 7 / 10;
        let panel_width = metrics.cell_width as i32 * cells as i32;
        let start_x = rect.x + ((rect.width as i32 - panel_width) / 2);
        let start_y = rect.y + ((rect.height as i32 - digit_height as i32) / 2);
        if self.bezel {
            // Before the digits, so a lit segment at the very edge of its cell
            // covers the bezel rather than being cut by it.
            self.draw_bezel(
                context,
                Rect::new(start_x, start_y, panel_width.max(0) as u32, digit_height),
                bg_color,
            );
        }
        for (i, ch) in display_text.chars().enumerate() {
            let digit_x =
                (start_x + i as i32 * metrics.cell_width as i32 + metrics.digit_offset) as u32;
            let digit_y = start_y as u32;
            self.draw_digit(
                context,
                ch,
                digit_x,
                digit_y,
                metrics.digit_width,
                digit_height,
                metrics.segment_width,
                fg_color,
            );
        }
        if self.check_overflow() {
            // Overflow is the state a user has to act on, so it reads the theme's
            // warning token rather than a literal yellow.
            let overflow_color = crate::style::semantic_color(crate::style::SemanticColor::Warning)
                .map(|token| token.blend(&bg_color, 0.2))
                .unwrap_or_else(|| fg_color.blend(&bg_color, 0.3));
            context.fill_circle(Point::new(rect.x + 10, rect.y + 10), 5, overflow_color);
        }
        // This control handles no input of its own, so disabling it changes nothing a pointer
        // could notice — the receded picture is the only evidence that it is off (W5-03).
        self.base.paint_disabled_veil(context, rect);
    }
}

/// One digit's horizontal geometry inside the panel's cell grid.
///
/// See [`LCDNumber::digit_metrics`] for why a digit does not fill its cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DigitMetrics {
    /// The full cell width the panel divides its rectangle into.
    cell_width: u32,
    /// The width the seven-segment glyph occupies inside the cell.
    digit_width: u32,
    /// The left inset from the cell's edge to the glyph's box.
    digit_offset: i32,
    /// The thickness of one segment.
    segment_width: u32,
}

impl LCDNumber {
    /// The horizontal geometry of one digit inside its cell.
    ///
    /// A digit used to span its whole cell, so two neighbouring digits' vertical segments met
    /// exactly at the cell boundary: a run of eights painted as one solid block (the committed
    /// snapshot showed it). The inset is what makes each digit a separate glyph, and it is
    /// derived from the cell rather than fixed so a small panel still gets one pixel of gap.
    fn digit_metrics(&self, cells: usize, rect: Rect) -> DigitMetrics {
        let cell_width = (rect.width / cells.max(1) as u32).max(1);
        let digit_gap = (cell_width / 8).max(1);
        let digit_width = cell_width.saturating_sub(digit_gap).max(1);
        DigitMetrics {
            cell_width,
            digit_width,
            digit_offset: (cell_width.saturating_sub(digit_width) / 2) as i32,
            segment_width: (digit_width / 8).max(1),
        }
    }

    /// Paints the recessed frame around the digit area.
    ///
    /// A sunken well is described by two opposite edges: the top and left are
    /// shadowed, the bottom and right catch the light. Both shades are derived
    /// from the panel's own colour rather than from fixed greys, so the bezel
    /// follows the active appearance instead of vanishing on a dark panel.
    fn draw_bezel(&self, context: &mut RenderContext, area: Rect, panel: Color) {
        if area.width < 2 || area.height < 2 {
            return;
        }
        let shadow = panel.blend(&Color::BLACK, 0.55);
        let highlight = panel.blend(&Color::WHITE, 0.55);
        context.fill_rect(Rect::new(area.x, area.y, area.width, 1), shadow);
        context.fill_rect(Rect::new(area.x, area.y, 1, area.height), shadow);
        context.fill_rect(
            Rect::new(area.x + area.width as i32 - 1, area.y, 1, area.height),
            highlight,
        );
        context.fill_rect(
            Rect::new(area.x, area.y + area.height as i32 - 1, area.width, 1),
            highlight,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_digit(
        &self,
        context: &mut RenderContext,
        ch: char,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        segment_width: u32,
        color: Color,
    ) {
        let segments = self.get_segments(ch);
        // A decimal point is not a seven-segment digit: it owns no segments and is drawn as its own
        // dot at the cell's foot. `get_segments` answers all-false for `.`, so without this arm the
        // character occupied a position and painted nothing -- and `small_decimal_point`, which
        // exists only to choose this dot's size, could not change a pixel.
        if ch == '.' {
            self.draw_decimal_point(context, x, y, width, height, color);
            return;
        }
        let hw = (segment_width / 2) as i32;
        // let mid_x = x as i32 + width as i32 / 2;
        let mid_y = y as i32 + height as i32 / 2;
        let top_y = y as i32;
        let bottom_y = y as i32 + height as i32;
        let left_x = x as i32;
        let right_x = x as i32 + width as i32;
        if segments[0] {
            self.draw_horizontal_segment(
                context,
                left_x + hw,
                top_y,
                right_x - hw,
                top_y + segment_width as i32,
                color,
            );
        }
        if segments[1] {
            self.draw_vertical_segment(
                context,
                right_x - segment_width as i32,
                top_y + hw,
                right_x,
                mid_y - hw,
                color,
            );
        }
        if segments[2] {
            self.draw_vertical_segment(
                context,
                right_x - segment_width as i32,
                mid_y + hw,
                right_x,
                bottom_y - hw,
                color,
            );
        }
        if segments[3] {
            self.draw_horizontal_segment(
                context,
                left_x + hw,
                bottom_y - segment_width as i32,
                right_x - hw,
                bottom_y,
                color,
            );
        }
        if segments[4] {
            self.draw_vertical_segment(
                context,
                left_x,
                mid_y + hw,
                left_x + segment_width as i32,
                bottom_y - hw,
                color,
            );
        }
        if segments[5] {
            self.draw_vertical_segment(
                context,
                left_x,
                top_y + hw,
                left_x + segment_width as i32,
                mid_y - hw,
                color,
            );
        }
        if segments[6] {
            self.draw_horizontal_segment(
                context,
                left_x + hw,
                mid_y - hw / 2,
                right_x - hw,
                mid_y + hw / 2,
                color,
            );
        }
    }
    /// Draws a decimal point: a square dot on the cell's baseline.
    ///
    /// # The two sizes, and why this is a property at all
    ///
    /// A seven-segment panel's cells are wide because the digits are; a decimal point is a *mark*
    /// rather than a glyph, so at full cell width it reads as a stray bar between two digits rather
    /// than as punctuation. `small_decimal_point` (the reference toolkit's own name for the choice, and the field this
    /// widget publishes) selects the reduced dot; the normal one is a quarter of the segment
    /// thickness wide, which is the smallest mark that still reads on a panel this coarse.
    ///
    /// The dot is anchored to the cell's **foot**, not its centre: a decimal point sits on the
    /// baseline, and a dot vertically centred between two digits reads as a middle dot — a
    /// different piece of punctuation.
    fn draw_decimal_point(
        &self,
        context: &mut RenderContext,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        color: Color,
    ) {
        let side = if self.small_decimal_point {
            // Reduced: a third of the cell's width, which is what "small" means beside a digit that
            // fills the cell.
            (width / 3).max(1)
        } else {
            // Normal: half the cell's width. Not the full width -- the point would touch the digits
            // on either side of it and read as a bar.
            (width / 2).max(1)
        };
        // Horizontally centred in its cell, flush with the cell's foot and inset by one dot's side so
        // it does not sit on the baseline the digits rest on.
        let dot_x = x as i32 + (width as i32 - side as i32) / 2;
        let dot_y = y as i32 + height as i32 - side as i32 - (side as i32 / 4);
        context.fill_rect(Rect::new(dot_x, dot_y.max(y as i32), side, side), color);
    }
    fn draw_horizontal_segment(
        &self,
        context: &mut RenderContext,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        color: Color,
    ) {
        let width = (x2 - x1).max(1) as u32;
        let height = (y2 - y1).max(1) as u32;
        match self.segment_style {
            SegmentStyle::Outline => {
                context.draw_rect(Rect::new(x1, y1, width, height), color);
            }
            SegmentStyle::Filled => {
                context.fill_rect(Rect::new(x1, y1, width, height), color);
            }
            SegmentStyle::Flat => {
                context.fill_rect(Rect::new(x1, y1, width, height), color);
            }
        }
    }
    fn draw_vertical_segment(
        &self,
        context: &mut RenderContext,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        color: Color,
    ) {
        let width = (x2 - x1).max(1) as u32;
        let height = (y2 - y1).max(1) as u32;
        match self.segment_style {
            SegmentStyle::Outline => {
                context.draw_rect(Rect::new(x1, y1, width, height), color);
            }
            SegmentStyle::Filled => {
                context.fill_rect(Rect::new(x1, y1, width, height), color);
            }
            SegmentStyle::Flat => {
                context.fill_rect(Rect::new(x1, y1, width, height), color);
            }
        }
    }
    fn get_segments(&self, ch: char) -> [bool; 7] {
        match ch.to_ascii_uppercase() {
            '0' => [true, true, true, true, true, true, false],
            '1' => [false, true, true, false, false, false, false],
            '2' => [true, true, false, true, true, false, true],
            '3' => [true, true, true, true, false, false, true],
            '4' => [false, true, true, false, false, true, true],
            '5' => [true, false, true, true, false, true, true],
            '6' => [true, false, true, true, true, true, true],
            '7' => [true, true, true, false, false, false, false],
            '8' => [true, true, true, true, true, true, true],
            '9' => [true, true, true, true, false, true, true],
            'A' => [true, true, true, false, true, true, true],
            'B' => [false, false, true, true, true, true, true],
            'C' => [true, false, false, true, true, true, false],
            'D' => [false, true, true, true, true, false, true],
            'E' => [true, false, false, true, true, true, true],
            'F' => [true, false, false, false, true, true, true],
            '-' => [false, false, false, false, false, false, true],
            '.' => [false, false, false, false, false, false, false],
            ' ' => [false, false, false, false, false, false, false],
            _ => [false, false, false, false, false, false, false],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Rect;
    use crate::widget::svg::render_to_svg;

    /// The paint path's readout is memoised and refreshes when its inputs change (WDGT-06).
    #[test]
    fn the_drawn_readout_is_cached_and_refreshes_when_an_input_changes() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_value(42.0);
        assert_eq!(&*lcd.display_text_cached(), lcd.display_text().as_str());
        assert_eq!(
            &*lcd.display_text_cached(),
            lcd.display_text().as_str(),
            "a second frame reuses it"
        );

        lcd.set_value(7.0);
        assert_eq!(&*lcd.display_text_cached(), lcd.display_text().as_str());
        lcd.set_mode(LCDNumberMode::Hex);
        assert_eq!(&*lcd.display_text_cached(), lcd.display_text().as_str());
        lcd.set_num_digits(3);
        assert_eq!(&*lcd.display_text_cached(), lcd.display_text().as_str());
    }

    #[test]
    fn lcd_creation_defaults() {
        let lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        assert!((lcd.value() - 0.0).abs() < f64::EPSILON);
        assert!((lcd.min_value() - (-999999.0)).abs() < f64::EPSILON);
        assert!((lcd.max_value() - 999999.0).abs() < f64::EPSILON);
        assert_eq!(lcd.num_digits(), 6);
        assert!(!lcd.is_small_decimal_point());
        assert_eq!(lcd.mode(), LCDNumberMode::Dec);
        assert_eq!(lcd.segment_style(), SegmentStyle::Filled);
        assert!(!lcd.check_overflow());
    }

    #[test]
    fn lcd_set_value() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_value(42.5);
        assert!((lcd.value() - 42.5).abs() < f64::EPSILON);
    }

    #[test]
    fn lcd_set_value_clamps() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_value(9999999.0);
        assert!((lcd.value() - 999999.0).abs() < f64::EPSILON);
        lcd.set_value(-9999999.0);
        assert!((lcd.value() - (-999999.0)).abs() < f64::EPSILON);
    }

    #[test]
    fn lcd_set_min_max_value() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_min_value(-100.0);
        assert!((lcd.min_value() - (-100.0)).abs() < f64::EPSILON);
        lcd.set_max_value(500.0);
        assert!((lcd.max_value() - 500.0).abs() < f64::EPSILON);
    }

    #[test]
    fn lcd_set_num_digits() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_num_digits(4);
        assert_eq!(lcd.num_digits(), 4);
        lcd.set_num_digits(0); // floors at 1
        assert_eq!(lcd.num_digits(), 1);
    }

    #[test]
    fn lcd_small_decimal_point() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        assert!(!lcd.is_small_decimal_point());
        lcd.set_small_decimal_point(true);
        assert!(lcd.is_small_decimal_point());
        lcd.set_small_decimal_point(false);
        assert!(!lcd.is_small_decimal_point());
    }

    #[test]
    fn lcd_mode_roundtrip() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_mode(LCDNumberMode::Hex);
        assert_eq!(lcd.mode(), LCDNumberMode::Hex);
        lcd.set_mode(LCDNumberMode::Oct);
        assert_eq!(lcd.mode(), LCDNumberMode::Oct);
        lcd.set_mode(LCDNumberMode::Bin);
        assert_eq!(lcd.mode(), LCDNumberMode::Bin);
        lcd.set_mode(LCDNumberMode::Dec);
        assert_eq!(lcd.mode(), LCDNumberMode::Dec);
    }

    #[test]
    fn lcd_segment_style_roundtrip() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_segment_style(SegmentStyle::Outline);
        assert_eq!(lcd.segment_style(), SegmentStyle::Outline);
        lcd.set_segment_style(SegmentStyle::Flat);
        assert_eq!(lcd.segment_style(), SegmentStyle::Flat);
        lcd.set_segment_style(SegmentStyle::Filled);
        assert_eq!(lcd.segment_style(), SegmentStyle::Filled);
    }

    /// Neighbouring digits must not share an edge.
    ///
    /// The panel's own snapshot showed `8888` as one solid block: each glyph spanned its whole
    /// cell, so the right vertical of one digit and the left vertical of the next met at the cell
    /// boundary. This pins the inset that separates them, at the census rect and at a narrow one
    /// where the gap has to fall back to one pixel.
    #[test]
    fn digits_are_inset_so_neighbours_do_not_touch() {
        let lcd = LCDNumber::new(Rect::new(0, 0, 240, 120));
        let metrics = lcd.digit_metrics(6, Rect::new(0, 0, 240, 120));
        assert_eq!(metrics.cell_width, 40);
        assert!(metrics.digit_width < metrics.cell_width);
        assert!(metrics.digit_offset > 0, "the glyph is centred, not left-aligned");
        // The right edge of one box and the left edge of the next: strictly less than the cell
        // width, i.e. a real gap rather than a shared boundary.
        let first_right = metrics.digit_offset as u32 + metrics.digit_width;
        let second_left = metrics.cell_width + metrics.digit_offset as u32;
        assert!(first_right < second_left, "{metrics:?}");

        // A narrow panel still leaves one pixel: the gap is floored, not scaled to zero.
        let narrow = lcd.digit_metrics(32, Rect::new(0, 0, 96, 48));
        assert!(narrow.digit_width > 0);
        assert!(narrow.digit_width < narrow.cell_width);
    }

    #[test]
    fn lcd_display_text_dec() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_value(1234.0);
        // Padded to `num_digits` (the default is 6), because that is what the property means:
        // it is the *number of digit positions* the display renders, right-aligned and blank-
        // filled, which is the configured digit-count contract. These tests previously
        // asserted the bare value, which is why `num_digits` could be read for the cell width and
        // ignored for the readout's shape without anything failing.
        assert_eq!(lcd.display_text(), "  1234");
        lcd.set_num_digits(3);
        assert_eq!(lcd.display_text(), "1234", "a value wider than the budget is shown in full");
        lcd.set_num_digits(8);
        assert_eq!(lcd.display_text(), "    1234");
    }

    #[test]
    fn lcd_display_text_hex() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_mode(LCDNumberMode::Hex);
        lcd.set_value(255.0);
        assert_eq!(lcd.display_text(), "    FF");
    }

    #[test]
    fn lcd_display_text_oct() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_mode(LCDNumberMode::Oct);
        lcd.set_value(64.0);
        assert_eq!(lcd.display_text(), "   100");
    }

    #[test]
    fn lcd_display_text_bin() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_mode(LCDNumberMode::Bin);
        lcd.set_value(5.0);
        assert_eq!(lcd.display_text(), "   101");
    }

    #[test]
    fn lcd_decimal_shows_its_point_and_the_other_modes_truncate() {
        // `Dec` used `format!("{}", f64)` while the other three formatted an integer, so a
        // fractional value produced a decimal point the seven-segment renderer had no glyph for,
        // drawing `3.5` as `35` -- a rounding a reader cannot see. `draw_decimal_point` is now that
        // glyph, so `Dec` keeps the point; the three positional modes (16/8/2) have no use for one
        // and truncate, which is what makes the branch a `Dec`-only decision.
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_num_digits(4);
        lcd.set_value(3.5);
        // `num_digits` counts *positions*, so the point is charged against the budget exactly as a
        // sign is: four positions hold three digits and one point. Without that the panel would grow
        // a cell the caller did not ask for the moment a fraction appeared.
        assert_eq!(lcd.display_text(), "  3.");
        assert_eq!(lcd.display_text().chars().count(), 4, "the point is a position, not a digit");

        // A whole value paints no point, so the common case is unchanged.
        lcd.set_value(3.0);
        assert_eq!(lcd.display_text(), "   3");
        // Representation noise on a *whole* value is not a fraction: `0.1 + 0.2 - 0.3` is
        // 5.55e-17 rather than 0, and painting a point for it would show a fraction the caller never
        // asked for. The tolerance in `has_fraction` is what makes this an integer.
        lcd.set_value(0.1 + 0.2 - 0.3);
        assert_eq!(lcd.display_text(), "   0", "noise is not a fraction");
        // A real fraction below one still shows its point, so the tolerance is not a blanket
        // "small values are whole".
        lcd.set_value(0.3);
        assert_eq!(lcd.display_text(), "  0.");

        // The positional modes truncate the fraction rather than splitting the digits across a
        // base that has no point.
        for (mode, expected) in [
            (LCDNumberMode::Hex, "   3"),
            (LCDNumberMode::Oct, "   3"),
            (LCDNumberMode::Bin, "  11"),
        ] {
            lcd.set_mode(mode);
            lcd.set_value(3.5);
            assert_eq!(lcd.display_text(), expected, "{mode:?} is positional");
        }

        // A magnitude larger than `i64::MAX` saturates rather than producing an exponent or a
        // wrapped value. That is the honest behaviour of a seven-segment readout: it shows the
        // largest integer it can represent, and `check_overflow()` is what tells the caller the
        // value did not fit. Before this, `Dec` rendered `1e20` as the literal characters
        // `1`,`e`,`2`,`0`, which is not a number at all.
        lcd.set_mode(LCDNumberMode::Dec);
        lcd.set_max_value(1e21);
        lcd.set_value(1e20);
        let shown = lcd.display_text();
        assert!(
            !shown.contains('e') && !shown.contains('.'),
            "a large value must render as digits, not as an exponent: {shown:?}"
        );
        assert!(
            shown.trim().chars().all(|ch| ch.is_ascii_digit()),
            "every visible cell must be a digit: {shown:?}"
        );
    }

    /// `small_decimal_point` chooses the point's size, and the point reaches the pixels.
    ///
    /// # What was dead, and what proves it is alive now
    ///
    /// `small_decimal_point` was stored, published (getter, setter, schema row, round-trip test) and
    /// read by nothing -- and it *could not* be read, because no decimal point was drawn at all.
    /// This asserts the two settings paint different amounts of ink in the point's own cell, which
    /// is the thing the property names.
    #[test]
    fn small_decimal_point_changes_the_dot_it_names() {
        let build = |small: bool| {
            let mut lcd = LCDNumber::new(Rect::new(0, 0, 120, 40));
            lcd.set_num_digits(1);
            lcd.set_value(0.5);
            lcd.set_small_decimal_point(small);
            lcd
        };
        // The panel is one digit plus the point, so the point's cell is the trailing half.
        assert_eq!(build(false).display_text(), "0.");

        let large = render_to_svg(&mut build(false));
        let small = render_to_svg(&mut build(true));
        assert_ne!(
            large, small,
            "the two settings must not render identically -- that was the dead state"
        );

        // And the point is drawn at all: a value with a fraction paints more than the same digits
        // without one. `render_to_svg` is a string, so the comparison is on its `rect` count.
        let with_point = render_to_svg(&mut build(false));
        let mut whole = LCDNumber::new(Rect::new(0, 0, 120, 40));
        whole.set_num_digits(1);
        whole.set_value(0.0);
        let without_point = render_to_svg(&mut whole);
        assert!(
            with_point.matches("<rect").count() > without_point.matches("<rect").count(),
            "the point adds a filled mark: {} vs {}",
            with_point.matches("<rect").count(),
            without_point.matches("<rect").count()
        );
    }

    #[test]
    fn lcd_negative_values_charge_the_sign_against_the_budget() {
        // The sign occupies a position, so it comes out of `num_digits` rather than being added
        // on top of it — otherwise a 6-digit readout of a negative number would render seven
        // cells and overflow the panel it was sized for.
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_num_digits(4);
        lcd.set_value(-42.0);
        assert_eq!(lcd.display_text(), " -42");
        assert_eq!(lcd.display_text().chars().count(), 4);
    }

    #[test]
    fn lcd_overflow_detection() {
        let lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        // Freshly constructed, no overflow has been requested.
        assert!(!lcd.check_overflow());

        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_value(500000.0);
        assert!(!lcd.check_overflow()); // value is within default range
    }

    #[test]
    fn lcd_overflow_is_emitted_and_sticky() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        let emitted = Arc::new(AtomicUsize::new(0));
        let counter = emitted.clone();
        lcd.overflow.connect(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });

        // An out-of-range value clamps the display and raises overflow.
        lcd.set_value(9_999_999.0);
        assert!(lcd.check_overflow());
        assert_eq!(emitted.load(Ordering::SeqCst), 1);
        assert!((lcd.value() - 999_999.0).abs() < f64::EPSILON);

        // Sticky until the next in-range set clears it.
        lcd.set_value(9_999_999.0);
        assert!(lcd.check_overflow());
        assert_eq!(emitted.load(Ordering::SeqCst), 2);

        lcd.set_value(42.0);
        assert!(!lcd.check_overflow());
        assert_eq!(emitted.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn lcd_geometry_delegation() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        lcd.set_geometry(Rect::new(10, 10, 300, 60));
        assert_eq!(lcd.geometry(), Rect::new(10, 10, 300, 60));
    }

    #[test]
    fn lcd_visibility() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        assert!(lcd.is_visible());
        lcd.hide();
        assert!(!lcd.is_visible());
        lcd.show();
        assert!(lcd.is_visible());
    }

    #[test]
    fn lcd_enabled() {
        let mut lcd = LCDNumber::new(Rect::new(0, 0, 200, 50));
        assert!(lcd.is_enabled());
        lcd.set_enabled(false);
        assert!(!lcd.is_enabled());
        lcd.set_enabled(true);
        assert!(lcd.is_enabled());
    }

    #[test]
    fn lcd_id_kind() {
        let lcd_a = LCDNumber::new(Rect::new(0, 0, 100, 50));
        let lcd_b = LCDNumber::new(Rect::new(0, 0, 100, 50));
        assert_ne!(lcd_a.id(), lcd_b.id());
        assert_eq!(lcd_a.kind(), WidgetKind::LCDNumber);
        assert_eq!(lcd_b.kind(), WidgetKind::LCDNumber);
    }

    #[test]
    fn lcd_signal_accessors() {
        let lcd = LCDNumber::new(Rect::new(0, 0, 100, 50));
        let _value_changed = &lcd.value_changed;
        let _overflow = &lcd.overflow;
    }

    /// The bezel is opt-in, and when enabled it adds the shadowed top/left and
    /// lit bottom/right edges around the digit area.
    #[test]
    fn lcd_bezel_is_opt_in_and_frames_the_digit_area() {
        let mut flat = LCDNumber::new(Rect::new(0, 0, 200, 50));
        flat.set_value(42.0);
        assert!(!flat.bezel(), "the panel is flat by default");
        let flat_svg = render_to_svg(&mut flat);

        flat.set_bezel(true);
        assert!(flat.bezel());
        let bezelled = render_to_svg(&mut flat);
        assert_ne!(flat_svg, bezelled, "the bezel reaches the rendering");
        assert_eq!(
            bezelled.matches("<rect").count(),
            flat_svg.matches("<rect").count() + 4,
            "four 1px edges are added"
        );

        flat.set_bezel(false);
        assert_eq!(render_to_svg(&mut flat), flat_svg, "turning it off restores the flat panel");
    }
}
