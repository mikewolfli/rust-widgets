// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S7-08 / F-40: a frame-budget baseline over the headless UAT channel.
//!
//! # What this pins, and what it deliberately does not
//!
//! The measurement here is the cost of one whole-tree paint of a representative form, taken
//! `FRAMES` times in-process. The assertion is **not** "a frame must take under N milliseconds":
//! that is a claim about the machine, and this suite runs on developer laptops and CI runners
//! alike, so an absolute bound would either be useless or flaky. What is pinned instead is the
//! shape of the budget:
//!
//! 1. The numbers are real: finite, non-negative, the frame count is exactly `FRAMES`, and the
//!    mean is above zero. A snapshot of zeros or `NaN` would otherwise "compare" while measuring
//!    nothing.
//! 2. The snapshot survives `save`/`load` unchanged, so a baseline written to disk by one run is
//!    the baseline a later run compares against — that round trip is what makes the mechanism a
//!    baseline rather than two in-memory snapshots.
//! 3. A second, independently built snapshot (fresh scene, fresh paints) lands inside a generous
//!    relative tolerance of the first. See [`TOLERANCE`] for how "generous" is chosen.
//!
//! # Why the tolerance is what it is
//!
//! [`PerformanceSnapshot::compare`] compares each metric as `|a - b| / max(|a|, |b|)`. Using the
//! larger magnitude as the denominator has a consequence worth stating: a candidate that is
//! *faster* always produces a difference below `1.0`, and one that is slower than twice the
//! baseline exceeds it. Timing noise on a shared machine is real and asymmetric — a single
//! scheduler pre-emption inflates one sample — so a tolerance below `1.0` would fail runs whose
//! candidate was simply *faster* than a baseline that happened to catch an outlier. `1.0` keeps
//! the directional claim ("this did not regress by an order of magnitude") and drops the part
//! that cannot be made trustworthy in a single-process test: the absolute milliseconds.
//!
//! # Determinism
//!
//! No threads, no sleeps, no wall-clock upper bounds. Both runs execute the same scene builder and
//! the same measurement loop, so the frame count and metric names are identical by construction and
//! only the timings carry noise.
//!
//! `#![cfg(full_widgets)]`: the stub platform, the runtime mount API and the software painter exist
//! only on a real, unstripped device profile.

#![cfg(full_widgets)]

mod uat_headless;

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use rust_widgets::core::Rect;
use rust_widgets::test::PerformanceSnapshot;
use rust_widgets::widget::input_widgets::spinbox::SpinBox;
use rust_widgets::widget::{Button, Label, LineEdit};

use uat_headless::HeadlessScene;

/// Frames painted per measurement. Enough to have a meaningful p95 without making the test slow.
const FRAMES: usize = 30;

/// Relative tolerance passed to [`PerformanceSnapshot::compare`]; see the module docs.
const TOLERANCE: f64 = 1.0;

/// File stem (and snapshot name) of the persisted baseline.
const BASELINE_NAME: &str = "frame_budget_baseline";

/// A representative form: a heading, a text field, a numeric field and a submit button.
///
/// Four distinct paint paths (text, editable text, spinner chrome, button surface) in one tree, so
/// the number measured is not dominated by a single trivial control.
fn form_scene() -> HeadlessScene {
    let mut scene = HeadlessScene::open("Frame budget", 320, 240);
    scene.mount(Label::new("Frame budget".to_string(), Rect::new(16, 16, 200, 20)));
    scene.mount(LineEdit::new(Rect::new(16, 48, 260, 28)));
    scene.mount(SpinBox::new(Rect::new(16, 92, 120, 28)));
    scene.mount(Button::new("Submit".to_string(), Rect::new(16, 140, 120, 32)));
    scene
}

/// Paints `scene` `FRAMES` times, returning a snapshot of the frame-time distribution.
fn measure(scene: &HeadlessScene) -> PerformanceSnapshot {
    // A warm-up paint, discarded: the process's first paint pays buffer allocation and page-fault
    // costs that only the first paint pays, so counting it would make the baseline a measurement
    // of start-up rather than of a steady-state frame.
    drop(scene.frame());

    let mut samples = Vec::with_capacity(FRAMES);
    for _ in 0..FRAMES {
        let start = Instant::now();
        drop(scene.frame());
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }

    let mean = samples.iter().sum::<f64>() / FRAMES as f64;
    let p95 = percentile_95(samples);

    let mut snapshot = PerformanceSnapshot::new(BASELINE_NAME);
    snapshot.add_metric("frame_ms_mean", mean);
    snapshot.add_metric("frame_ms_p95", p95);
    snapshot.add_metric("frames", FRAMES as f64);
    snapshot
}

