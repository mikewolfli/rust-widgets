// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S5-04: one gesture-sequence composer for every "drag a pointer" test.
//!
//! # Why this is `tests/gesture_sim/mod.rs` and not `tests/gesture_sim.rs`
//!
//! Cargo compiles every top-level `tests/*.rs` as its own test binary. A file that only provides
//! helpers is therefore a *module*: `tests/gesture_sim/mod.rs` is not a target, and any test crate
//! reaches it with `mod gesture_sim;`. The plan's `tests/gesture_sim.rs` names the module; the path
//! is what Cargo's target discovery allows.
//!
//! # What is shared, and what is not
//!
//! Two of the composers are pointer sequences through the runtime
//! (`dispatch_pointer_event`), and two are **time-synthesised touch sequences** through
//! [`GestureEngine`] — that split is not cosmetic:
//!
//! * a drag is a mouse gesture the runtime already routes; the composer only supplies the
//!   press → moves → release envelope, and both the window-level chain and a single control
//!   (`EventHandler`) are supported so a probe can use it without mounting;
//! * a long press and a pinch are recognised from synthetic time (`process(event, now_ms)`), which
//!   is the only way to test them without a real device: no clock, no timers, and the threshold
//!   arithmetic is the engine's own (`long_press_min_ms`, `double_tap_timeout_ms`), not a number
//!   copied into the test.
//!
//! A double click is judged by the same engine timing through [`DoubleClickTracker`], whose
//! `observe_press` takes `now_ms` for exactly this reason.
//!
//! # Reverse injection
//!
//! Removing the release event from [`GestureSim::drag_widget`] must fail the drag tests; moving the
//! long-press timer tick *before* the threshold must fail `GestureSim::long_press`'s test.

// Each test crate compiles its own copy of this module and uses a subset of it: the signature-pad
// probe needs only `drag_events`, this file's own test needs the composers, and the code-editor
// probe needs `drag_events`. Warning per crate about the rest would make every consumer either
// carry an `#[allow]` of its own or stop sharing the module.
#![allow(dead_code)]

use rust_widgets::core::{ObjectId, Point};
use rust_widgets::event::{DoubleClickTracker, Event, EventHandler};
use rust_widgets::gesture::{tuning, GestureEngine};

/// A synthetic-time pointer sequence driver.
pub struct GestureSim {
    engine: GestureEngine,
    now_ms: u64,
}

impl Default for GestureSim {
    fn default() -> Self {
        Self::new()
    }
}

impl GestureSim {
    /// Starts the clock at a non-zero instant, so a `now_ms` of 0 stays available for a "no time
    /// passed" assertion.
    pub fn new() -> Self {
        Self { engine: GestureEngine::new(), now_ms: 1_000 }
    }

    /// Advances the synthetic clock.
    pub fn advance(&mut self, delta_ms: u64) {
        self.now_ms += delta_ms;
    }

    /// The current synthetic instant.
    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    fn step(&mut self, event: Event) -> Option<Event> {
        self.engine.process(&event, self.now_ms)
    }

    /// Feeds one event at the current synthetic instant.
    ///
    /// The composed sequences cover the shapes a test normally needs; this is the raw step for a
    /// test that asserts the *negative* half of a threshold (an event before the deadline must
    /// produce nothing), where a composer that always advances to "after" could not help.
    pub fn feed(&mut self, event: Event) -> Option<Event> {
        self.step(event)
    }

    // ── Touch sequences (synthetic time) ───────────────────────────────────

    /// One finger down and up at the same point: the recogniser's `Tap`.
    pub fn tap(&mut self, at: Point) -> Option<Event> {
        self.step(Event::TouchBegin { pos: at, touch_id: 1 });
        self.step(Event::TouchEnd { pos: at, touch_id: 1 })
    }

    /// Two taps within the engine's double-tap window.
    pub fn double_tap(&mut self, at: Point) -> Option<Event> {
        let _first = self.tap(at);
        self.advance(tuning().double_tap_timeout_ms / 2);
        self.tap(at)
    }

    /// A finger held still past `long_press_min_ms`, then released.
    ///
    /// The recogniser fires on a **non-touch** event once the threshold has elapsed (that is why a
    /// real loop feeds it `Event::Timer`), so the composer sends the timer tick at the later
    /// instant rather than pretending a move happened.
    pub fn long_press(&mut self, at: Point) -> Option<Event> {
        self.step(Event::TouchBegin { pos: at, touch_id: 1 });
        self.advance(tuning().long_press_min_ms + 1);
        let fired = self.engine.process(&Event::Timer { id: 0 }, self.now_ms);
        self.step(Event::TouchEnd { pos: at, touch_id: 1 });
        fired
    }

