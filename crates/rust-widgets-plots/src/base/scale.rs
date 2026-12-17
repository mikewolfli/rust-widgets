// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Scale divisions, numeric transforms and automatic scale engines.

use super::interval::Interval;

/// A three-level scale division: minor, medium and major tick positions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ScaleDivision {
    /// Lower end of the division.
    pub lower_bound: f64,
    /// Upper end of the division.
    pub upper_bound: f64,
    /// Minor ticks.
    pub minor: Vec<f64>,
    /// Medium ticks.
    pub medium: Vec<f64>,
    /// Major ticks.
    pub major: Vec<f64>,
}

impl ScaleDivision {
    /// Creates an empty division over `lower_bound ..= upper_bound`.
    pub fn new(lower_bound: f64, upper_bound: f64) -> Self {
        Self { lower_bound, upper_bound, minor: Vec::new(), medium: Vec::new(), major: Vec::new() }
    }

    /// Whether the division carries no ticks.
    pub fn is_empty(&self) -> bool {
        self.minor.is_empty() && self.medium.is_empty() && self.major.is_empty()
    }

    /// All ticks at every detail level, sorted and deduplicated.
    pub fn all_ticks(&self) -> Vec<f64> {
        let mut ticks: Vec<f64> = self
            .minor
            .iter()
            .chain(self.medium.iter())
            .chain(self.major.iter())
            .copied()
            .filter(|v| v.is_finite())
            .collect();
        ticks.sort_by(|a, b| a.total_cmp(b));
        ticks.dedup_by(|a, b| (*a - *b).abs() <= f64::EPSILON * a.abs().max(1.0));
        ticks
    }

    /// Major ticks plus bounds.
    pub fn contains(&self, value: f64) -> bool {
        value >= self.lower_bound && value <= self.upper_bound
    }
}

/// A monotone numeric transform used by scale mappings.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ScaleTransform {
    /// Identity transform.
    #[default]
    Linear,
    /// Base-10 logarithm with a positive lower limit.
    Logarithmic {
        /// Smallest value accepted by the transform.
        min_positive: f64,
    },
    /// Signed power transform `sign(x) * |x|^factor`.
    Power {
        /// Exponent, greater than zero.
        factor: f64,
    },
}

impl ScaleTransform {
    /// Applies the transform. Returns `None` for inputs outside the transform domain.
    pub fn transform(&self, value: f64) -> Option<f64> {
        if !value.is_finite() {
            return None;
        }
        match *self {
            Self::Linear => Some(value),
            Self::Logarithmic { min_positive } => {
                let floor = if min_positive.is_finite() && min_positive > 0.0 {
                    min_positive
                } else {
                    f64::MIN_POSITIVE
                };
                if value <= 0.0 {
                    return None;
                }
                Some(value.max(floor).log10())
            }
            Self::Power { factor } => {
                let factor = if factor.is_finite() && factor > 0.0 { factor } else { 1.0 };
                Some(value.signum() * value.abs().powf(factor))
            }
        }
    }

    /// Inverse of [`Self::transform`].
    pub fn inverse(&self, transformed: f64) -> Option<f64> {
        if !transformed.is_finite() {
            return None;
        }
        match *self {
            Self::Linear => Some(transformed),
            Self::Logarithmic { .. } => Some(10.0_f64.powf(transformed)),
            Self::Power { factor } => {
                let factor = if factor.is_finite() && factor > 0.0 { factor } else { 1.0 };
                Some(transformed.signum() * transformed.abs().powf(1.0 / factor))
            }
        }
    }
}

/// Maps data values to pixel values through a transform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleMapping {
    /// Source data interval.
    pub source: Interval,
    /// Target value interval.
    pub target: Interval,
    /// Transform applied before linear interpolation.
    pub transform: ScaleTransform,
}

impl ScaleMapping {
    /// Creates a mapping with the linear transform.
    pub fn new(source: Interval, target: Interval) -> Self {
        Self { source, target, transform: ScaleTransform::Linear }
    }

    /// Creates a mapping with an explicit transform.
    pub fn with_transform(source: Interval, target: Interval, transform: ScaleTransform) -> Self {
        Self { source, target, transform }
    }

