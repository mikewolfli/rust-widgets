// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Shared slider protocol for meter controls.
//!
//! The meter family exposes several controls that map a pointer position or a
//! key press onto a bounded value: [`crate::meter::ScaleSlider`],
//! [`crate::meter::RotaryWheel`] and [`crate::meter::Knob`]. They all need the
//! same range clamping, step quantisation, inversion and tick specification. This
//! module states those rules once so the controls cannot drift apart.

/// Submits a value change to the accessibility bridge when the control is mounted.
///
/// Shared by the meter controls so every clamped value write reports the same way
/// as the core controls (`CheckBox`, `Slider`).
#[cfg(not(alloc_frugal))]
pub(crate) fn notify_value_changed(base: &rust_widgets::widget::BaseWidget) {
    if let Some(id) = rust_widgets::widget::runtime::registry_id_of(base.id()) {
        rust_widgets::widget::a11y_submit::submit_value_changed(id);
    }
}

/// The interaction strength used by the meter controls' hover/pressed feedback:
/// `0.0` at rest or disabled, `0.5` while hovered, `1.0` while pressed.
pub(crate) fn hover_strength(base: &rust_widgets::widget::BaseWidget) -> f32 {
    if !base.is_enabled() {
        0.0
    } else if base.is_pressed() {
        1.0
    } else if base.is_hovered() {
        0.5
    } else {
        0.0
    }
}

/// Lifts an accent colour toward white by the interaction strength.
pub(crate) fn lift_color(
    color: rust_widgets::core::Color,
    strength: f32,
) -> rust_widgets::core::Color {
    if strength <= 0.0 {
        color
    } else {
        color.blend(&rust_widgets::core::Color::WHITE, (0.22 * strength).clamp(0.0, 0.5))
    }
}

/// Paints the hover/pressed halo around a meter control.
pub(crate) fn paint_hover_halo(
    context: &mut rust_widgets::render::RenderContext,
    base: &rust_widgets::widget::BaseWidget,
    rect: rust_widgets::core::Rect,
    accent: rust_widgets::core::Color,
    radius: u32,
) {
    let strength = hover_strength(base);
    if strength <= 0.0 {
        return;
    }
    let color = accent.with_alpha((60.0 + 80.0 * strength) as u8);
    context.draw_rounded_rect_stroke(rect, radius, color, 2);
}

/// An inclusive numeric range for a slider-like control.
///
/// Bounds are stored in the order supplied, but every arithmetic helper works on
/// the ordered pair (`low <= high`). That makes an inverted range safe to use:
/// clamping never panics and a degenerate range maps every fraction to its single
/// point. Non-finite bounds are sanitised to zero on construction so the stored
/// span is always finite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderRange {
    /// The first bound supplied by the caller.
    pub minimum: f64,
    /// The second bound supplied by the caller.
    pub maximum: f64,
}

impl SliderRange {
    /// Creates a range from two bounds, sanitising non-finite values to zero.
    pub fn new(minimum: f64, maximum: f64) -> Self {
        let sanitize = |value: f64| if value.is_finite() { value } else { 0.0 };
        Self { minimum: sanitize(minimum), maximum: sanitize(maximum) }
    }

    /// The lower of the two stored bounds.
    pub fn low(&self) -> f64 {
        self.minimum.min(self.maximum)
    }

    /// The higher of the two stored bounds.
    pub fn high(&self) -> f64 {
        self.minimum.max(self.maximum)
    }

    /// The distance between the two bounds.
    pub fn span(&self) -> f64 {
        self.high() - self.low()
    }

    /// Whether both bounds describe the same point.
    pub fn is_degenerate(&self) -> bool {
        self.span() <= 0.0
    }

    /// Clamps `value` into the ordered range.
    ///
    /// A `NaN` value has no position on the scale, so it takes the lower bound.
    /// Infinities clamp to the bound they lie past.
    pub fn clamp(&self, value: f64) -> f64 {
        let low = self.low();
        let high = self.high();
        if value.is_nan() || value < low {
            low
        } else if value > high {
            high
        } else {
            value
        }
    }