    /// Two fingers moving apart (or together) around `centre`, `steps` moves apart.
    ///
    /// Returns the last [`Event::Pinch`] the recogniser emitted, which is the frame a consumer
    /// would have acted on.
    pub fn pinch(
        &mut self,
        centre: Point,
        from_gap: i32,
        to_gap: i32,
        steps: usize,
    ) -> Option<Event> {
        let steps = steps.max(1);
        let at = |gap: i32| {
            (Point::new(centre.x - gap / 2, centre.y), Point::new(centre.x + gap / 2, centre.y))
        };
        let (left, right) = at(from_gap);
        self.step(Event::TouchBegin { pos: left, touch_id: 1 });
        self.step(Event::TouchBegin { pos: right, touch_id: 2 });
        let mut emitted = None;
        for step in 1..=steps {
            let gap = from_gap + (to_gap - from_gap) * step as i32 / steps as i32;
            let (left, right) = at(gap);
            if let Some(event) = self.step(Event::TouchMove { pos: left, touch_id: 1 }) {
                emitted = Some(event);
            }
            if let Some(event) = self.step(Event::TouchMove { pos: right, touch_id: 2 }) {
                emitted = Some(event);
            }
            self.advance(16);
        }
        self.step(Event::TouchEnd { pos: right, touch_id: 1 });
        self.step(Event::TouchEnd { pos: right, touch_id: 2 });
        emitted
    }

    // ── Mouse drag (the runtime's pointer chain) ───────────────────────────

    /// Press at `path[0]`, move through `path[1..len-1]`, release at the last point, delivering
    /// each event to one control.
    ///
    /// The path is supplied rather than interpolated because a probe that measures *where* the
    /// pointer went (a signature pad's smoothing, an editor's scroll anchoring) needs its own
    /// points; a straight line would change what it measures.
    pub fn drag_widget(&mut self, target: &mut dyn EventHandler, path: &[Point]) {
        for event in drag_events(path) {
            target.handle_event(&event);
        }
    }

    /// The same envelope through the window-level chain. Returns whether every event was
    /// delivered.
    pub fn drag_mounted(&mut self, root: ObjectId, path: &[Point]) -> bool {
        let mut delivered = true;
        for event in drag_events(path) {
            let pos = match event {
                Event::MousePress { pos, .. }
                | Event::MouseMove { pos }
                | Event::MouseRelease { pos, .. } => pos,
                _ => continue,
            };
            delivered &= rust_widgets::widget::runtime::dispatch_pointer_event(root, &event, pos);
        }
        delivered && !path.is_empty()
    }

    /// A straight drag, `steps` moves apart, through the window-level chain.
    pub fn drag(&mut self, root: ObjectId, from: Point, to: Point, steps: usize) -> bool {
        let steps = steps.max(1);
        let mut path = Vec::with_capacity(steps + 1);
        path.push(from);
        for step in 1..steps {
            let x = from.x + (to.x - from.x) * step as i32 / steps as i32;
            let y = from.y + (to.y - from.y) * step as i32 / steps as i32;
            path.push(Point::new(x, y));
        }
        path.push(to);
        self.drag_mounted(root, &path)
    }

    // ── Mouse double click (the engine's timing, injected) ─────────────────

    /// Two primary presses on one target, `gap_ms` apart, judged by [`DoubleClickTracker`].
    ///
    /// Returns whether the pair is a double click. The gap is a parameter so a test can assert both
    /// sides of the interval without sleeping.
    pub fn double_click(
        &mut self,
        tracker: &mut DoubleClickTracker,
        target: ObjectId,
        at: Point,
        gap_ms: u64,
    ) -> bool {
        tracker.observe_press(target, at, 1, self.now_ms);
        self.advance(gap_ms);
        tracker.observe_press(target, at, 1, self.now_ms)
    }
}

/// The event sequence of a drag over `path`, in order.
///
/// A probe that must act *between* events — a signature pad that renders the stroke, an editor
/// that measures the paint of each drag frame — cannot hand the whole sequence to
/// [`GestureSim::drag_widget`]. It should not hand-roll the sequence either: the envelope (press
/// first, release last, moves between) is the thing this module exists to define once, so those
/// probes iterate this list and add their own per-event work.
pub fn drag_events(path: &[Point]) -> Vec<Event> {
    let Some((first, rest)) = path.split_first() else {
        return Vec::new();
    };
    let mut events = Vec::with_capacity(path.len() + 1);
    events.push(Event::MousePress { pos: *first, button: 1, modifiers: 0 });
    // Every later point is a move, **including the last**: the release then repeats the final
    // position. Dropping that last move made a control that interpolates between move events stop
    // one hop short of where the pointer was released, which the signature-pad probe caught.
    events.extend(rest.iter().map(|point| Event::MouseMove { pos: *point }));
    let last = *path.last().expect("non-empty checked above");
    events.push(Event::MouseRelease { pos: last, button: 1, modifiers: 0 });
    events
}
