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

#[cfg(feature = "linux-a11y")]
use crate::compat::Box;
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
    /// Currently usable context, published only after state restoration.
    route: std::sync::Arc<Mutex<Option<IbusRoute>>>,
    /// Read by [`LinuxImeBridge::has_ibus_bridge`]; the mini GTK host routes IME through its own
    /// delivery handler, so that reader is not compiled there and the flag is only written.
    #[cfg_attr(all(unix_desktop, feature = "gtk-native", alloc_frugal), allow(dead_code))]
    exposed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Serialises DBus calls onto one worker thread.
    ///
    /// The UI thread used to run `pollster::block_on` for every keystroke, so a busy IBus
    /// daemon froze typing. Focus and cursor notifications are now queued with no wait;
    /// only `ProcessKeyEvent` waits, at most [`IBUS_REPLY_TIMEOUT`].
    worker: std::sync::mpsc::Sender<IbusJob>,
}

/// A DBus call executed on the IBus worker thread.
#[cfg(feature = "linux-a11y")]
type IbusJob = Box<dyn FnOnce(&mut IbusWorkerState) + Send + 'static>;

#[cfg(feature = "linux-a11y")]
#[derive(Clone)]
struct IbusRoute {
    owner: String,
    path: String,
    connection: zbus::Connection,
}

#[cfg(feature = "linux-a11y")]
struct IbusWorkerState {
    connection: Option<zbus::Connection>,
    route: std::sync::Arc<Mutex<Option<IbusRoute>>>,
    exposed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    capabilities: Option<u32>,
    focused: bool,
    cursor: Option<(i32, i32, i32, i32)>,
}

#[cfg(feature = "linux-a11y")]
enum IbusReplay {
    Capabilities(u32),
    Focus(bool),
    Cursor(Option<(i32, i32, i32, i32)>),
}

/// How long the caller waits for an IBus reply before falling back.
///
/// One frame at 60 Hz. A healthy IBus answers in well under a millisecond; this bound only
/// matters when the daemon is busy or wedged, and it keeps the input path responsive.
#[cfg(feature = "linux-a11y")]
const IBUS_REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(16);

#[cfg(feature = "linux-a11y")]
const IBUS_OWNER_CHECK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// IBus input-context interface name.
#[cfg(feature = "linux-a11y")]
const IBUS_IC_INTERFACE: &str = "org.freedesktop.IBus.InputContext";

#[cfg(feature = "linux-a11y")]
fn ibus_bus_address() -> Option<String> {
    if let Ok(address) = std::env::var("IBUS_ADDRESS") {
        let address = address.trim();
        if !address.is_empty() {
            return Some(address.to_string());
        }
    }
    let machine_id = std::fs::read_to_string("/var/lib/dbus/machine-id")
        .or_else(|_| std::fs::read_to_string("/etc/machine-id"))
        .ok()?;
    let machine_id = machine_id.trim();
    if machine_id.is_empty() {
        return None;
    }
    let display = std::env::var("DISPLAY")
        .ok()
        .map(|value| value.trim().trim_start_matches(':').to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var("WAYLAND_DISPLAY")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })?;
    let config_dir = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|value| !value.is_empty())
                .map(|home| std::path::PathBuf::from(home).join(".config"))
        })?;
    let contents = std::fs::read_to_string(
        config_dir.join("ibus").join("bus").join(format!("{machine_id}-unix-{display}")),
    )
    .ok()?;
    contents.lines().find_map(|line| {
        line.strip_prefix("IBUS_ADDRESS=")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string)
    })
}

#[cfg(feature = "linux-a11y")]
fn connect_ibus_connection() -> Option<zbus::Connection> {
    if let Some(address) = ibus_bus_address() {
        match zbus::connection::Builder::address(address.as_str())
            .and_then(|builder| pollster::block_on(builder.build()))
        {
            Ok(connection) => return Some(connection),
            Err(error) => {
                log::warn!("[Linux IME] IBus bus {address} unavailable: {error}");
            }
        }
    }
    pollster::block_on(zbus::Connection::session()).ok()
}

#[cfg(feature = "linux-a11y")]
impl IbusWorkerState {
    fn reset_connection(&mut self) {
        *lock(&self.route) = None;
        if let Some(connection) = self.connection.take() {
            if let Err(error) = pollster::block_on(connection.close()) {
                log::warn!("[Linux IME] could not close the old session connection: {error}");
            }
        }
    }

