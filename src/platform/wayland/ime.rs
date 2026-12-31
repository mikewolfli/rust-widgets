// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Wayland `text-input-v3` IME bridge (BLUE28 B28.12).
//!
//! The compositor's input method owns the composition: a client enables the text-input object for
//! the focused surface, tells it the cursor rectangle, and receives `preedit_string`,
//! `commit_string` and `delete_surrounding_text` events. That direction is the reason this bridge
//! is the inverse of the desktop state machines: [`ImeBridge::set_composition`] cannot push a
//! preedit here (the protocol has no such request), so the composition is delivered when the
//! compositor completes its event batch with `done`.
//!
//! # Availability
//!
//! `zwp_text_input_manager_v3` is an unstable protocol. The backend binds it when the compositor
//! advertises it and answers `capabilities().ime == false` when it does not; mini also requires
//! a host-registered event handler. A compositor without the protocol must not look like one with
//! a working input method. The `unstable` feature of
//! `wayland-protocols` is what generates the bindings.

#![cfg(all(feature = "wayland-native", unix_desktop))]

#[cfg(alloc_frugal)]
use crate::compat::ToString;
use crate::compat::{lock, Arc, Mutex, String};
use crate::core::ObjectId;
use crate::platform::ime::{ImeBridge, ImeCandidatePosition, ImeComposition};
use wayland_client::{Connection, Proxy};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    ContentHint, ContentPurpose, ZwpTextInputV3,
};

/// The IME state shared by the platform and the protocol dispatch.
#[derive(Clone)]
pub(crate) struct WaylandIme {
    inner: Arc<Mutex<Inner>>,
}

struct Channel {
    #[allow(dead_code)]
    manager: ZwpTextInputManagerV3,
    text_input: ZwpTextInputV3,
    conn: Connection,
    commits: u32,
    synchronized: bool,
    content_pending: bool,
    candidate_pending: bool,
    routes: crate::compat::VecDeque<ImeRoute>,
}

#[derive(Clone)]
struct ImeRoute {
    serial: u32,
    last_serial: u32,
    widget: Option<ObjectId>,
    #[cfg(alloc_frugal)]
    delivery: Option<super::types::WaylandImeHandler>,
    generation: u64,
}

impl Channel {
    fn record_route(&mut self, mut route: ImeRoute) {
        route.serial = self.commits;
        route.last_serial = self.commits;
        if let Some(last) = self.routes.back_mut() {
            #[cfg(alloc_frugal)]
            let same_handler = match (&last.delivery, &route.delivery) {
                (Some(left), Some(right)) => Arc::ptr_eq(left, right),
                (None, None) => true,
                _ => false,
            };
            #[cfg(not(alloc_frugal))]
            let same_handler = true;
            if last.last_serial.wrapping_add(1) == route.serial
                && last.generation == route.generation
                && last.widget == route.widget
                && same_handler
            {
                last.last_serial = route.serial;
                return;
            }
        }
        self.routes.push_back(route);
    }
}

struct Inner {
    channel: Option<Channel>,
    focused_widget: Option<ObjectId>,
    candidate: ImeCandidatePosition,
    pending: Pending,
    /// Set by `enter` and cleared by `leave`: the compositor is routing input to our surface.
    active: bool,
    #[cfg(alloc_frugal)]
    delivery: Option<super::types::WaylandImeHandler>,
    delivery_generation: u64,
    #[cfg(alloc_frugal)]
    deliveries: crate::compat::VecDeque<QueuedImeEvent>,
    #[cfg(alloc_frugal)]
    delivering: bool,
}

#[cfg(alloc_frugal)]
struct QueuedImeEvent {
    widget: ObjectId,
    handler: super::types::WaylandImeHandler,
    event: crate::event::Event,
    generation: Option<u64>,
}

#[derive(Default)]
struct Pending {
    preedit: Option<(String, i32, i32)>,
    commit: Option<String>,
    delete_surrounding: Option<(u32, u32)>,
    focus_generation: Option<u64>,
}

type PreeditClear = ObjectId;

