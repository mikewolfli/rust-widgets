// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Wayland backend platform types.
//!
//! This module defines the Wayland platform's widget handle kind enum, the
//! in-process menu state, and the main `WaylandPlatform` adapter.
//!
//! # BLUE15: no per-kind control state
//!
//! `WaylandHandleKind` used to carry one variant per logical control — `Button`,
//! `Label`, `ComboBox`, every dialog kind and so on — because every
//! `Platform::create_*` override classified the widget it had just recorded. Those
//! overrides are gone: the library paints every `WidgetKind`, and `xdg_shell` has
//! no protocol object for a button or a dialog, so nothing classified a control's
//! kind and no per-control state was ever read back. Keeping the variants (or the
//! list storage that fed them) would leave dead state that the next reader has to
//! disprove; rule #59 says delete means delete.
//!
//! The variants that remain are the ones the surviving code actually names: the
//! window, and the three kinds of the in-process menu model.
//!
//! ## Menu semantics (Wayland)
//!
//! Wayland defines no menu protocol, so `MenuBar`/`Menu`/`MenuItem` are not host
//! controls. They are in-process data with kind-constrained parents and injectable
//! trigger events, matching the iOS backend's `IosHandleKind` menu variants and
//! the contract stated in `crate::platform::types`.

use crate::compat::{HashMap, Vec, VecDeque};
use crate::platform::state::BackendState;
use crate::platform::WidgetTriggerEvent;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

/// Platform-specific widget handle kind for the Wayland backend.
///
/// `Window` names the host capability this backend owns (an `xdg_toplevel`);
/// `MenuBar`/`Menu`/`MenuItem` name the nodes of the in-process menu data model.
/// Every other `WidgetKind` is painted by `src/widget/` and needs no host-side
/// classification, so no variant exists for it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum WaylandHandleKind {
    /// Top-level window (wl_surface / xdg_surface / xdg_toplevel).
    Window,
    /// Root of the in-process menu model; owned by a window.
    ///
    /// Not a compositor object: Wayland has no menu protocol.
    MenuBar,
    /// Hierarchical node of the in-process menu model; owned by a menu bar or
    /// another menu.
    Menu,
    /// Leaf of the in-process menu model; carries text plus the shortcut's
    /// display form. Owned by a menu.
    MenuItem,
}

/// Window events delivered to a directly owned Wayland backend in the mini profile.
#[cfg(all(feature = "wayland-native", unix_desktop, alloc_frugal))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaylandWindowEvent {
    /// The compositor changed keyboard focus for this window.
    Focus {
        /// Backend window identifier.
        window: u64,
        /// Whether the window has keyboard focus.
        focused: bool,
    },
    /// The compositor requested a new client size.
    Resize {
        /// Backend window identifier.
        window: u64,
        /// Client width in logical pixels.
        width: u32,
        /// Client height in logical pixels.
        height: u32,
    },
    /// The compositor requested that the host close this window.
    CloseRequested {
        /// Backend window identifier.
        window: u64,
    },
}

/// Receives `ImePreedit` or `ImeCommit` for a host-owned widget and reports delivery.
#[cfg(all(feature = "wayland-native", unix_desktop, alloc_frugal))]
pub type WaylandImeHandler =
    std::sync::Arc<dyn Fn(u64, &crate::event::Event) -> bool + Send + Sync>;

#[cfg(all(feature = "wayland-native", unix_desktop, alloc_frugal))]
impl WaylandWindowEvent {
    pub(crate) fn window(self) -> u64 {
        match self {
            Self::Focus { window, .. }
            | Self::Resize { window, .. }
            | Self::CloseRequested { window } => window,
        }
    }
}

/// Runtime state for the in-process menu data model.
#[derive(Default)]
pub(crate) struct WaylandMenuState {
    /// Maps window id to attached menu bar id.
    pub(crate) attached_menu_bar: HashMap<u64, u64>,
    /// Maps parent menu id to child menu item ids.
    pub(crate) menu_children: HashMap<u64, Vec<u64>>,
    /// FIFO queue for menu trigger events.
    pub(crate) pending_menu_events: VecDeque<u64>,
    /// FIFO queue for typed widget trigger events.
    pub(crate) pending_widget_events: VecDeque<WidgetTriggerEvent>,
    #[cfg(all(feature = "wayland-native", unix_desktop, alloc_frugal))]
    pub(crate) pending_window_events: VecDeque<WaylandWindowEvent>,
}

impl WaylandMenuState {
    /// Drops every menu record that names `widget_id` (PLAT-08).
    pub(crate) fn purge(&mut self, widget_id: u64) {
        crate::platform::menu_bookkeeping::purge(
            &mut self.attached_menu_bar,
            &mut self.menu_children,
            Some(&mut self.pending_menu_events),
            widget_id,
        );
        self.pending_widget_events.retain(|event| event.widget_id != widget_id);
        #[cfg(all(feature = "wayland-native", unix_desktop, alloc_frugal))]
        self.pending_window_events.retain(|event| event.window() != widget_id);
    }
}