    fn call<B>(&self, route: &IbusRoute, method: &str, body: &B) -> Option<zbus::Message>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        match pollster::block_on(route.connection.call_method(
            Some(route.owner.as_str()),
            route.path.as_str(),
            Some(IBUS_IC_INTERFACE),
            method,
            body,
        )) {
            Ok(reply) => Some(reply),
            Err(error) => {
                log::warn!("[Linux IME] IBus {method} failed: {error}");
                None
            }
        }
    }

    fn owner(&self) -> Option<String> {
        pollster::block_on(async {
            let reply = self
                .connection
                .as_ref()?
                .call_method(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    Some("org.freedesktop.DBus"),
                    "GetNameOwner",
                    &("org.freedesktop.IBus",),
                )
                .await
                .ok()?;
            reply.body().deserialize().ok()
        })
    }

    fn refresh(&mut self) {
        if self.connection.as_ref().is_none_or(zbus::Connection::is_closed) {
            *lock(&self.route) = None;
            match connect_ibus_connection() {
                Some(connection) => self.connection = Some(connection),
                None => {
                    log::debug!("[Linux IME] IBus bus reconnect failed");
                    return;
                }
            }
        }

        let owner = self.owner();
        let current = lock(&self.route).clone();
        if current.as_ref().is_some_and(|route| Some(&route.owner) == owner.as_ref()) {
            return;
        }
        if current.is_some() {
            self.reset_connection();
            return;
        }
        let Some(owner) = owner else {
            return;
        };
        let Some(connection) = self.connection.as_ref().cloned() else {
            return;
        };
        let path: Option<zbus::zvariant::OwnedObjectPath> = pollster::block_on(async {
            let reply = connection
                .call_method(
                    Some(owner.as_str()),
                    "/org/freedesktop/IBus",
                    Some("org.freedesktop.IBus"),
                    "CreateInputContext",
                    &("rust_widgets",),
                )
                .await
                .ok()?;
            reply.body().deserialize().ok()
        });
        let Some(path) = path else {
            log::warn!("[Linux IME] could not create an IBus input context for {owner}");
            return;
        };
        let route = IbusRoute { owner, path: path.to_string(), connection };
        if let Some(capabilities) = self.capabilities {
            if self.call(&route, "SetCapabilities", &(capabilities,)).is_none() {
                self.reset_connection();
                return;
            }
        }
        if self.focused && self.call(&route, "FocusIn", &()).is_none() {
            self.reset_connection();
            return;
        }
        if let Some((x, y, w, h)) = self.cursor {
            if self.call(&route, "SetCursorLocation", &(x, y, w, h)).is_none() {
                self.reset_connection();
                return;
            }
        }
        if self.owner().as_deref() != Some(route.owner.as_str()) {
            self.reset_connection();
            return;
        }
        log::info!(
            "[Linux IME] IBus connected (owner: {}); input context: {}",
            route.owner,
            route.path
        );
        *lock(&self.route) = Some(route);
        self.exposed.store(true, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(feature = "linux-a11y")]
impl IbusConnection {
    /// Attempt to connect to the IBus daemon and create an input context.
    ///
    /// Resolves `org.freedesktop.IBus` and creates its input context when available.
    /// A reachable session bus retains a worker even if IBus starts later.
    fn try_connect() -> Option<Self> {
        // Prefer the daemon's advertised bus (real IBus runs on its own private bus); fall back
        // to the session bus used by IBus services and the isolated D-Bus contract tests.
        let conn = connect_ibus_connection();
        if conn.is_none()
            && std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none()
            && std::env::var_os("IBUS_ADDRESS").is_none()
        {
            return None;
        }

        let route = std::sync::Arc::new(Mutex::new(None));
        let exposed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut state = IbusWorkerState {
            connection: conn,
            route: route.clone(),
            exposed: exposed.clone(),
            capabilities: None,
            focused: false,
            cursor: None,
        };
        if state.connection.is_some() {
            state.refresh();
        }
        let (worker, jobs) = std::sync::mpsc::channel::<IbusJob>();
        std::thread::Builder::new()
            .name("rw-ibus-worker".to_string())
            .spawn(move || {
                let mut next_check = std::time::Instant::now() + IBUS_OWNER_CHECK_INTERVAL;
                loop {
                    match jobs.recv_timeout(
                        next_check.saturating_duration_since(std::time::Instant::now()),
                    ) {
                        Ok(job) => job(&mut state),
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    if std::time::Instant::now() >= next_check {
                        state.refresh();
                        next_check = std::time::Instant::now() + IBUS_OWNER_CHECK_INTERVAL;
                    }
                }
            })
            .ok()?;

        Some(IbusConnection { route, exposed, worker })
    }

    fn is_available(&self) -> bool {
        lock(&self.route).as_ref().is_some_and(|route| !route.connection.is_closed())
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
        replay: Option<IbusReplay>,
        deadline: Option<std::time::Instant>,
    ) -> IbusJob
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Clone + Send + 'static,
    {
        let method = method.to_string();
        let body = body.clone();
        Box::new(move |state| {
            if deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
                log::warn!("[Linux IME] IBus {method} expired before it could be sent");
                if let Some(reply_tx) = reply_tx {
                    let _ = reply_tx.send(None);
                }
                return;
            }
            match replay {
                Some(IbusReplay::Capabilities(flags)) => state.capabilities = Some(flags),
                Some(IbusReplay::Focus(focused)) => state.focused = focused,
                Some(IbusReplay::Cursor(cursor)) => state.cursor = cursor,
                None => {}
            }
            let route = lock(&state.route).clone();
            let reply = route.and_then(|route| state.call(&route, method.as_str(), &body));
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
        let deadline = std::time::Instant::now() + IBUS_REPLY_TIMEOUT;
        let job = self.input_context_job(method, body, Some(reply_tx), None, Some(deadline));
        if self.worker.send(job).is_err() {
            return None;
        }
        reply_rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .ok()
            .flatten()
    }

    /// Queue a method call on the worker and return without waiting for its reply.
    ///
    /// Returns `true` only when the job was accepted by the worker's channel; `false` means the
    /// worker is gone and the call will never reach the daemon. The reply is not observable to
    /// the caller, which is the point: focus transitions run on the UI thread and must not block
    /// on a session-bus round-trip (G-602).
    fn call_input_context_queued<B>(&self, method: &str, body: &B, replay: IbusReplay) -> bool
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Clone + Send + 'static,
    {
        let job = self.input_context_job(method, body, None, Some(replay), None);
        self.worker.send(job).is_ok()
    }

    /// Set input capabilities advertised to the engine.
    ///
    /// Signature: `SetCapabilities(u)`. Only advertise features this context handles.
    fn set_capabilities(&self, flags: u32) -> bool {
        self.call_input_context_queued(
            "SetCapabilities",
            &(flags,),
            IbusReplay::Capabilities(flags),
        )
    }

    /// Notify the engine that focus entered the input context.
    ///
    /// Signature: `FocusIn()` — takes no arguments.
    fn focus_in(&self) -> bool {
        self.call_input_context_queued("FocusIn", &(), IbusReplay::Focus(true))
    }

    /// Notify the engine that focus left the input context.
    ///
    /// Signature: `FocusOut()` — takes no arguments.
    fn focus_out(&self) -> bool {
        self.call_input_context_queued("FocusOut", &(), IbusReplay::Focus(false))
    }

    /// Tell the engine where the insertion point is (candidate window anchor).
    ///
    /// Signature: `SetCursorLocation(iiii)` in screen coordinates.
    fn set_cursor_location(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        self.call_input_context_queued(
            "SetCursorLocation",
            &(x, y, w, h),
            IbusReplay::Cursor(Some((x, y, w, h))),
        )
    }

    fn clear_cursor_location(&self) -> bool {
        self.worker.send(Box::new(|state| state.cursor = None)).is_ok()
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

/// IBus focus support; this bridge does not receive preedit or lookup-table signals.
#[cfg(feature = "linux-a11y")]
const IBUS_CAP_FOCUS: u32 = 1 << 3;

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
    /// IBus worker and the currently published input context, when available.
    #[cfg(feature = "linux-a11y")]
    ibus_connection: Option<IbusConnection>,
}

crate::impl_default_via_new!(LinuxImeBridge);

impl LinuxImeBridge {
    /// Create a new Linux IME bridge.
    ///
    /// When the `linux-a11y` feature (zbus) is active, this attempts to
    /// connect to the IBus daemon.  On failure or in headless builds it
    /// falls back to pure state tracking.
    pub fn new() -> Self {
        #[cfg(feature = "linux-a11y")]
        let ibus_connection = IbusConnection::try_connect();

        Self {
            focused_widget: Mutex::new(None),
            active: Mutex::new(false),
            marked_text: Mutex::new(String::new()),
            cursor_pos: Mutex::new(0),
            cursor_rect: Mutex::new((0, 0, 0, 0)),
            #[cfg(feature = "linux-a11y")]
            ibus_connection,
        }
    }

    /// Whether an IBus input context was usable at the worker's most recent owner check.
    ///
    /// The worker checks at most every 250 ms when its D-Bus calls are responsive.
    pub fn is_ibus_available(&self) -> bool {
        #[cfg(feature = "linux-a11y")]
        {
            self.ibus_connection.as_ref().is_some_and(IbusConnection::is_available)
        }

        #[cfg(not(feature = "linux-a11y"))]
        {
            false
        }
    }

    #[cfg(not(all(unix_desktop, feature = "gtk-native", alloc_frugal)))]
    pub(crate) fn has_ibus_bridge(&self) -> bool {
        #[cfg(feature = "linux-a11y")]
        {
            self.ibus_connection.as_ref().is_some_and(|connection| {
                connection.exposed.load(std::sync::atomic::Ordering::Acquire)
            })
        }
        #[cfg(not(feature = "linux-a11y"))]
        {
            false
        }
    }

    // ── Native IME interface (exposed for platform event dispatch) ──

    /// Set the cursor (insertion-point) rectangle — tells IBus where
    /// to place the candidate popup.
    ///
    /// Always records the rectangle locally. When IBus is connected, forwards
    /// dimensions that fit its signed integer protocol and logs any rejection.
    pub fn set_cursor_rect(&self, x: i32, y: i32, w: u32, h: u32) {
        log::debug!("[Linux IME] set_cursor_rect: x={x}, y={y}, w={w}, h={h}");
        let mut cursor_rect = lock(&self.cursor_rect);
        *cursor_rect = (x, y, w, h);
        #[cfg(feature = "linux-a11y")]
        if let Some(conn) = self.ibus_connection.as_ref() {
            let (queued, invalid) = match (i32::try_from(w), i32::try_from(h)) {
                (Ok(width), Ok(height)) => (conn.set_cursor_location(x, y, width, height), false),
                _ => (conn.clear_cursor_location(), true),
            };
            drop(cursor_rect);
            if !queued {
                log::warn!("[Linux IME] cursor update was not queued (the IBus worker is gone)");
            }
            if invalid {
                log::error!(
                    "[Linux IME] SetCursorLocation dimensions exceed the IBus integer range: {w}x{h}"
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
            let consumed = self
                .ibus_connection
                .as_ref()
                .and_then(|conn| conn.process_key_event(key_code, key_code, modifiers));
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
        #[cfg(feature = "linux-a11y")]
        let queued;
        {
            let mut focused = lock(&self.focused_widget);
            *focused = Some(widget_id);
            *lock(&self.active) = true;
            // The worker sends D-Bus calls later, in the same order as focus changes.
            #[cfg(feature = "linux-a11y")]
            {
                queued = self
                    .ibus_connection
                    .as_ref()
                    .map(|conn| (conn.set_capabilities(IBUS_CAP_FOCUS), conn.focus_in()));
            }
        }
        #[cfg(feature = "linux-a11y")]
        if let Some((capabilities, focus)) = queued {
            if !capabilities {
                log::warn!("[Linux IME] IBus SetCapabilities was not queued");
            }
            if !focus {
                log::warn!("[Linux IME] IBus FocusIn was not queued");
            }
        }
        log::info!("[Linux IME] focus_in: widget={widget_id}");
    }

    fn focus_out(&self, widget_id: ObjectId) {
        #[cfg(feature = "linux-a11y")]
        let queued;
        {
            let mut focused = lock(&self.focused_widget);
            if focused.is_some_and(|current| current != widget_id) {
                return;
            }
            *focused = None;
            *lock(&self.active) = false;
            self.clear_composition();
            #[cfg(feature = "linux-a11y")]
            {
                queued = self.ibus_connection.as_ref().map(IbusConnection::focus_out);
            }
        }
        #[cfg(feature = "linux-a11y")]
        if queued == Some(false) {
            log::warn!("[Linux IME] IBus FocusOut was not queued");
        }
        log::info!("[Linux IME] focus_out: widget={widget_id}");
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
        // A hidden composition cursor has no offset; anchor the stored position at the end of the
        // preedit. `text-input-v3`'s `cursor_begin == cursor_end == -1` is the only producer of
        // `None` today.
        let cursor = composition.cursor_position.unwrap_or(len).min(len);

        *lock(&self.marked_text) = text.to_string();
        *lock(&self.cursor_pos) = cursor;
    }

    fn set_candidate_window_position(&self, position: ImeCandidatePosition) {
        // PL2-02: IBus positions its own candidate window from the input context's cursor location;
        // this bridge has no call that moves it, so the value is deliberately not stored.
        let _ = position;
    }

    /// Reports focus and the worker's most recently checked IBus availability.
    fn is_active(&self) -> bool {
        if !*lock(&self.active) {
            return false;
        }
        #[cfg(feature = "linux-a11y")]
        {
            self.is_ibus_available()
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
    #[cfg(all(feature = "linux-a11y", alloc_frugal))]
    use crate::compat::Vec;

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn ibus_expired_queued_key_is_not_delivered() {
        use std::sync::mpsc;
        use std::time::Duration;

        struct Service;
        #[zbus::interface(name = "org.freedesktop.IBus")]
        impl Service {
            fn create_input_context(&self, _name: &str) -> zbus::zvariant::OwnedObjectPath {
                zbus::zvariant::OwnedObjectPath::try_from("/org/freedesktop/IBus/InputContext_1")
                    .expect("valid input context path")
            }
        }
        struct Context(mpsc::Sender<u32>);
        #[zbus::interface(name = "org.freedesktop.IBus.InputContext")]
        impl Context {
            fn process_key_event(&self, keyval: u32, _keycode: u32, _state: u32) -> bool {
                self.0.send(keyval).expect("observe key event");
                false
            }
        }

        let (keys, observed) = mpsc::channel();
        let _service = pollster::block_on(async {
            zbus::connection::Builder::session()
                .expect("isolated D-Bus session")
                .name("org.freedesktop.IBus")
                .expect("valid IBus name")
                .serve_at("/org/freedesktop/IBus", Service)
                .expect("valid IBus object")
                .serve_at("/org/freedesktop/IBus/InputContext_1", Context(keys))
                .expect("valid input context")
                .build()
                .await
                .expect("start isolated IBus service")
        });
        let bridge = LinuxImeBridge::new();
        let connection = bridge.ibus_connection.as_ref().expect("IBus worker");
        assert_eq!(connection.process_key_event(65, 65, 0), Some(false));
        assert_eq!(observed.recv_timeout(Duration::from_secs(2)), Ok(65));

        let (started, running) = mpsc::sync_channel(0);
        let (release, blocked) = mpsc::sync_channel(0);
        connection
            .worker
            .send(Box::new(move |_| {
                started.send(()).expect("notify blocked IBus worker");
                blocked.recv_timeout(Duration::from_secs(2)).expect("release worker");
            }))
            .expect("block IBus worker");
        running.recv_timeout(Duration::from_secs(2)).expect("worker blocked");
        assert_eq!(bridge.process_key_event(66, 0, true).as_deref(), Some("B"));
        release.send(()).expect("release worker");
        let (fence, completed) = mpsc::sync_channel(0);
        connection
            .worker
            .send(Box::new(move |_| fence.send(()).expect("complete IBus fence")))
            .expect("queue IBus fence");
        completed.recv_timeout(Duration::from_secs(2)).expect("IBus worker fence");
        assert!(observed.try_recv().is_err(), "expired queued key reached IBus");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires a private D-Bus daemon"]
    fn ibus_recovers_after_session_bus_starts() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        const CHILD: &str = "RW_TEST_IBUS_LATE_BUS";
        const SOCKET: &str = "RW_TEST_IBUS_LATE_BUS_SOCKET";
        if std::env::var_os(CHILD).is_none() {
            let directory =
                std::env::temp_dir().join(format!("rw-ibus-late-{}", std::process::id()));
            std::fs::create_dir(&directory).expect("create private test directory");
            let socket = directory.join("bus");
            let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "platform::ime_linux::tests::ibus_recovers_after_session_bus_starts",
                    "--ignored",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env(SOCKET, &socket)
                .env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", socket.display()))
                .output()
                .expect("run private late-bus test");
            if socket.exists() {
                std::fs::remove_file(&socket).expect("remove private bus socket");
            }
            std::fs::remove_dir(&directory).expect("remove private test directory");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed; 0 failed"),
                "late-bus test failed:\n{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        struct Daemon(std::process::Child);
        impl Drop for Daemon {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        fn start_daemon(address: &str) -> Daemon {
            Daemon(
                std::process::Command::new("dbus-daemon")
                    .arg("--nofork")
                    .arg(format!(
                        "--config-file={}/tests/fixtures/private-dbus.conf",
                        env!("CARGO_MANIFEST_DIR")
                    ))
                    .arg(format!("--address={address}"))
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .expect("start private D-Bus daemon"),
            )
        }
        fn wait_for_bus() {
            let deadline = Instant::now() + Duration::from_secs(3);
            while pollster::block_on(zbus::Connection::session()).is_err() {
                assert!(Instant::now() < deadline, "private bus did not start");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        struct Service;
        #[zbus::interface(name = "org.freedesktop.IBus")]
        impl Service {
            fn create_input_context(&self, _name: &str) -> zbus::zvariant::OwnedObjectPath {
                zbus::zvariant::OwnedObjectPath::try_from("/org/freedesktop/IBus/InputContext_1")
                    .expect("valid input context path")
            }
        }
        struct Context(mpsc::Sender<()>);
        #[zbus::interface(name = "org.freedesktop.IBus.InputContext")]
        impl Context {
            fn set_capabilities(&self, flags: u32) {
                assert_eq!(flags, 1 << 3);
            }
            fn focus_in(&self) {
                self.0.send(()).expect("observe restored focus");
            }
        }

        let bridge = LinuxImeBridge::new();
        assert!(bridge.ibus_connection.is_some(), "a configured bus must be retried");
        assert!(!bridge.is_ibus_available());
        bridge.focus_in(42);
        let socket = std::env::var_os(SOCKET).expect("private socket path");
        let address = format!("unix:path={}", std::path::Path::new(&socket).display());
        let mut daemon = start_daemon(&address);
        wait_for_bus();
        let (events, observed) = mpsc::channel();
        let _service = pollster::block_on(async {
            zbus::connection::Builder::session()
                .expect("private bus")
                .name("org.freedesktop.IBus")
                .expect("valid IBus name")
                .serve_at("/org/freedesktop/IBus", Service)
                .expect("valid IBus object")
                .serve_at("/org/freedesktop/IBus/InputContext_1", Context(events.clone()))
                .expect("valid context")
                .build()
                .await
                .expect("start private IBus service")
        });
        observed.recv_timeout(Duration::from_secs(3)).expect("focus after late bus start");
        let deadline = Instant::now() + Duration::from_secs(3);
        while !bridge.is_active() {
            assert!(Instant::now() < deadline, "late bus remained unavailable");
            std::thread::sleep(Duration::from_millis(10));
        }
        daemon.0.kill().expect("stop private D-Bus daemon");
        daemon.0.wait().expect("wait for private daemon");
        drop(daemon);
        let deadline = Instant::now() + Duration::from_secs(3);
        while bridge.is_active() {
            assert!(Instant::now() < deadline, "stopped bus remained active");
            std::thread::sleep(Duration::from_millis(10));
        }
        if std::path::Path::new(&socket).exists() {
            std::fs::remove_file(&socket).expect("remove stopped private bus socket");
        }
        let _restarted = start_daemon(&address);
        wait_for_bus();
        let _replacement = pollster::block_on(async {
            zbus::connection::Builder::session()
                .expect("restarted private bus")
                .name("org.freedesktop.IBus")
                .expect("valid IBus name")
                .serve_at("/org/freedesktop/IBus", Service)
                .expect("valid IBus object")
                .serve_at("/org/freedesktop/IBus/InputContext_1", Context(events))
                .expect("valid context")
                .build()
                .await
                .expect("start replacement IBus service")
        });
        observed.recv_timeout(Duration::from_secs(3)).expect("focus after bus restart");
        let deadline = Instant::now() + Duration::from_secs(3);
        while !bridge.is_active() {
            assert!(Instant::now() < deadline, "restarted bus remained unavailable");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn ibus_focus_notifications_follow_the_latest_focus() {
        use std::sync::{mpsc, Arc};
        use std::time::Duration;

        const CHILD: &str = "RW_TEST_IBUS_FOCUS_ORDER";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "platform::ime_linux::tests::ibus_focus_notifications_follow_the_latest_focus",
                    "--ignored",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .expect("run isolated IBus focus test");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed; 0 failed"),
                "isolated IBus focus test failed:\n{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        struct IbusProbe;
        #[zbus::interface(name = "org.freedesktop.IBus")]
        impl IbusProbe {
            fn create_input_context(&self, _name: &str) -> zbus::zvariant::OwnedObjectPath {
                zbus::zvariant::OwnedObjectPath::try_from("/org/freedesktop/IBus/InputContext_1")
                    .expect("valid input context path")
            }
        }

        struct InputContext {
            focus: mpsc::Sender<&'static str>,
            cursor: mpsc::Sender<(i32, i32, i32, i32)>,
        }
        #[zbus::interface(name = "org.freedesktop.IBus.InputContext")]
        impl InputContext {
            fn set_capabilities(&self, flags: u32) {
                assert_eq!(flags, 1 << 3, "only IBus focus support is wired to this context");
            }
            fn focus_in(&self) {
                self.focus.send("in").expect("observe FocusIn");
            }
            fn focus_out(&self) {
                self.focus.send("out").expect("observe FocusOut");
            }
            fn set_cursor_location(&self, x: i32, y: i32, width: i32, height: i32) {
                self.cursor.send((x, y, width, height)).expect("observe SetCursorLocation");
            }
        }

        struct ReplacementProbe {
            created: mpsc::Sender<()>,
        }
        #[zbus::interface(name = "org.freedesktop.IBus")]
        impl ReplacementProbe {
            fn create_input_context(&self, _name: &str) -> zbus::zvariant::OwnedObjectPath {
                self.created.send(()).expect("observe replacement context creation");
                zbus::zvariant::OwnedObjectPath::try_from("/org/freedesktop/IBus/InputContext_2")
                    .expect("valid replacement context path")
            }
        }

        struct PauseFocusOut {
            entered: mpsc::SyncSender<()>,
            release: std::sync::Mutex<mpsc::Receiver<()>>,
        }
        impl log::Log for PauseFocusOut {
            fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
                metadata.level() <= log::Level::Info
            }
            fn log(&self, record: &log::Record<'_>) {
                if record.args().to_string() == "[Linux IME] focus_out: widget=1" {
                    self.entered.send(()).expect("pause old focus out");
                    self.release
                        .lock()
                        .expect("release mutex")
                        .recv_timeout(Duration::from_secs(2))
                        .expect("resume focus out");
                }
            }
            fn flush(&self) {
                std::io::Write::flush(&mut std::io::stderr()).expect("flush test logger");
            }
        }

        let (events, observed) = mpsc::channel();
        let (cursor, locations) = mpsc::channel();
        let _service = pollster::block_on(async {
            zbus::connection::Builder::session()
                .expect("isolated D-Bus session")
                .name("org.freedesktop.IBus")
                .expect("valid IBus name")
                .serve_at("/org/freedesktop/IBus", IbusProbe)
                .expect("valid IBus object")
                .serve_at(
                    "/org/freedesktop/IBus/InputContext_1",
                    InputContext { focus: events, cursor },
                )
                .expect("valid input context")
                .build()
                .await
                .expect("start isolated IBus service")
        });
        let (entered, waiting) = mpsc::sync_channel(0);
        let (release, resume) = mpsc::channel();
        log::set_logger(Box::leak(Box::new(PauseFocusOut {
            entered,
            release: std::sync::Mutex::new(resume),
        })))
        .expect("install isolated test logger");
        log::set_max_level(log::LevelFilter::Info);
        let bridge = Arc::new(LinuxImeBridge::new());
        assert!(bridge.is_ibus_available(), "isolated service must provide a context");
        bridge.focus_in(1);
        assert_eq!(observed.recv_timeout(Duration::from_secs(2)), Ok("in"));
        let old = Arc::clone(&bridge);
        let worker = std::thread::spawn(move || old.focus_out(1));
        waiting.recv_timeout(Duration::from_secs(2)).expect("old focus out must pause");
        bridge.focus_in(2);
        release.send(()).expect("resume old focus out");
        worker.join().expect("old focus worker");
        let (fence, completed) = mpsc::sync_channel(0);
        bridge
            .ibus_connection
            .as_ref()
            .expect("IBus connection")
            .worker
            .send(Box::new(move |_| fence.send(()).expect("complete IBus fence")))
            .expect("queue IBus fence");
        completed.recv_timeout(Duration::from_secs(2)).expect("IBus worker fence");
        assert_eq!(observed.try_iter().collect::<Vec<_>>(), ["out", "in"]);
        assert_eq!(*lock(&bridge.focused_widget), Some(2));
        bridge.focus_out(1);
        bridge.focus_out(2);
        bridge.focus_in(3);
        assert_eq!(observed.recv_timeout(Duration::from_secs(2)), Ok("out"));
        assert_eq!(observed.recv_timeout(Duration::from_secs(2)), Ok("in"));
        assert!(observed.try_recv().is_err(), "stale focus out must not reach IBus");
        assert_eq!(*lock(&bridge.focused_widget), Some(3));

        let (started, running) = mpsc::sync_channel(0);
        let (release_worker, blocked) = mpsc::sync_channel(0);
        bridge
            .ibus_connection
            .as_ref()
            .expect("IBus connection")
            .worker
            .send(Box::new(move |_| {
                started.send(()).expect("notify blocked IBus worker");
                blocked.recv_timeout(Duration::from_secs(4)).expect("release IBus worker");
            }))
            .expect("block IBus worker");
        running.recv_timeout(Duration::from_secs(2)).expect("IBus worker blocked");
        let (returned, result) = mpsc::channel();
        let next = Arc::clone(&bridge);
        let focus = std::thread::spawn(move || {
            next.focus_in(4);
            returned.send(()).expect("notify focus return");
        });
        let returned_without_worker = result.recv_timeout(Duration::from_secs(2));
        release_worker.send(()).expect("release IBus worker");
        focus.join().expect("focus worker");
        assert_eq!(returned_without_worker, Ok(()), "focus must not wait for the IBus worker");
        assert_eq!(observed.recv_timeout(Duration::from_secs(2)), Ok("in"));

        bridge.set_cursor_rect(-1, -2, i32::MAX as u32, i32::MAX as u32);
        assert_eq!(
            locations.recv_timeout(Duration::from_secs(2)),
            Ok((-1, -2, i32::MAX, i32::MAX))
        );
        bridge.set_cursor_rect(1, 2, i32::MAX as u32 + 1, 10);
        bridge.set_cursor_rect(3, 4, 10, i32::MAX as u32 + 1);
        let (fence, completed) = mpsc::sync_channel(0);
        bridge
            .ibus_connection
            .as_ref()
            .expect("IBus connection")
            .worker
            .send(Box::new(move |_| fence.send(()).expect("complete IBus fence")))
            .expect("queue IBus fence");
        completed.recv_timeout(Duration::from_secs(2)).expect("IBus worker fence");
        let unexpected = locations.try_iter().collect::<Vec<_>>();
        assert!(unexpected.is_empty(), "overflow dimensions reached IBus: {unexpected:?}");
        assert_eq!(*lock(&bridge.cursor_rect), (3, 4, 10, i32::MAX as u32 + 1));
        bridge.set_cursor_rect(6, 7, 8, 9);
        assert_eq!(locations.recv_timeout(Duration::from_secs(2)), Ok((6, 7, 8, 9)));
        pollster::block_on(_service.close()).expect("stop IBus service");
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while bridge.is_active() {
            assert!(std::time::Instant::now() < deadline, "stopped IBus still appears active");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!bridge.is_ibus_available(), "stopped IBus must be unavailable");

        let (created, contexts) = mpsc::channel();
        let (old_events, old_observed) = mpsc::channel();
        let (old_cursor, _) = mpsc::channel();
        let (replacement_events, replacement_observed) = mpsc::channel();
        let (replacement_cursor, replacement_locations) = mpsc::channel();
        let _replacement = pollster::block_on(async {
            zbus::connection::Builder::session()
                .expect("isolated D-Bus session")
                .name("org.freedesktop.IBus")
                .expect("valid IBus name")
                .serve_at("/org/freedesktop/IBus", ReplacementProbe { created })
                .expect("valid replacement IBus object")
                .serve_at(
                    "/org/freedesktop/IBus/InputContext_1",
                    InputContext { focus: old_events, cursor: old_cursor },
                )
                .expect("valid old-path trap")
                .serve_at(
                    "/org/freedesktop/IBus/InputContext_2",
                    InputContext { focus: replacement_events, cursor: replacement_cursor },
                )
                .expect("valid input context")
                .build()
                .await
                .expect("start replacement IBus service")
        });
        contexts.recv_timeout(Duration::from_secs(3)).expect("replacement context created");
        assert_eq!(replacement_observed.recv_timeout(Duration::from_secs(3)), Ok("in"));
        assert_eq!(replacement_locations.recv_timeout(Duration::from_secs(3)), Ok((6, 7, 8, 9)));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !bridge.is_active() {
            assert!(std::time::Instant::now() < deadline, "restarted IBus remains inactive");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(bridge.is_ibus_available());
        bridge.focus_in(5);
        let (fence, completed) = mpsc::sync_channel(0);
        bridge
            .ibus_connection
            .as_ref()
            .expect("IBus connection")
            .worker
            .send(Box::new(move |_| fence.send(()).expect("complete IBus fence")))
            .expect("queue IBus fence");
        completed.recv_timeout(Duration::from_secs(2)).expect("IBus worker fence");
        assert!(
            old_observed.try_iter().collect::<Vec<_>>().is_empty(),
            "an old input context must not be sent to a replacement IBus owner"
        );
        assert_eq!(replacement_observed.recv_timeout(Duration::from_secs(2)), Ok("in"));

        assert!(pollster::block_on(_replacement.release_name("org.freedesktop.IBus"))
            .expect("release IBus name"));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while bridge.is_active() {
            assert!(std::time::Instant::now() < deadline, "released IBus name still active");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(bridge);
        pollster::block_on(_replacement.close()).expect("stop replacement service");

        let late_bridge = LinuxImeBridge::new();
        assert!(!late_bridge.is_ibus_available(), "no service must mean unavailable");
        late_bridge.focus_in(20);
        late_bridge.focus_out(20);
        late_bridge.focus_in(21);
        late_bridge.set_cursor_rect(1, 2, 3, 4);
        late_bridge.set_cursor_rect(1, 2, i32::MAX as u32 + 1, 4);
        let (fence, completed) = mpsc::sync_channel(0);
        late_bridge
            .ibus_connection
            .as_ref()
            .expect("session connection")
            .worker
            .send(Box::new(move |_| fence.send(()).expect("complete IBus fence")))
            .expect("queue IBus fence");
        completed.recv_timeout(Duration::from_secs(2)).expect("IBus worker fence");

        let (created, contexts) = mpsc::channel();
        let (events, late_observed) = mpsc::channel();
        let (cursor, late_locations) = mpsc::channel();
        let _late_service = pollster::block_on(async {
            zbus::connection::Builder::session()
                .expect("isolated D-Bus session")
                .name("org.freedesktop.IBus")
                .expect("valid IBus name")
                .serve_at("/org/freedesktop/IBus", ReplacementProbe { created })
                .expect("valid IBus object")
                .serve_at(
                    "/org/freedesktop/IBus/InputContext_2",
                    InputContext { focus: events, cursor },
                )
                .expect("valid input context")
                .build()
                .await
                .expect("start late IBus service")
        });
        contexts.recv_timeout(Duration::from_secs(3)).expect("late context created");
        assert_eq!(late_observed.recv_timeout(Duration::from_secs(3)), Ok("in"));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !late_bridge.is_active() {
            assert!(std::time::Instant::now() < deadline, "late IBus remains inactive");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(late_locations.try_recv().is_err(), "invalid latest cursor must not be replayed");
        late_bridge.focus_out(21);
        assert_eq!(late_observed.recv_timeout(Duration::from_secs(2)), Ok("out"));
        let client_connection =
            lock(&late_bridge.ibus_connection.as_ref().expect("IBus worker").route)
                .as_ref()
                .expect("live input context")
                .connection
                .clone();
        pollster::block_on(client_connection.close())
            .expect("close private IBus client connection");
        assert!(!late_bridge.is_ibus_available(), "closed bus connection must be unavailable");
        contexts.recv_timeout(Duration::from_secs(3)).expect("reconnected context created");
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !late_bridge.is_ibus_available() {
            assert!(std::time::Instant::now() < deadline, "IBus client did not reconnect");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!late_bridge.is_active(), "unfocused state must survive reconnection");
        assert!(late_observed.try_recv().is_err(), "reconnect must not restore stale focus");
        late_bridge.focus_in(22);
        assert_eq!(late_observed.recv_timeout(Duration::from_secs(2)), Ok("in"));
    }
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
            cursor_position: Some(5),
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

    /// End-to-end check against an isolated IBus-compatible service.
    ///
    /// Requires an isolated session where an IBus service owns `org.freedesktop.IBus`.
    /// It asserts the bridge created an input context and that each protocol call
    /// (`SetCapabilities`, `FocusIn`, `SetCursorLocation`, `ProcessKeyEvent`,
    /// `FocusOut`) receives a reply with the expected D-Bus signature. It does
    /// not establish that an input engine processed the key or committed text.
    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated session with an IBus-compatible service"]
    fn test_real_ibus_input_context_when_daemon_present() {
        let bridge = LinuxImeBridge::new();
        assert!(bridge.is_ibus_available(), "an isolated IBus service is required");

        let context_path =
            lock(&bridge.ibus_connection.as_ref().expect("available implies a connection").route)
                .as_ref()
                .expect("available implies an input context")
                .path
                .clone();
        assert!(
            context_path.starts_with("/org/freedesktop/IBus/InputContext_"),
            "unexpected input-context path: {context_path}"
        );

        {
            let conn = bridge.ibus_connection.as_ref().unwrap();
            let reply = |method, body: &()| {
                conn.call_input_context(method, body)
                    .expect("IBus method reply")
                    .body()
                    .deserialize::<()>()
                    .expect("empty IBus reply");
            };
            conn.call_input_context("SetCapabilities", &(IBUS_CAP_FOCUS,))
                .expect("SetCapabilities reply")
                .body()
                .deserialize::<()>()
                .expect("empty SetCapabilities reply");
            reply("FocusIn", &());
            conn.call_input_context("SetCursorLocation", &(10i32, 20i32, 100i32, 30i32))
                .expect("SetCursorLocation reply")
                .body()
                .deserialize::<()>()
                .expect("empty SetCursorLocation reply");
            assert!(
                conn.process_key_event('a' as u32, 38, 0).is_some(),
                "ProcessKeyEvent must receive a reply"
            );
            reply("FocusOut", &());
        }

        bridge.focus_in(1);
        assert!(bridge.is_active(), "focus_in must mark the session active");
        bridge.set_cursor_rect(10, 20, 100, 30);
        bridge.focus_out(1);
        assert!(!bridge.is_active(), "focus_out must clear active state");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated real IBus daemon with libpinyin engine"]
    fn test_real_ibus_engine_preedit_and_commit_when_daemon_present() {
        use std::sync::mpsc;
        use std::time::Duration;

        let address =
            std::env::var("IBUS_ADDRESS").expect("IBUS_ADDRESS must name the isolated IBus bus");
        let client = zbus::blocking::connection::Builder::address(address.as_str())
            .expect("valid IBus address")
            .build()
            .expect("IBus connection");
        let bus = zbus::blocking::Proxy::new(
            &client,
            "org.freedesktop.IBus",
            "/org/freedesktop/IBus",
            "org.freedesktop.IBus",
        )
        .expect("IBus root proxy");
        let dbus = zbus::blocking::Proxy::new(
            &client,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )
        .expect("bus proxy");
        let owner: std::string::String =
            dbus.call("GetNameOwner", &("org.freedesktop.IBus",)).expect("IBus owner");
        let _: () = bus.call("SetGlobalEngine", &("libpinyin",)).expect("libpinyin engine");
        let path: zbus::zvariant::OwnedObjectPath =
            bus.call("CreateInputContext", &("rust_widgets",)).expect("IBus input context");
        eprintln!("owner={owner:?} path={path:?}");
        let context = zbus::blocking::Proxy::new(
            &client,
            owner.as_str(),
            path.as_str(),
            "org.freedesktop.IBus.InputContext",
        )
        .expect("IBus input context proxy");
        let mut preedit = context.receive_signal("UpdatePreeditText").expect("preedit stream");
        let mut commit = context.receive_signal("CommitText").expect("commit stream");
        let (preedit_tx, preedit_rx) = mpsc::channel();
        std::thread::spawn(move || {
            while let Some(message) = preedit.next() {
                let _ = preedit_tx.send(message);
            }
        });
        let (commit_tx, commit_rx) = mpsc::channel();
        std::thread::spawn(move || {
            while let Some(message) = commit.next() {
                let _ = commit_tx.send(message);
            }
        });
        let _: () = context.call("FocusIn", &()).expect("focus in");
        for (key, keycode) in [('n' as u32, 57u32), ('i' as u32, 31u32)] {
            let consumed: bool =
                context.call("ProcessKeyEvent", &(key, keycode, 0u32)).expect("key reply");
            eprintln!("key {key} consumed={consumed}");
            if let Ok(message) = preedit_rx.recv_timeout(Duration::from_millis(500)) {
                eprintln!(
                    "preedit header={:?} signature={} body={:?}",
                    message.header(),
                    message.body().signature(),
                    message.body()
                );
            }
        }
        let consumed: bool =
            context.call("ProcessKeyEvent", &(' ' as u32, 65u32, 0u32)).expect("space reply");
        eprintln!("space consumed={consumed}");
        if let Ok(message) = commit_rx.recv_timeout(Duration::from_millis(1000)) {
            eprintln!(
                "commit header={:?} signature={} body={:?}",
                message.header(),
                message.body().signature(),
                message.body()
            );
        } else {
            eprintln!("no commit signal");
        }
        let _: () = context.call("FocusOut", &()).expect("focus out");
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