impl WaylandIme {
    /// Creates an inactive bridge with no protocol channel.
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                channel: None,
                focused_widget: None,
                candidate: ImeCandidatePosition { x: 0, y: 0 },
                pending: Pending::default(),
                active: false,
                #[cfg(alloc_frugal)]
                delivery: None,
                delivery_generation: 0,
                #[cfg(alloc_frugal)]
                deliveries: crate::compat::VecDeque::new(),
                #[cfg(alloc_frugal)]
                delivering: false,
            })),
        }
    }

    /// Drops protocol objects from a session that is going away.
    pub(crate) fn clear_channel(&self) {
        let clear_widget = {
            let mut inner = lock(&self.inner);
            let clear_widget =
                if inner.accepts_delivery() && inner.active { inner.focused_widget } else { None };
            inner.delivery_generation = inner.delivery_generation.wrapping_add(1);
            inner.channel = None;
            inner.active = false;
            inner.pending = Pending::default();
            inner.clear_target(clear_widget)
        };
        self.clear_preedit(clear_widget);
    }

    /// Records the `zwp_text_input_v3` created for the session's seat.
    pub(crate) fn attach_channel(
        &self,
        manager: ZwpTextInputManagerV3,
        text_input: ZwpTextInputV3,
        conn: Connection,
    ) {
        let mut inner = lock(&self.inner);
        inner.channel = Some(Channel {
            manager,
            text_input,
            conn,
            commits: 0,
            synchronized: true,
            content_pending: false,
            candidate_pending: false,
            routes: crate::compat::VecDeque::from([ImeRoute {
                serial: 0,
                last_serial: 0,
                widget: None,
                #[cfg(alloc_frugal)]
                delivery: None,
                generation: inner.delivery_generation,
            }]),
        });
        inner.active = false;
        inner.pending = Pending::default();
    }

    /// Whether a text-input channel exists on a connection without a detected error.
    #[cfg(test)]
    pub(crate) fn available(&self) -> bool {
        lock(&self.inner)
            .channel
            .as_ref()
            .is_some_and(|channel| channel.conn.backend().last_error().is_none())
    }

    pub(crate) fn capability_available(&self) -> bool {
        let inner = lock(&self.inner);
        inner.accepts_delivery()
            && inner
                .channel
                .as_ref()
                .is_some_and(|channel| channel.conn.backend().last_error().is_none())
    }

    #[cfg(alloc_frugal)]
    pub(crate) fn set_delivery(&self, delivery: Option<super::types::WaylandImeHandler>) {
        {
            let mut inner = lock(&self.inner);
            inner.preserve_pending_focus();
            inner.delivery_generation = inner.delivery_generation.wrapping_add(1);
            let old = core::mem::replace(&mut inner.delivery, delivery);
            let clear = if old.is_some() && inner.active { inner.focused_widget } else { None };
            if inner.active && inner.focused_widget.is_some() {
                if old.is_some() {
                    inner.apply(false);
                }
                if inner.delivery.is_some() {
                    inner.apply(true);
                }
            }
            if let (Some(handler), Some(widget)) = (old, clear) {
                inner.enqueue_clear(widget, handler);
            }
        }
        self.drain_deliveries();
    }

    #[cfg(all(test, alloc_frugal))]
    fn deliver(&self, widget: ObjectId, event: &crate::event::Event) -> bool {
        let queued = {
            let mut inner = lock(&self.inner);
            if let Some(handler) = inner.delivery.clone() {
                inner.deliveries.push_back(QueuedImeEvent {
                    widget,
                    handler,
                    event: event.clone(),
                    generation: None,
                });
                true
            } else {
                false
            }
        };
        self.drain_deliveries();
        queued
    }

    #[cfg(alloc_frugal)]
    fn drain_deliveries(&self) {
        struct DrainGuard<'a> {
            ime: &'a WaylandIme,
            active: bool,
        }

        impl Drop for DrainGuard<'_> {
            fn drop(&mut self) {
                if self.active {
                    let mut inner = lock(&self.ime.inner);
                    inner.delivering = false;
                    if !inner.deliveries.is_empty() {
                        log::error!(
                            "[wayland] IME handler panicked; queued events await the next delivery"
                        );
                    }
                }
            }
        }

        {
            let mut inner = lock(&self.inner);
            if inner.delivering || inner.deliveries.is_empty() {
                return;
            }
            inner.delivering = true;
        }
        let mut guard = DrainGuard { ime: self, active: true };
        loop {
            let next = {
                let mut inner = lock(&self.inner);
                match inner.deliveries.pop_front() {
                    Some(event) => {
                        let current = event.generation.is_none_or(|generation| {
                            inner.active
                                && inner.focused_widget == Some(event.widget)
                                && inner.delivery_generation == generation
                        });
                        Some((event, current))
                    }
                    None => {
                        inner.delivering = false;
                        guard.active = false;
                        None
                    }
                }
            };
            let Some((event, current)) = next else { break };
            if current && !(event.handler)(event.widget, &event.event) {
                log::warn!("[wayland] failed to deliver IME event for widget {}", event.widget);
            }
        }
    }

    /// Records the compositor's `enter`/`leave` for a surface.
    pub(crate) fn set_active(&self, active: bool) {
        let clear_widget = {
            let mut inner = lock(&self.inner);
            let clear_widget = if inner.accepts_delivery() && inner.active && !active {
                inner.focused_widget
            } else {
                None
            };
            if inner.active && !active {
                inner.delivery_generation = inner.delivery_generation.wrapping_add(1);
            }
            inner.active = active;
            if !active {
                inner.pending = Pending::default();
                if let Some(channel) = inner.channel.as_mut() {
                    channel.content_pending = false;
                    channel.candidate_pending = false;
                }
            }
            if inner.accepts_delivery() && active && inner.focused_widget.is_some() {
                inner.apply(true);
            }
            inner.clear_target(clear_widget)
        };
        self.clear_preedit(clear_widget);
    }

    fn clear_preedit(&self, clear: Option<PreeditClear>) {
        #[cfg(alloc_frugal)]
        {
            let _ = clear;
            self.drain_deliveries();
        }
        #[cfg(not(alloc_frugal))]
        if let Some(clear) = clear {
            let widget = clear;
            if crate::widget::runtime::defer_ime_clear(widget) {
                return;
            }
            let delivered = crate::platform::ime::clear_wayland_composition(widget);
            if !delivered {
                log::warn!("[wayland] failed to clear preedit for widget {widget}");
            }
        }
    }

    fn prepare_focus_out(&self, widget_id: ObjectId) -> Option<PreeditClear> {
        let mut inner = lock(&self.inner);
        if inner.focused_widget != Some(widget_id) {
            return None;
        }
        inner.preserve_pending_focus();
        inner.delivery_generation = inner.delivery_generation.wrapping_add(1);
        #[cfg(not(alloc_frugal))]
        if inner.channel.is_none() {
            inner.pending = Pending::default();
        }
        inner.focused_widget = None;
        if inner.accepts_delivery() && inner.active {
            inner.apply(false);
            inner.clear_target(Some(widget_id))
        } else {
            None
        }
    }

    pub(crate) fn queue_preedit(&self, text: String, cursor_begin: i32, cursor_end: i32) {
        lock(&self.inner).pending.preedit = Some((text, cursor_begin, cursor_end));
    }

    pub(crate) fn queue_commit(&self, text: String) {
        lock(&self.inner).pending.commit = Some(text);
    }

    pub(crate) fn queue_delete_surrounding(&self, before: u32, after: u32) {
        lock(&self.inner).pending.delete_surrounding =
            (before != 0 || after != 0).then_some((before, after));
    }

    pub(crate) fn done(&self, serial: u32) {
        self.done_transaction(serial);
    }

    fn done_transaction(&self, serial: u32) {
        let (widget, pending, channel_id, generation) = {
            let mut inner = lock(&self.inner);
            let channel_id = inner.channel.as_mut().map(|channel| {
                channel.synchronized = serial == channel.commits;
                channel.text_input.id()
            });
            let route = inner.channel.as_mut().and_then(|channel| {
                let index = channel.routes.iter().position(|route| {
                    serial.wrapping_sub(route.serial)
                        <= route.last_serial.wrapping_sub(route.serial)
                })?;
                for _ in 0..index {
                    channel.routes.pop_front();
                }
                channel.routes.front().cloned()
            });
            let pending = core::mem::take(&mut inner.pending);
            let matching_focus = pending.focus_generation.is_none_or(|generation| {
                route.as_ref().is_some_and(|route| route.generation == generation)
            });
            if !matching_focus {
                log::error!(
                    "[wayland] rejected IME transaction crossing a focus change for serial {serial}"
                );
            }
            #[cfg(not(alloc_frugal))]
            let (widget, generation) = match (route, matching_focus) {
                (_, false) => (None, None),
                (Some(route), true) => (route.widget, Some(route.generation)),
                (None, true) if channel_id.is_none() => {
                    (if inner.active { inner.focused_widget } else { None }, None)
                }
                (None, true) => {
                    log::error!(
                        "[wayland] IME transaction has no widget route for serial {serial}"
                    );
                    (None, None)
                }
            };
            #[cfg(alloc_frugal)]
            let (widget, generation, pending) = {
                if let Some(route) = route.filter(|_| matching_focus) {
                    inner.enqueue_transaction(route, pending);
                } else if matching_focus {
                    log::error!("[wayland] IME transaction has no host route for serial {serial}");
                }
                (None::<ObjectId>, None::<u64>, Pending::default())
            };
            (widget, pending, channel_id, generation)
        };
        #[cfg(alloc_frugal)]
        let _ = (widget, generation);
        #[cfg(not(alloc_frugal))]
        if let Some(widget) = widget {
            // The protocol applies a committed batch in a fixed order: discard the previous
            // preedit, delete the requested surrounding text, insert the commit, then show the new
            // preedit. The old preedit is cleared first because `before_length` is counted from
            // its beginning and `after_length` from its end; this backend never writes a preedit
            // into the text, so its caret already sits at that point once the preview is gone.
            let delete = pending.delete_surrounding;
            let clear_first =
                pending.commit.is_some() || delete.is_some() || pending.preedit.is_none();
            if clear_first {
                self.clear_preedit(Some(widget));
            }
            if let Some((before, after)) = delete {
                if !crate::platform::ime::deliver_delete_surrounding(
                    widget,
                    before as usize,
                    after as usize,
                ) {
                    log::warn!("[wayland] failed to delete surrounding text for widget {widget}");
                }
            }
            if let Some(text) = pending.commit {
                if !text.is_empty() && !self.deliver_commit(widget, &text) {
                    log::warn!("[wayland] failed to commit text for widget {widget}");
                }
            }
            if let Some((text, cursor_begin, cursor_end)) = pending.preedit {
                let still_focused = {
                    let inner = lock(&self.inner);
                    inner.active
                        && inner.focused_widget == Some(widget)
                        && generation.is_none_or(|value| inner.delivery_generation == value)
                };
                if still_focused {
                    self.preedit_for(widget, text, cursor_begin, cursor_end);
                }
            }
        }
        #[cfg(alloc_frugal)]
        {
            let _ = pending;
            self.drain_deliveries();
        }
        let mut inner = lock(&self.inner);
        if channel_id.is_some()
            && inner.channel.as_ref().map(|channel| channel.text_input.id()) == channel_id
        {
            inner.flush_deferred();
        }
    }

    /// A `preedit_string` event arrived: deliver it to the focused widget.
    #[cfg(test)]
    pub(crate) fn preedit(&self, text: &str, cursor_begin: i32, cursor_end: i32) {
        let widget = lock(&self.inner).focused_widget;
        let Some(widget) = widget else { return };
        self.preedit_for(widget, text.to_string(), cursor_begin, cursor_end);
    }

    #[cfg(any(test, not(alloc_frugal)))]
    fn preedit_for(&self, widget: ObjectId, text: String, cursor_begin: i32, cursor_end: i32) {
        let Some(composition) = Self::preedit_composition(text, cursor_begin, cursor_end) else {
            return;
        };
        #[cfg(not(alloc_frugal))]
        let delivered = crate::platform::ime::deliver_composition_owned(widget, composition);
        #[cfg(alloc_frugal)]
        let delivered = self.deliver(
            widget,
            &crate::event::Event::ImePreedit {
                text: composition.text,
                cursor: composition.cursor_position,
            },
        );
        if !delivered {
            log::warn!("[wayland] failed to deliver preedit for widget {widget}");
        }
    }

    fn preedit_composition(
        text: String,
        cursor_begin: i32,
        cursor_end: i32,
    ) -> Option<ImeComposition> {
        if cursor_begin == -1 && cursor_end == -1 {
            // The protocol hides the composition cursor when both offsets are -1; there is no
            // position to place it at, which is exactly what `None` carries.
            return Some(ImeComposition { text, cursor_position: None, selection_length: 0 });
        }
        if cursor_begin < 0
            || cursor_end < 0
            || !text.is_char_boundary(cursor_begin as usize)
            || !text.is_char_boundary(cursor_end as usize)
        {
            log::warn!(
                "[wayland] invalid text-input preedit byte offsets: {cursor_begin}, {cursor_end}"
            );
            return None;
        }
        let cursor = cursor_begin as usize;
        let end = cursor_end as usize;
        Some(ImeComposition {
            text,
            cursor_position: Some(cursor),
            selection_length: end.saturating_sub(cursor),
        })
    }

    #[cfg(any(test, not(alloc_frugal)))]
    fn deliver_commit(&self, widget: ObjectId, text: &str) -> bool {
        #[cfg(not(alloc_frugal))]
        {
            crate::platform::ime::deliver_commit(widget, text)
        }
        #[cfg(alloc_frugal)]
        {
            self.deliver(widget, &crate::event::Event::ImeCommit { text: text.to_string() })
        }
    }

    /// A `commit_string` event arrived: deliver it to the focused widget.
    #[cfg(test)]
    pub(crate) fn commit(&self, text: &str) {
        let widget = lock(&self.inner).focused_widget;
        let Some(widget) = widget else { return };
        let _ = self.deliver_commit(widget, text);
    }
}

impl Inner {
    fn preserve_pending_focus(&mut self) {
        if self.channel.is_some()
            && (self.pending.preedit.is_some()
                || self.pending.commit.is_some()
                || self.pending.delete_surrounding.is_some())
        {
            self.pending.focus_generation.get_or_insert(self.delivery_generation);
        }
    }

    fn clear_target(&mut self, widget: Option<ObjectId>) -> Option<PreeditClear> {
        #[cfg(not(alloc_frugal))]
        {
            widget
        }
        #[cfg(alloc_frugal)]
        {
            if let (Some(widget), Some(handler)) = (widget, self.delivery.clone()) {
                self.enqueue_clear(widget, handler);
            }
            None
        }
    }

    #[cfg(alloc_frugal)]
    fn enqueue_clear(&mut self, widget: ObjectId, handler: super::types::WaylandImeHandler) {
        self.deliveries.push_back(QueuedImeEvent {
            widget,
            handler,
            event: crate::event::Event::ImePreedit { text: String::new(), cursor: None },
            generation: None,
        });
    }

