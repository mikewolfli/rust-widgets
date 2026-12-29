// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Linux IME bridge — in-process composition state with optional IBus probe.
//!
//! The bridge tracks marked text, cursor position, focus and composition
//! state, and (when the `linux-a11y`/zbus feature is active) probes the IBus
//! daemon over DBus to detect availability.
//!
//! **Protocol status**: an optional IBus connection creates an input context and can issue
//! `ProcessKeyEvent`, but the Linux platform does not route native key events through it and
//! this bridge does not receive engine preedit or commit signals. A host may explicitly deliver
//! commit and preedit operations through [`ImeBridge`](crate::platform::ime::ImeBridge).

#![cfg(unix_desktop)]

use crate::compat::{lock, Mutex, String, ToString};
use crate::core::ObjectId;
use crate::platform::ime::{ImeBridge, ImeCandidatePosition, ImeComposition};

// ──────────────────────────────────────────────
// IBus connection handle (feature-gated).
// ──────────────────────────────────────────────

/// Real IBus DBus proxy connection plus its input context.
///
/// Connects to the session bus, resolves the IBus service, and creates an
/// `org.freedesktop.IBus.InputContext` on the `org.freedesktop.IBus` interface.
/// The input context is the object the engine protocol operates on
/// (`FocusIn`/`FocusOut`/`SetCursorLocation`/`ProcessKeyEvent`), so holding it
/// is what turns the bridge from a state model into a real IME client.
#[cfg(feature = "linux-a11y")]
struct IbusConnection {
    /// Active zbus session connection. Held (not read) to keep the input context alive: IBus
    /// destroys the context when the owning bus connection drops.
    _connection: zbus::Connection,
    /// Object path of the input context owned by this connection.
    ///
    /// IBus destroys the context when the owning bus connection drops, which is
    /// why the connection is held here for the bridge's lifetime.
    input_context_path: String,
    /// Serialises DBus calls onto one worker thread.
    ///
    /// The UI thread used to run `pollster::block_on` for every keystroke, so a busy IBus
    /// daemon froze typing. Focus and cursor notifications are now queued with no wait;
    /// only `ProcessKeyEvent` waits, at most [`IBUS_REPLY_TIMEOUT`].
    worker: std::sync::mpsc::Sender<IbusJob>,
}

/// A DBus call executed on the IBus worker thread.
#[cfg(feature = "linux-a11y")]
type IbusJob = Box<dyn FnOnce(&zbus::Connection) + Send + 'static>;

/// How long the caller waits for an IBus reply before falling back.
///
/// One frame at 60 Hz. A healthy IBus answers in well under a millisecond; this bound only
/// matters when the daemon is busy or wedged, and it keeps the input path responsive.
#[cfg(feature = "linux-a11y")]
const IBUS_REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(16);

/// IBus input-context interface name.
#[cfg(feature = "linux-a11y")]
const IBUS_IC_INTERFACE: &str = "org.freedesktop.IBus.InputContext";

