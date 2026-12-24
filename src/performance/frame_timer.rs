// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

use crate::compat::Instant;
use alloc::collections::VecDeque;
use core::time::Duration;

/// Tracks frame timestamps and computes running average FPS and frame time
/// over a configurable sliding window (default 60 frames).
pub struct FrameTimer {
    timestamps: VecDeque<Instant>,
    window_size: usize,
}

impl FrameTimer {
    /// Creates a new `FrameTimer` with a 60-frame sliding window.
    pub fn new() -> Self {
        Self { timestamps: VecDeque::with_capacity(60), window_size: 60 }
    }

    /// Creates a new `FrameTimer` with a custom window size.
    pub fn with_window_size(window_size: usize) -> Self {
        Self { timestamps: VecDeque::with_capacity(window_size), window_size }
    }

    /// Records a new frame timestamp.
    ///
    /// Returns the duration elapsed since the last recorded frame, or
    /// [`Duration::ZERO`] if this is the first frame.
    pub fn tick(&mut self) -> Duration {
        let now = Instant::now();
        let elapsed =
            self.timestamps.back().map_or(Duration::ZERO, |last| now.duration_since(*last));

        self.timestamps.push_back(now);

        // Evict oldest timestamps beyond the window limit
        while self.timestamps.len() > self.window_size {
            self.timestamps.pop_front();
        }

        elapsed
    }

    /// Returns the average FPS over the current sliding window.
    ///
    /// Returns `0.0` if fewer than 2 frames have been recorded.
    pub fn average_fps(&self) -> f64 {
        let count = self.timestamps.len();
        if count < 2 {
            return 0.0;
        }
        // `front`/`back` answer `None` only on an empty deque, and `count >= 2` above rules that
        // out — but the guard and the read are two statements, so a later edit to the guard would
        // turn the pair into a panic on a statistics call. Destructuring the ends once keeps the
        // read and its proof together, and the `else` returns the documented answer (`0.0`) rather
        // than inventing a second one.
        let (Some(first), Some(last)) = (self.timestamps.front(), self.timestamps.back()) else {
            return 0.0;
        };
        let total_secs = last.duration_since(*first).as_secs_f64();
        if total_secs <= 0.0 {
            return 0.0;
        }
        (count - 1) as f64 / total_secs
    }

    /// Returns the average frame time in milliseconds over the current
    /// sliding window.
    ///
    /// Returns `0.0` if fewer than 2 frames have been recorded.
    pub fn frame_time_ms(&self) -> f64 {
        let count = self.timestamps.len();
        if count < 2 {
            return 0.0;
        }
        let first = self.timestamps.front().unwrap();
        let last = self.timestamps.back().unwrap();
        let total_ms = last.duration_since(*first).as_secs_f64() * 1000.0;
        if total_ms <= 0.0 {
            return 0.0;
        }
        total_ms / (count - 1) as f64
    }

    /// Clears all recorded frame timestamps, resetting the timer.
    pub fn reset(&mut self) {
        self.timestamps.clear();
    }
}

crate::impl_default_via_new!(FrameTimer);

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn record_frames(timer: &mut FrameTimer, count: usize, interval: Duration) {
        let start = Instant::now();
        for index in 0..count {
            timer.timestamps.push_back(
                start + interval * u32::try_from(index).expect("small test frame count"),
            );
        }
    }

    #[test]
    fn test_new_timer_is_empty() {
        let timer = FrameTimer::new();
        assert_eq!(timer.average_fps(), 0.0);
        assert_eq!(timer.frame_time_ms(), 0.0);
    }

    #[test]
    fn test_first_tick_returns_zero() {
        let mut timer = FrameTimer::new();
        let elapsed = timer.tick();
        assert_eq!(elapsed, Duration::ZERO);
    }

    #[test]
    fn test_tick_returns_elapsed() {
        let mut timer = FrameTimer::new();
        timer.tick(); // first tick, ZERO
        thread::sleep(Duration::from_millis(10));
        let elapsed = timer.tick();
        assert!(elapsed >= Duration::from_millis(10));
    }

    #[test]
    fn test_average_fps_smoke() {
        let mut timer = FrameTimer::new();
        record_frames(&mut timer, 10, Duration::from_millis(10));
        let fps = timer.average_fps();
        assert!((fps - 100.0).abs() < 0.001);
    }

    #[test]
    fn test_frame_time_ms_smoke() {
        let mut timer = FrameTimer::new();
        record_frames(&mut timer, 10, Duration::from_millis(10));
        let ft = timer.frame_time_ms();
        assert!((ft - 10.0).abs() < 0.001);
    }

    #[test]
    fn test_window_size_limit() {
        let mut timer = FrameTimer::with_window_size(5);
        for _ in 0..10 {
            timer.tick();
        }
        assert_eq!(timer.timestamps.len(), 5);
    }

    #[test]
    fn test_reset_clears() {
        let mut timer = FrameTimer::new();
        record_frames(&mut timer, 2, Duration::from_millis(5));
        assert!(timer.average_fps() > 0.0);
        timer.reset();
        assert_eq!(timer.average_fps(), 0.0);
        assert_eq!(timer.frame_time_ms(), 0.0);
    }

    #[test]
    fn test_default_equals_new() {
        let a = FrameTimer::new();
        let b = FrameTimer::default();
        assert_eq!(a.window_size, b.window_size);
    }
}
