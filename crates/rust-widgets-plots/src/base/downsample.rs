// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Downsampling fitters: largest-triangle-three-buckets, min-max mixed
//! downsampling and a render-time adaptive downsampler.

use super::fitter::CurveFitter;

/// Default sample count above which curve downsampling engages automatically.
pub const DOWNSAMPLE_TRIGGER_POINTS: usize = 4_000;
/// Default LTTB output budget.
pub const DOWNSAMPLE_TARGET_POINTS: usize = 2_000;

/// Downsampling policy attached to a curve item.
///
/// The default policy is LTTB with a 2,000-point budget and a 4,000-sample
/// trigger, so small curves are never touched and dense curves are reduced
/// before mapping. Variants keep the existing fitter types as the engine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DownsamplePolicy {
    /// Largest-triangle-three-buckets above `threshold` samples.
    Lttb { target_points: usize, threshold: usize },
    /// Min-max LTTB above `threshold` samples.
    MinMaxLttb { target_points: usize, threshold: usize },
    /// Adaptive render-time downsampler.
    Adaptive(AdaptiveDownsampler),
}

impl Default for DownsamplePolicy {
    fn default() -> Self {
        Self::Lttb { target_points: DOWNSAMPLE_TARGET_POINTS, threshold: DOWNSAMPLE_TRIGGER_POINTS }
    }
}

impl DownsamplePolicy {
    /// An LTTB policy with explicit target and trigger.
    pub fn lttb(target_points: usize, threshold: usize) -> Self {
        Self::Lttb { target_points, threshold }
    }

    /// A min-max LTTB policy with explicit target and trigger.
    pub fn min_max_lttb(target_points: usize, threshold: usize) -> Self {
        Self::MinMaxLttb { target_points, threshold }
    }

    /// Whether the policy reduces a series of `point_count` samples.
    pub fn should_downsample(&self, point_count: usize) -> bool {
        match self {
            Self::Lttb { target_points, threshold }
            | Self::MinMaxLttb { target_points, threshold } => {
                *target_points > 0 && point_count > (*threshold).max(*target_points)
            }
            Self::Adaptive(adaptive) => adaptive.should_downsample(point_count),
        }
    }

    /// Applies the policy, returning the unchanged samples when it does not engage.
    pub fn downsample(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
        if !self.should_downsample(points.len()) {
            return points.to_vec();
        }
        match self {
            Self::Lttb { target_points, .. } => lttb(points, *target_points),
            Self::MinMaxLttb { target_points, .. } => min_max_lttb(points, *target_points),
            Self::Adaptive(adaptive) => adaptive.downsample(points),
        }
    }
}

/// Largest-triangle-three-buckets downsampler implementing [`CurveFitter`].
///
/// The output never exceeds `target_points` samples and always keeps the first
/// and last input point when at least two points are requested.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LttbFitter {
    /// Maximum number of output points.
    pub target_points: usize,
}

impl LttbFitter {
    /// Creates an LTTB fitter with the given output budget.
    pub fn new(target_points: usize) -> Self {
        Self { target_points }
    }
}

impl CurveFitter for LttbFitter {
    fn fit(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
        lttb(points, self.target_points)
    }
}

/// Min-max mixed downsampler: keeps each bucket's extremes, then reduces to the
/// target budget with LTTB when necessary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MinMaxLttbFitter {
    /// Maximum number of output points.
    pub target_points: usize,
}

impl MinMaxLttbFitter {
    /// Creates a min-max LTTB fitter with the given output budget.
    pub fn new(target_points: usize) -> Self {
        Self { target_points }
    }
}

impl CurveFitter for MinMaxLttbFitter {
    fn fit(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
        min_max_lttb(points, self.target_points)
    }
}

/// Render-time adaptive downsampling control.
///
/// The downsampler only engages when it is enabled, the target pixel width is
/// positive, and the sample count exceeds
/// `ceil(target_pixels * trigger_ratio)`. It can run the built-in LTTB pass or
/// delegate to any other [`CurveFitter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdaptiveDownsampler {
    target_pixels: usize,
    trigger_ratio: f64,
    enabled: bool,
}

impl AdaptiveDownsampler {
    /// Creates an enabled adaptive downsampler for `target_pixels` pixels.
    pub fn new(target_pixels: usize) -> Self {
        Self { target_pixels, trigger_ratio: 1.0, enabled: true }
    }

    /// Sets the trigger ratio: downsampling starts when
    /// `point_count > ceil(target_pixels * trigger_ratio)`. Non-finite or
    /// non-positive ratios fall back to `1.0`.
    pub fn with_trigger_ratio(mut self, ratio: f64) -> Self {
        self.trigger_ratio = if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
        self
    }