/// Runtime lifecycle state for the Wayland backend.
pub(crate) struct WaylandRuntimeState {
    pub(crate) initialized: AtomicBool,
    pub(crate) running: AtomicBool,
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
#[derive(Default)]
pub(crate) struct NativeWindowLifecycle {
    pub(crate) live: std::collections::HashSet<u64>,
    pub(crate) pending_destroy: std::vec::Vec<u64>,
}

impl WaylandRuntimeState {
    pub(crate) fn new() -> Self {
        Self { initialized: AtomicBool::new(false), running: AtomicBool::new(false) }
    }
}

/// Wayland desktop platform adapter.
///
/// Provides the `Platform` trait implementation backed by
/// `BackendState<WaylandHandleKind>` for windows and by the native Wayland
/// session for the actual surface. Controls are painted by the library, so this
/// adapter holds no per-control state and no toolkit handles.
pub struct WaylandPlatform {
    pub(crate) state: BackendState<WaylandHandleKind>,
    pub(crate) menus: Mutex<WaylandMenuState>,
    pub(crate) runtime: WaylandRuntimeState,
    /// `wl_data_device`-backed clipboard shared with the session's protocol dispatch (B28.04).
    pub(crate) clipboard: crate::platform::wayland::clipboard::WaylandClipboard,
    /// `text-input-v3` IME, shared with the session's protocol dispatch (B28.12).
    pub(crate) ime: crate::platform::wayland::ime::WaylandIme,
    /// Persistent Wayland session (connection, event queue, and global proxies).
    /// Initialized on first `try_create_native_window` call; used by `run()` for event dispatch.
    #[cfg(all(feature = "wayland-native", unix_desktop))]
    pub(crate) native_session:
        Mutex<Option<crate::platform::wayland::platform_impl::WaylandSession>>,
    #[cfg(all(feature = "wayland-native", unix_desktop))]
    pub(crate) native_output: Mutex<
        Option<(
            wayland_client::Connection,
            std::sync::Arc<Mutex<crate::platform::wayland::platform_impl::WaylandOutputState>>,
        )>,
    >,
    /// Distinguishes an absent connection from a session temporarily owned by the event loop.
    #[cfg(all(feature = "wayland-native", unix_desktop))]
    pub(crate) native_session_checked_out: AtomicBool,
    #[cfg(all(feature = "wayland-native", unix_desktop))]
    pub(crate) native_session_waiters: std::sync::atomic::AtomicUsize,
    #[cfg(all(feature = "wayland-native", unix_desktop))]
    pub(crate) native_session_ready: std::sync::Condvar,
    #[cfg(all(feature = "wayland-native", unix_desktop))]
    pub(crate) native_events: std::sync::Arc<
        Mutex<std::collections::VecDeque<crate::platform::wayland::platform_impl::NativeEvent>>,
    >,
    #[cfg(all(feature = "wayland-native", unix_desktop))]
    pub(crate) native_events_draining: AtomicBool,
    #[cfg(all(feature = "wayland-native", unix_desktop))]
    pub(crate) native_windows: Mutex<NativeWindowLifecycle>,
}

impl WaylandPlatform {
    /// Installs or removes IME delivery for host-owned mini widgets.
    ///
    /// The handler runs on a thread delivering events and must route them to the given widget.
    /// Calls are serialized; events generated during a callback are delivered after it returns.
    /// A concurrent or reentrant operation may therefore return before its event is delivered.
    /// Return `false` when the widget cannot receive an event. Without a handler the bridge
    /// retains focus but does not enable text input or advertise IME capability.
    /// A handler panic unwinds its caller; remaining queued events await the next delivery.
    /// An earlier protocol transaction may still reach its original handler after replacement
    /// or removal. A handler that calls back into this platform should hold a weak reference
    /// to avoid an ownership cycle. If the handler forwards events asynchronously, the host
    /// must preserve their order and synchronize widget access and destruction.
    #[cfg(all(feature = "wayland-native", unix_desktop, alloc_frugal))]
    pub fn set_ime_event_handler(&self, handler: Option<WaylandImeHandler>) {
        self.ime.set_delivery(handler);
    }

    /// Returns the next compositor window event for a mini host.
    ///
    /// Call [`Platform::run`](crate::platform::Platform::run) on the session owner thread to
    /// dispatch events. A close request leaves the decision and destruction to the host.
    /// Compositor resizes are reported here, not through the widget trigger queue.
    #[cfg(all(feature = "wayland-native", unix_desktop, alloc_frugal))]
    pub fn poll_window_event(&self) -> Option<WaylandWindowEvent> {
        match self.menus.lock() {
            Ok(mut menus) => menus.pending_window_events.pop_front(),
            Err(_) => {
                log::error!("[wayland] poll_window_event: mutex poisoned");
                None
            }
        }
    }

    /// Creates a new Wayland platform adapter.
    pub fn new() -> Self {
        Self {
            state: BackendState::new(),
            menus: Mutex::new(WaylandMenuState::default()),
            runtime: WaylandRuntimeState::new(),
            clipboard: crate::platform::wayland::clipboard::WaylandClipboard::new(),
            ime: crate::platform::wayland::ime::WaylandIme::new(),
            #[cfg(all(feature = "wayland-native", unix_desktop))]
            native_session: Mutex::new(None),
            #[cfg(all(feature = "wayland-native", unix_desktop))]
            native_output: Mutex::new(None),
            #[cfg(all(feature = "wayland-native", unix_desktop))]
            native_session_checked_out: AtomicBool::new(false),
            #[cfg(all(feature = "wayland-native", unix_desktop))]
            native_session_waiters: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(all(feature = "wayland-native", unix_desktop))]
            native_session_ready: std::sync::Condvar::new(),
            #[cfg(all(feature = "wayland-native", unix_desktop))]
            native_events: std::sync::Arc::new(Mutex::new(std::collections::VecDeque::new())),
            #[cfg(all(feature = "wayland-native", unix_desktop))]
            native_events_draining: AtomicBool::new(false),
            #[cfg(all(feature = "wayland-native", unix_desktop))]
            native_windows: Mutex::new(NativeWindowLifecycle::default()),
        }
    }
}

crate::impl_default_via_new!(WaylandPlatform);

impl WaylandPlatform {
    /// Insert widget state record and return allocated logical id.
    pub(crate) fn insert_widget(
        &self,
        kind: WaylandHandleKind,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> u64 {
        self.state.create_widget(kind, text, x, y, width, height)
    }
}
