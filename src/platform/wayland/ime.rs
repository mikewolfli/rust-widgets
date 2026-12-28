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
//! advertises it and answers `capabilities().ime == false` when it does not; a compositor without
//! it must not look like one with a working input method. The `unstable` feature of
//! `wayland-protocols` is what generates the bindings.

#![cfg(all(feature = "wayland-native", unix_desktop))]

use crate::compat::{lock, Arc, Mutex, String, ToString};
use crate::core::ObjectId;
use crate::platform::ime::{ImeBridge, ImeCandidatePosition, ImeComposition};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Proxy, QueueHandle};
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
}

struct Inner {
    channel: Option<Channel>,
    focused_widget: Option<ObjectId>,
    candidate: ImeCandidatePosition,
    pending: Pending,
    /// Set by `enter` and cleared by `leave`: the compositor is routing input to our surface.
    active: bool,
}

#[derive(Default)]
struct Pending {
    preedit: Option<(String, i32, i32)>,
    commit: Option<String>,
    unsupported_delete: Option<(u32, u32)>,
}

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
            })),
        }
    }

    /// Drops protocol objects from a session that is going away.
    pub(crate) fn clear_channel(&self) {
        let clear_widget = {
            let mut inner = lock(&self.inner);
            let clear_widget = if inner.active { inner.focused_widget } else { None };
            inner.channel = None;
            inner.active = false;
            inner.pending = Pending::default();
            clear_widget
        };
        Self::clear_preedit(clear_widget);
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
        });
        inner.active = false;
        inner.pending = Pending::default();
    }

    /// Whether a text-input channel exists on a connection without a detected error.
    pub(crate) fn available(&self) -> bool {
        lock(&self.inner)
            .channel
            .as_ref()
            .is_some_and(|channel| channel.conn.backend().last_error().is_none())
    }

    /// Records the compositor's `enter`/`leave` for a surface.
    pub(crate) fn set_active(&self, active: bool) {
        let clear_widget = {
            let mut inner = lock(&self.inner);
            let clear_widget = if inner.active && !active { inner.focused_widget } else { None };
            inner.active = active;
            if !active {
                inner.pending = Pending::default();
                if let Some(channel) = inner.channel.as_mut() {
                    channel.content_pending = false;
                    channel.candidate_pending = false;
                }
            }
            if active && inner.focused_widget.is_some() {
                inner.apply(true);
            }
            clear_widget
        };
        Self::clear_preedit(clear_widget);
    }

    fn clear_preedit(widget: Option<ObjectId>) {
        if let Some(widget) = widget {
            let composition =
                ImeComposition { text: String::new(), cursor_position: 0, selection_length: 0 };
            if !crate::platform::ime::deliver_composition_owned(widget, composition) {
                log::warn!("[wayland] failed to clear preedit for widget {widget}");
            }
        }
    }

    pub(crate) fn queue_preedit(&self, text: String, cursor_begin: i32, cursor_end: i32) {
        lock(&self.inner).pending.preedit = Some((text, cursor_begin, cursor_end));
    }

    pub(crate) fn queue_commit(&self, text: String) {
        lock(&self.inner).pending.commit = Some(text);
    }

    pub(crate) fn queue_delete_surrounding(&self, before: u32, after: u32) {
        if before != 0 || after != 0 {
            lock(&self.inner).pending.unsupported_delete = Some((before, after));
        }
    }

    pub(crate) fn done(&self, serial: u32) {
        let (widget, pending, channel_id) = {
            let mut inner = lock(&self.inner);
            let channel_id = inner.channel.as_mut().map(|channel| {
                channel.synchronized = serial == channel.commits;
                channel.text_input.id()
            });
            let pending = core::mem::take(&mut inner.pending);
            (if inner.active { inner.focused_widget } else { None }, pending, channel_id)
        };
        if let Some((before, after)) = pending.unsupported_delete {
            log::error!(
                "[wayland] rejected IME transaction: surrounding-text deletion is unsupported \
                 ({before} bytes before, {after} bytes after)"
            );
            Self::clear_preedit(widget);
        } else if let Some(widget) = widget {
            if let Some(text) = pending.commit {
                Self::clear_preedit(Some(widget));
                if !text.is_empty() && !crate::platform::ime::deliver_commit(widget, &text) {
                    log::warn!("[wayland] failed to commit text for widget {widget}");
                }
            } else if pending.preedit.is_none() {
                Self::clear_preedit(Some(widget));
            }
            if let Some((text, cursor_begin, cursor_end)) = pending.preedit {
                let still_focused = {
                    let inner = lock(&self.inner);
                    inner.active && inner.focused_widget == Some(widget)
                };
                if still_focused {
                    self.preedit_for(widget, &text, cursor_begin, cursor_end);
                }
            }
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
        self.preedit_for(widget, text, cursor_begin, cursor_end);
    }

    fn preedit_for(&self, widget: ObjectId, text: &str, cursor_begin: i32, cursor_end: i32) {
        let (cursor, end) = if cursor_begin == -1 && cursor_end == -1 {
            (text.len(), text.len())
        } else if cursor_begin >= 0
            && cursor_end >= 0
            && text.is_char_boundary(cursor_begin as usize)
            && text.is_char_boundary(cursor_end as usize)
        {
            (cursor_begin as usize, cursor_end as usize)
        } else {
            log::warn!(
                "[wayland] invalid text-input preedit byte offsets: {cursor_begin}, {cursor_end}"
            );
            return;
        };
        let composition = ImeComposition {
            text: text.to_string(),
            cursor_position: cursor,
            selection_length: end.saturating_sub(cursor),
        };
        let _ = crate::platform::ime::deliver_composition_owned(widget, composition);
    }

    /// A `commit_string` event arrived: deliver it to the focused widget.
    #[cfg(test)]
    pub(crate) fn commit(&self, text: &str) {
        let widget = lock(&self.inner).focused_widget;
        let Some(widget) = widget else { return };
        let _ = crate::platform::ime::deliver_commit(widget, text);
    }
}