    /// Maps a data value into target space, returning `None` when out of transform domain or
    /// when either interval has zero width.
    pub fn map(&self, value: f64) -> Option<f64> {
        if !self.source.is_valid() || !self.target.is_valid() {
            return None;
        }
        let s_min = self.transform.transform(self.source.min)?;
        let s_max = self.transform.transform(self.source.max)?;
        let v = self.transform.transform(value)?;
        let span = s_max - s_min;
        if span == 0.0 || !span.is_finite() {
            return None;
        }
        let t = (v - s_min) / span;
        Some(self.target.min + t * (self.target.max - self.target.min))
    }

    /// Maps a target value back into data space.
    pub fn inv_map(&self, target: f64) -> Option<f64> {
        if !self.source.is_valid() || !self.target.is_valid() {
            return None;
        }
        let span = self.target.max - self.target.min;
        if span == 0.0 || !span.is_finite() {
            return None;
        }
        let s_min = self.transform.transform(self.source.min)?;
        let s_max = self.transform.transform(self.source.max)?;
        let t = (target - self.target.min) / span;
        let transformed = s_min + t * (s_max - s_min);
        self.transform.inverse(transformed)
    }
}

/// An engine that divides a data interval into tick levels.
pub trait ScaleEngine {
    /// Divides `interval` into at most roughly `max_ticks` major ticks.
    fn divide_scale(&self, interval: &Interval, max_ticks: usize) -> ScaleDivision;
}

/// Linear automatic scale engine producing 1-2-5 steps.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LinearScaleEngine {
    /// Whether the bounds are rounded outward to whole major steps.
    pub round_out: bool,
}

impl LinearScaleEngine {
    /// Creates a linear scale engine that keeps the requested bounds.
    pub fn new() -> Self {
        Self { round_out: false }
    }

    /// Creates a linear scale engine that rounds bounds outward.
    pub fn rounded() -> Self {
        Self { round_out: true }
    }
}

impl ScaleEngine for LinearScaleEngine {
    fn divide_scale(&self, interval: &Interval, max_ticks: usize) -> ScaleDivision {
        if !interval.is_valid() {
            return ScaleDivision::new(0.0, 1.0);
        }
        let max_ticks = max_ticks.max(2);
        let span = interval.max - interval.min;
        if span == 0.0 {
            return ScaleDivision::new(interval.min, interval.max);
        }
        let step = nice_step(span, max_ticks);
        if !step.is_finite() || step <= 0.0 {
            return ScaleDivision::new(interval.min, interval.max);
        }
        let (lower, upper) = if self.round_out {
            ((interval.min / step).floor() * step, (interval.max / step).ceil() * step)
        } else {
            (interval.min, interval.max)
        };
        let mut division = ScaleDivision::new(lower, upper);
        let first_major = (lower / step).ceil() as i64;
        let last_major = (upper / step).floor() as i64;
        for i in first_major..=last_major {
            division.major.push(i as f64 * step);
        }
        let minor_step = step / 5.0;
        let medium_step = step / 2.0;
        let first_minor = (lower / minor_step).ceil() as i64;
        let last_minor = (upper / minor_step).floor() as i64;
        for i in first_minor..=last_minor {
            let value = i as f64 * minor_step;
            if is_multiple(value, step) {
                continue;
            }
            if is_multiple(value, medium_step) {
                division.medium.push(value);
            } else {
                division.minor.push(value);
            }
        }
        division
    }
}

/// Logarithmic automatic scale engine.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LogScaleEngine;

impl LogScaleEngine {
    /// Creates a logarithmic scale engine.
    pub fn new() -> Self {
        Self
    }
}