    #[cfg(alloc_frugal)]
    fn enqueue_transaction(&mut self, route: ImeRoute, pending: Pending) {
        let Some(widget) = route.widget else { return };
        let Some(handler) = route.delivery else { return };
        // Same order as the applied path: clear the old preview, delete surrounding text, insert
        // the commit, then show the new preedit (text-input-v3 `done` ordering).
        let delete = pending.delete_surrounding;
        let clear_first = pending.commit.is_some() || delete.is_some() || pending.preedit.is_none();
        if clear_first {
            self.enqueue_clear(widget, handler.clone());
        }
        if let Some((before, after)) = delete {
            self.deliveries.push_back(QueuedImeEvent {
                widget,
                handler: handler.clone(),
                event: crate::event::Event::ime_delete_surrounding(before as usize, after as usize),
                generation: None,
            });
        }
        if let Some(text) = pending.commit {
            if !text.is_empty() {
                self.deliveries.push_back(QueuedImeEvent {
                    widget,
                    handler: handler.clone(),
                    event: crate::event::Event::ImeCommit { text },
                    generation: None,
                });
            }
        }
        if let Some((text, begin, end)) = pending.preedit {
            if let Some(composition) = WaylandIme::preedit_composition(text, begin, end) {
                self.deliveries.push_back(QueuedImeEvent {
                    widget,
                    handler,
                    event: crate::event::Event::ImePreedit {
                        text: composition.text,
                        cursor: composition.cursor_position,
                    },
                    generation: Some(route.generation),
                });
            }
        }
    }

    fn accepts_delivery(&self) -> bool {
        #[cfg(not(alloc_frugal))]
        {
            true
        }
        #[cfg(alloc_frugal)]
        {
            self.delivery.is_some()
        }
    }

    fn route(&self, enabled: bool) -> ImeRoute {
        ImeRoute {
            serial: 0,
            last_serial: 0,
            widget: if enabled { self.focused_widget } else { None },
            #[cfg(alloc_frugal)]
            delivery: if enabled { self.delivery.clone() } else { None },
            generation: self.delivery_generation,
        }
    }

    /// Sends `enable`/`disable` plus the cursor rectangle, then flushes.
    fn apply(&mut self, enabled: bool) {
        let route = self.route(enabled);
        let Some(channel) = self.channel.as_mut() else { return };
        if enabled {
            channel.text_input.enable();
            if channel.synchronized {
                channel.text_input.set_content_type(ContentHint::None, ContentPurpose::Normal);
                channel.text_input.set_cursor_rectangle(self.candidate.x, self.candidate.y, 1, 1);
                channel.content_pending = false;
                channel.candidate_pending = false;
            } else {
                channel.content_pending = true;
                channel.candidate_pending = true;
            }
        } else {
            channel.text_input.disable();
            channel.content_pending = false;
            channel.candidate_pending = false;
        }
        channel.text_input.commit();
        channel.commits = channel.commits.wrapping_add(1);
        channel.record_route(route);
        if let Err(e) = channel.conn.flush() {
            log::warn!("[wayland] text-input flush failed: {e}");
        }
    }

    fn apply_candidate(&mut self) {
        let route = self.route(true);
        let Some(channel) = self.channel.as_mut() else { return };
        if !channel.synchronized {
            channel.candidate_pending = true;
            return;
        }
        channel.candidate_pending = false;
        channel.text_input.set_cursor_rectangle(self.candidate.x, self.candidate.y, 1, 1);
        channel.text_input.commit();
        channel.commits = channel.commits.wrapping_add(1);
        channel.record_route(route);
        if let Err(e) = channel.conn.flush() {
            log::warn!("[wayland] text-input cursor flush failed: {e}");
        }
    }

    fn flush_deferred(&mut self) {
        let route = self.route(true);
        let Some(channel) = self.channel.as_mut() else { return };
        if !channel.synchronized || !self.active || self.focused_widget.is_none() {
            return;
        }
        if !channel.content_pending && !channel.candidate_pending {
            return;
        }
        if channel.content_pending {
            channel.text_input.set_content_type(ContentHint::None, ContentPurpose::Normal);
            channel.content_pending = false;
        }
        if channel.candidate_pending {
            channel.text_input.set_cursor_rectangle(self.candidate.x, self.candidate.y, 1, 1);
            channel.candidate_pending = false;
        }
        channel.text_input.commit();
        channel.commits = channel.commits.wrapping_add(1);
        channel.record_route(route);
        if let Err(e) = channel.conn.flush() {
            log::warn!("[wayland] deferred text-input state flush failed: {e}");
        }
    }
}

impl ImeBridge for WaylandIme {
    fn focus_in(&self, widget_id: ObjectId) {
        let previous = {
            let mut inner = lock(&self.inner);
            if inner.focused_widget == Some(widget_id) {
                return;
            }
            inner.preserve_pending_focus();
            inner.delivery_generation = inner.delivery_generation.wrapping_add(1);
            let previous =
                if inner.accepts_delivery() && inner.active { inner.focused_widget } else { None };
            #[cfg(not(alloc_frugal))]
            if inner.channel.is_none() {
                inner.pending = Pending::default();
            }
            inner.focused_widget = Some(widget_id);
            if inner.accepts_delivery() && inner.active {
                inner.apply(true);
            }
            if !inner.accepts_delivery() {
                log::warn!(
                    "[wayland] IME input unavailable for widget {widget_id}: no delivery handler"
                );
            }
            inner.clear_target(previous)
        };
        self.clear_preedit(previous);
    }

    fn focus_out(&self, widget_id: ObjectId) {
        let clear = self.prepare_focus_out(widget_id);
        self.clear_preedit(clear);
    }

    /// Delivers a host-supplied commit to the focused widget.
    ///
    /// `wp_text_input_v3` has no client-to-IME commit request, so this is the only honest meaning
    /// of the call: the text goes to the control, not to the compositor.
    fn commit_text(&self, text: &str) {
        #[cfg(not(alloc_frugal))]
        {
            let widget = lock(&self.inner).focused_widget;
            if let Some(widget) = widget {
                if !self.deliver_commit(widget, text) {
                    log::warn!("[wayland] failed to commit text for widget {widget}");
                }
            } else {
                log::warn!("[wayland] IME commit rejected: no focused widget");
            }
        }
        #[cfg(alloc_frugal)]
        {
            let mut inner = lock(&self.inner);
            match (inner.focused_widget, inner.delivery.clone()) {
                (Some(widget), Some(handler)) => {
                    inner.deliveries.push_back(QueuedImeEvent {
                        widget,
                        handler,
                        event: crate::event::Event::ImeCommit { text: text.to_string() },
                        generation: None,
                    });
                }
                (Some(widget), None) => {
                    log::warn!("[wayland] failed to commit text for widget {widget}");
                }
                (None, _) => log::warn!("[wayland] IME commit rejected: no focused widget"),
            }
            drop(inner);
            self.drain_deliveries();
        }
    }

    /// The compositor owns the preedit, so this records nothing on the wire.
    ///
    /// A composition produced by the widget layer (rather than by the input method) has no
    /// protocol representation; reporting it as sent would be false. The method is still
    /// meaningful to the widget layer, which may use it to render a preview locally.
    fn set_composition(&self, _composition: &ImeComposition) {}

    fn set_candidate_window_position(&self, position: ImeCandidatePosition) {
        let mut inner = lock(&self.inner);
        inner.candidate = position;
        if inner.accepts_delivery() && inner.active && inner.focused_widget.is_some() {
            inner.apply_candidate();
        }
    }

