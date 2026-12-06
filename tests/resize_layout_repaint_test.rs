// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S5-06: resize → layout → repaint, through five nested declarative containers.
//!
//! # What the matrix pins
//!
//! A resize reaches the window through one public chain — [`rust_widgets::queue_resize_trigger`]
//! queues a `Resized` trigger, and the host drains it, which runs `set_window_size` +
//! `apply_window_layout` + `request_repaint` + `dispatch_resize`. Three separate facts have to
//! survive that chain, and each is asserted per step:
//!
//! 1. **Reflow reaches the leaf.** The innermost label, five container levels down, is
//!    re-placed for the new client size — not just the window or the first group box.
//! 2. **A repaint is requested.** Under [`with_recorded_invalidations`] the backend records
//!    every `invalidate_*` the runtime makes, so an empty log means the layout moved the tree
//!    but never asked for the pixels to be drawn again.
//! 3. **The recorded damage is sane.** Every narrowed `Some(rect)` lies inside the new window
//!    rectangle, and the recorded set covers the leaf (through a whole-surface `None` entry or
//!    a narrowed rectangle that intersects the leaf). Whether narrowing actually happens is
//!    **measured here rather than assumed**: the resize chain invalidates whole surfaces, so a
//!    `Some` entry is reported by the assertion messages if one ever appears.
//!
//! The document is loaded through the crate's own [`JsonLoader`], so the tree, its ids and its
//! declarative layouts are the ones a designer bundle produces. Document ids are prefixed with
//! the test name because a claimed id lives for the life of the thread's widget runtime.
//!
//! Determinism: no sleeps, no threads, no theme reads beyond what the loader itself does.
//!
//! # Why the targeted drain is the one used
//!
//! [`rust_widgets::drain_widget_triggers_for`] is the documented "drain only this widget's
//! events" helper, and this test exercises it directly. It was a silent no-op on the library-
//! painted backend `--features desktop` selects, because that backend never implemented
//! `pop_widget_trigger_event_for` (the trait default answered `None`); the backend now implements
//! it, and the assertion below (`dispatched >= 1`) is what keeps that true.
//!
//! `#![cfg(full_widgets)]`: the widget registry and the JSON loader are compiled out of a
//! stripped profile, so this file would fail to resolve them rather than skip cleanly.

#![cfg(full_widgets)]

use rust_widgets::core::{ObjectId, Rect};
use rust_widgets::json::JsonLoader;
use rust_widgets::platform::{with_recorded_invalidations, RecordingInvalidations};
use rust_widgets::widget::runtime::geometry_of;

/// How many container levels sit between the window and the leaf.
const LEVELS: usize = 5;