    /// Maps `value` to a `0.0 ..= 1.0` fraction of the range.
    pub fn fraction_of(&self, value: f64) -> f64 {
        let span = self.span();
        if span <= 0.0 {
            return 0.0;
        }
        let fraction = (self.clamp(value) - self.low()) / span;
        if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        }
    }

    /// Maps a `0.0 ..= 1.0` fraction back to a value inside the range.
    pub fn value_at(&self, fraction: f64) -> f64 {
        let fraction = if fraction.is_nan() { 0.0 } else { fraction.clamp(0.0, 1.0) };
        self.low() + self.span() * fraction
    }
}

impl Default for SliderRange {
    fn default() -> Self {
        Self::new(0.0, 100.0)
    }
}

/// Tick geometry for a slider scale.
///
/// `spacing` is the distance, in value units, between adjacent major ticks.
/// `minor_per_major` is the number of minor intervals between two major ticks;
/// `show_minor` enables drawing the minor marks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickSpec {
    /// Value distance between two major ticks.
    pub spacing: f64,
    /// Number of minor intervals between adjacent major ticks.
    pub minor_per_major: u32,
    /// Whether minor ticks are drawn.
    pub show_minor: bool,
}

impl TickSpec {
    /// Creates a tick specification with the supplied major spacing.
    ///
    /// A non-positive or non-finite spacing falls back to `10.0` so tick
    /// generation always has a usable stride.
    pub fn new(spacing: f64) -> Self {
        Self {
            spacing: if spacing.is_finite() && spacing > 0.0 { spacing } else { 10.0 },
            minor_per_major: 4,
            show_minor: true,
        }
    }

    /// Sets the number of minor intervals per major tick. Zero is raised to one.
    pub fn with_minor_per_major(mut self, count: u32) -> Self {
        self.minor_per_major = count.max(1);
        self
    }

    /// Enables or disables minor ticks.
    pub fn with_minor(mut self, show: bool) -> Self {
        self.show_minor = show;
        self
    }

    /// The major tick positions across `range`, starting at the range's low end.
    pub fn major_ticks(&self, range: SliderRange) -> Vec<f64> {
        let spacing = self.spacing;
        if !spacing.is_finite() || spacing <= 0.0 {
            return Vec::new();
        }
        let span = range.span();
        if span <= 0.0 {
            return vec![range.low()];
        }
        let count = (span / spacing).floor().min(1000.0) as usize;
        let mut ticks = Vec::with_capacity(count + 1);
        for index in 0..=count {
            let value = range.low() + index as f64 * spacing;
            if value <= range.high() + spacing * 1e-9 {
                ticks.push(value.min(range.high()));
            }
        }
        ticks
    }

    /// The minor tick positions across `range`, excluding positions that coincide
    /// with a major tick.
    pub fn minor_ticks(&self, range: SliderRange) -> Vec<f64> {
        if !self.show_minor || self.minor_per_major <= 1 {
            return Vec::new();
        }
        let spacing = self.spacing;
        if !spacing.is_finite() || spacing <= 0.0 || range.span() <= 0.0 {
            return Vec::new();
        }
        let major = self.major_ticks(range);
        let minor_spacing = spacing / self.minor_per_major as f64;
        let mut ticks = Vec::new();
        for major_index in 0..=major.len() {
            for step in 1..self.minor_per_major {
                let value = range.low()
                    + (major_index as f64 * self.minor_per_major as f64 + step as f64)
                        * minor_spacing;
                if value >= range.high() - minor_spacing * 1e-9 {
                    continue;
                }
                let on_major =
                    major.iter().any(|tick| (tick - value).abs() <= minor_spacing * 1e-9);
                if !on_major {
                    ticks.push(value);
                }
            }
            if major_index == major.len() {
                break;
            }
        }
        ticks.sort_by(|a, b| a.total_cmp(b));
        ticks
    }

    /// All major and minor tick positions, sorted and deduplicated.
    pub fn all_ticks(&self, range: SliderRange) -> Vec<f64> {
        let mut ticks = self.major_ticks(range);
        ticks.extend(self.minor_ticks(range));
        ticks.sort_by(|a, b| a.total_cmp(b));
        ticks.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * a.abs().max(1.0));
        ticks
    }
}

impl Default for TickSpec {
    fn default() -> Self {
        Self::new(10.0)
    }
}

