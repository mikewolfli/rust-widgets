// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Controllable real-time sampling driver.
//!
//! [`SamplingThread`] triggers a sampling callback every `period` seconds using
//! a manual, caller-advanced clock, so tests and headless hosts never depend on
//! real sleeping or OS threads. It pairs with [`super::CyclicPointSeries`] to
//! drive rolling plots.

/// Lifecycle state of a [`SamplingThread`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplingState {
    /// Not running; elapsed time is cleared.
    Stopped,
    /// Advancing and firing period callbacks.
    Running,
    /// Suspended while preserving the elapsed period remainder.
    Paused,
}

/// Periodic sampling driver with manual stepping.
pub struct SamplingThread {
    period: f64,
    elapsed: f64,
    time: f64,
    ticks: u64,
    state: SamplingState,
    callback: Option<Box<dyn FnMut(f64)>>,
}

impl Default for SamplingThread {
    fn default() -> Self {
        Self::new(1.0)
    }
}

impl SamplingThread {
    /// Creates a stopped sampling driver with a `period` in seconds. Negative
    /// or non-finite periods become `0.0` (no scheduled ticks).
    pub fn new(period: f64) -> Self {
        Self {
            period: sanitize_period(period),
            elapsed: 0.0,
            time: 0.0,
            ticks: 0,
            state: SamplingState::Stopped,
            callback: None,
        }
    }

    /// The configured period in seconds.
    pub fn period(&self) -> f64 {
        self.period
    }

    /// Sets the period; non-finite or negative values become `0.0`.
    pub fn set_period(&mut self, period: f64) {
        self.period = sanitize_period(period);
        if self.period <= 0.0 && self.state == SamplingState::Running {
            self.state = SamplingState::Paused;
        }
    }

    /// The current lifecycle state.
    pub fn state(&self) -> SamplingState {
        self.state
    }

    /// Whether the driver is running.
    pub fn is_running(&self) -> bool {
        self.state == SamplingState::Running
    }

    /// The accumulated simulation time in seconds.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// Number of triggered periods since creation.
    pub fn tick_count(&self) -> u64 {
        self.ticks
    }

    /// Installs the sampling callback; it receives the simulation time of each tick.
    pub fn set_callback<F>(&mut self, callback: F)
    where
        F: FnMut(f64) + 'static,
    {
        self.callback = Some(Box::new(callback));
    }

    /// Removes the sampling callback.
    pub fn clear_callback(&mut self) {
        self.callback = None;
    }

    /// Whether a callback is installed.
    pub fn has_callback(&self) -> bool {
        self.callback.is_some()
    }

    /// Starts or restarts sampling. Returns `false` when the period is zero.
    pub fn start(&mut self) -> bool {
        if self.period <= 0.0 {
            return false;
        }
        self.state = SamplingState::Running;
        self.elapsed = 0.0;
        true
    }

    /// Pauses a running driver, preserving the elapsed remainder.
    pub fn pause(&mut self) -> bool {
        if self.state == SamplingState::Running {
            self.state = SamplingState::Paused;
            true
        } else {
            false
        }
    }

    /// Resumes a paused driver.
    pub fn resume(&mut self) -> bool {
        if self.state == SamplingState::Paused && self.period > 0.0 {
            self.state = SamplingState::Running;
            true
        } else {
            false
        }
    }

    /// Stops the driver and resets the elapsed remainder.
    pub fn stop(&mut self) {
        self.state = SamplingState::Stopped;
        self.elapsed = 0.0;
    }

    /// Advances the manual clock by `delta_seconds` and fires the callback for
    /// every complete period crossed.
    ///
    /// Returns the number of callbacks actually invoked. Non-finite or
    /// non-positive deltas, non-running states and zero periods contribute
    /// nothing. The per-call tick loop is capped to keep a pathological delta
    /// from hanging the host.
    pub fn advance(&mut self, delta_seconds: f64) -> usize {
        if self.state != SamplingState::Running
            || self.period <= 0.0
            || !delta_seconds.is_finite()
            || delta_seconds <= 0.0
        {
            return 0;
        }
        const MAX_TICKS_PER_ADVANCE: usize = 100_000;
        self.elapsed += delta_seconds;
        let mut fired = 0;
        let mut guard = 0usize;
        while self.elapsed + f64::EPSILON >= self.period && guard < MAX_TICKS_PER_ADVANCE {
            self.elapsed -= self.period;
            if self.elapsed < 0.0 {
                self.elapsed = 0.0;
            }
            self.time += self.period;
            self.ticks = self.ticks.saturating_add(1);
            guard += 1;
            if let Some(callback) = self.callback.as_mut() {
                callback(self.time);
                fired += 1;
            }
        }
        fired
    }

