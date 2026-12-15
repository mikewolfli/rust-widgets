// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S6-01: the headless UAT channel, shared by the S7 journeys.
//!
//! # What this is
//!
//! One place that puts a real widget tree into a real `StubPlatform` window and drives it the way
//! a host does: create the window, mount the tree into it, inject input through the runtime,
//! paint the tree into a [`SoftwarePaintBackend`], and read the resulting RGBA back out as a
//! [`Snapshot`]. The S7 journeys are multi-step sequences over this base; keeping the mechanics
//! here means a journey reads as the user story it tests rather than as plumbing.
//!
//! # Why a stub platform, and why `register_with_id`
//!
//! [`StubPlatform`] is an in-memory backend: no window server, no GPU, no thread. Its
//! `create_window` allocates a live id and records the window state. That id is then handed to
//! [`register_with_id`] so the runtime widget and the platform record share **one** id — the
//! same invariant a real backend maintains. The tree itself is built from runtime widgets, not
//! from `StubPlatform::create_label` (which correctly returns `0`: the stub paints no native
//! controls). This is the same self-drawn route the library uses on every backend for controls it
//! paints itself.
//!
//! # Scope
//!
//! Each scene leaks one `StubPlatform` because [`with_platform`] wants a `&'static` backend, and
//! the override is thread-local. Different tests therefore get different backend instances even
//! when they run concurrently, and a scene's platform is scoped to the calls the scene makes.
//!
//! `#![cfg(device_profile)]`: the window/mounting/paint APIs used here exist only on a real,
//! unstripped device profile.

#![cfg(device_profile)]
#![allow(dead_code)]

use std::sync::Arc;

use rust_widgets::core::{Color, ObjectId, PlatformFamily, Point, Rect, Size};
use rust_widgets::event::Event;
use rust_widgets::platform::{with_platform, Platform, StubPlatform};
use rust_widgets::render::SoftwarePaintBackend;
use rust_widgets::signal::ConnectionHandle;
use rust_widgets::test::{Snapshot, SnapshotComparison};
use rust_widgets::widget::capability::{read_widget_property_by_id, CapabilityValue};
use rust_widgets::widget::runtime::{
    dispatch_event, dispatch_pointer_event, dispatch_text_char, focus_widget, register,
    register_with_id, unregister, with_widget, with_widget_mut,
};
use rust_widgets::widget::{Widget, Window};

/// A headless window plus the runtime tree mounted into it.
pub struct HeadlessScene {
    /// The runtime id of the root `Window`, also the platform window id.
    pub root: ObjectId,
    /// The backend installed for every call this scene makes.
    pub backend: &'static StubPlatform,
    size: Size,
    nodes: Vec<ObjectId>,
    /// Connections kept alive for the scene's lifetime, so a signal subscription cannot outlive
    /// the control it was made on (the handle is the caller's to drop).
    handles: Vec<ConnectionHandle>,
}

impl HeadlessScene {
    /// Opens a headless window of `width x height` and mounts a `Window` widget as its root.
    ///
    /// The window is created **hidden**, exactly as [`rust_widgets::create_window`] documents; a
    /// headless scene never needs it mapped, because painting goes straight into a software
    /// backend.
    pub fn open(title: &str, width: u32, height: u32) -> Self {
        let backend: &'static StubPlatform =
            Box::leak(Box::new(StubPlatform::new("uat-headless", PlatformFamily::Desktop)));
        let size = Size::new(width, height);
        let root = with_platform(backend, || {
            let window_id = backend.create_window(title, 0, 0, width, height);
            assert_ne!(window_id, 0, "the stub backend must allocate a live window id");
            let root = Window::new(title.to_string(), Rect::new(0, 0, width, height));
            register_with_id(Box::new(root), window_id).unwrap_or_else(|occupied| {
                panic!("the platform window id {occupied} must be free in the runtime registry")
            })
        });
        Self { root, backend, size, nodes: Vec::new(), handles: Vec::new() }
    }