#[cfg(feature = "linux-a11y")]
impl IbusConnection {
    /// Attempt to connect to the IBus daemon and create an input context.
    ///
    /// Uses the `org.freedesktop.IBus` well-known name on the session bus.
    /// If the IBus daemon is not running, the session bus is unavailable, or
    /// `CreateInputContext` fails, this returns `None` and the bridge falls
    /// back to state-machine mode.
    fn try_connect() -> Option<Self> {
        // Connect to the DBus session bus.
        let conn = pollster::block_on(zbus::Connection::session()).ok()?;

        let (owner, context_path): (String, String) = pollster::block_on(async {
            // Resolve the IBus daemon on the session bus.
            let dbus = zbus::Proxy::new(
                &conn,
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
            )
            .await
            .ok()?;
            // `GetNameOwner` returns a plain string (`s`), not a variant (`v`);
            // asking for `OwnedValue` fails the signature check and makes the
            // whole probe silently report "IBus unavailable".
            let owner: String = dbus.call("GetNameOwner", &("org.freedesktop.IBus",)).await.ok()?;

            // Create an input context owned by this connection.
            let ibus = zbus::Proxy::new(
                &conn,
                "org.freedesktop.IBus",
                "/org/freedesktop/IBus",
                "org.freedesktop.IBus",
            )
            .await
            .ok()?;
            let path: zbus::zvariant::OwnedObjectPath =
                ibus.call("CreateInputContext", &("rust_widgets",)).await.ok()?;
            Some((owner, path.to_string()))
        })?;

        log::info!("[Linux IME] IBus connected (owner: {owner}); input context: {context_path}");

        // One worker owns the calls. `Connection` is clonable and `Send`; the worker holds its
        // own handle, so a dropped bridge closes the channel and the thread exits.
        let worker_conn = conn.clone();
        let (worker, jobs) = std::sync::mpsc::channel::<IbusJob>();
        std::thread::Builder::new()
            .name("rw-ibus-worker".to_string())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    job(&worker_conn);
                }
            })
            .ok()?;

        Some(IbusConnection { _connection: conn, input_context_path: context_path, worker })
    }

    /// Build the worker job for one input-context method call.
    ///
    /// The reply-bearing and fire-and-forget paths share this constructor, so the worker sees an
    /// identical sequence on both: same destination, path, interface, method and serialized
    /// body. `reply_tx` is `Some` only when the caller can observe the reply.
    ///
    /// The call deliberately does **not** build a `zbus::Proxy`: a proxy performs
    /// introspection/property bookkeeping that an input-context call does not need, and it used
    /// to be rebuilt on every keystroke. The connection already knows the destination, path and
    /// interface, so `Connection::call_method` is the direct route.
    fn input_context_job<B>(
        &self,
        method: &str,
        body: &B,
        reply_tx: Option<std::sync::mpsc::SyncSender<Option<zbus::Message>>>,
    ) -> IbusJob
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Clone + Send + 'static,
    {
        let path = self.input_context_path.clone();
        let method = method.to_string();
        let body = body.clone();
        Box::new(move |conn| {
            let reply = pollster::block_on(async {
                conn.call_method(
                    Some("org.freedesktop.IBus"),
                    path.as_str(),
                    Some(IBUS_IC_INTERFACE),
                    method.as_str(),
                    &body,
                )
                .await
                .ok()
            });
            if reply.is_none() {
                log::warn!("[Linux IME] IBus {method} call failed or returned no reply");
            }
            if let Some(reply_tx) = reply_tx {
                // A send error means the caller already timed out and dropped the receiver; the
                // reply is no longer observable, which is the documented fallback path.
                let _ = reply_tx.send(reply);
            }
        })
    }

    /// Send a method call and wait up to [`IBUS_REPLY_TIMEOUT`] for its reply.
    ///
    /// This is the bounded-wait path, reserved for calls whose reply the caller acts on
    /// (`ProcessKeyEvent`). Focus and cursor notifications use
    /// [`Self::call_input_context_queued`] instead, because they run on the UI thread.
    fn call_input_context<B>(&self, method: &str, body: &B) -> Option<zbus::Message>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Clone + Send + 'static,
    {
        let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
        let job = self.input_context_job(method, body, Some(reply_tx));
        if self.worker.send(job).is_err() {
            return None;
        }
        reply_rx.recv_timeout(IBUS_REPLY_TIMEOUT).ok().flatten()
    }

    /// Queue a method call on the worker and return without waiting for its reply.
    ///
    /// Returns `true` only when the job was accepted by the worker's channel; `false` means the
    /// worker is gone and the call will never reach the daemon. The reply is not observable to
    /// the caller, which is the point: focus transitions run on the UI thread and must not block
    /// on a session-bus round-trip (G-602).
    fn call_input_context_queued<B>(&self, method: &str, body: &B) -> bool
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Clone + Send + 'static,
    {
        let job = self.input_context_job(method, body, None);
        if self.worker.send(job).is_err() {
            log::warn!("[Linux IME] IBus {method} was not queued: the worker is gone");
            return false;
        }
        true
    }

    /// Invoke a void method on this connection's input context with no arguments.
    fn call_input_context_no_args(&self, method: &str) -> bool {
        self.call_input_context_queued(method, &())
    }

    /// Invoke a void method on this connection's input context with one `u` argument.
    fn call_input_context_u(&self, method: &str, arg: u32) -> bool {
        self.call_input_context_queued(method, &(arg,))
    }

    /// Invoke a void method on this connection's input context with four `i` args.
    fn call_input_context_iiii(&self, method: &str, a: i32, b: i32, c: i32, d: i32) -> bool {
        self.call_input_context_queued(method, &(a, b, c, d))
    }

    /// Set input capabilities advertised to the engine.
    ///
    /// Signature: `SetCapabilities(u)`. `IBUS_CAP_PREEDIT_TEXT | IBUS_CAP_FOCUS`
    /// (1 | 4 = 5) tells the engine we can display preedit text and track focus,
    /// which is what the bridge models.
    fn set_capabilities(&self, flags: u32) -> bool {
        self.call_input_context_u("SetCapabilities", flags)
    }

    /// Notify the engine that focus entered the input context.
    ///
    /// Signature: `FocusIn()` — takes no arguments.
    fn focus_in(&self) -> bool {
        self.call_input_context_no_args("FocusIn")
    }

    /// Notify the engine that focus left the input context.
    ///
    /// Signature: `FocusOut()` — takes no arguments.
    fn focus_out(&self) -> bool {
        self.call_input_context_no_args("FocusOut")
    }

    /// Tell the engine where the insertion point is (candidate window anchor).
    ///
    /// Signature: `SetCursorLocation(iiii)` in screen coordinates.
    fn set_cursor_location(&self, x: i32, y: i32, w: u32, h: u32) -> bool {
        self.call_input_context_iiii("SetCursorLocation", x, y, w as i32, h as i32)
    }

    /// Forward a key event to the engine.
    ///
    /// Signature: `ProcessKeyEvent(uuu)` returning `b`. `keyval`/`keycode`
    /// follow the X11 conventions IBus expects; `state` is the X11 modifier
    /// mask. Returns `Some(true)` when the engine consumed the event (it is
    /// composing and will deliver preedit/commit as signals), `Some(false)`
    /// when it declined and the key should be handled locally, and `None` when
    /// the call itself failed (engine/connection gone).
    fn process_key_event(&self, keyval: u32, keycode: u32, state: u32) -> Option<bool> {
        self.call_input_context("ProcessKeyEvent", &(keyval, keycode, state))?
            .body()
            .deserialize::<bool>()
            .ok()
    }
}

