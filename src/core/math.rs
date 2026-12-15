// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Shared numeric helpers used by core widgets and the plotting crate.

/// Chooses a tick step from the 1-2-5 sequence for a range of `span`.
///
/// The result is the smallest value of the form `{1,2,5} * 10^n` that keeps the
/// number of intervals at or below `target`. A non-positive or non-finite span
/// answers `1.0`, which is a valid step for an empty axis.
///
/// This is the single definition shared by the timeline widget and the plotting
/// suite (principle #54).
pub fn nice_tick_step(span: f64, target: usize) -> f64 {
    if !span.is_finite() || span <= 0.0 || target == 0 {
        return 1.0;
    }
    let raw = span / target as f64;
    if !raw.is_finite() || raw <= 0.0 {
        return 1.0;
    }
    let magnitude = 10f64.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let multiplier = if normalized <= 1.0 {
        1.0
    } else if normalized <= 2.0 {
        2.0
    } else if normalized <= 5.0 {
        5.0
    } else {
        10.0
    };
    multiplier * magnitude
}

#[cfg(test)]
mod tests {
    use super::nice_tick_step;

    #[test]
    fn nice_tick_step_follows_one_two_five() {
        assert_eq!(nice_tick_step(10.0, 5), 2.0);
        assert_eq!(nice_tick_step(1.0, 10), 0.1);
        assert_eq!(nice_tick_step(0.0, 5), 1.0);
        assert_eq!(nice_tick_step(f64::NAN, 5), 1.0);
    }
}