/// The shared value-mapping contract for slider-like meter controls.
///
/// Implementors supply a range, step and optional inversion and tick layout; the
/// default methods provide clamping, step quantisation and the two-way
/// fraction/value mapping used by pointer and keyboard handling.
pub trait SliderProtocol {
    /// The inclusive value range.
    fn range(&self) -> SliderRange;

    /// The value increment used by quantisation and stepping. A value that is not
    /// positive or finite disables quantisation.
    fn step(&self) -> f64 {
        1.0
    }

    /// Whether the visual scale runs from maximum to minimum instead of minimum
    /// to maximum.
    fn inverted(&self) -> bool {
        false
    }

    /// The tick specification for the scale.
    fn ticks(&self) -> TickSpec {
        TickSpec::default()
    }

    /// Clamps `value` into the protocol's ordered range.
    fn clamp_value(&self, value: f64) -> f64 {
        self.range().clamp(value)
    }

    /// Quantises `value` to the nearest step boundary measured from the range's
    /// low end, then clamps it into the range.
    ///
    /// A non-positive, non-finite or larger-than-span stride is handled without
    /// panicking: a disabled step returns the clamped value unchanged, and a
    /// quantised value that would leave the range is pulled back to its bound.
    fn quantize(&self, value: f64) -> f64 {
        let range = self.range();
        let clamped = range.clamp(value);
        let step = self.step();
        if !step.is_finite() || step <= 0.0 || range.is_degenerate() {
            return clamped;
        }
        let offset = (clamped - range.low()) / step;
        if !offset.is_finite() {
            return clamped;
        }
        let snapped = range.low() + offset.round() * step;
        if snapped.is_finite() {
            range.clamp(snapped)
        } else {
            clamped
        }
    }

    /// Maps a value to a display fraction, applying inversion when requested.
    fn value_to_fraction(&self, value: f64) -> f64 {
        let fraction = self.range().fraction_of(value);
        if self.inverted() {
            1.0 - fraction
        } else {
            fraction
        }
    }