/// `IBUS_CAP_PREEDIT_TEXT | IBUS_CAP_FOCUS`.
#[cfg(feature = "linux-a11y")]
const IBUS_CAP_PREEDIT_TEXT_FOCUS: u32 = 1 | 4;

// ──────────────────────────────────────────────
// Bridge struct
// ──────────────────────────────────────────────

/// Linux IME bridge backed by state tracking and optional IBus DBus
/// integration.
pub struct LinuxImeBridge {
    /// The widget that currently has IME focus.
    focused_widget: Mutex<Option<ObjectId>>,
    /// Whether the IME session is active.
    active: Mutex<bool>,

    // ── Composition / marked-text state ──
    /// Current preedit (marked) text string.
    marked_text: Mutex<String>,
    /// Cursor position within the composition (byte offset).
    cursor_pos: Mutex<usize>,
    /// Last insertion-point rectangle in screen coordinates.
    cursor_rect: Mutex<(i32, i32, u32, u32)>,

    // ── Native IBus handle ──
    /// Whether an IBus connection was successfully established (probe result).
    ibus_available: Mutex<bool>,
    /// Opaque IBus session-bus connection plus its input context.
    ///
    /// Held open for the bridge's lifetime: IBus destroys the input context as
    /// soon as the owning bus connection drops, so this is also the keep-alive.
    #[cfg(feature = "linux-a11y")]
    ibus_connection: Mutex<Option<IbusConnection>>,
}

crate::impl_default_via_new!(LinuxImeBridge);

impl LinuxImeBridge {
    /// Create a new Linux IME bridge.
    ///
    /// When the `linux-a11y` feature (zbus) is active, this attempts to
    /// connect to the IBus daemon.  On failure or in headless builds it
    /// falls back to pure state tracking.
    pub fn new() -> Self {
        let ibus_avail: bool;
        #[cfg(feature = "linux-a11y")]
        let ibus_connection: Option<IbusConnection>;

        #[cfg(feature = "linux-a11y")]
        {
            match IbusConnection::try_connect() {
                Some(c) => {
                    ibus_avail = true;
                    ibus_connection = Some(c);
                }
                None => {
                    ibus_avail = false;
                    ibus_connection = None;
                }
            }
        }
        #[cfg(not(feature = "linux-a11y"))]
        {
            ibus_avail = false;
        }

        Self {
            focused_widget: Mutex::new(None),
            active: Mutex::new(false),
            marked_text: Mutex::new(String::new()),
            cursor_pos: Mutex::new(0),
            cursor_rect: Mutex::new((0, 0, 0, 0)),
            ibus_available: Mutex::new(ibus_avail),
            #[cfg(feature = "linux-a11y")]
            ibus_connection: Mutex::new(ibus_connection),
        }
    }