impl ScaleEngine for LogScaleEngine {
    fn divide_scale(&self, interval: &Interval, max_ticks: usize) -> ScaleDivision {
        if !interval.is_valid() || interval.min <= 0.0 || interval.max <= 0.0 {
            return ScaleDivision::new(0.0, 1.0);
        }
        let decades = interval.max.log10() - interval.min.log10();
        if !decades.is_finite() || decades <= 0.0 {
            return ScaleDivision::new(interval.min, interval.max);
        }
        let _ = max_ticks;
        let low_exp = interval.min.log10().floor() as i32;
        let high_exp = interval.max.log10().ceil() as i32;
        let mut division = ScaleDivision::new(interval.min, interval.max);
        for exp in low_exp..=high_exp {
            let base = 10.0_f64.powi(exp);
            for mult in 1..=9 {
                let value = base * mult as f64;
                if value < interval.min || value > interval.max {
                    continue;
                }
                if mult == 1 {
                    division.major.push(value);
                } else if mult == 5 {
                    division.medium.push(value);
                } else {
                    division.minor.push(value);
                }
            }
        }
        division
    }
}

/// Date tick unit used by [`DateAxis`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateTickUnit {
    /// Calendar years.
    Year,
    /// Calendar months.
    Month,
    /// Calendar weeks aligned to Monday midnight.
    Week,
    /// Days.
    Day,
    /// Hours.
    Hour,
    /// Minutes.
    Minute,
    /// Seconds.
    Second,
}

/// Calendar interval hint for how [`DateAxis`] grades date ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DateInterval {
    /// Chooses a calendar interval automatically from the axis span.
    #[default]
    Auto,
    /// Calendar-year ticks at January 1st midnight.
    Year,
    /// Calendar-month ticks at the first day of each month (month length adapts).
    Month,
    /// Week ticks aligned to Monday midnight.
    Week,
    /// Day ticks aligned to midnight.
    Day,
    /// Hour ticks aligned to the start of each hour.
    Hour,
}

/// Date/time interval decision helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DateAxis {
    interval_hint: DateInterval,
}

impl DateAxis {
    /// Creates a date axis helper with automatic interval selection.
    pub fn new() -> Self {
        Self { interval_hint: DateInterval::Auto }
    }

    /// Builder helper selecting a fixed calendar interval hint.
    pub fn with_interval_hint(mut self, interval_hint: DateInterval) -> Self {
        self.interval_hint = interval_hint;
        self
    }

    /// Selects a fixed calendar interval hint.
    pub fn set_interval_hint(&mut self, interval_hint: DateInterval) {
        self.interval_hint = interval_hint;
    }

    /// The selected calendar interval hint.
    pub fn interval_hint(&self) -> DateInterval {
        self.interval_hint
    }

    /// Chooses a calendar unit and stride so the span divides into at most `max_ticks`.
    pub fn choose_unit(span_seconds: f64, max_ticks: usize) -> (DateTickUnit, i64) {
        let max_ticks = max_ticks.max(2) as f64;
        if !span_seconds.is_finite() || span_seconds <= 0.0 {
            return (DateTickUnit::Second, 1);
        }
        let candidates: [(DateTickUnit, f64, i64); 7] = [
            (DateTickUnit::Year, 365.25 * 86400.0, 1),
            (DateTickUnit::Month, 30.0 * 86400.0, 1),
            (DateTickUnit::Week, 7.0 * 86400.0, 1),
            (DateTickUnit::Day, 86400.0, 1),
            (DateTickUnit::Hour, 3600.0, 1),
            (DateTickUnit::Minute, 60.0, 1),
            (DateTickUnit::Second, 1.0, 1),
        ];
        for (unit, seconds, _) in candidates {
            if span_seconds < seconds {
                continue;
            }
            let raw = span_seconds / seconds / max_ticks;
            if raw <= 1.0 {
                return (unit, 1);
            }
            for stride in [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000] {
                if stride as f64 >= raw {
                    return (unit, stride);
                }
            }
        }
        (DateTickUnit::Second, 1)
    }