    /// Enables or disables downsampling.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Enables or disables downsampling.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Whether downsampling is enabled.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// The target pixel width.
    pub fn target_pixels(&self) -> usize {
        self.target_pixels
    }

    /// The trigger ratio.
    pub fn trigger_ratio(&self) -> f64 {
        self.trigger_ratio
    }

    /// Whether `point_count` exceeds the trigger threshold.
    pub fn should_downsample(&self, point_count: usize) -> bool {
        if !self.enabled || self.target_pixels == 0 {
            return false;
        }
        let threshold = (self.target_pixels as f64 * self.trigger_ratio).ceil();
        point_count as f64 > threshold
    }

    /// Downsamples with LTTB when the threshold is crossed, otherwise returns a copy.
    pub fn downsample(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
        if self.should_downsample(points.len()) {
            lttb(points, self.target_pixels)
        } else {
            points.to_vec()
        }
    }

    /// Downsamples with a caller-provided fitter when the threshold is crossed.
    pub fn downsample_with(
        &self,
        points: &[(f64, f64)],
        fitter: &dyn CurveFitter,
    ) -> Vec<(f64, f64)> {
        if self.should_downsample(points.len()) {
            fitter.fit(points)
        } else {
            points.to_vec()
        }
    }
}

impl CurveFitter for AdaptiveDownsampler {
    fn fit(&self, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
        self.downsample(points)
    }
}

fn lttb(points: &[(f64, f64)], threshold: usize) -> Vec<(f64, f64)> {
    if threshold == 0 || points.is_empty() {
        return Vec::new();
    }
    if threshold >= points.len() || points.len() <= 2 {
        return points.to_vec();
    }
    if threshold == 1 {
        return vec![points[0]];
    }
    if threshold == 2 {
        return vec![points[0], points[points.len() - 1]];
    }
    let mut sampled = Vec::with_capacity(threshold);
    sampled.push(points[0]);
    let every = (points.len() - 2) as f64 / (threshold - 2) as f64;
    let mut anchor = 0usize;
    for bucket in 0..threshold - 2 {
        let average_start = ((bucket + 1) as f64 * every).floor() as usize + 1;
        let average_end = (((bucket + 2) as f64 * every).floor() as usize + 1).min(points.len());
        let average = if average_start < average_end {
            let mut sum_x = 0.0;
            let mut sum_y = 0.0;
            for point in &points[average_start..average_end] {
                sum_x += point.0;
                sum_y += point.1;
            }
            let count = (average_end - average_start) as f64;
            (sum_x / count, sum_y / count)
        } else {
            points[points.len() - 1]
        };
        let range_start = (((bucket as f64) * every).floor() as usize + 1).min(points.len() - 1);
        let range_end = ((((bucket + 1) as f64) * every).floor() as usize + 1)
            .clamp(range_start + 1, points.len() - 1);
        let anchor_point = points[anchor];
        let mut best_index = range_start;
        let mut max_area = -1.0;
        for (offset, point) in points[range_start..range_end].iter().enumerate() {
            let area = ((anchor_point.0 - average.0) * (point.1 - anchor_point.1)
                - (anchor_point.0 - point.0) * (average.1 - anchor_point.1))
                .abs();
            if area > max_area {
                max_area = area;
                best_index = range_start + offset;
            }
        }
        sampled.push(points[best_index]);
        anchor = best_index;
    }
    sampled.push(points[points.len() - 1]);
    sampled
}