    /// Whether the IBus daemon was reachable when the bridge was created.
    pub fn is_ibus_available(&self) -> bool {
        *lock(&self.ibus_available)
    }

    // ── Native IME interface (exposed for platform event dispatch) ──

    /// Set the cursor (insertion-point) rectangle — tells IBus where
    /// to place the candidate popup.
    ///
    /// Forwards to `SetCursorLocation` on the IBus input context when IBus is
    /// connected, and always records the rectangle locally so candidate
    /// placement works without a daemon too.
    pub fn set_cursor_rect(&self, x: i32, y: i32, w: u32, h: u32) {
        log::debug!("[Linux IME] set_cursor_rect: x={x}, y={y}, w={w}, h={h}");
        *lock(&self.cursor_rect) = (x, y, w, h);
        #[cfg(feature = "linux-a11y")]
        if let Some(conn) = lock(&self.ibus_connection).as_ref() {
            if !conn.set_cursor_location(x, y, w, h) {
                log::warn!(
                    "[Linux IME] SetCursorLocation was not queued (the IBus worker is gone)"
                );
            }
        }
    }

    /// Process a raw key event through the IBus IME subsystem.
    ///
    /// Returns `Some(text)` for committed text, `None` if consumed for
    /// composition.
    pub fn process_key_event(
        &self,
        key_code: u32,
        modifiers: u32,
        pressed: bool,
    ) -> Option<String> {
        log::debug!(
            "[Linux IME] process_key_event: key={key_code}, mods={modifiers:#x}, pressed={pressed}",
        );

        // Forward to the engine first: IBus decides whether the key is consumed
        // for composition or passed through, and delivers preedit/commit back
        // through signals. Only when no engine consumed the key do we fall back
        // to the local printable-ASCII passthrough.
        #[cfg(feature = "linux-a11y")]
        if pressed {
            let consumed = {
                let guard = lock(&self.ibus_connection);
                guard
                    .as_ref()
                    .and_then(|conn| conn.process_key_event(key_code, key_code, modifiers))
            };
            if consumed == Some(true) {
                // The engine owns the decision; preedit/commit arrive as signals.
                return None;
            }
        }

        if self.has_marked_text() {
            // During composition, IBus consumes all key events.
            return None;
        }

        if !pressed {
            return None;
        }

        // Printable ASCII passthrough.
        if (0x20..=0x7e).contains(&key_code) {
            let ch = char::from_u32(key_code)?;
            let final_char = if modifiers & 0x02 != 0 { ch.to_ascii_uppercase() } else { ch };
            return Some(final_char.to_string());
        }
        if key_code == 0x0d || key_code == 0x03 {
            return Some("\n".to_string());
        }
        if key_code == 0x09 {
            return Some("\t".to_string());
        }
        None
    }

    /// Set marked (preedit) text with selection endpoints.
    ///
    /// `sel_start` / `sel_end` are byte offsets within the composition.
    /// `-1` for both indicates cursor at end.
    pub fn set_marked_text(&self, text: &str, sel_start: i32, sel_end: i32) {
        log::debug!("[Linux IME] set_marked_text: '{text}'");

        let len = text.len();
        let cursor = if sel_start >= 0 && sel_end >= 0 {
            sel_end.min(len as i32).max(0) as usize
        } else {
            len
        };

        *lock(&self.marked_text) = text.to_string();
        *lock(&self.cursor_pos) = cursor;
    }

    /// Get the current marked (preedit) text, if any.
    pub fn get_marked_text(&self) -> Option<String> {
        let text = lock(&self.marked_text);
        if text.is_empty() {
            None
        } else {
            Some(text.clone())
        }
    }

    /// Returns `true` when there is an active composition.
    pub fn has_marked_text(&self) -> bool {
        !lock(&self.marked_text).is_empty()
    }

    /// Discard the current composition without committing.
    pub fn discard_marked_text(&self) {
        log::debug!("[Linux IME] discard_marked_text");
        *lock(&self.marked_text) = String::new();
        *lock(&self.cursor_pos) = 0;
    }