    fn is_active(&self) -> bool {
        let inner = lock(&self.inner);
        inner.accepts_delivery()
            && inner.active
            && inner.focused_widget.is_some()
            && inner
                .channel
                .as_ref()
                .is_some_and(|channel| channel.conn.backend().last_error().is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(alloc_frugal)]
    use crate::compat::Vec;
    use wayland_client::protocol::wl_seat::WlSeat;

    #[test]
    fn preedit_composition_keeps_the_owned_text_allocation() {
        let text = String::from("你好");
        let allocation = text.as_ptr();
        let composition = WaylandIme::preedit_composition(text, 3, 6).expect("valid offsets");
        assert_eq!(composition.text.as_ptr(), allocation);
        assert_eq!(composition.cursor_position, Some(3));
        assert_eq!(composition.selection_length, 3);
    }

    #[cfg(alloc_frugal)]
    #[test]
    fn mini_focus_out_clear_remains_with_original_handler_after_replacement_or_removal() {
        use std::sync::mpsc;

        for replace in [false, true] {
            let ime = WaylandIme::new();
            let (old_sender, old_receiver) = mpsc::channel();
            let (new_sender, new_receiver) = mpsc::channel();
            ime.set_delivery(Some(Arc::new(move |widget, event| {
                old_sender.send((widget, event.clone())).is_ok()
            })));
            ime.focus_in(42);
            ime.set_active(true);
            let clear = ime.prepare_focus_out(42);
            let new_handler: Option<super::super::types::WaylandImeHandler> = if replace {
                Some(Arc::new(move |widget, event: &crate::event::Event| {
                    new_sender.send((widget, event.clone())).is_ok()
                }))
            } else {
                None
            };
            ime.set_delivery(new_handler);
            ime.clear_preedit(clear);

            assert!(matches!(
                old_receiver.try_recv(),
                Ok((42, crate::event::Event::ImePreedit { text, .. })) if text.is_empty()
            ));
            assert!(new_receiver.try_recv().is_err(), "clear reached the replacement handler");
        }
    }

    #[cfg(alloc_frugal)]
    #[test]
    fn mini_clear_follows_inflight_preedit_across_lifecycle_changes() {
        use super::super::platform_impl::WaylandSessionState;
        use std::os::unix::net::UnixStream;
        use std::sync::mpsc;

        for action in 0..5 {
            let (client, _server) = UnixStream::pair().expect("private protocol socket");
            let conn = Connection::from_socket(client).expect("Wayland connection");
            let queue = conn.new_event_queue::<WaylandSessionState>();
            let qh = queue.handle();
            let registry = conn.display().get_registry(&qh, ());
            let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
            let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
            let input = manager.get_text_input(&seat, &qh, ());
            let ime = WaylandIme::new();
            ime.attach_channel(manager, input, conn.clone());
            let (entered_sender, entered_receiver) = mpsc::channel();
            let (release_sender, release_receiver) = mpsc::channel();
            let release_receiver = Mutex::new(release_receiver);
            let events = Arc::new(Mutex::new(Vec::new()));
            let observed = events.clone();
            ime.set_delivery(Some(Arc::new(move |_, event| {
                match event {
                    crate::event::Event::ImePreedit { text, .. } => {
                        if !text.is_empty() {
                            entered_sender.send(()).expect("notify test");
                            lock(&release_receiver).recv().expect("release preedit");
                        }
                        lock(&observed).push(text.clone());
                    }
                    crate::event::Event::ImeCommit { text } => {
                        lock(&observed).push(std::format!("commit:{text}"));
                    }
                    _ => return false,
                }
                true
            })));
            ime.focus_in(42);
            ime.set_active(true);
            ime.queue_preedit("inflight".into(), 8, 8);
            let dispatch = ime.clone();
            let thread = std::thread::spawn(move || dispatch.done(1));
            entered_receiver.recv().expect("preedit entered handler");
            ime.queue_preedit("queued".into(), 6, 6);
            ime.done(1);
            ime.commit_text("host");
            let (new_sender, new_receiver) = mpsc::channel();
            match action {
                0 => {
                    ime.focus_out(42);
                    ime.focus_in(42);
                }
                1 => {
                    ime.set_active(false);
                    ime.set_active(true);
                }
                2 => {
                    ime.clear_channel();
                    let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
                    let input = manager.get_text_input(&seat, &qh, ());
                    ime.attach_channel(manager, input, conn);
                    ime.set_active(true);
                }
                3 => ime.set_delivery(None),
                4 => ime.set_delivery(Some(Arc::new(move |_, event| {
                    new_sender.send(event.clone()).is_ok()
                }))),
                _ => unreachable!(),
            }
            release_sender.send(()).expect("release handler");
            thread.join().expect("dispatch completed");

            assert_eq!(&*lock(&events), &["inflight", "commit:host", ""], "action {action}");
            assert!(new_receiver.try_recv().is_err(), "action {action}: wrong handler");
        }
    }

    #[cfg(alloc_frugal)]
    #[test]
    fn mini_pending_clear_can_drain_after_handler_panics() {
        use std::sync::mpsc;

        let ime = WaylandIme::new();
        let callback_ime = ime.clone();
        let (sender, receiver) = mpsc::channel();
        ime.set_delivery(Some(Arc::new(move |widget, event| {
            if let crate::event::Event::ImePreedit { text, .. } = event {
                if !text.is_empty() {
                    callback_ime.focus_out(widget);
                    panic!("test handler panic");
                }
                return sender.send(widget).is_ok();
            }
            true
        })));
        ime.focus_in(42);
        ime.set_active(true);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ime.preedit("x", 1, 1);
        }));
        assert!(result.is_err());
        ime.set_delivery(None);
        assert_eq!(receiver.try_recv(), Ok(42));
    }

    #[cfg(alloc_frugal)]
    #[test]
    fn mini_partly_read_transaction_tracks_focus_generation() {
        use super::super::platform_impl::WaylandSessionState;
        use crate::event::Event;
        use std::os::unix::net::UnixStream;
        use std::sync::mpsc;

        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let input = manager.get_text_input(&seat, &qh, ());
        let ime = WaylandIme::new();
        ime.attach_channel(manager, input, conn);
        let (sender, receiver) = mpsc::channel();
        ime.set_delivery(Some(Arc::new(move |widget, event| {
            sender.send((widget, event.clone())).is_ok()
        })));
        ime.focus_in(42);
        ime.set_active(true);
        ime.queue_commit("old".into());
        ime.focus_in(43);
        assert!(matches!(
            receiver.try_recv(),
            Ok((42, Event::ImePreedit { text, .. })) if text.is_empty()
        ));
        assert!(receiver.try_recv().is_err());
        ime.done(1);
        assert!(matches!(
            receiver.try_recv(),
            Ok((42, Event::ImePreedit { text, .. })) if text.is_empty()
        ));
        assert!(matches!(
            receiver.try_recv(),
            Ok((42, Event::ImeCommit { text })) if text == "old"
        ));
        assert!(receiver.try_recv().is_err());
        ime.queue_commit("mismatched".into());
        ime.focus_in(44);
        assert!(matches!(
            receiver.try_recv(),
            Ok((43, Event::ImePreedit { text, .. })) if text.is_empty()
        ));
        assert!(receiver.try_recv().is_err());
        ime.done(3);
        assert!(receiver.try_recv().is_err(), "mismatched focus must be rejected");
        ime.queue_commit("current".into());
        ime.done(3);
        assert!(matches!(
            receiver.try_recv(),
            Ok((44, Event::ImePreedit { text, .. })) if text.is_empty()
        ));
        assert!(matches!(
            receiver.try_recv(),
            Ok((44, Event::ImeCommit { text })) if text == "current"
        ));
        assert!(receiver.try_recv().is_err());
    }

    #[cfg(alloc_frugal)]
    #[test]
    fn mini_transaction_applies_delete_before_commit_and_hides_the_preedit_cursor() {
        use super::super::platform_impl::WaylandSessionState;
        use crate::event::Event;
        use std::os::unix::net::UnixStream;
        use std::sync::mpsc;

        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let input = manager.get_text_input(&seat, &qh, ());
        let ime = WaylandIme::new();
        ime.attach_channel(manager, input, conn);
        let (sender, receiver) = mpsc::channel();
        ime.set_delivery(Some(Arc::new(move |_, event| sender.send(event.clone()).is_ok())));
        ime.focus_in(42);
        ime.set_active(true);
        ime.queue_preedit("old".into(), 3, 3);
        ime.done(1);
        assert!(matches!(
            receiver.try_recv(),
            Ok(Event::ImePreedit { text, cursor: Some(3) }) if text == "old"
        ));
        ime.queue_delete_surrounding(1, 0);
        ime.queue_commit("X".into());
        ime.done(1);
        assert!(matches!(
            receiver.try_recv(),
            Ok(Event::ImePreedit { text, cursor: None }) if text.is_empty()
        ));
        assert!(matches!(
            receiver.try_recv(),
            Ok(Event::ImeDeleteSurrounding { before: 1, after: 0 })
        ));
        assert!(matches!(
            receiver.try_recv(),
            Ok(Event::ImeCommit { text }) if text == "X"
        ));
        ime.queue_preedit("hidden".into(), -1, -1);
        ime.done(1);
        assert!(matches!(
            receiver.try_recv(),
            Ok(Event::ImePreedit { text, cursor: None }) if text == "hidden"
        ));
        assert!(receiver.try_recv().is_err());
    }

    #[cfg(alloc_frugal)]
    #[test]
    fn mini_routes_stale_serials_without_growing_per_candidate_update() {
        use super::super::platform_impl::WaylandSessionState;
        use std::os::unix::net::UnixStream;
        use std::sync::mpsc;

        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let input = manager.get_text_input(&seat, &qh, ());
        let ime = WaylandIme::new();
        ime.attach_channel(manager, input, conn);
        let (sender, receiver) = mpsc::channel();
        ime.set_delivery(Some(Arc::new(move |_, event| sender.send(event.clone()).is_ok())));
        ime.focus_in(42);
        ime.set_active(true);
        for x in 0..64 {
            ime.set_candidate_window_position(ImeCandidatePosition { x, y: 1 });
        }
        {
            let inner = lock(&ime.inner);
            let channel = inner.channel.as_ref().expect("IME channel");
            assert_eq!(channel.commits, 65);
            assert_eq!(channel.routes.len(), 2);
            assert_eq!(
                channel.routes.back().map(|route| (route.serial, route.last_serial)),
                Some((1, 65))
            );
        }
        ime.queue_commit("old".into());
        ime.done(32);
        assert!(
            matches!(receiver.try_recv(), Ok(crate::event::Event::ImePreedit { text, .. }) if text.is_empty())
        );
        assert!(
            matches!(receiver.try_recv(), Ok(crate::event::Event::ImeCommit { text }) if text == "old")
        );
    }

    #[cfg(alloc_frugal)]
    #[test]
    fn mini_routes_serial_wrap_and_repeated_done() {
        use super::super::platform_impl::WaylandSessionState;
        use std::os::unix::net::UnixStream;
        use std::sync::mpsc;

        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let input = manager.get_text_input(&seat, &qh, ());
        let ime = WaylandIme::new();
        ime.attach_channel(manager, input, conn);
        {
            let mut inner = lock(&ime.inner);
            let channel = inner.channel.as_mut().expect("IME channel");
            channel.commits = u32::MAX - 1;
            channel.routes.clear();
        }
        let (sender, receiver) = mpsc::channel();
        ime.set_delivery(Some(Arc::new(move |_, event| sender.send(event.clone()).is_ok())));
        ime.focus_in(42);
        ime.set_active(true);
        ime.set_candidate_window_position(ImeCandidatePosition { x: 1, y: 1 });
        {
            let inner = lock(&ime.inner);
            let channel = inner.channel.as_ref().expect("IME channel");
            assert_eq!(channel.commits, 0);
            assert_eq!(channel.routes.len(), 1);
            assert_eq!(
                channel.routes.front().map(|route| (route.serial, route.last_serial)),
                Some((u32::MAX, 0))
            );
        }
        for (serial, text) in [(u32::MAX, "before"), (0, "wrapped"), (0, "again")] {
            ime.queue_commit(text.into());
            ime.done(serial);
            assert!(matches!(
                receiver.try_recv(),
                Ok(crate::event::Event::ImePreedit { text, .. }) if text.is_empty()
            ));
            assert!(matches!(
                receiver.try_recv(),
                Ok(crate::event::Event::ImeCommit { text: actual }) if actual == text
            ));
        }
        assert!(receiver.try_recv().is_err());
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn focus_changes_clear_the_previous_widgets_preedit() {
        use crate::widget::input_widgets::lineedit::LineEdit;

        let first = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("first text widget");
        let second = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("second text widget");
        let composition = |id| {
            crate::widget::runtime::with_widget(id, |value| {
                (value as &dyn std::any::Any)
                    .downcast_ref::<LineEdit>()
                    .expect("line edit")
                    .composition()
                    .map(str::to_string)
            })
            .expect("mounted widget")
        };
        let ime = WaylandIme::new();
        ime.focus_in(first);
        ime.set_active(true);
        ime.queue_preedit("first".into(), 5, 5);
        ime.done(0);
        assert_eq!(composition(first).as_deref(), Some("first"));
        ime.focus_in(second);
        assert_eq!(composition(first), None, "focus transfer must clear the old preedit");
        ime.queue_preedit("second".into(), 6, 6);
        ime.done(0);
        ime.focus_out(first);
        assert_eq!(composition(second).as_deref(), Some("second"), "stale focus out");
        ime.focus_out(second);
        assert_eq!(composition(second), None, "focus out must clear preedit immediately");
        assert!(crate::widget::runtime::unregister(first));
        assert!(crate::widget::runtime::unregister(second));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn unread_transaction_stays_with_its_original_focus() {
        use super::super::platform_impl::WaylandSessionState;
        use crate::widget::input_widgets::lineedit::LineEdit;
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        use wayland_client::protocol::wl_seat::WlSeat;

        let first = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("first text widget");
        let second = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("second text widget");
        let (client, mut server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let mut queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let input = manager.get_text_input(&seat, &qh, ());
        let id = input.id().protocol_id();
        let ime = WaylandIme::new();
        ime.attach_channel(manager, input.clone(), conn);
        let mut protocol =
            WaylandSessionState::new(super::super::clipboard::WaylandClipboard::new(), ime.clone());
        protocol.text_input = Some(input);
        ime.focus_in(first);
        ime.set_active(true);
        let mut wire = Vec::new();
        wire.extend_from_slice(&id.to_ne_bytes());
        wire.extend_from_slice(&((16u32 << 16) | 3).to_ne_bytes());
        wire.extend_from_slice(&4u32.to_ne_bytes());
        wire.extend_from_slice(b"old\0");
        wire.extend_from_slice(&id.to_ne_bytes());
        wire.extend_from_slice(&((28u32 << 16) | 2).to_ne_bytes());
        wire.extend_from_slice(&6u32.to_ne_bytes());
        wire.extend_from_slice(b"stale\0\0\0");
        wire.extend_from_slice(&5i32.to_ne_bytes());
        wire.extend_from_slice(&5i32.to_ne_bytes());
        wire.extend_from_slice(&id.to_ne_bytes());
        wire.extend_from_slice(&((12u32 << 16) | 5).to_ne_bytes());
        wire.extend_from_slice(&1u32.to_ne_bytes());
        server.write_all(&wire).expect("send old transaction");
        ime.focus_in(second);
        queue.prepare_read().expect("prepare read").read().expect("read old transaction");
        queue.dispatch_pending(&mut protocol).expect("dispatch old transaction");
        let state = |id| {
            crate::widget::runtime::with_widget(id, |widget| {
                let field =
                    (widget as &dyn std::any::Any).downcast_ref::<LineEdit>().expect("line edit");
                (field.text().to_string(), field.composition().map(str::to_string))
            })
            .expect("mounted widget")
        };
        assert_eq!((state(first), state(second)), (("old".into(), None), (String::new(), None)));
        ime.queue_commit("new".into());
        ime.done(2);
        assert_eq!(state(second), ("new".into(), None));
        ime.queue_commit("unknown".into());
        ime.done(1234);
        assert_eq!(state(second), ("new".into(), None), "unknown serial must not commit");
        ime.focus_out(second);
        ime.focus_in(second);
        ime.queue_preedit("stale".into(), 5, 5);
        ime.done(2);
        assert_eq!(state(second), ("new".into(), None), "old focus must not restore preedit");
        ime.queue_preedit("fresh".into(), 5, 5);
        ime.done(4);
        assert_eq!(state(second), ("new".into(), Some("fresh".into())));
        ime.queue_commit("partial".into());
        ime.focus_in(first);
        ime.done(4);
        assert_eq!(state(second), ("newpartial".into(), None), "partly read commit was lost");
        assert_eq!(state(first), ("old".into(), None));
        ime.queue_commit("mismatched".into());
        ime.focus_in(second);
        ime.done(7);
        assert_eq!(state(first), ("old".into(), None));
        assert_eq!(state(second), ("newpartial".into(), None), "mismatched focus must be rejected");
        ime.queue_commit("correct".into());
        ime.done(7);
        assert_eq!(state(second), ("newpartialcorrect".into(), None));
        ime.focus_out(second);
        assert!(crate::widget::runtime::unregister(first));
        assert!(crate::widget::runtime::unregister(second));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn focus_clear_callback_can_reenter_the_bridge() {
        use crate::widget::input_widgets::lineedit::LineEdit;

        let first = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("first text widget");
        let second = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("second text widget");
        let ime = WaylandIme::new();
        ime.focus_in(first);
        ime.set_active(true);
        ime.queue_preedit("first".into(), 5, 5);
        ime.done(0);
        let bridge = ime.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(first, move |text, _| {
            if text.is_empty() {
                bridge.focus_in(second);
            }
        }));
        ime.queue_preedit("stale".into(), 5, 5);
        ime.focus_out(first);
        assert_eq!(lock(&ime.inner).focused_widget, Some(second));
        ime.done(0);
        let composition = crate::widget::runtime::with_widget(second, |value| {
            (value as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .composition()
                .map(str::to_string)
        })
        .expect("mounted second widget");
        assert_eq!(composition, None, "pending old preedit must not reach the new focus");
        ime.focus_out(second);
        assert!(crate::widget::runtime::unregister(first));
        assert!(crate::widget::runtime::unregister(second));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn focus_out_clears_preedit_after_exclusive_widget_loan() {
        use crate::widget::input_widgets::lineedit::LineEdit;

        let widget = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("text widget");
        let ime = WaylandIme::new();
        ime.focus_in(widget);
        ime.set_active(true);
        ime.queue_preedit("lent".into(), 4, 4);
        ime.done(0);
        crate::widget::runtime::with_widget_mut(widget, |_| ime.focus_out(widget))
            .expect("lend text widget");
        let composition = crate::widget::runtime::with_widget(widget, |value| {
            (value as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .composition()
                .map(str::to_string)
        })
        .expect("mounted widget");
        assert!(crate::widget::runtime::unregister(widget));
        assert_eq!(composition, None, "focus out must clear a lent widget");
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn focus_out_clears_preedit_after_shared_widget_loan() {
        use crate::widget::input_widgets::lineedit::LineEdit;

        let widget = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("text widget");
        let ime = WaylandIme::new();
        ime.focus_in(widget);
        ime.set_active(true);
        ime.queue_preedit("shared".into(), 6, 6);
        ime.done(0);
        crate::widget::runtime::with_widget(widget, |_| ime.focus_out(widget))
            .expect("lend text widget");
        let composition = crate::widget::runtime::with_widget(widget, |value| {
            (value as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .composition()
                .map(str::to_string)
        })
        .expect("mounted widget");
        assert!(crate::widget::runtime::unregister(widget));
        assert_eq!(composition, None, "focus out must clear a read-lent widget");
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn protocol_leave_and_channel_clear_defer_cleanup_for_lent_widget() {
        use crate::widget::input_widgets::lineedit::LineEdit;

        for clear_channel in [false, true] {
            let widget = crate::widget::runtime::register(Box::new(LineEdit::new(
                crate::core::Rect::new(0, 0, 10, 10),
            )))
            .expect("text widget");
            let ime = WaylandIme::new();
            ime.focus_in(widget);
            ime.set_active(true);
            ime.queue_preedit("pending".into(), 7, 7);
            ime.done(0);
            crate::widget::runtime::with_widget_mut(widget, |_| {
                if clear_channel {
                    ime.clear_channel();
                } else {
                    ime.set_active(false);
                }
            })
            .expect("lend text widget");
            let composition = crate::widget::runtime::with_widget(widget, |value| {
                (value as &dyn std::any::Any)
                    .downcast_ref::<LineEdit>()
                    .expect("line edit")
                    .composition()
                    .map(str::to_string)
            })
            .expect("mounted widget");
            assert!(crate::widget::runtime::unregister(widget));
            assert_eq!(composition, None, "clear_channel={clear_channel}");
        }
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn focus_out_during_preedit_notifies_before_deferred_clear() {
        use crate::event::{Event, EventHandler};
        use crate::widget::{BaseWidget, Widget, WidgetKind};
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        struct Input {
            base: BaseWidget,
            ime: WaylandIme,
            id: Rc<Cell<ObjectId>>,
        }
        impl Widget for Input {
            fn base(&self) -> &BaseWidget {
                &self.base
            }
            fn base_mut(&mut self) -> &mut BaseWidget {
                &mut self.base
            }
        }
        impl EventHandler for Input {
            fn handle_event(&mut self, event: &Event) {
                if matches!(event, Event::ImePreedit { text, .. } if !text.is_empty()) {
                    self.ime.focus_out(self.id.get());
                }
            }
        }

        let ime = WaylandIme::new();
        let id = Rc::new(Cell::new(0));
        let widget = crate::widget::runtime::register(Box::new(Input {
            base: BaseWidget::new(WidgetKind::LineEdit, crate::core::Rect::new(0, 0, 10, 10), ""),
            ime: ime.clone(),
            id: id.clone(),
        }))
        .expect("text widget");
        id.set(widget);
        let events = Rc::new(RefCell::new(Vec::new()));
        let observed = events.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(widget, move |text, _| {
            observed.borrow_mut().push(text.to_string());
        }));
        ime.focus_in(widget);
        ime.set_active(true);
        ime.queue_preedit("old".into(), 3, 3);
        ime.done(0);
        assert_eq!(&*events.borrow(), &["old", ""]);
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn focus_out_from_preedit_observer_delivers_clear_after_observer_returns() {
        use crate::widget::input_widgets::lineedit::LineEdit;
        use std::cell::RefCell;
        use std::rc::Rc;

        let widget = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("text widget");
        let ime = WaylandIme::new();
        let events = Rc::new(RefCell::new(Vec::new()));
        let observed = events.clone();
        let bridge = ime.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(widget, move |text, _| {
            observed.borrow_mut().push(format!("first:{text}"));
            if !text.is_empty() {
                bridge.focus_out(widget);
            }
        }));
        let observed = events.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(widget, move |text, _| {
            observed.borrow_mut().push(format!("second:{text}"));
        }));
        ime.focus_in(widget);
        ime.set_active(true);
        ime.queue_preedit("old".into(), 3, 3);
        ime.done(0);
        assert_eq!(&*events.borrow(), &["first:old", "second:old", "first:", "second:"]);
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn focus_out_clears_preedit_when_a_modal_blocks_input() {
        use crate::widget::input_widgets::lineedit::LineEdit;

        let widget = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("text widget");
        let modal = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("modal widget");
        let ime = WaylandIme::new();
        ime.focus_in(widget);
        ime.set_active(true);
        ime.queue_preedit("blocked".into(), 7, 7);
        ime.done(0);
        assert!(crate::widget::runtime::enter_modal(modal));
        assert!(crate::widget::runtime::modal_blocks(widget));
        assert!(!crate::widget::runtime::dispatch_event(
            widget,
            &crate::event::Event::ImePreedit { text: "new".into(), cursor: Some(3) },
        ));
        assert!(!crate::widget::runtime::dispatch_event(
            widget,
            &crate::event::Event::ImePreedit { text: String::new(), cursor: Some(0) },
        ));
        ime.focus_out(widget);
        let composition = crate::widget::runtime::with_widget(widget, |value| {
            (value as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .composition()
                .map(str::to_string)
        })
        .expect("mounted widget");
        assert!(crate::widget::runtime::exit_modal(modal));
        assert!(crate::widget::runtime::unregister(widget));
        assert!(crate::widget::runtime::unregister(modal));
        assert_eq!(composition, None, "modal input blocking must not block preedit cleanup");
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn deferred_preedit_clear_is_discarded_when_widget_is_destroyed() {
        use crate::widget::input_widgets::lineedit::LineEdit;
        use std::cell::RefCell;
        use std::rc::Rc;

        let widget = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("text widget");
        let ime = WaylandIme::new();
        ime.focus_in(widget);
        ime.set_active(true);
        ime.queue_preedit("old".into(), 3, 3);
        ime.done(0);
        crate::widget::runtime::with_widget_mut(widget, |_| {
            ime.focus_out(widget);
            assert!(crate::widget::runtime::unregister(widget));
        })
        .expect("lend text widget");
        crate::widget::runtime::register_with_id(
            Box::new(LineEdit::new(crate::core::Rect::new(0, 0, 10, 10))),
            widget,
        )
        .expect("reuse widget id");
        let events = Rc::new(RefCell::new(Vec::new()));
        let observed = events.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(widget, move |text, _| {
            observed.borrow_mut().push(text.to_string());
        }));
        crate::widget::runtime::with_widget(widget, |_| ()).expect("replacement widget");
        assert!(events.borrow().is_empty(), "old clear reached the replacement widget");
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn deferred_preedit_clear_is_discarded_after_a_panicking_loan() {
        use crate::widget::input_widgets::lineedit::LineEdit;
        use std::cell::RefCell;
        use std::rc::Rc;

        for shared in [false, true] {
            let widget = crate::widget::runtime::register(Box::new(LineEdit::new(
                crate::core::Rect::new(0, 0, 10, 10),
            )))
            .expect("text widget");
            let ime = WaylandIme::new();
            ime.focus_in(widget);
            ime.set_active(true);
            ime.queue_preedit("old".into(), 3, 3);
            ime.done(0);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if shared {
                    crate::widget::runtime::with_widget(widget, |_| {
                        ime.focus_out(widget);
                        panic!("shared loan panic");
                    });
                } else {
                    crate::widget::runtime::with_widget_mut(widget, |_| {
                        ime.focus_out(widget);
                        panic!("exclusive loan panic");
                    });
                }
            }));
            assert!(result.is_err());
            crate::widget::runtime::register_with_id(
                Box::new(LineEdit::new(crate::core::Rect::new(0, 0, 10, 10))),
                widget,
            )
            .expect("reuse widget id");
            let events = Rc::new(RefCell::new(Vec::new()));
            let observed = events.clone();
            assert!(crate::widget::runtime::register_ime_preedit_callback(
                widget,
                move |text, _| {
                    observed.borrow_mut().push(text.to_string());
                }
            ));
            crate::widget::runtime::with_widget(widget, |_| ()).expect("replacement widget");
            assert!(events.borrow().is_empty(), "old clear survived shared={shared} panic");
            assert!(crate::widget::runtime::unregister(widget));
        }
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn surrounding_delete_applies_before_commit_in_transaction_order() {
        use super::super::platform_impl::WaylandSessionState;
        use crate::widget::input_widgets::lineedit::LineEdit;
        use std::os::unix::net::UnixStream;
        use wayland_client::Dispatch;
        use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::Event;

        let mut field = LineEdit::new(crate::core::Rect::new(0, 0, 10, 10));
        field.set_text("abc");
        let widget = crate::widget::runtime::register(Box::new(field)).expect("text widget");
        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let text_input = manager.get_text_input(&seat, &qh, ());
        let surface =
            registry.bind::<wayland_client::protocol::wl_surface::WlSurface, _, _>(3, 1, &qh, ());
        let ime = WaylandIme::new();
        ime.focus_in(widget);
        ime.attach_channel(manager, text_input.clone(), conn.clone());
        let mut state =
            WaylandSessionState::new(super::super::clipboard::WaylandClipboard::new(), ime.clone());
        state.text_input = Some(text_input.clone());
        let text = || {
            crate::widget::runtime::with_widget(widget, |value| {
                (value as &dyn std::any::Any)
                    .downcast_ref::<LineEdit>()
                    .expect("line edit")
                    .text()
                    .to_string()
            })
            .expect("mounted text widget")
        };
        let composition = || {
            crate::widget::runtime::with_widget(widget, |value| {
                (value as &dyn std::any::Any)
                    .downcast_ref::<LineEdit>()
                    .expect("line edit")
                    .composition()
                    .map(str::to_string)
            })
            .expect("mounted text widget")
        };
        let hidden = || {
            crate::widget::runtime::with_widget(widget, |value| {
                (value as &dyn std::any::Any)
                    .downcast_ref::<LineEdit>()
                    .expect("line edit")
                    .composition_cursor_hidden()
            })
            .expect("mounted text widget")
        };
        let dispatch = |state: &mut WaylandSessionState, events: Vec<Event>| {
            for event in events {
                <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
                    state,
                    &text_input,
                    event,
                    &(),
                    &conn,
                    &qh,
                );
            }
        };
        // A first transaction leaves a preview; the next transaction clears it before the
        // surrounding deletion, applies the deletion, inserts the commit, then shows the new
        // preedit — the protocol's fixed `done` order.
        dispatch(
            &mut state,
            vec![
                Event::Enter { surface },
                Event::PreeditString { text: Some("old".into()), cursor_begin: 3, cursor_end: 3 },
                Event::Done { serial: 1 },
                Event::DeleteSurroundingText { before_length: 0, after_length: 0 },
                Event::DeleteSurroundingText { before_length: 1, after_length: 0 },
                Event::CommitString { text: Some("X".into()) },
                Event::PreeditString {
                    text: Some("partial".into()),
                    cursor_begin: 7,
                    cursor_end: 7,
                },
                Event::Done { serial: 1 },
            ],
        );
        assert_eq!(text(), "abX", "one byte before the caret is deleted, then the commit lands");
        assert_eq!(composition(), Some("partial".to_string()));
        // The latest `delete_surrounding_text` wins: a zero request cancels the queued deletion.
        dispatch(
            &mut state,
            vec![
                Event::DeleteSurroundingText { before_length: 1, after_length: 1 },
                Event::DeleteSurroundingText { before_length: 0, after_length: 0 },
                Event::CommitString { text: Some("Y".into()) },
                Event::Done { serial: 1 },
            ],
        );
        assert_eq!(text(), "abXY", "a zero deletion must allow the transaction to commit");
        assert_eq!(composition(), None);
        // Deletion after the caret removes the requested characters on that side.
        crate::widget::runtime::with_widget_mut(widget, |value| {
            (value as &mut dyn std::any::Any)
                .downcast_mut::<LineEdit>()
                .expect("line edit")
                .set_cursor_position(2);
        })
        .expect("mounted text widget");
        dispatch(
            &mut state,
            vec![
                Event::DeleteSurroundingText { before_length: 0, after_length: 2 },
                Event::CommitString { text: Some("Z".into()) },
                Event::Done { serial: 1 },
            ],
        );
        assert_eq!(text(), "abZ", "two bytes after the caret are deleted before the commit");
        // `cursor_begin == cursor_end == -1` hides the preedit cursor instead of placing it.
        dispatch(
            &mut state,
            vec![
                Event::PreeditString {
                    text: Some("hidden".into()),
                    cursor_begin: -1,
                    cursor_end: -1,
                },
                Event::Done { serial: 1 },
            ],
        );
        assert_eq!(composition(), Some("hidden".to_string()));
        assert!(hidden(), "a -1/-1 preedit must hide the composition cursor");
        // An out-of-boundary cursor keeps the previous composition rather than placing it inside
        // a code point.
        dispatch(
            &mut state,
            vec![
                Event::PreeditString { text: Some("界".into()), cursor_begin: 1, cursor_end: 1 },
                Event::Done { serial: 1 },
            ],
        );
        assert_eq!(composition(), Some("hidden".to_string()));
        ime.focus_out(widget);
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn text_input_leave_clears_the_focused_widgets_preedit() {
        use super::super::platform_impl::WaylandSessionState;
        use crate::widget::input_widgets::lineedit::LineEdit;
        use std::cell::RefCell;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;
        use wayland_client::Dispatch;
        use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::Event;

        let preedits = Rc::new(RefCell::new(Vec::new()));
        let widget = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("register text widget");
        let observed = preedits.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(widget, move |text, _| {
            observed.borrow_mut().push(text.to_string());
        }));
        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let text_input = manager.get_text_input(&seat, &qh, ());
        let surface =
            registry.bind::<wayland_client::protocol::wl_surface::WlSurface, _, _>(3, 1, &qh, ());
        let ime = WaylandIme::new();
        ime.focus_in(widget);
        ime.attach_channel(manager, text_input.clone(), conn.clone());
        let mut state =
            WaylandSessionState::new(super::super::clipboard::WaylandClipboard::new(), ime.clone());
        state.text_input = Some(text_input.clone());
        for (index, event) in [
            Event::Enter { surface: surface.clone() },
            Event::PreeditString { text: Some("ni".into()), cursor_begin: 2, cursor_end: 2 },
            Event::Done { serial: 1 },
            Event::Leave { surface: surface.clone() },
        ]
        .into_iter()
        .enumerate()
        {
            <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
                &mut state,
                &text_input,
                event,
                &(),
                &conn,
                &qh,
            );
            if index == 1 {
                assert!(preedits.borrow().is_empty(), "preedit must wait for done");
            }
        }
        assert_eq!(&*preedits.borrow(), &["ni", ""]);
        let composition = || {
            crate::widget::runtime::with_widget(widget, |value| {
                (value as &dyn std::any::Any)
                    .downcast_ref::<LineEdit>()
                    .expect("line edit")
                    .composition()
                    .map(str::to_string)
            })
            .expect("mounted line edit")
        };
        assert_eq!(composition(), None);
        for event in [
            Event::Enter { surface },
            Event::PreeditString { text: Some("hao".into()), cursor_begin: 3, cursor_end: 3 },
            Event::Done { serial: 2 },
        ] {
            <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
                &mut state,
                &text_input,
                event,
                &(),
                &conn,
                &qh,
            );
        }
        assert_eq!(composition().as_deref(), Some("hao"));
        <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
            &mut state,
            &text_input,
            Event::CommitString { text: Some("你".into()) },
            &(),
            &conn,
            &qh,
        );
        let text = || {
            crate::widget::runtime::with_widget(widget, |value| {
                (value as &dyn std::any::Any)
                    .downcast_ref::<LineEdit>()
                    .expect("line edit")
                    .text()
                    .to_string()
            })
            .expect("mounted line edit")
        };
        assert_eq!(text(), "", "commit must wait for done");
        assert_eq!(composition().as_deref(), Some("hao"));
        <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
            &mut state,
            &text_input,
            Event::Done { serial: 2 },
            &(),
            &conn,
            &qh,
        );
        assert_eq!(text(), "你");
        assert_eq!(composition(), None);
        for event in [
            Event::CommitString { text: Some("好".into()) },
            Event::PreeditString { text: Some("x".into()), cursor_begin: 1, cursor_end: 1 },
            Event::Done { serial: 2 },
        ] {
            <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
                &mut state,
                &text_input,
                event,
                &(),
                &conn,
                &qh,
            );
        }
        assert_eq!(text(), "你好");
        assert_eq!(composition().as_deref(), Some("x"));
        ime.queue_preedit("stale".into(), 5, 5);
        ime.focus_out(widget);
        ime.focus_in(widget);
        ime.done(4);
        assert_eq!(composition(), None);
        assert!(!preedits.borrow().iter().any(|text| text == "stale"));
        ime.queue_preedit("x".into(), 1, 1);
        ime.done(4);
        let next = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("register next text widget");
        let bridge = ime.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(widget, move |text, _| {
            if text.is_empty() {
                bridge.focus_in(next);
            }
        }));
        ime.queue_commit("Z".into());
        ime.queue_preedit("late".into(), 4, 4);
        ime.done(4);
        assert_eq!(text(), "你好Z");
        assert_eq!(composition(), None, "preedit must not return to a widget that lost focus");
        assert!(!preedits.borrow().iter().any(|text| text == "late"));
        ime.clear_channel();
        ime.clear_channel();
        assert_eq!(&*preedits.borrow(), &["ni", "", "hao", "", "", "x", "", "x", "", ""]);
        assert_eq!(composition(), None);
        ime.focus_out(widget);
        ime.focus_out(next);
        assert!(crate::widget::runtime::unregister(next));
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    #[ignore = "requires an isolated compositor with text-input-v3, keyboard, and input method"]
    fn live_text_input_enters_a_previously_focused_widget() {
        use super::super::types::WaylandPlatform;
        use crate::platform::types::Platform;

        let backend = WaylandPlatform::new();
        backend.init();
        let field = crate::widget::runtime::register(Box::new(
            crate::widget::input_widgets::lineedit::LineEdit::new(crate::core::Rect::new(
                0, 0, 80, 24,
            )),
        ))
        .expect("register text widget");
        let ime = backend.ime_bridge().expect("Wayland IME bridge");
        ime.focus_in(field);
        let window = backend.create_window("LiveImeFocus", 0, 0, 200, 120);
        assert!(window > 0);
        assert!(backend.capabilities().ime, "text-input-v3 must be bound");
        backend.show_widget(window);
        let entered = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
                while !ime.is_active() && std::time::Instant::now() < deadline {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                entered.store(ime.is_active(), std::sync::atomic::Ordering::SeqCst);
                backend.quit();
            });
            backend.run();
        });
        ime.focus_out(field);
        assert!(crate::widget::runtime::unregister(field));
        assert!(backend.destroy_widget(window));
        assert!(
            entered.load(std::sync::atomic::Ordering::SeqCst),
            "the compositor must enter the focused text-input surface"
        );
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    #[ignore = "requires isolated Sway, Fcitx5, D-Bus, and RW_WTYPE"]
    fn live_fcitx_pinyin_preedit_and_commit_reach_line_edit() {
        use super::super::types::WaylandPlatform;
        use crate::platform::types::Platform;
        use crate::widget::input_widgets::lineedit::LineEdit;

        let wtype = std::env::var_os("RW_WTYPE").expect("RW_WTYPE must name the virtual keyboard");
        let backend = WaylandPlatform::new();
        backend.init();
        let committed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let commit_signal = committed.clone();
        let line_edit = LineEdit::new(crate::core::Rect::new(0, 0, 100, 24));
        line_edit.text_changed.connect(move |_| {
            commit_signal.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let field =
            crate::widget::runtime::register(Box::new(line_edit)).expect("register text widget");
        let preedits = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let observed = preedits.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(field, move |text, _| {
            observed.lock().expect("preedit observer").push(text.to_string());
        }));
        let ime = backend.ime_bridge().expect("Wayland IME bridge");
        ime.focus_in(field);
        let window = backend.create_window("LivePinyin", 0, 0, 200, 120);
        assert!(window > 0);
        assert!(backend.capabilities().ime, "text-input-v3 must be bound");
        backend.show_widget(window);
        let result = std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let result = (|| -> Result<(), String> {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    while !ime.is_active() && std::time::Instant::now() < deadline {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    if !ime.is_active() {
                        return Err("text-input did not enter the surface".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    let select = std::process::Command::new("fcitx5-remote")
                        .args(["-s", "pinyin"])
                        .output()
                        .map_err(|error| error.to_string())?;
                    if !select.status.success() {
                        return Err(format!("fcitx5-remote failed: {:?}", select));
                    }
                    let typed = std::process::Command::new(&wtype)
                        .args(["-d", "30", "ni"])
                        .output()
                        .map_err(|error| error.to_string())?;
                    if !typed.status.success() {
                        return Err(format!("wtype failed: {:?}", typed));
                    }
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    while !preedits.lock().expect("preedit observer").iter().any(|s| s == "ni")
                        && std::time::Instant::now() < deadline
                    {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    if !preedits.lock().expect("preedit observer").iter().any(|s| s == "ni") {
                        return Err("pinyin preedit 'ni' did not reach the widget".into());
                    }
                    let commit = std::process::Command::new(&wtype)
                        .args(["-k", "space"])
                        .output()
                        .map_err(|error| error.to_string())?;
                    if !commit.status.success() {
                        return Err(format!("wtype commit failed: {:?}", commit));
                    }
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    while !committed.load(std::sync::atomic::Ordering::SeqCst)
                        && std::time::Instant::now() < deadline
                    {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    if !committed.load(std::sync::atomic::Ordering::SeqCst) {
                        return Err("pinyin commit did not change the widget text".into());
                    }
                    Ok(())
                })();
                backend.quit();
                result
            });
            backend.run();
            worker.join().expect("input worker")
        });
        let text = crate::widget::runtime::with_widget(field, |value| {
            (value as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .text()
                .to_string()
        })
        .expect("mounted line edit");
        ime.focus_out(field);
        assert!(crate::widget::runtime::unregister(field));
        assert!(backend.destroy_widget(window));
        result.expect("pinyin interaction");
        assert_eq!(text, "你");
    }

    #[test]
    fn focus_and_candidate_requests_follow_text_input_enter() {
        use super::super::platform_impl::WaylandSessionState;
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use wayland_client::{Dispatch, Proxy};
        use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::Event;

        fn messages(
            server: &mut UnixStream,
            conn: &Connection,
            target: u32,
        ) -> Vec<(u16, Vec<u8>)> {
            conn.flush().expect("flush requests");
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 1024];
            loop {
                match server.read(&mut buffer) {
                    Ok(0) => panic!("protocol socket closed"),
                    Ok(count) => bytes.extend_from_slice(&buffer[..count]),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(error) => panic!("read requests: {error}"),
                }
            }
            let mut messages = Vec::new();
            let mut offset = 0;
            while offset < bytes.len() {
                assert!(bytes.len() - offset >= 8);
                let id = u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap());
                let header = u32::from_ne_bytes(bytes[offset + 4..offset + 8].try_into().unwrap());
                let size = (header >> 16) as usize;
                assert!(size >= 8 && offset + size <= bytes.len());
                if id == target {
                    messages.push((header as u16, bytes[offset + 8..offset + size].to_vec()));
                }
                offset += size;
            }
            messages
        }

        fn requests(server: &mut UnixStream, conn: &Connection, target: u32) -> Vec<u16> {
            messages(server, conn, target).into_iter().map(|(opcode, _)| opcode).collect()
        }

        let (client, mut server) = UnixStream::pair().expect("private protocol socket");
        server.set_nonblocking(true).expect("nonblocking server");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let text_input = manager.get_text_input(&seat, &qh, ());
        let surface =
            registry.bind::<wayland_client::protocol::wl_surface::WlSurface, _, _>(3, 1, &qh, ());
        let id = text_input.id().protocol_id();
        let ime = WaylandIme::new();
        ime.focus_in(42);
        ime.attach_channel(manager, text_input.clone(), conn.clone());
        let mut state =
            WaylandSessionState::new(super::super::clipboard::WaylandClipboard::new(), ime.clone());
        state.text_input = Some(text_input.clone());
        let mut set_active = |active| {
            let event = if active {
                Event::Enter { surface: surface.clone() }
            } else {
                Event::Leave { surface: surface.clone() }
            };
            <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
                &mut state,
                &text_input,
                event,
                &(),
                &conn,
                &qh,
            );
        };
        assert!(requests(&mut server, &conn, id).is_empty());

        set_active(true);
        if cfg!(alloc_frugal) {
            assert!(requests(&mut server, &conn, id).is_empty());
            assert!(!ime.is_active());
            ime.commit_text("rejected");
            ime.set_candidate_window_position(ImeCandidatePosition { x: 10, y: 20 });
            assert!(requests(&mut server, &conn, id).is_empty());
            return;
        }
        assert_eq!(requests(&mut server, &conn, id), [1, 5, 6, 7]);
        assert!(ime.is_active());
        ime.set_candidate_window_position(ImeCandidatePosition { x: 10, y: 20 });
        assert_eq!(requests(&mut server, &conn, id), [6, 7]);
        ime.focus_out(99);
        assert!(requests(&mut server, &conn, id).is_empty());
        assert!(ime.is_active());
        ime.focus_out(42);
        assert_eq!(requests(&mut server, &conn, id), [2, 7]);
        assert!(!ime.is_active());
        ime.focus_in(84);
        assert_eq!(requests(&mut server, &conn, id), [1, 5, 6, 7]);
        assert!(ime.is_active());
        set_active(false);
        ime.focus_in(85);
        assert!(requests(&mut server, &conn, id).is_empty());
        set_active(true);
        assert_eq!(requests(&mut server, &conn, id), [1, 5, 6, 7]);
        <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
            &mut state,
            &text_input,
            Event::Done { serial: 4 },
            &(),
            &conn,
            &qh,
        );
        ime.set_candidate_window_position(ImeCandidatePosition { x: 30, y: 40 });
        assert!(requests(&mut server, &conn, id).is_empty(), "stale done must defer state");
        <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
            &mut state,
            &text_input,
            Event::Done { serial: 5 },
            &(),
            &conn,
            &qh,
        );
        assert_eq!(requests(&mut server, &conn, id), [6, 7]);
        <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
            &mut state,
            &text_input,
            Event::Done { serial: 5 },
            &(),
            &conn,
            &qh,
        );
        ime.set_candidate_window_position(ImeCandidatePosition { x: 50, y: 60 });
        ime.focus_out(85);
        ime.focus_in(86);
        assert_eq!(requests(&mut server, &conn, id), [2, 7, 1, 7]);
        <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
            &mut state,
            &text_input,
            Event::Done { serial: 7 },
            &(),
            &conn,
            &qh,
        );
        assert!(requests(&mut server, &conn, id).is_empty());
        <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
            &mut state,
            &text_input,
            Event::Done { serial: 8 },
            &(),
            &conn,
            &qh,
        );
        let deferred = messages(&mut server, &conn, id);
        assert_eq!(deferred.iter().map(|(opcode, _)| *opcode).collect::<Vec<_>>(), [5, 6, 7]);
        let rectangle = &deferred[1].1;
        assert_eq!(rectangle.len(), 16);
        let coordinates: Vec<i32> =
            rectangle.as_chunks::<4>().0.iter().map(|bytes| i32::from_ne_bytes(*bytes)).collect();
        assert_eq!(coordinates, [50, 60, 1, 1]);

        #[cfg(not(alloc_frugal))]
        {
            let widget = crate::widget::runtime::register(Box::new(
                crate::widget::input_widgets::lineedit::LineEdit::new(crate::core::Rect::new(
                    0, 0, 10, 10,
                )),
            ))
            .expect("register text widget");
            let bridge = ime.clone();
            assert!(crate::widget::runtime::register_ime_preedit_callback(
                widget,
                move |text, _| {
                    if text == "ni" {
                        bridge.set_candidate_window_position(ImeCandidatePosition { x: 70, y: 80 });
                    }
                },
            ));
            ime.focus_in(widget);
            assert_eq!(requests(&mut server, &conn, id), [1, 5, 6, 7]);
            <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
                &mut state,
                &text_input,
                Event::Done { serial: 9 },
                &(),
                &conn,
                &qh,
            );
            ime.set_candidate_window_position(ImeCandidatePosition { x: 10, y: 20 });
            ime.queue_preedit("ni".into(), 2, 2);
            <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
                &mut state,
                &text_input,
                Event::Done { serial: 10 },
                &(),
                &conn,
                &qh,
            );
            let updated = messages(&mut server, &conn, id);
            assert_eq!(updated.iter().map(|(opcode, _)| *opcode).collect::<Vec<_>>(), [6, 7]);
            let coordinates: Vec<i32> = updated[0]
                .1
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| i32::from_ne_bytes(*bytes))
                .collect();
            assert_eq!(coordinates, [70, 80, 1, 1]);
            ime.focus_out(widget);
            assert!(crate::widget::runtime::unregister(widget));
        }
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn preedit_cursor_uses_protocol_utf8_byte_offsets() {
        use crate::event::{Event, EventHandler};
        use crate::widget::{BaseWidget, Widget, WidgetKind};
        use std::cell::RefCell;
        use std::rc::Rc;

        struct Recorder {
            base: BaseWidget,
            cursors: Rc<RefCell<Vec<Option<usize>>>>,
        }
        impl Widget for Recorder {
            fn base(&self) -> &BaseWidget {
                &self.base
            }
            fn base_mut(&mut self) -> &mut BaseWidget {
                &mut self.base
            }
        }
        impl EventHandler for Recorder {
            fn handle_event(&mut self, event: &Event) {
                if let Event::ImePreedit { cursor, .. } = event {
                    self.cursors.borrow_mut().push(*cursor);
                }
            }
        }

        let cursors = Rc::new(RefCell::new(Vec::new()));
        let id = crate::widget::runtime::register(Box::new(Recorder {
            base: BaseWidget::new(
                WidgetKind::LineEdit,
                crate::core::Rect::new(0, 0, 10, 10),
                "ime",
            ),
            cursors: cursors.clone(),
        }))
        .expect("mount input");
        let ime = WaylandIme::new();
        ime.focus_in(id);
        for offset in [0, 3, 6, 10, 11] {
            ime.preedit("你好🙂x", offset, offset);
        }
        ime.preedit("你好🙂x", 3, 6);
        ime.preedit("你好🙂x", 1, 3);
        ime.preedit("你好🙂x", 3, 12);
        ime.preedit("你好🙂x", -1, 3);
        ime.preedit("你好🙂x", -1, -1);
        assert_eq!(
            *cursors.borrow(),
            [Some(0), Some(3), Some(6), Some(10), Some(11), Some(3), None]
        );
        ime.focus_out(id);
        assert!(crate::widget::runtime::unregister(id));
    }

    #[test]
    fn an_unbound_bridge_reports_no_channel() {
        let ime = WaylandIme::new();
        assert!(!ime.available());
        assert!(!ime.is_active());
        ime.focus_in(42);
        assert_eq!(lock(&ime.inner).focused_widget, Some(42));
        assert!(!ime.available());
        assert!(!ime.is_active());
        ime.clear_channel();
        assert_eq!(lock(&ime.inner).focused_widget, Some(42));
        assert!(!ime.is_active());
        ime.focus_out(42);
        assert_eq!(lock(&ime.inner).focused_widget, None);
        assert!(!ime.available());
        assert!(!ime.is_active());
        ime.preedit("あ", 0, 0);
        ime.commit("あ");
    }
}
