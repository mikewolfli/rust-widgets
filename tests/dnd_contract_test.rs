// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The drag-and-drop injection contract, tested without a real window.
//!
//! # What the contract is
//!
//! `Platform::inject_drop_event` is the host-side seam a test (or a platform harness) uses to
//! hand a drop to the backend as if the OS had delivered it. The contract has two halves:
//!
//! * A backend that **cannot** inject a drop answers `false`. `false` is the honest "I did not
//!   take this event" — it must not be reported as success, and the event must not appear on the
//!   poll side afterwards.
//! * A backend that **can** inject a drop must round-trip it: an accepted [`DropEvent`] comes back
//!   out of [`rust_widgets::poll_drop_event`] with the same widget ids and file paths, and exactly
//!   once.
//!
//! The tests below pin both halves on the public `StubPlatform`. They are pure state checks: no
//! window is opened, no OS event loop runs, and nothing here spawns a thread.
//!
//! `#![cfg(full_widgets)]`: the crate-root `poll_drop_event` re-export and `with_platform` only
//! exist on a real, unstripped device profile, so a stripped profile skips this target rather than
//! compiling against names that correctly do not exist there.

#![cfg(full_widgets)]

use rust_widgets::core::{ObjectId, PlatformFamily};
use rust_widgets::platform::{with_platform, DropAction, DropEvent, Platform, StubPlatform};

/// A leaked stub backend, so `with_platform` (which wants `&'static dyn Platform`) can install it.
fn leaked_stub(name: &'static str) -> &'static StubPlatform {
    Box::leak(Box::new(StubPlatform::new(name, PlatformFamily::Desktop)))
}

/// A drop carrying both bytes and a file path, so the round-trip can be checked field by field.
fn drop_event(source: ObjectId, target: ObjectId) -> DropEvent {
    DropEvent {
        source_widget_id: source,
        target_widget_id: target,
        mime: "text/uri-list".to_string(),
        payload: b"file:///tmp/dnd-contract.txt".to_vec(),
        files: vec![std::path::PathBuf::from("/tmp/dnd-contract.txt")],
        action: DropAction::Copy,
        position: Some((7, 11)),
    }
}

/// A drop naming a widget that does not exist is refused, not queued for a later poll.
///
/// Zero is never a live id, and neither is an id that this host never allocated; both must answer
/// `false`. The second assertion is the one that matters: if the refusal were only cosmetic — the
/// return value saying `false` while the event was still pushed — `poll_drop_event` would hand a
/// drop to the caller for a target that does not exist.
#[test]
fn a_drop_for_an_unknown_target_is_refused_rather_than_queued() {
    let backend = leaked_stub("dnd-contract-refusal");

    assert!(
        !backend.inject_drop_event(drop_event(0, 0)),
        "a drop targeting widget 0 must be refused"
    );
    assert!(
        !backend.inject_drop_event(drop_event(1, 99_999)),
        "a drop targeting a never-created widget must be refused"
    );
    assert!(
        backend.poll_drop_event().is_none(),
        "a refused drop must not be queued for the next poll"
    );
}

/// When `inject_drop_event` answers `false`, the host-facing poll must not fabricate a delivery.
#[test]
fn a_refused_injection_yields_no_host_poll_delivery() {
    let backend = leaked_stub("dnd-contract-poll");

    with_platform(backend, || {
        assert!(
            !backend.inject_drop_event(drop_event(0, 42_424)),
            "the unknown target must be refused"
        );
        assert!(
            rust_widgets::poll_drop_event().is_none(),
            "poll_drop_event must not deliver an event the backend refused"
        );
    });
}

/// A backend that accepts an injection must round-trip it through the poll side exactly once.
#[test]
fn an_accepted_injection_round_trips_to_the_host_poll() {
    let backend = leaked_stub("dnd-contract-roundtrip");
    let target = backend.create_window("drop-target", 0, 0, 160, 90);
    assert_ne!(target, 0, "the stub must allocate a live window id");

    let expected = drop_event(target, target);

    with_platform(backend, || {
        assert!(
            backend.inject_drop_event(expected.clone()),
            "a drop onto a live widget must be accepted"
        );

        let polled = rust_widgets::poll_drop_event()
            .expect("an accepted injection must be visible on the poll side");
        assert_eq!(
            polled, expected,
            "the round-trip must preserve every field of the injected event"
        );
        assert_eq!(polled.target_widget_id, target, "the target widget id must survive");
        assert_eq!(
            polled.files,
            vec![std::path::PathBuf::from("/tmp/dnd-contract.txt")],
            "the drag's file paths must survive the round-trip"
        );
        assert!(
            rust_widgets::poll_drop_event().is_none(),
            "the queue must drain, so one injection is one delivery"
        );
    });
}