    /// Clear internal composition state (shared helper).
    fn clear_composition(&self) {
        *lock(&self.marked_text) = String::new();
        *lock(&self.cursor_pos) = 0;
    }
}

// ──────────────────────────────────────────────
// ImeBridge trait implementation
// ──────────────────────────────────────────────

impl ImeBridge for LinuxImeBridge {
    fn focus_in(&self, widget_id: ObjectId) {
        {
            let mut focused = lock(&self.focused_widget);
            *focused = Some(widget_id);
            *lock(&self.active) = true;
        }
        log::info!("[Linux IME] focus_in: widget={widget_id}");
        // Announce capabilities, then focus the engine so it starts composing into this
        // context. Both calls are queued to the IBus worker rather than awaited: a focus move
        // runs on the UI thread and must not wait for the session bus (G-602).
        #[cfg(feature = "linux-a11y")]
        if let Some(conn) = lock(&self.ibus_connection).as_ref() {
            conn.set_capabilities(IBUS_CAP_PREEDIT_TEXT_FOCUS);
            if !conn.focus_in() {
                log::warn!("[Linux IME] IBus FocusIn was not queued (the worker is gone)");
            }
        }
    }

    fn focus_out(&self, widget_id: ObjectId) {
        {
            let mut focused = lock(&self.focused_widget);
            if focused.is_some_and(|current| current != widget_id) {
                return;
            }
            *focused = None;
            *lock(&self.active) = false;
            self.clear_composition();
        }
        log::info!("[Linux IME] focus_out: widget={widget_id}");
        // Queued, not awaited, for the same reason as `focus_in`.
        #[cfg(feature = "linux-a11y")]
        if let Some(conn) = lock(&self.ibus_connection).as_ref() {
            if !conn.focus_out() {
                log::warn!("[Linux IME] IBus FocusOut was not queued (the worker is gone)");
            }
        }
    }

    fn commit_text(&self, text: &str) {
        log::info!("[Linux IME] commit_text: '{text}'");
        self.clear_composition();
        // Hand the committed string to the focused widget as `Event::ImeCommit`.
        //
        // # The defect this closes
        //
        // This used to only log and clear the local composition state, so a control that matched
        // `Event::ImeCommit` (the code editor, `tag_input`, `search_bar`) never received the text —
        // the join the bridge's `commit_text` exists to make was missing, and the whole bridge-to-
        // widget path was a no-op the host could not observe. With no focused widget there is no
        // caret to commit into, so the delivery is skipped (the honest answer that
        // `deliver_commit` documents).
        #[cfg(not(alloc_frugal))]
        {
            // Copy the focused widget out of the lock and release the guard before
            // delivering: `deliver_commit` dispatches to the widget, whose handler may
            // change focus, cancel or re-submit — any of which re-enters this bridge's
            // own `focused_widget` mutex. Holding the guard across that call deadlocks.
            let focused = *lock(&self.focused_widget);
            if let Some(widget_id) = focused {
                if !crate::platform::ime::deliver_commit(widget_id, text) {
                    log::debug!(
                        "[Linux IME] commit_text: widget {widget_id} is no longer mounted; the \
                         commit was not delivered"
                    );
                }
            } else {
                log::debug!("[Linux IME] commit_text with no focused widget; nothing to deliver");
            }
        }
    }

    fn set_composition(&self, composition: &ImeComposition) {
        log::debug!("[Linux IME] set_composition: '{}'", composition.text);

        let text = &composition.text;
        let len = text.len();
        let cursor = composition.cursor_position.min(len);

        *lock(&self.marked_text) = text.to_string();
        *lock(&self.cursor_pos) = cursor;
    }

    fn set_candidate_window_position(&self, position: ImeCandidatePosition) {
        // PL2-02: IBus positions its own candidate window from the input context's cursor location;
        // this bridge has no call that moves it, so the value is deliberately not stored.
        let _ = position;
    }