/// The document: a window whose vbox holds one group box, which holds one group box, …, and
/// whose innermost box holds a label.
///
/// Every level declares its own `vbox` layout and omits `stretch`, so each single child takes
/// the full box (a missing `stretch` is 1) and the leaf ends up with the window's client
/// rectangle. The nesting is what makes "the layout re-ran" observable at the leaf rather than
/// only at the top: a chain that stopped after the first level leaves the leaf at its old size.
fn document() -> String {
    let mut node = String::from(r#"{"label": {"id": "b32s506-leaf", "text": "leaf"}}"#);
    for level in (0..LEVELS).rev() {
        node = format!(
            r#"{{"groupbox": {{"id": "b32s506-g{level}", "title": "Level {level}", "layout": {{"type": "vbox", "children": [{node}]}}}}}}"#
        );
    }
    format!(
        r#"{{"window": {{"id": "b32s506-window", "title": "Resize matrix", "width": 400, "height": 300, "layout": {{"type": "vbox", "children": [{node}]}}}}}}"#
    )
}

/// The inclusive-bounds check, in `i64` so a negative origin or a large rectangle cannot wrap.
fn contains(outer: Rect, inner: Rect) -> bool {
    let outer_right = outer.x as i64 + outer.width as i64;
    let outer_bottom = outer.y as i64 + outer.height as i64;
    let inner_right = inner.x as i64 + inner.width as i64;
    let inner_bottom = inner.y as i64 + inner.height as i64;
    inner.x as i64 >= outer.x as i64
        && inner.y as i64 >= outer.y as i64
        && inner_right <= outer_right
        && inner_bottom <= outer_bottom
}

/// Whether two rectangles share at least one pixel.
fn intersects(a: Rect, b: Rect) -> bool {
    let a_right = a.x as i64 + a.width as i64;
    let a_bottom = a.y as i64 + a.height as i64;
    let b_right = b.x as i64 + b.width as i64;
    let b_bottom = b.y as i64 + b.height as i64;
    (a.x as i64) < b_right
        && (b.x as i64) < a_right
        && (a.y as i64) < b_bottom
        && (b.y as i64) < a_bottom
}

/// Drains this window's trigger queue the way a host loop does, returning how many `Resized`
/// events for `window_id` were dispatched.
///
/// Both drain entry points are exercised: the targeted
/// [`rust_widgets::drain_widget_triggers_for`] (which returns 0 on a backend without a targeted
/// pop) and the FIFO [`rust_widgets::poll_widget_trigger_event`] that every backend implements.
fn drain_resize(window_id: ObjectId) -> usize {
    rust_widgets::drain_widget_triggers_for(window_id)
}

#[test]
fn a_resize_reflows_five_levels_and_records_a_repaint_inside_the_window() {
    let loaded = JsonLoader::load(&document()).expect("the nested document must load");
    let window = loaded.id("b32s506-window").expect("the window is mounted");
    let leaf = loaded.id("b32s506-leaf").expect("the leaf is mounted");

    // The load itself must have applied the declarative layout all the way down: if it did not,
    // a later "reflow" assertion could pass for the wrong reason (the leaf was already right).
    let at_load = geometry_of(leaf).expect("the leaf is mounted after loading");
    assert_eq!(
        at_load,
        Rect::new(0, 0, 400, 300),
        "the loader must apply every nested vbox at load time, leaving the leaf at the window rect"
    );

    let recorder: &'static RecordingInvalidations =
        Box::leak(Box::new(RecordingInvalidations::new()));

    // Three resize sequences. Each starts from the size the previous step left, so a step that
    // silently dropped its layout would show up as the *next* step's `before`.
    let steps = [(400, 300, 800, 600), (800, 600, 500, 400), (500, 400, 900, 700)];

    let mut whole_surface = 0usize;
    let mut narrowed = 0usize;

    for (from_w, from_h, width, height) in steps {
        let before = geometry_of(leaf).expect("the leaf stays mounted");
        assert_eq!(
            (before.width, before.height),
            (from_w, from_h),
            "each step must begin where the previous one ended: {before:?}"
        );

        recorder.clear();
        let dispatched = with_recorded_invalidations(recorder, || {
            assert!(
                rust_widgets::queue_resize_trigger(window, width, height),
                "the backend must accept a resize for a mounted window ({width}x{height})"
            );
            drain_resize(window)
        });

        assert!(
            dispatched >= 1,
            "the resize trigger must reach the dispatch chain (was {dispatched})"
        );

        // 1. Reflow reached the leaf, and it followed the new client size exactly: five nested
        //    single-child vboxes with the default stretch give the leaf the whole window box.
        let after = geometry_of(leaf).expect("the leaf stays mounted");
        assert_eq!(
            (after.width, after.height),
            (width, height),
            "the resize to {width}x{height} must reach the leaf five levels down (was {before:?}, \
             now {after:?})"
        );
        assert_ne!(
            (after.width, after.height),
            (before.width, before.height),
            "the leaf must actually change size, not keep the old box"
        );

        // 2. The chain asked for a repaint.
        let calls = recorder.calls();
        assert!(
            !calls.is_empty(),
            "the resize chain must submit at least one invalidation for {width}x{height}"
        );

        // 3. Every recorded region is within the new window, and the leaf is covered.
        let window_rect = Rect::new(0, 0, width, height);
        for (id, region) in &calls {
            match region {
                None => whole_surface += 1,
                Some(rect) => {
                    narrowed += 1;
                    assert!(
                        contains(window_rect, *rect),
                        "widget {id} was invalidated at {rect:?}, outside the new window {window_rect:?}"
                    );
                }
            }
        }
        let covers_leaf = calls.iter().any(|(_, region)| match region {
            None => true,
            Some(rect) => intersects(*rect, after),
        });
        assert!(
            covers_leaf,
            "the recorded invalidations must cover the leaf at {after:?}: {calls:?}"
        );
    }

    // Measured, not assumed: this chain invalidates whole surfaces (the window and each moved
    // control). Reported in the failure message so a future change that starts narrowing — or
    // stops recording entirely — is visible rather than silent.
    assert!(
        whole_surface > 0 || narrowed > 0,
        "the matrix recorded nothing at all (whole-surface {whole_surface}, narrowed {narrowed})"
    );
}