    /// Maps a display fraction back to a quantised value, applying inversion when
    /// requested.
    fn fraction_to_value(&self, fraction: f64) -> f64 {
        let fraction = if fraction.is_nan() { 0.0 } else { fraction.clamp(0.0, 1.0) };
        let base_fraction = if self.inverted() { 1.0 - fraction } else { fraction };
        self.quantize(self.range().value_at(base_fraction))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestSlider {
        range: SliderRange,
        step: f64,
        inverted: bool,
        ticks: TickSpec,
    }

    impl TestSlider {
        fn new(minimum: f64, maximum: f64, step: f64) -> Self {
            Self {
                range: SliderRange::new(minimum, maximum),
                step,
                inverted: false,
                ticks: TickSpec::default(),
            }
        }
    }

    impl SliderProtocol for TestSlider {
        fn range(&self) -> SliderRange {
            self.range
        }
        fn step(&self) -> f64 {
            self.step
        }
        fn inverted(&self) -> bool {
            self.inverted
        }
        fn ticks(&self) -> TickSpec {
            self.ticks
        }
    }

    #[test]
    fn range_clamps_both_sides_and_handles_nan_and_infinity() {
        let range = SliderRange::new(0.0, 100.0);
        assert_eq!(range.clamp(-5.0), 0.0);
        assert_eq!(range.clamp(42.5), 42.5);
        assert_eq!(range.clamp(500.0), 100.0);
        assert_eq!(range.clamp(f64::NAN), 0.0);
        assert_eq!(range.clamp(f64::INFINITY), 100.0);
        assert_eq!(range.clamp(f64::NEG_INFINITY), 0.0);
    }

    #[test]
    fn range_orders_an_inverted_pair_and_sanitises_non_finite_bounds() {
        let range = SliderRange::new(10.0, 0.0);
        assert_eq!(range.low(), 0.0);
        assert_eq!(range.high(), 10.0);
        assert_eq!(range.clamp(5.0), 5.0);
        let mutated = SliderRange::new(f64::NAN, f64::INFINITY);
        assert_eq!(mutated.low(), 0.0);
        assert_eq!(mutated.high(), 0.0);
        assert!(mutated.is_degenerate());
    }

    #[test]
    fn fraction_and_value_round_trip() {
        let range = SliderRange::new(-10.0, 30.0);
        assert!((range.fraction_of(-10.0) - 0.0).abs() < 1e-12);
        assert!((range.fraction_of(30.0) - 1.0).abs() < 1e-12);
        assert!((range.fraction_of(10.0) - 0.5).abs() < 1e-12);
        assert!((range.value_at(0.25) - 0.0).abs() < 1e-12);
        assert_eq!(range.value_at(2.0), 30.0);
        assert_eq!(range.value_at(-1.0), -10.0);
    }

    #[test]
    fn step_quantisation_rounds_to_the_nearest_boundary() {
        let slider = TestSlider::new(0.0, 100.0, 10.0);
        assert_eq!(slider.quantize(21.0), 20.0);
        assert_eq!(slider.quantize(26.0), 30.0);
        assert_eq!(slider.quantize(25.0), 30.0);
        assert_eq!(slider.quantize(-12.0), 0.0);
        assert_eq!(slider.quantize(140.0), 100.0);
    }

    #[test]
    fn step_quantisation_handles_odd_origins_and_disabled_steps() {
        let slider = TestSlider::new(5.0, 55.0, 10.0);
        assert_eq!(slider.quantize(13.0), 15.0);
        assert_eq!(slider.quantize(17.0), 15.0);
        let continuous = TestSlider::new(0.0, 10.0, 0.0);
        assert_eq!(continuous.quantize(3.25), 3.25);
        let nan_step = TestSlider::new(0.0, 10.0, f64::NAN);
        assert_eq!(nan_step.quantize(3.25), 3.25);
    }

    #[test]
    fn quantisation_survives_a_tiny_step_without_overflowing() {
        let slider = TestSlider::new(0.0, 100.0, f64::MIN_POSITIVE);
        let value = slider.quantize(42.0);
        assert!(value.is_finite());
        assert!((0.0..=100.0).contains(&value));
    }

    #[test]
    fn inverted_protocol_reverses_the_fraction_mapping() {
        let mut slider = TestSlider::new(0.0, 100.0, 1.0);
        slider.inverted = true;
        assert_eq!(slider.value_to_fraction(0.0), 1.0);
        assert_eq!(slider.value_to_fraction(100.0), 0.0);
        assert!((slider.value_to_fraction(25.0) - 0.75).abs() < 1e-12);
        assert_eq!(slider.fraction_to_value(0.0), 100.0);
        assert_eq!(slider.fraction_to_value(1.0), 0.0);
        assert_eq!(slider.fraction_to_value(0.5), 50.0);
    }

    #[test]
    fn fraction_to_value_quantises_the_mapped_result() {
        let slider = TestSlider::new(0.0, 100.0, 10.0);
        assert_eq!(slider.fraction_to_value(0.26), 30.0);
        assert_eq!(slider.fraction_to_value(0.24), 20.0);
    }

    #[test]
    fn tick_spec_generates_major_minor_and_combined_ticks() {
        let range = SliderRange::new(0.0, 100.0);
        let spec = TickSpec::new(25.0).with_minor_per_major(2);
        assert_eq!(spec.major_ticks(range), vec![0.0, 25.0, 50.0, 75.0, 100.0]);
        let minor = spec.minor_ticks(range);
        assert_eq!(minor.len(), 4);
        assert!((minor[0] - 12.5).abs() < 1e-9);
        let all = spec.all_ticks(range);
        assert_eq!(all.len(), 9);
        let hidden = spec.with_minor(false);
        assert!(hidden.minor_ticks(range).is_empty());
    }

    #[test]
    fn degenerate_tick_ranges_and_bad_specs_are_safe() {
        let range = SliderRange::new(10.0, 10.0);
        let spec = TickSpec::new(0.0);
        assert_eq!(spec.spacing, 10.0);
        assert_eq!(spec.major_ticks(range), vec![10.0]);
        assert!(!spec.minor_ticks(SliderRange::new(0.0, 100.0)).is_empty());
    }

    #[test]
    fn large_span_is_capped_instead_of_allocating_without_bound() {
        let range = SliderRange::new(0.0, 1_000_000_000.0);
        let spec = TickSpec::new(1.0);
        let ticks = spec.major_ticks(range);
        assert!(ticks.len() <= 1001);
        assert!(!ticks.is_empty());
    }
}