    /// Advances by exactly one period.
    pub fn step(&mut self) -> usize {
        if self.period <= 0.0 {
            return 0;
        }
        self.advance(self.period)
    }
}

fn sanitize_period(period: f64) -> f64 {
    if period.is_finite() && period > 0.0 {
        period
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{CyclicPointSeries, SeriesData};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn state_machine_pause_resume_stop_and_period_ticks() {
        let mut thread = SamplingThread::new(0.5);
        assert_eq!(thread.state(), SamplingState::Stopped);
        assert!(!thread.is_running());
        assert_eq!(thread.advance(1.0), 0, "stopped driver does not fire");

        let fired = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&fired);
        thread.set_callback(move |time| sink.borrow_mut().push(time));
        assert!(thread.has_callback());
        assert!(thread.start());
        assert_eq!(thread.state(), SamplingState::Running);
        assert_eq!(thread.advance(1.1), 2, "two complete periods fire");
        assert_eq!(thread.tick_count(), 2);
        assert!(thread.time() > 0.99 && thread.time() <= 1.01);
        assert_eq!(fired.borrow().len(), 2);
        assert!((fired.borrow()[0] - 0.5).abs() < 1e-9);
        assert!((fired.borrow()[1] - 1.0).abs() < 1e-9);

        assert!(thread.pause());
        assert!(!thread.pause());
        assert_eq!(thread.state(), SamplingState::Paused);
        assert_eq!(thread.advance(2.0), 0, "paused driver does not fire");
        assert!(thread.resume());
        assert!(!thread.resume());
        assert_eq!(thread.state(), SamplingState::Running);
        let before = fired.borrow().len();
        let fired_now = thread.step();
        assert_eq!(fired_now, 1);
        assert_eq!(fired.borrow().len(), before + 1);

        thread.stop();
        assert_eq!(thread.state(), SamplingState::Stopped);
        assert_eq!(thread.advance(5.0), 0);
    }

    #[test]
    fn empty_callback_zero_period_and_bad_delta_are_safe() {
        let mut thread = SamplingThread::new(0.25);
        assert!(thread.start());
        assert_eq!(thread.advance(1.0), 0, "no callback installed");
        assert_eq!(thread.tick_count(), 4);
        assert_eq!(thread.advance(f64::NAN), 0);
        assert_eq!(thread.advance(-1.0), 0);
        thread.clear_callback();
        assert!(!thread.has_callback());

        let mut zero = SamplingThread::new(0.0);
        assert!(!zero.start());
        assert_eq!(zero.state(), SamplingState::Stopped);
        assert_eq!(zero.advance(1.0), 0);
        assert_eq!(zero.step(), 0);

        let mut negative = SamplingThread::new(-5.0);
        assert_eq!(negative.period(), 0.0);
        negative.set_period(f64::INFINITY);
        assert_eq!(negative.period(), 0.0);
        negative.set_period(1.0);
        assert_positive_start(&mut negative);
    }

    fn assert_positive_start(thread: &mut SamplingThread) {
        assert!(thread.start());
        thread.set_period(0.0);
        assert_eq!(thread.state(), SamplingState::Paused);
    }

    #[test]
    fn sampling_fills_a_cyclic_series_integration() {
        let series = Rc::new(RefCell::new(CyclicPointSeries::new(3)));
        let sink = Rc::clone(&series);
        let mut thread = SamplingThread::new(0.5);
        thread.set_callback(move |time| {
            sink.borrow_mut().push(time, (time * 2.0).sin());
        });
        assert!(thread.start());
        // Drive 8 periods; the ring buffer keeps the newest 3 samples.
        let fired = thread.advance(4.0);
        assert_eq!(fired, 8);
        let series = series.borrow();
        assert_eq!(series.len(), 3);
        assert_eq!(
            series.samples(),
            vec![
                (3.0, (3.0_f64 * 2.0).sin()),
                (3.5, (3.5_f64 * 2.0).sin()),
                (4.0, (4.0_f64 * 2.0).sin())
            ]
        );
        assert!(series.x_interval().min >= 3.0);
    }
}