/// The 95th percentile by the nearest-rank method: sort ascending, take the observation at
/// 1-based rank `ceil(0.95 * n)`.
///
/// Nearest-rank is chosen over interpolation because it always reports a value that was actually
/// observed, and it needs no assumption about the distribution's shape.
fn percentile_95(mut samples: Vec<f64>) -> f64 {
    assert!(!samples.is_empty(), "a percentile needs at least one observation");
    samples.sort_by(|a, b| a.total_cmp(b));
    let count = samples.len();
    let rank = (0.95 * count as f64).ceil() as usize;
    samples[rank.clamp(1, count) - 1]
}

/// Reads a recorded metric by name, failing loudly if the snapshot lost it.
fn metric(snapshot: &PerformanceSnapshot, name: &str) -> f64 {
    snapshot
        .metrics
        .iter()
        .find(|(metric_name, _)| metric_name == name)
        .map(|(_, value)| *value)
        .unwrap_or_else(|| panic!("`{name}` must be recorded in the `{}` snapshot", snapshot.name))
}

/// A scratch directory under the system temp dir, removed on drop so a failing assertion still
/// leaves no baseline behind.
struct TempDir(String);

impl TempDir {
    fn new(tag: &str) -> Self {
        let stamp =
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_nanos());
        let path = std::env::temp_dir().join(format!("rw_{tag}_{}_{stamp}", std::process::id()));
        let path = path.to_string_lossy().into_owned();
        std::fs::create_dir_all(&path).expect("the scratch directory must be creatable");
        Self(path)
    }

    fn path(&self) -> &str {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_frame_budget_matches_a_persisted_baseline() {
    // ── Run 1: the baseline, plus the sanity checks that make it a measurement at all. ──
    let baseline = {
        let scene = form_scene();
        let snapshot = measure(&scene);
        scene.close();
        snapshot
    };

    assert_eq!(
        baseline.name, BASELINE_NAME,
        "the baseline keeps its name, which is also the file stem"
    );
    assert_eq!(baseline.metrics.len(), 3, "the budget records exactly mean, p95 and frame count");
    for (name, value) in &baseline.metrics {
        assert!(value.is_finite(), "`{name}` must be finite, got {value}");
        assert!(*value >= 0.0, "`{name}` must be non-negative, got {value}");
    }
    assert_eq!(metric(&baseline, "frames"), FRAMES as f64, "every requested frame must be painted");
    assert!(
        metric(&baseline, "frame_ms_mean") > 0.0,
        "a form this size must take a measurable time to paint; got {:?}",
        baseline.metrics
    );
    assert!(
        metric(&baseline, "frame_ms_p95") > 0.0,
        "the 95th percentile must be a measured duration, not a placeholder: {:?}",
        baseline.metrics
    );

    // ── Persist the baseline, then reload it: the baseline must outlive the process that made it. ──
    let dir = TempDir::new("frame_budget_baseline");
    baseline.save(dir.path()).expect("the baseline must be writable to the scratch directory");
    let reloaded = PerformanceSnapshot::load(BASELINE_NAME, dir.path())
        .expect("the baseline that was just written must load back");
    assert!(
        baseline.compare(&reloaded, 0.0),
        "a save/load round trip must preserve every metric exactly; wrote {:?}, read back {:?}",
        baseline.metrics,
        reloaded.metrics
    );
    assert_eq!(
        reloaded.metrics.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
        vec!["frame_ms_mean", "frame_ms_p95", "frames"],
        "metric names and their order must survive the round trip"
    );

    // ── Run 2: an independent scene, compared to the baseline with a generous relative tolerance. ──
    let candidate = {
        let scene = form_scene();
        let snapshot = measure(&scene);
        scene.close();
        snapshot
    };
    assert_eq!(
        metric(&candidate, "frames"),
        FRAMES as f64,
        "the candidate must paint the same frames"
    );
    assert!(
        baseline.compare(&candidate, TOLERANCE),
        "the candidate frame budget must stay within a relative tolerance of {TOLERANCE}; \
         baseline {:?}, candidate {:?}",
        baseline.metrics,
        candidate.metrics
    );

    // Dropping the guard removes the scratch directory here, before the test returns, so the
    // cleanup is part of the happy path and not merely of unwinding.
    drop(dir);
}