    /// Produces calendar-aligned tick values for `interval` (Unix seconds).
    pub fn divide(&self, interval: &Interval, max_ticks: usize) -> Vec<f64> {
        if !interval.is_valid() {
            return Vec::new();
        }
        let span = interval.max - interval.min;
        let (unit, stride) = match self.interval_hint {
            DateInterval::Auto => Self::choose_unit(span, max_ticks),
            DateInterval::Year => (DateTickUnit::Year, 1),
            DateInterval::Month => (DateTickUnit::Month, 1),
            DateInterval::Week => (DateTickUnit::Week, 1),
            DateInterval::Day => (DateTickUnit::Day, 1),
            DateInterval::Hour => (DateTickUnit::Hour, 1),
        };
        let mut ticks = Vec::new();
        match unit {
            DateTickUnit::Year => {
                let (y0, _, _, _, _, _) = civil_from_seconds(interval.min);
                let first_year = y0 + if is_start_of_year(interval.min) { 0 } else { 1 };
                let last_year = civil_from_seconds(interval.max).0;
                let mut year = first_year;
                while year <= last_year && ticks.len() < 4096 {
                    let t = seconds_from_civil(year, 1, 1, 0, 0, 0.0);
                    if t >= interval.min && t <= interval.max {
                        ticks.push(t);
                    }
                    year += stride as i32;
                }
            }
            DateTickUnit::Month => {
                let (mut year, mut month, _, _, _, _) = civil_from_seconds(interval.min);
                if !is_start_of_month(interval.min) {
                    advance_month(&mut year, &mut month, 1);
                }
                loop {
                    if ticks.len() >= 4096 {
                        break;
                    }
                    let t = seconds_from_civil(year, month, 1, 0, 0, 0.0);
                    if t > interval.max {
                        break;
                    }
                    if t >= interval.min {
                        ticks.push(t);
                    }
                    advance_month(&mut year, &mut month, stride.max(1) as u32);
                }
            }
            DateTickUnit::Week => {
                // 1970-01-01 was a Thursday, so Monday-based weeks start three days earlier.
                let day_index = (interval.min.floor() as i64).div_euclid(86400);
                let weekday = (day_index + 3).rem_euclid(7);
                let mut week_start_day = day_index - weekday;
                let step_days = 7 * stride.max(1);
                loop {
                    if ticks.len() >= 4096 {
                        break;
                    }
                    let t = week_start_day as f64 * 86400.0;
                    if t > interval.max + 1e-6 {
                        break;
                    }
                    if t >= interval.min {
                        ticks.push(t);
                    }
                    week_start_day += step_days;
                }
            }
            _ => {
                let seconds = match unit {
                    DateTickUnit::Day => 86400.0,
                    DateTickUnit::Hour => 3600.0,
                    DateTickUnit::Minute => 60.0,
                    DateTickUnit::Second => 1.0,
                    DateTickUnit::Year | DateTickUnit::Month | DateTickUnit::Week => unreachable!(),
                };
                let step = seconds * stride.max(1) as f64;
                let first = (interval.min / step).ceil() * step;
                let mut value = first;
                while value <= interval.max + 1e-6 && ticks.len() < 4096 {
                    if value >= interval.min {
                        ticks.push(value);
                    }
                    value += step;
                }
            }
        }
        ticks
    }
}

/// Formats Unix seconds as a calendar tick label.
///
/// The shortest form that still distinguishes the timestamp is used: a year
/// boundary prints `YYYY`, a month boundary prints `YYYY-MM`, a midnight time prints
/// `YYYY-MM-DD`, and other times include `HH:MM` (plus seconds when non-zero).
/// Non-finite input returns `"NaN"`.
pub fn format_date_tick(seconds: f64) -> String {
    if !seconds.is_finite() {
        return "NaN".to_string();
    }
    let (year, month, day, hour, minute, second) = civil_from_seconds(seconds);
    if is_start_of_year(seconds) {
        format!("{year:04}")
    } else if is_start_of_month(seconds) {
        format!("{year:04}-{month:02}")
    } else if hour == 0 && minute == 0 && second.abs() < 1e-6 {
        format!("{year:04}-{month:02}-{day:02}")
    } else if second.abs() < 1e-6 {
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
    } else {
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{:02}", second.round() as i64)
    }
}

/// Automatic date scale engine delegating to [`DateAxis`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DateScaleEngine;

impl ScaleEngine for DateScaleEngine {
    fn divide_scale(&self, interval: &Interval, max_ticks: usize) -> ScaleDivision {
        if !interval.is_valid() {
            return ScaleDivision::new(0.0, 1.0);
        }
        let ticks = DateAxis::new().divide(interval, max_ticks);
        let mut division = ScaleDivision::new(interval.min, interval.max);
        division.major = ticks;
        division
    }
}