fn min_max_lttb(points: &[(f64, f64)], threshold: usize) -> Vec<(f64, f64)> {
    if threshold == 0 || points.is_empty() {
        return Vec::new();
    }
    if threshold >= points.len() || points.len() <= 2 {
        return points.to_vec();
    }
    if threshold < 4 {
        return lttb(points, threshold);
    }
    let interior = points.len() - 2;
    let buckets = ((threshold - 2) / 2).max(1);
    let mut indices = vec![0usize];
    for bucket in 0..buckets {
        let start = 1 + (bucket * interior) / buckets;
        let end = (1 + ((bucket + 1) * interior) / buckets).min(points.len() - 1);
        if start >= end {
            continue;
        }
        let Some(extremes) = super::argminmax::arg_min_max_y(&points[start..end]) else {
            continue;
        };
        let min_index = start + extremes.min_index;
        let max_index = start + extremes.max_index;
        let (first, second) =
            if min_index <= max_index { (min_index, max_index) } else { (max_index, min_index) };
        if indices.last().copied() != Some(first) {
            indices.push(first);
        }
        if second != first {
            indices.push(second);
        }
    }
    indices.push(points.len() - 1);
    indices.sort_unstable();
    indices.dedup();
    let selected: Vec<(f64, f64)> = indices.iter().map(|&index| points[index]).collect();
    if selected.len() > threshold {
        lttb(&selected, threshold)
    } else {
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(count: usize) -> Vec<(f64, f64)> {
        (0..count)
            .map(|index| {
                let x = index as f64;
                (x, (x * 0.1).sin() + (x * 0.37).cos() * 0.4)
            })
            .collect()
    }

    #[test]
    fn lttb_respects_budget_and_keeps_endpoints() {
        let points = series(1000);
        for target in [3usize, 10, 50, 200] {
            let result = LttbFitter::new(target).fit(&points);
            assert!(result.len() <= target, "target {target}: got {}", result.len());
            assert_eq!(result.first(), points.first());
            assert_eq!(result.last(), points.last());
            assert!(result.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        }
        let all = LttbFitter::new(2000).fit(&points);
        assert_eq!(all, points);
        assert_eq!(LttbFitter::new(0).fit(&points), Vec::<(f64, f64)>::new());
        assert_eq!(LttbFitter::new(1).fit(&points), vec![points[0]]);
        assert_eq!(LttbFitter::new(2).fit(&points), vec![points[0], points[999]]);
    }

    #[test]
    fn min_max_lttb_respects_budget_and_keeps_endpoints() {
        let points = series(800);
        for target in [4usize, 16, 64, 128] {
            let result = MinMaxLttbFitter::new(target).fit(&points);
            assert!(result.len() <= target, "target {target}: got {}", result.len());
            assert_eq!(result.first(), points.first());
            assert_eq!(result.last(), points.last());
            assert!(result.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        }
    }

    #[test]
    fn downsamplers_handle_degenerate_input() {
        for fitter in [
            Box::new(LttbFitter::new(10)) as Box<dyn CurveFitter>,
            Box::new(MinMaxLttbFitter::new(10)) as Box<dyn CurveFitter>,
        ] {
            assert!(fitter.fit(&[]).is_empty());
            assert_eq!(fitter.fit(&[(1.0, 2.0)]), vec![(1.0, 2.0)]);
            assert_eq!(fitter.fit(&[(0.0, 0.0), (1.0, 1.0)]), vec![(0.0, 0.0), (1.0, 1.0)]);
        }
    }

    #[test]
    fn min_max_buckets_skip_non_finite_y_samples() {
        let mut points = series(200);
        points[10].1 = f64::NAN;
        points[50].1 = f64::INFINITY;
        points[80].1 = f64::NEG_INFINITY;
        let result = MinMaxLttbFitter::new(32).fit(&points);
        assert!(result.len() <= 32);
        assert_eq!(result.first(), points.first());
        assert_eq!(result.last(), points.last());
        assert!(result.iter().all(|(_, y)| y.is_finite()));
    }

    #[test]
    fn adaptive_downsampler_triggers_and_honours_disable() {
        let points = series(100);
        let adaptive = AdaptiveDownsampler::new(10);
        assert!(adaptive.should_downsample(100));
        assert!(!adaptive.should_downsample(10));
        let reduced = adaptive.downsample(&points);
        assert!(reduced.len() <= 10);
        assert_eq!(reduced.first(), points.first());
        assert_eq!(reduced.last(), points.last());
        assert_eq!(adaptive.downsample(&points[..5]), points[..5].to_vec());

        let disabled = AdaptiveDownsampler::new(10).with_enabled(false);
        assert!(!disabled.should_downsample(100));
        assert_eq!(disabled.downsample(&points), points);
        assert_eq!(AdaptiveDownsampler::new(0).downsample(&points), points);

        let with_ratio = AdaptiveDownsampler::new(10).with_trigger_ratio(2.0);
        assert_eq!(with_ratio.trigger_ratio(), 2.0);
        assert!(!with_ratio.should_downsample(20));
        assert!(with_ratio.should_downsample(21));

        let delegated = adaptive.downsample_with(&points, &MinMaxLttbFitter::new(8));
        assert!(delegated.len() <= 8);
        assert_eq!(adaptive.downsample_with(&points[..3], &MinMaxLttbFitter::new(8)).len(), 3);
        assert_eq!(AdaptiveDownsampler::new(5).with_trigger_ratio(f64::NAN).trigger_ratio(), 1.0);
    }
}