    /// The scene's window size.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Registers `widget` and appends it to the root's children.
    ///
    /// The widget keeps the geometry it was constructed with; callers lay children out with
    /// absolute coordinates inside the window, which is what the runtime's hit test and the tree
    /// painter both expect.
    pub fn mount<W: Widget + 'static>(&mut self, widget: W) -> ObjectId {
        let id = register(Box::new(widget)).expect("a test thread has a widget registry");
        with_widget_mut(self.root, |parent| parent.add_child(id));
        self.nodes.push(id);
        id
    }

    /// The text a control publishes through the capability property route.
    ///
    /// Reading through the published property (rather than a type-specific getter) is the same
    /// contract a designer and a view manifest see, so an assertion cannot pass on a private
    /// accessor that disagrees with the published value.
    pub fn text_of(&self, id: ObjectId) -> String {
        match with_platform(self.backend, || read_widget_property_by_id(id, "text")) {
            Ok(CapabilityValue::String(text)) => text,
            other => panic!("the control must publish a string `text` property, got {other:?}"),
        }
    }

    /// Focuses `id`, so text and key events have a target.
    pub fn focus(&self, id: ObjectId) {
        assert!(
            with_platform(self.backend, || focus_widget(id)),
            "the control must accept focus, or typed input has no target"
        );
    }

    /// Delivers a printable character to `target` (the focused control).
    pub fn type_char(&self, target: ObjectId, ch: char) {
        assert!(
            with_platform(self.backend, || dispatch_text_char(target, ch)),
            "the character {ch:?} must be delivered"
        );
    }

    /// Types a whole string one character at a time into `target`.
    pub fn type_text(&self, target: ObjectId, text: &str) {
        for ch in text.chars() {
            self.type_char(target, ch);
        }
    }

    /// Delivers a key event to `target` through the window root.
    pub fn key(&self, target: ObjectId, event: &Event) {
        assert!(
            with_platform(self.backend, || dispatch_event(target, event)),
            "the key event must be delivered"
        );
    }

    /// Clicks `point` (window coordinates) through the full pointer chain.
    ///
    /// Press and release are pair-ordered at one point, which is the shape a tap takes; a control
    /// that needs a move between them has [`Self::click_with_move`].
    pub fn click(&self, point: Point) {
        self.click_with_move(point, point);
    }

    /// Presses at `press`, moves to `release`, and releases there.
    pub fn click_with_move(&self, press: Point, release: Point) {
        with_platform(self.backend, || {
            assert!(
                dispatch_pointer_event(
                    self.root,
                    &Event::MousePress { pos: press, button: 1, modifiers: 0 },
                    press,
                ),
                "the press must be delivered"
            );
            assert!(
                dispatch_pointer_event(self.root, &Event::MouseMove { pos: release }, release),
                "the move must be delivered"
            );
            assert!(
                dispatch_pointer_event(
                    self.root,
                    &Event::MouseRelease { pos: release, button: 1, modifiers: 0 },
                    release,
                ),
                "the release must be delivered"
            );
        });
    }

    /// Subscribes to a published event signal, returning the flag the callback increments.
    ///
    /// The connection is held by the scene and released with it; a journey that needs the exact
    /// count reads the returned `Arc` after the interaction.
    pub fn count_signal(
        &mut self,
        id: ObjectId,
        signal: &'static str,
    ) -> Arc<std::sync::atomic::AtomicUsize> {
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let sink = Arc::clone(&count);
        let subscribed = with_widget(id, |widget| {
            widget.event_signal_dyn(signal).map(|signal| {
                signal.subscribe(Box::new(move |_payload| {
                    sink.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }))
            })
        })
        .flatten();
        let handle =
            subscribed.unwrap_or_else(|| panic!("the control must publish a `{signal}` signal"));
        self.handles.push(handle);
        count
    }

    /// Paints the mounted tree and returns one RGBA value per pixel.
    pub fn frame(&self) -> Vec<u8> {
        let mut backend = SoftwarePaintBackend::new(self.size, 1.0);
        let painted = with_platform(self.backend, || {
            rust_widgets::widget::runtime::paint_tree_into(
                self.root,
                self.size,
                Color::WHITE,
                &mut backend,
            )
        });
        assert!(painted, "the window tree must paint");
        backend.take_frame_rgba()
    }

    /// Paints the tree into a [`Snapshot`].
    pub fn snapshot(&self, name: &str) -> Snapshot {
        let frame = self.frame();
        Snapshot::try_new(name, frame, self.size.width, self.size.height)
            .expect("the painted frame must be a whole RGBA buffer")
    }

    /// Asserts that two consecutive paints are byte-identical.
    ///
    /// This is the harness's own determinism check: a journey that compares a before/after pair
    /// must not be fooled by a frame that changes on its own.
    pub fn assert_repaint_is_stable(&self, name: &str) {
        let first = self.snapshot(name);
        let second = self.snapshot(name);
        assert!(
            matches!(first.compare(&second, 0.0), SnapshotComparison::Identical),
            "two paints of an unchanged scene must be identical"
        );
    }

    /// Asserts that `before` and the current frame differ (something visible changed).
    pub fn assert_changed_since(&self, before: &Snapshot, name: &str) {
        let after = self.snapshot(name);
        assert!(
            !after.compare(before, 0.0).is_match(),
            "the interaction must change the painted frame"
        );
    }

    /// Unmounts every control this scene created, children first, then the root.
    pub fn close(mut self) {
        for id in self.nodes.drain(..).rev() {
            unregister(id);
        }
        unregister(self.root);
    }
}