/// Computes a 1-2-5 "nice" tick step covering `span` in at most `target` steps.
pub fn nice_step(span: f64, target: usize) -> f64 {
    if !span.is_finite() || span <= 0.0 || target == 0 {
        return 1.0;
    }
    let raw = span / target as f64;
    let magnitude = 10.0_f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let nice = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * magnitude
}

fn is_multiple(value: f64, step: f64) -> bool {
    if step <= 0.0 {
        return false;
    }
    let ratio = value / step;
    (ratio - ratio.round()).abs() <= 1e-9
}

/// Converts Unix seconds to `(year, month, day, hour, minute, second)`.
fn civil_from_seconds(seconds: f64) -> (i32, u32, u32, u32, u32, f64) {
    let total = seconds.floor() as i64;
    let days = total.div_euclid(86400);
    let rem = total.rem_euclid(86400);
    let hour = (rem / 3600) as u32;
    let minute = ((rem % 3600) / 60) as u32;
    let second = (rem % 60) as f64 + (seconds - seconds.floor());
    let (year, month, day) = civil_from_days(days);
    (year, month, day, hour, minute, second)
}

fn seconds_from_civil(year: i32, month: u32, day: u32, hour: i64, minute: i64, second: f64) -> f64 {
    let days = days_from_civil(year, month, day);
    days as f64 * 86400.0 + hour as f64 * 3600.0 + minute as f64 * 60.0 + second
}

fn is_start_of_year(seconds: f64) -> bool {
    let (_, month, day, hour, minute, second) = civil_from_seconds(seconds);
    month == 1 && day == 1 && hour == 0 && minute == 0 && second.abs() < 1e-6
}

fn is_start_of_month(seconds: f64) -> bool {
    let (_, _, day, hour, minute, second) = civil_from_seconds(seconds);
    day == 1 && hour == 0 && minute == 0 && second.abs() < 1e-6
}