impl Inner {
    /// Sends `enable`/`disable` plus the cursor rectangle, then flushes.
    fn apply(&mut self, enabled: bool) {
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
        if let Err(e) = channel.conn.flush() {
            log::warn!("[wayland] text-input flush failed: {e}");
        }
    }

    fn apply_candidate(&mut self) {
        let Some(channel) = self.channel.as_mut() else { return };
        if !channel.synchronized {
            channel.candidate_pending = true;
            return;
        }
        channel.candidate_pending = false;
        channel.text_input.set_cursor_rectangle(self.candidate.x, self.candidate.y, 1, 1);
        channel.text_input.commit();
        channel.commits = channel.commits.wrapping_add(1);
        if let Err(e) = channel.conn.flush() {
            log::warn!("[wayland] text-input cursor flush failed: {e}");
        }
    }

    fn flush_deferred(&mut self) {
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
        if let Err(e) = channel.conn.flush() {
            log::warn!("[wayland] deferred text-input state flush failed: {e}");
        }
    }
}

impl ImeBridge for WaylandIme {
    fn focus_in(&self, widget_id: ObjectId) {
        let mut inner = lock(&self.inner);
        if inner.focused_widget == Some(widget_id) {
            return;
        }
        inner.pending = Pending::default();
        inner.focused_widget = Some(widget_id);
        if inner.active {
            inner.apply(true);
        }
    }

    fn focus_out(&self, widget_id: ObjectId) {
        let mut inner = lock(&self.inner);
        if inner.focused_widget != Some(widget_id) {
            return;
        }
        inner.pending = Pending::default();
        inner.focused_widget = None;
        if inner.active {
            inner.apply(false);
        }
    }

    /// Delivers a host-supplied commit to the focused widget.
    ///
    /// `wp_text_input_v3` has no client-to-IME commit request, so this is the only honest meaning
    /// of the call: the text goes to the control, not to the compositor.
    fn commit_text(&self, text: &str) {
        let widget = lock(&self.inner).focused_widget;
        if let Some(widget) = widget {
            let _ = crate::platform::ime::deliver_commit(widget, text);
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
        if inner.active && inner.focused_widget.is_some() {
            inner.apply_candidate();
        }
    }

    fn is_active(&self) -> bool {
        let inner = lock(&self.inner);
        inner.active
            && inner.focused_widget.is_some()
            && inner
                .channel
                .as_ref()
                .is_some_and(|channel| channel.conn.backend().last_error().is_none())
    }
}

/// Creates the text-input object once the manager and seat are both known.
pub(crate) fn create_text_input(
    ime: &WaylandIme,
    manager: &ZwpTextInputManagerV3,
    seat: &WlSeat,
    qh: &QueueHandle<super::platform_impl::WaylandSessionState>,
    conn: &Connection,
) -> ZwpTextInputV3 {
    let text_input = manager.get_text_input(seat, qh, ());
    ime.attach_channel(manager.clone(), text_input.clone(), conn.clone());
    text_input
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(alloc_frugal))]
    #[test]
    fn unsupported_surrounding_delete_does_not_partially_commit_a_transaction() {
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
        for event in [
            Event::Enter { surface },
            Event::PreeditString { text: Some("old".into()), cursor_begin: 3, cursor_end: 3 },
            Event::Done { serial: 1 },
            Event::DeleteSurroundingText { before_length: 1, after_length: 0 },
            Event::CommitString { text: Some("X".into()) },
            Event::PreeditString { text: Some("partial".into()), cursor_begin: 7, cursor_end: 7 },
            Event::Done { serial: 1 },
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
        let text = crate::widget::runtime::with_widget(widget, |value| {
            (value as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .text()
                .to_string()
        })
        .expect("mounted text widget");
        assert_eq!(text, "abc", "unsupported deletion must not insert only the replacement");
        let composition = crate::widget::runtime::with_widget(widget, |value| {
            (value as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .composition()
                .map(str::to_string)
        })
        .expect("mounted text widget");
        assert_eq!(composition, None, "a rejected transaction must not apply its preedit");
        for event in [
            Event::DeleteSurroundingText { before_length: 0, after_length: 0 },
            Event::CommitString { text: Some("Y".into()) },
            Event::Done { serial: 1 },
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
        let text = crate::widget::runtime::with_widget(widget, |value| {
            (value as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .text()
                .to_string()
        })
        .expect("mounted text widget");
        assert_eq!(text, "abcY", "the following supported transaction must still commit");
        for event in [
            Event::DeleteSurroundingText { before_length: 0, after_length: 1 },
            Event::CommitString { text: Some("Z".into()) },
            Event::Done { serial: 1 },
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
        let text = crate::widget::runtime::with_widget(widget, |value| {
            (value as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .text()
                .to_string()
        })
        .expect("mounted text widget");
        assert_eq!(text, "abcY", "deletion after the caret must also reject the transaction");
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
        assert_eq!(&*preedits.borrow(), &["ni", "", "hao", "", "", "x", "", "x", ""]);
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
        let coordinates: Vec<i32> = rectangle
            .chunks_exact(4)
            .map(|bytes| i32::from_ne_bytes(bytes.try_into().expect("coordinate")))
            .collect();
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
                .chunks_exact(4)
                .map(|bytes| i32::from_ne_bytes(bytes.try_into().expect("coordinate")))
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
            cursors: Rc<RefCell<Vec<usize>>>,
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
        assert_eq!(*cursors.borrow(), [0, 3, 6, 10, 11, 3, 11]);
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
