// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Analytic waveform generators for scientific plots, demos and signal tests.
//!
//! The built-in shapes mirror the common synthetic signals used by plotting
//! examples: sine, cosine, damped sine, exponential decay and a linear ramp.
//! Sampling is deterministic and inclusive of both interval endpoints.

/// Shape of a generated waveform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WaveformShape {
    /// `amplitude * sin(x + phase)`.
    Sine {
        /// Peak amplitude.
        amplitude: f64,
        /// Phase shift in radians.
        phase: f64,
    },
    /// `amplitude * cos(x + phase)`.
    Cosine {
        /// Peak amplitude.
        amplitude: f64,
        /// Phase shift in radians.
        phase: f64,
    },
    /// `amplitude * sin(x + phase) * exp(-damping * x)`.
    DampedSine {
        /// Peak amplitude.
        amplitude: f64,
        /// Exponential damping coefficient.
        damping: f64,
        /// Phase shift in radians.
        phase: f64,
    },
    /// `amplitude * exp(-rate * x)`.
    ExponentialDecay {
        /// Peak amplitude.
        amplitude: f64,
        /// Decay rate coefficient.
        rate: f64,
    },
    /// `slope * x + offset`.
    Linear {
        /// Slope.
        slope: f64,
        /// Value at `x = 0`.
        offset: f64,
    },
}

impl WaveformShape {
    /// Evaluates the waveform at `x`.
    ///
    /// Non-finite inputs return `f64::NAN` unchanged, matching the arithmetic
    /// result of the corresponding expression.
    pub fn evaluate(&self, x: f64) -> f64 {
        match *self {
            Self::Sine { amplitude, phase } => amplitude * (x + phase).sin(),
            Self::Cosine { amplitude, phase } => amplitude * (x + phase).cos(),
            Self::DampedSine { amplitude, damping, phase } => {
                amplitude * (x + phase).sin() * (-damping * x).exp()
            }
            Self::ExponentialDecay { amplitude, rate } => amplitude * (-rate * x).exp(),
            Self::Linear { slope, offset } => slope * x + offset,
        }
    }
}

/// Generator tying a [`WaveformShape`] to a sampling helper.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaveformGenerator {
    shape: WaveformShape,
}

impl WaveformGenerator {
    /// Creates a generator for `shape`.
    pub fn new(shape: WaveformShape) -> Self {
        Self { shape }
    }

    /// The waveform shape.
    pub fn shape(&self) -> WaveformShape {
        self.shape
    }

    /// Evaluates the waveform at one `x`.
    pub fn evaluate(&self, x: f64) -> f64 {
        self.shape.evaluate(x)
    }

    /// Samples `count` points over `[x_min, x_max]`, both endpoints included.
    ///
    /// Returns an empty vector when `count == 0` or either bound is non-finite.
    /// A single requested point is placed at `x_min`; equal bounds repeat that
    /// value for every requested point. A reversed interval is sampled as given
    /// (from `x_max` up to `x_min`) rather than silently reordered.
    pub fn sample(&self, count: usize, x_min: f64, x_max: f64) -> Vec<(f64, f64)> {
        if count == 0 || !x_min.is_finite() || !x_max.is_finite() {
            return Vec::new();
        }
        if count == 1 {
            return vec![(x_min, self.evaluate(x_min))];
        }
        let step = (x_max - x_min) / (count - 1) as f64;
        (0..count)
            .map(|index| {
                let x = if index == count - 1 { x_max } else { x_min + step * index as f64 };
                (x, self.evaluate(x))
            })
            .collect()
    }
}

impl From<WaveformShape> for WaveformGenerator {
    fn from(shape: WaveformShape) -> Self {
        Self::new(shape)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "expected {b}, got {a}");
    }

    #[test]
    fn every_shape_evaluates_its_closed_form() {
        let pi = core::f64::consts::PI;
        let sine = WaveformShape::Sine { amplitude: 2.0, phase: pi * 0.5 };
        assert_close(sine.evaluate(0.0), 2.0);
        assert_close(sine.evaluate(pi * 0.5), 0.0);

        let cosine = WaveformShape::Cosine { amplitude: 3.0, phase: 0.0 };
        assert_close(cosine.evaluate(0.0), 3.0);
        assert_close(cosine.evaluate(pi), -3.0);

        let damped = WaveformShape::DampedSine { amplitude: 4.0, damping: 0.5, phase: 0.0 };
        assert_close(damped.evaluate(0.0), 0.0);
        assert_close(damped.evaluate(pi * 0.5), 4.0 * (-0.5 * pi * 0.5).exp());

        let decay = WaveformShape::ExponentialDecay { amplitude: 2.0, rate: 0.25 };
        assert_close(decay.evaluate(0.0), 2.0);
        assert_close(decay.evaluate(4.0), 2.0 * (-1.0f64).exp());

        let linear = WaveformShape::Linear { slope: 1.5, offset: -2.0 };
        assert_close(linear.evaluate(2.0), 1.0);
    }

    #[test]
    fn sampling_is_inclusive_deterministic_and_handles_degenerate_bounds() {
        let generator = WaveformGenerator::new(WaveformShape::Sine { amplitude: 1.0, phase: 0.0 });
        let sampled = generator.sample(5, 0.0, core::f64::consts::PI);
        assert_eq!(sampled.len(), 5);
        assert_close(sampled[0].0, 0.0);
        assert_close(sampled[4].0, core::f64::consts::PI);
        assert_close(sampled[2].1, 1.0);
        assert!(sampled.windows(2).all(|pair| pair[0].0 <= pair[1].0));

        assert_eq!(generator.sample(0, 0.0, 1.0), Vec::new());
        assert_eq!(
            WaveformGenerator::from(WaveformShape::Linear { slope: 2.0, offset: 1.0 })
                .sample(1, 3.0, 5.0),
            vec![(3.0, 7.0)]
        );
        let equal = generator.sample(3, 2.0, 2.0);
        assert_eq!(equal.len(), 3);
        assert!(equal.iter().all(|(x, _)| *x == 2.0));
        assert!(generator.sample(3, f64::NAN, 1.0).is_empty());
        assert!(generator.sample(3, 0.0, f64::INFINITY).is_empty());

        let reversed = WaveformGenerator::new(WaveformShape::Linear { slope: 1.0, offset: 0.0 })
            .sample(3, 2.0, 0.0);
        assert_eq!(reversed, vec![(2.0, 2.0), (1.0, 1.0), (0.0, 0.0)]);
    }
}