fn advance_month(year: &mut i32, month: &mut u32, count: u32) {
    let index = (*year as i64) * 12 + (*month as i64 - 1) + count as i64;
    *year = index.div_euclid(12) as i32;
    *month = (index.rem_euclid(12) + 1) as u32;
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    // Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m as u32, d as u32)
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    // Howard Hinnant's days-from-civil algorithm.
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_division_has_major_medium_minor() {
        let engine = LinearScaleEngine::new();
        let div = engine.divide_scale(&Interval::new(0.0, 100.0), 5);
        assert!(!div.major.is_empty());
        assert!(div.major.len() <= 12);
        assert!(!div.minor.is_empty());
        assert!(div.all_ticks().windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn linear_rounded_out_bounds() {
        let div = LinearScaleEngine::rounded().divide_scale(&Interval::new(1.3, 9.7), 5);
        assert!(div.lower_bound <= 1.3);
        assert!(div.upper_bound >= 9.7);
        assert!((div.lower_bound / 2.0).fract().abs() < 1e-9);
    }

    #[test]
    fn log_division_and_invalid_inputs() {
        let engine = LogScaleEngine::new();
        let div = engine.divide_scale(&Interval::new(1.0, 1000.0), 4);
        assert!(div.major.contains(&1.0));
        assert!(div.major.contains(&10.0));
        assert!(div.major.contains(&100.0));
        assert!(!div.minor.is_empty());
        // Non-positive intervals are handled honestly without panic.
        let bad = engine.divide_scale(&Interval::new(-5.0, 10.0), 4);
        assert_eq!((bad.lower_bound, bad.upper_bound), (0.0, 1.0));
        assert!(LogScaleEngine.divide_scale(&Interval::new(0.0, 0.0), 4).is_empty());
    }

    #[test]
    fn transform_handles_zero_negative_without_panic() {
        let log = ScaleTransform::Logarithmic { min_positive: f64::MIN_POSITIVE };
        assert!(log.transform(0.0).is_none());
        assert!(log.transform(-1.0).is_none());
        let mapped =
            ScaleMapping::with_transform(Interval::new(1.0, 100.0), Interval::new(0.0, 100.0), log);
        assert!((mapped.map(10.0).unwrap() - 50.0).abs() < 1e-9);
        assert!(mapped.map(0.0).is_none());
        assert!((mapped.inv_map(50.0).unwrap() - 10.0).abs() < 1e-6);
        let power = ScaleTransform::Power { factor: 2.0 };
        assert_eq!(power.transform(2.0), Some(4.0));
        assert_eq!(power.inverse(4.0), Some(2.0));
    }

    #[test]
    fn date_axis_crosses_month_and_year_boundaries() {
        // 2023-12-31 00:00:00 UTC to 2024-02-01 00:00:00 UTC
        let start = seconds_from_civil(2023, 12, 31, 0, 0, 0.0);
        let end = seconds_from_civil(2024, 2, 1, 0, 0, 0.0);
        let axis = DateAxis::new();
        let div = DateScaleEngine.divide_scale(&Interval::new(start, end), 6);
        assert!(!div.major.is_empty());
        // Every tick lies within the interval and is sorted.
        assert!(div.major.windows(2).all(|w| w[0] < w[1]));
        assert!(div.major.iter().all(|t| *t >= start && *t <= end));
        let ticks = axis.divide(&Interval::new(start, end), 6);
        assert!(ticks.len() >= 2);
        // A monthly division should land on day 1 of a month.
        for tick in ticks {
            let (_, _, day, hour, minute, second) = civil_from_seconds(tick);
            assert_eq!(day, 1);
            assert_eq!((hour, minute), (0, 0));
            assert!(second.abs() < 1e-6);
        }
    }

    #[test]
    fn date_axis_years() {
        let start = seconds_from_civil(2020, 1, 1, 0, 0, 0.0);
        let end = seconds_from_civil(2025, 1, 1, 0, 0, 0.0);
        let ticks = DateAxis::new().divide(&Interval::new(start, end), 6);
        assert!(ticks.contains(&seconds_from_civil(2021, 1, 1, 0, 0, 0.0)));
        assert!(!ticks.is_empty());
    }

    #[test]
    fn date_axis_interval_hint_explicit_intervals_align_calendar_boundaries() {
        assert_eq!(DateAxis::new().interval_hint(), DateInterval::Auto);

        let year_start = seconds_from_civil(2020, 1, 1, 0, 0, 0.0);
        let year_end = seconds_from_civil(2025, 1, 1, 0, 0, 0.0);
        let mut year_axis = DateAxis::new();
        year_axis.set_interval_hint(DateInterval::Year);
        assert_eq!(year_axis.interval_hint(), DateInterval::Year);
        let year_ticks = year_axis.divide(&Interval::new(year_start, year_end), 20);
        assert_eq!(year_ticks.len(), 6);
        assert!(year_ticks.iter().all(|tick| is_start_of_year(*tick)));

        let month_interval = Interval::new(
            seconds_from_civil(2023, 12, 15, 0, 0, 0.0),
            seconds_from_civil(2024, 3, 10, 0, 0, 0.0),
        );
        let month_ticks =
            DateAxis::new().with_interval_hint(DateInterval::Month).divide(&month_interval, 20);
        assert_eq!(
            month_ticks,
            vec![
                seconds_from_civil(2024, 1, 1, 0, 0, 0.0),
                seconds_from_civil(2024, 2, 1, 0, 0, 0.0),
                seconds_from_civil(2024, 3, 1, 0, 0, 0.0),
            ]
        );

        // 2024-01-03 (Wednesday) .. 2024-01-22 (Monday): Mondays are Jan 8, 15 and 22.
        let week_interval = Interval::new(
            seconds_from_civil(2024, 1, 3, 0, 0, 0.0),
            seconds_from_civil(2024, 1, 22, 0, 0, 0.0),
        );
        let week_ticks =
            DateAxis::new().with_interval_hint(DateInterval::Week).divide(&week_interval, 20);
        assert_eq!(
            week_ticks,
            vec![
                seconds_from_civil(2024, 1, 8, 0, 0, 0.0),
                seconds_from_civil(2024, 1, 15, 0, 0, 0.0),
                seconds_from_civil(2024, 1, 22, 0, 0, 0.0),
            ]
        );

        let day_interval = Interval::new(
            seconds_from_civil(2024, 2, 1, 12, 0, 0.0),
            seconds_from_civil(2024, 2, 5, 0, 0, 0.0),
        );
        let day_ticks =
            DateAxis::new().with_interval_hint(DateInterval::Day).divide(&day_interval, 20);
        assert_eq!(
            day_ticks,
            vec![
                seconds_from_civil(2024, 2, 2, 0, 0, 0.0),
                seconds_from_civil(2024, 2, 3, 0, 0, 0.0),
                seconds_from_civil(2024, 2, 4, 0, 0, 0.0),
                seconds_from_civil(2024, 2, 5, 0, 0, 0.0),
            ]
        );

        let hour_interval = Interval::new(
            seconds_from_civil(2024, 2, 1, 10, 30, 0.0),
            seconds_from_civil(2024, 2, 1, 13, 15, 0.0),
        );
        let hour_ticks =
            DateAxis::new().with_interval_hint(DateInterval::Hour).divide(&hour_interval, 20);
        assert_eq!(
            hour_ticks,
            vec![
                seconds_from_civil(2024, 2, 1, 11, 0, 0.0),
                seconds_from_civil(2024, 2, 1, 12, 0, 0.0),
                seconds_from_civil(2024, 2, 1, 13, 0, 0.0),
            ]
        );
    }

    #[test]
    fn date_axis_auto_selects_interval_by_span() {
        let auto = DateAxis::new();
        let spans: [(Interval, usize, DateInterval); 5] = [
            (
                Interval::new(
                    seconds_from_civil(2020, 1, 1, 0, 0, 0.0),
                    seconds_from_civil(2025, 1, 1, 0, 0, 0.0),
                ),
                6,
                DateInterval::Year,
            ),
            (
                Interval::new(
                    seconds_from_civil(2023, 12, 1, 0, 0, 0.0),
                    seconds_from_civil(2024, 2, 1, 0, 0, 0.0),
                ),
                4,
                DateInterval::Month,
            ),
            (
                Interval::new(
                    seconds_from_civil(2024, 1, 3, 0, 0, 0.0),
                    seconds_from_civil(2024, 1, 18, 0, 0, 0.0),
                ),
                6,
                DateInterval::Week,
            ),
            (
                Interval::new(
                    seconds_from_civil(2024, 2, 1, 0, 0, 0.0),
                    seconds_from_civil(2024, 2, 6, 0, 0, 0.0),
                ),
                5,
                DateInterval::Day,
            ),
            (
                Interval::new(
                    seconds_from_civil(2024, 2, 1, 0, 0, 0.0),
                    seconds_from_civil(2024, 2, 1, 6, 0, 0.0),
                ),
                6,
                DateInterval::Hour,
            ),
        ];
        for (interval, max_ticks, expected_hint) in spans {
            let auto_ticks = auto.divide(&interval, max_ticks);
            let explicit_ticks =
                DateAxis::new().with_interval_hint(expected_hint).divide(&interval, max_ticks);
            assert_eq!(auto_ticks, explicit_ticks, "auto span should pick {expected_hint:?}");
        }
    }

    #[test]
    fn nice_step_values() {
        assert_eq!(nice_step(10.0, 5), 2.0);
        assert_eq!(nice_step(1.0, 10), 0.1);
        assert_eq!(nice_step(0.0, 5), 1.0);
    }

    #[test]
    fn date_tick_labels_use_shortest_calendar_form() {
        assert_eq!(format_date_tick(seconds_from_civil(2024, 1, 1, 0, 0, 0.0)), "2024");
        assert_eq!(format_date_tick(seconds_from_civil(2024, 3, 1, 0, 0, 0.0)), "2024-03");
        assert_eq!(format_date_tick(seconds_from_civil(2024, 3, 15, 0, 0, 0.0)), "2024-03-15");
        assert_eq!(
            format_date_tick(seconds_from_civil(2024, 3, 15, 13, 45, 0.0)),
            "2024-03-15 13:45"
        );
        assert_eq!(
            format_date_tick(seconds_from_civil(2024, 3, 15, 13, 45, 9.0)),
            "2024-03-15 13:45:09"
        );
        assert_eq!(format_date_tick(f64::NAN), "NaN");
    }
}