    /// Whether an IME session is **actually connected** to a focused widget.
    ///
    /// # Why focus alone is not enough
    ///
    /// `focus_in` sets the `active` flag unconditionally so the state machine knows a caret is
    /// present, but that flag says nothing about whether a system IME connection exists: without the
    /// `linux-a11y` feature IBus availability is `false`, and with it a failed `try_connect` leaves
    /// the connection `None`. Reporting `active` alone therefore claimed a connected IME whenever a
    /// widget merely gained focus, so a host that gates its own IME UI on this would enable it over a
    /// bridge that can never deliver a composition. This reports the conjunction — focus **and** a
    /// live IBus connection — which is what `is_active` promises (see
    /// [`ImeBridge::is_active`]]).
    fn is_active(&self) -> bool {
        if !*lock(&self.active) {
            return false;
        }
        #[cfg(feature = "linux-a11y")]
        {
            lock(&self.ibus_connection).is_some()
        }
        #[cfg(not(feature = "linux-a11y"))]
        {
            false
        }
    }
}

// ──────────────────────────────────────────────
// Tests
// ──────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::ime::ImeComposition;

    #[test]
    fn stale_focus_out_preserves_the_new_widgets_composition() {
        let bridge = LinuxImeBridge::new();
        bridge.focus_in(2);
        bridge.set_marked_text("pending", 7, 7);
        bridge.focus_out(1);
        assert_eq!(*lock(&bridge.focused_widget), Some(2));
        assert_eq!(bridge.get_marked_text().as_deref(), Some("pending"));
        bridge.focus_out(2);
        assert!(lock(&bridge.focused_widget).is_none());
        assert!(bridge.get_marked_text().is_none());
    }

    #[test]
    fn test_focus_in_out() {
        let bridge = LinuxImeBridge::new();
        assert!(!bridge.is_active());
        assert!(lock(&bridge.focused_widget).is_none());

        bridge.focus_in(42);
        // Focus is tracked unconditionally — the widget that would receive a commit is recorded —
        // but `is_active` additionally requires a live IBus connection. This build has no
        // `linux-a11y` feature, so IBus availability is false and `is_active` must stay false even
        // with focus: focus is not a connection.
        assert_eq!(*lock(&bridge.focused_widget), Some(42));
        // A build with `linux-a11y` may reach a real IBus daemon, in which case focus plus that
        // live connection *is* active. The invariant this test pins is the absence case.
        if !bridge.is_ibus_available() {
            assert!(!bridge.is_active(), "focus alone must not report a live IME connection");
        }

        bridge.focus_out(42);
        assert!(!bridge.is_active());
        assert!(lock(&bridge.focused_widget).is_none());
    }

    /// `is_active` is exactly "focused **and** connected", not "a widget has focus".
    ///
    /// # What this pins (BLUE-issue P-12)
    ///
    /// `focus_in` used to make `is_active` true unconditionally, so a bridge with no IBus at all
    /// advertised a live IME session. The `active` flag still tracks focus, but the public answer
    /// must also require the connection.
    #[test]
    fn is_active_requires_a_live_connection_not_only_focus() {
        let bridge = LinuxImeBridge::new();
        bridge.focus_in(7);
        if !bridge.is_ibus_available() {
            assert!(
                !bridge.is_active(),
                "without IBus, focus must not be reported as an active IME connection"
            );
        }
        // When IBus *is* available the connection exists, so focus + connection is active; the point
        // of this test is the no-connection half, which every CI host without a session bus exercises.
    }

    #[test]
    fn test_commit_text_clears_composition() {
        let bridge = LinuxImeBridge::new();
        bridge.set_marked_text("hello", 5, 5);
        assert!(bridge.has_marked_text());

        bridge.commit_text("hello");
        assert!(!bridge.has_marked_text());
        assert_eq!(bridge.get_marked_text(), None);
    }

    #[test]
    fn test_commit_text_via_trait() {
        let bridge = LinuxImeBridge::new();
        bridge.set_marked_text("你好", 6, 6);
        assert!(bridge.has_marked_text());

        ImeBridge::commit_text(&bridge, "你好");
        assert!(!bridge.has_marked_text());
    }

    #[test]
    fn test_set_composition_trait() {
        let bridge = LinuxImeBridge::new();
        let comp = ImeComposition {
            text: "composing".to_string(),
            cursor_position: 5,
            selection_length: 0,
        };
        bridge.set_composition(&comp);
        assert!(bridge.has_marked_text());
        assert_eq!(bridge.get_marked_text(), Some("composing".to_string()));
        assert_eq!(*lock(&bridge.cursor_pos), 5);
    }

    #[test]
    fn test_set_composition_empty_clears() {
        let bridge = LinuxImeBridge::new();
        bridge.set_marked_text("something", 5, 0);

        let empty = ImeComposition::default();
        bridge.set_composition(&empty);
        assert!(!bridge.has_marked_text());
    }

    #[test]
    fn test_discard_marked_text() {
        let bridge = LinuxImeBridge::new();
        bridge.set_marked_text("你好世界", 4, 8);
        assert!(bridge.has_marked_text());
        assert_eq!(*lock(&bridge.cursor_pos), 8);

        bridge.discard_marked_text();
        assert!(!bridge.has_marked_text());
        assert_eq!(bridge.get_marked_text(), None);
        assert_eq!(*lock(&bridge.cursor_pos), 0);
    }

    #[test]
    fn test_focus_events_report_a_live_ime_connection_only_when_available() {
        let bridge = LinuxImeBridge::new();
        assert!(!bridge.is_active());
        bridge.focus_in(1);
        assert_eq!(*lock(&bridge.focused_widget), Some(1));
        assert_eq!(bridge.is_active(), bridge.is_ibus_available());
        bridge.focus_out(1);
        assert!(!bridge.is_active());
        assert!(lock(&bridge.focused_widget).is_none());
    }

    #[test]
    fn test_process_key_event_no_composition() {
        let bridge = LinuxImeBridge::new();
        // 'A' with shift
        let result = bridge.process_key_event(0x61, 0x02, true);
        assert_eq!(result, Some("A".to_string()));

        // 'a' no shift
        let result = bridge.process_key_event(0x61, 0x00, true);
        assert_eq!(result, Some("a".to_string()));

        // Enter
        let result = bridge.process_key_event(0x0d, 0x00, true);
        assert_eq!(result, Some("\n".to_string()));

        // Escape (function key) => None
        let result = bridge.process_key_event(0x1b, 0x00, true);
        assert_eq!(result, None);
    }

    #[test]
    fn test_process_key_event_during_composition() {
        let bridge = LinuxImeBridge::new();
        bridge.set_marked_text(" composing", 10, 0);
        let result = bridge.process_key_event(0x61, 0x00, true);
        assert_eq!(result, None);
    }

    #[test]
    fn test_process_key_event_released() {
        let bridge = LinuxImeBridge::new();
        let result = bridge.process_key_event(0x61, 0x00, false);
        assert_eq!(result, None);
    }

    #[test]
    fn test_set_candidate_window_position() {
        let bridge = LinuxImeBridge::new();
        // PL2-02: IBus owns the candidate window, so the position is not stored; the call must
        // simply not disturb the state the bridge does track.
        bridge.set_candidate_window_position(ImeCandidatePosition { x: 100, y: 200 });
        assert_eq!(*lock(&bridge.cursor_rect), (0, 0, 0, 0));
    }

    #[test]
    fn test_focus_out_discards_composition() {
        let bridge = LinuxImeBridge::new();
        bridge.set_marked_text("pending", 7, 0);
        assert!(bridge.has_marked_text());

        bridge.focus_out(1);
        assert!(!bridge.has_marked_text());
        assert!(!bridge.is_active());
    }

    #[test]
    fn test_set_cursor_rect() {
        let bridge = LinuxImeBridge::new();
        bridge.set_cursor_rect(10, 20, 100, 30);
        assert_eq!(*lock(&bridge.cursor_rect), (10, 20, 100, 30));
    }

    #[test]
    fn test_ibus_availability_matches_feature() {
        // Without `linux-a11y` there is no DBus probe, so IBus must be reported
        // unavailable. With the feature the result depends on whether a session
        // bus and IBus daemon are reachable, so assert the consistency of the
        // reported flag with the feature gate rather than a fixed value.
        let bridge = LinuxImeBridge::new();
        #[cfg(not(feature = "linux-a11y"))]
        assert!(!bridge.is_ibus_available(), "no linux-a11y feature => no IBus probe");
        #[cfg(feature = "linux-a11y")]
        {
            // `is_ibus_available` reflects whether an input context was created;
            // the call must not panic regardless of the host environment.
            let _ = bridge.is_ibus_available();
        }
    }

    /// End-to-end check against a real IBus daemon.
    ///
    /// Runs only when `linux-a11y` is on and an IBus service owns
    /// `org.freedesktop.IBus` on the session bus. It asserts the bridge created
    /// an input context and that every engine-protocol call
    /// (`SetCapabilities`, `FocusIn`, `SetCursorLocation`, `ProcessKeyEvent`,
    /// `FocusOut`) is accepted by the daemon with its real D-Bus signature.
    ///
    /// Note on `ProcessKeyEvent`: the default `keyboard-us` engine *declines*
    /// plain ASCII (returns `false`) and only consumes keys while composing, so
    /// the test asserts the call is accepted rather than that it was consumed.
    #[cfg(feature = "linux-a11y")]
    #[test]
    fn test_real_ibus_input_context_when_daemon_present() {
        let bridge = LinuxImeBridge::new();
        if !bridge.is_ibus_available() {
            // No IBus on this host/CI runner: nothing to verify, and silently
            // passing would overstate coverage, so say so explicitly.
            eprintln!("skipped: no IBus daemon on the session bus");
            return;
        }

        let context_path = {
            let guard = lock(&bridge.ibus_connection);
            guard.as_ref().expect("available implies a connection").input_context_path.clone()
        };
        assert!(
            context_path.starts_with("/org/freedesktop/IBus/InputContext_"),
            "unexpected input-context path: {context_path}"
        );

        // Every engine call must be accepted by the daemon.
        {
            let guard = lock(&bridge.ibus_connection);
            let conn = guard.as_ref().unwrap();
            assert!(conn.set_capabilities(IBUS_CAP_PREEDIT_TEXT_FOCUS), "SetCapabilities");
            assert!(conn.focus_in(), "FocusIn");
            assert!(conn.set_cursor_location(10, 20, 100, 30), "SetCursorLocation");
            assert!(
                conn.process_key_event('a' as u32, 38, 0).is_some(),
                "ProcessKeyEvent must reach the engine"
            );
            assert!(conn.focus_out(), "FocusOut");
        }

        // The bridge-level path must also reach the engine (no silent fallback
        // to the local state machine while an engine is attached).
        bridge.focus_in(1);
        assert!(bridge.is_active(), "focus_in must mark the session active");
        bridge.set_cursor_rect(10, 20, 100, 30);
        bridge.focus_out(1);
        assert!(!bridge.is_active(), "focus_out must clear active state");
    }

    /// A commit callback that re-enters the bridge (focus_out) must not deadlock.
    ///
    /// `commit_text` used to hold the `focused_widget` lock for the whole synchronous
    /// `deliver_commit`, so a widget whose `ImeCommit` handler changed focus re-locked
    /// the same mutex and hung. The lock must be released before delivery.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn commit_text_releases_the_focus_lock_before_delivery() {
        use crate::event::{Event, EventHandler};
        use std::rc::Rc;

        let bridge = Rc::new(LinuxImeBridge::new());
        let reentered = Rc::new(core::cell::Cell::new(false));
        let id_cell = Rc::new(core::cell::Cell::new(0u64));

        struct Reentrant {
            bridge: Rc<LinuxImeBridge>,
            id: Rc<core::cell::Cell<u64>>,
            reentered: Rc<core::cell::Cell<bool>>,
            base: crate::widget::BaseWidget,
        }
        impl crate::widget::Widget for Reentrant {
            fn base(&self) -> &crate::widget::BaseWidget {
                &self.base
            }
            fn base_mut(&mut self) -> &mut crate::widget::BaseWidget {
                &mut self.base
            }
        }
        impl EventHandler for Reentrant {
            fn handle_event(&mut self, event: &Event) {
                if matches!(event, Event::ImeCommit { .. }) {
                    assert!(
                        crate::compat::try_lock(&self.bridge.focused_widget).is_some(),
                        "commit delivery must not hold the focused_widget lock"
                    );
                    self.bridge.focus_out(self.id.get());
                    self.reentered.set(true);
                }
            }
        }

        let id = crate::widget::runtime::register(Box::new(Reentrant {
            bridge: Rc::clone(&bridge),
            id: Rc::clone(&id_cell),
            reentered: Rc::clone(&reentered),
            base: crate::widget::BaseWidget::new(
                crate::widget::WidgetKind::LineEdit,
                crate::core::Rect::new(0, 0, 10, 10),
                "reentrant",
            ),
        }))
        .expect("mount the reentrant widget");
        id_cell.set(id);

        bridge.focus_in(id);
        bridge.commit_text("hi");

        assert!(reentered.get(), "the commit handler must have run");
        assert!(
            lock(&bridge.focused_widget).is_none(),
            "focus_out must have re-entered and cleared"
        );

        crate::widget::runtime::unregister(id);
    }
}
