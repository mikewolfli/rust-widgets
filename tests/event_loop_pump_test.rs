// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S5-08: the synchronous event-loop pump exists in every profile (F-15).
//!
//! # The gap this closes
//!
//! `EventLoop::pump_once` was `alloc_frugal`-only, so only `mini`/`embedded` tests could step the
//! loop synchronously. A **Full** build's tests could post events and then had nothing that
//! consumed the queue: the loop owns a thread, and a test that started it would race rather than
//! measure. The plan's adjudication is that Full keeps manual `dispatch_*` as its primary
//! instrument — that is what `tests/control_click_matrix_test.rs` and the S5-06 matrix do — and
//! gains the same synchronous pump for the things only the loop can answer (queue order,
//! priority, the animation-frame contract). The pump was therefore de-gated rather than copied: it
//! is one implementation whose timer tick is `alloc_frugal`-only, because a Full build's timer
//! worker posts due timers into the same queue and the pump must only drain it.
//!
//! # Queue ownership
//!
//! A Full-build pump is legal exactly while no loop thread owns the queue. These tests therefore
//! exercise a loop that was never `start`ed (the thread-free, caller-driven configuration) and
//! assert the converse — that a started loop's thread keeps the queue and the pump yields to it.
//! Filters must be registered before `start`, because `start` moves the chain onto the loop
//! thread (W-09); a never-started loop accepts them at any time.
//!
//! The profile-parity criterion (`#48`) was verified by compiling every profile this test can be
//! built for: `desktop`, `tablet`, `mobile`, `mini`, `embedded`, `android`.

#![cfg(not(alloc_frugal))]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use rust_widgets::event::{Event, EventLoop, EventPriority};

/// A `Custom` event with a name this test owns.
fn probe_event(name: &'static str) -> Event {
    Event::Custom { name: name.into(), payload: Vec::new() }
}

#[test]
fn the_pump_dispatches_one_posted_event_and_reports_an_empty_queue() {
    let mut loop_ = EventLoop::new();

    let seen = Arc::new(AtomicUsize::new(0));
    let sink = Arc::clone(&seen);
    assert!(
        loop_.add_event_filter(Arc::new(move |_target, event| {
            if matches!(event, Event::Custom { name, .. } if name.as_ref() == "b32s508-probe") {
                sink.fetch_add(1, Ordering::SeqCst);
            }
            // Observe without claiming: the loop still dispatches to the target afterwards.
            false
        })),
        "a never-started loop accepts a filter (the chain has not moved to a thread)"
    );

    assert!(
        loop_.post_event(7, probe_event("b32s508-probe"), EventPriority::Normal).is_ok(),
        "the event must be queued"
    );
    assert!(loop_.pump_once(), "a queued event is consumed work");
    assert_eq!(seen.load(Ordering::SeqCst), 1, "the pump delivered the event to the filter chain");

    assert!(!loop_.pump_once(), "an empty queue owes no work");
    assert_eq!(seen.load(Ordering::SeqCst), 1, "the empty pump dispatched nothing");
}

#[test]
fn the_pump_takes_the_highest_priority_event_first() {
    let mut loop_ = EventLoop::new();

    let order = Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
    let sink = Arc::clone(&order);
    assert!(loop_.add_event_filter(Arc::new(move |_target, event| {
        if let Event::Custom { name, .. } = event {
            sink.lock().unwrap().push(match name.as_ref() {
                "b32s508-idle" => "idle",
                "b32s508-high" => "high",
                "b32s508-normal" => "normal",
                _ => return false,
            });
        }
        false
    })));

    // Posted in the worst order for a FIFO pump: the high-priority event is last.
    assert!(loop_.post_event(1, probe_event("b32s508-idle"), EventPriority::Idle).is_ok());
    assert!(loop_.post_event(2, probe_event("b32s508-normal"), EventPriority::Normal).is_ok());
    assert!(loop_.post_event(3, probe_event("b32s508-high"), EventPriority::High).is_ok());

    let mut pumps = 0;
    while loop_.pump_once() {
        pumps += 1;
        assert!(pumps <= 3, "the queue holds three events");
    }
    assert_eq!(
        *order.lock().unwrap(),
        vec!["high", "normal", "idle"],
        "the pump must serve priority before arrival order"
    );
}

#[test]
fn the_pump_yields_the_queue_once_the_loop_thread_owns_it() {
    let mut loop_ = EventLoop::new();
    loop_.start();
    assert!(loop_.is_running(), "start brings the loop thread up");

    // The thread is now the queue's consumer, so a synchronous step must not race it — even when
    // work is queued. (Whether the thread has already drained it is immaterial: the pump's answer
    // is the same either way, which is what makes this deterministic.)
    assert!(loop_.post_event(1, probe_event("b32s508-thread"), EventPriority::High).is_ok());
    assert!(!loop_.pump_once(), "a running loop thread owns the queue");
    assert!(!loop_.pump_once(), "and keeps it until stopped");

    loop_.stop();
}
