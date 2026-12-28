// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Wayland backend platform implementation.
//!
//! This module implements the `Platform` trait for the Wayland backend.
//!
//! # BLUE15: the host supplies a window and a drawing surface, not controls
//!
//! This backend used to answer every `create_<control>` override by inserting a
//! per-kind `WaylandHandleKind` record — and, where the protocol allowed it, by
//! building a compositor object to go with it. Under the self-drawn strategy that
//! is the duplication BLUE15 removes: the library paints every `WidgetKind`, and
//! the host owes the widget layer a **window** and a **drawing surface** (rules
//! #55/#56). Those overrides never produced a real control that the library could
//! not paint itself, and `xdg_shell` has no vocabulary for buttons, labels or
//! dialogs, so the control creators and the per-kind handle state that existed
//! only to serve them are gone (rule #59: delete means delete).
//!
//! What survives is the platform-facing part the library cannot replace:
//!
//! - [`Platform::create_window`], including the native `xdg_toplevel` path
//!   (`wl_surface` → `xdg_surface` → `xdg_toplevel`) and the connection-wide
//!   session it keeps alive for event dispatch.
//! - The runtime lifecycle (`init`/`run`/`quit`), the fd-based event loop and
//!   `create_event_loop_pump`.
//! - Global discovery and scale handling: `wl_compositor`, `xdg_wm_base` and the
//!   `wl_output` scale event that feeds `dpi_scale_factor()`.
//! - The protocol dispatch implementations the compositor requires (registry
//!   globals, surface enter/leave, `xdg_wm_base` ping/pong, `xdg_surface`
//!   configure ack, `xdg_toplevel` configure/close).
//! - The injectable menu **data model** and the widget-trigger queue. Neither is
//!   control construction — see the menu note at `attach_menu_bar_to_window`.
//!
//! Per-widget state is still recorded in `BackendState<WaylandHandleKind>` for
//! windows, so the ordinary state operations (text, geometry, visibility, IME,
//! accessibility, clipboard, drag and drop) remain meaningful.
//!
//! ## Menu semantics (Wayland)
//!
//! Wayland defines no menu protocol: `xdg_shell` covers toplevels and popups only.
//! `MenuBar`/`Menu`/`MenuItem` are therefore an in-process data model with
//! kind-constrained parents, textual payload, and injectable trigger events — the
//! same shape of capability the iOS backend keeps (see
//! `platform/ios/platform_impl.rs`). They must not be described as native menus,
//! and `capabilities().native_menu` reports `false` accordingly.

use crate::compat::{String, ToString, Vec};
use crate::core::ObjectId;
use crate::core::PlatformFamily;
use crate::platform::clipboard::RichClipboardBackend as _;
use crate::platform::types::{
    Platform, PlatformCapabilities, WidgetTriggerEvent, WidgetTriggerKind,
};
use crate::platform::wayland::types::{WaylandHandleKind, WaylandPlatform};

/// The frame interval this backend advances the library by, in milliseconds.
///
/// # Why this is at file scope and not inside the loop
///
/// It was a `let`-scope `const` inside the native-fd loop, so only the `run()` loop could see
/// it — and `dispatch_native_events`, the pump-callback spelling of the same tick, referenced a
/// name that was not in *its* scope at all. The module therefore did not compile whenever the
/// native Wayland path was enabled: `cargo check --features wayland-native` failed with
/// `cannot find value FRAME_INTERVAL_MS`, which no CI job ran.
///
/// Same value and same reason as the other backends' twin constants: the number handed to
/// [`crate::drive_frame`] is what makes a transition take the time the theme said it should, so
/// it must not differ between the loop and the pump callback — nor from the other hosts.
const FRAME_INTERVAL_MS: u32 = crate::platform::types::FRAME_INTERVAL_MS as u32;

fn native_buffer_layout(width: u32, height: u32) -> Option<(i32, i32)> {
    let width = i32::try_from(width.max(1)).ok()?;
    let height = i32::try_from(height.max(1)).ok()?;
    let stride = width.checked_mul(4)?;
    Some((stride, stride.checked_mul(height)?))
}

struct RunGuard<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for RunGuard<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
use wayland_client as wl_client;

#[cfg(all(feature = "wayland-native", unix_desktop))]
use wayland_protocols as wl_protocols;

// ---------------------------------------------------------------------------
// Platform trait implementation
// ---------------------------------------------------------------------------

/// The output the compositor reported, as a [`Display`](crate::platform::Display).
///
/// A Wayland client without `xdg-output` has no logical position separate from the output's
/// `geometry` event and its current `mode`; `mode pixels / scale` is the logical size, and the
/// geometry x/y is the compositor's own placement. This is a measured derivation, not a guess:
/// `None` until a `Current` mode has been reported.
#[cfg(all(feature = "wayland-native", unix_desktop))]
fn session_output(platform: &WaylandPlatform) -> Option<crate::platform::Display> {
    let guard = platform.native_session.lock().ok()?;
    let session = guard.as_ref()?;
    let state = &session.state;
    if !state.output_ready || state.output_width == 0 || state.output_height == 0 {
        return None;
    }
    let scale =
        if state.dpi_scale.is_finite() && state.dpi_scale > 0.0 { state.dpi_scale } else { 1.0 };
    let width = (state.output_width as f32 / scale).round() as u32;
    let height = (state.output_height as f32 / scale).round() as u32;
    Some(crate::platform::Display {
        id: crate::platform::DisplayId::new(1),
        bounds: crate::core::Rect::new(state.output_x, state.output_y, width, height),
        // Wayland core has no work-area concept; the output's full mode is the only answer.
        work_area: crate::core::Rect::new(state.output_x, state.output_y, width, height),
        scale,
        is_primary: true,
    })
}

impl Platform for WaylandPlatform {
    // The uniform widget-property methods are answered once, over `self.state`, by the
    // shared expansion in `platform::state_impl` rather than re-written per backend.
    crate::impl_platform_state_properties!();

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn backend_name(&self) -> &'static str {
        "wayland"
    }

    fn family(&self) -> PlatformFamily {
        PlatformFamily::Desktop
    }

    /// Reads `MemTotal` from `/proc/meminfo` via [`crate::platform::os_probes`].
    fn total_memory_mb(&self) -> Option<u64> {
        crate::platform::os_probes::total_memory_mb()
    }

    /// Reports whether any battery in `/sys/class/power_supply` is discharging.
    fn is_on_battery(&self) -> bool {
        crate::platform::os_probes::is_on_battery()
    }

    /// Samples RSS over VmSize for this process from `/proc/self/status`.
    fn process_memory_utilization(&self) -> Option<f32> {
        crate::platform::os_probes::process_memory_utilization()
    }

    /// CPU utilization has no reliable one-shot source here, so this reports `None` (see
    /// `os_probes::process_cpu_utilization`); the thread budget is a separate fact.
    fn process_cpu_utilization(&self) -> Option<f32> {
        crate::platform::os_probes::process_cpu_utilization()
    }

    /// Submits the job to the unix print spooler via [`crate::platform::os_probes`].
    fn spawn_print_job(&self, job_file: &std::path::Path) -> Result<(), String> {
        crate::platform::os_probes::spawn_print_job(job_file)
    }

    /// Wayland sessions on Linux use CUPS. The `lp`/`lpr` clients are the only
    /// thing consulted — no compositor capability is involved.
    fn has_print_support(&self) -> bool {
        crate::platform::types::unix_print_clients_available()
    }

    /// The host integrations this backend actually provides.
    ///
    /// # Why `ime` and `clipboard` track a live protocol
    ///
    /// [`PlatformCapabilities::ime`] is a promise about [`Platform::ime_bridge`] **answering for
    /// this compositor**: the object exists on every build, but the flag is true only when
    /// `zwp_text_input_manager_v3` was actually bound (B28.12). `clipboard` follows a live
    /// `wl_data_device` the same way (B28.04); without a session the backend still answers the
    /// in-process record, which is not a host clipboard and is not advertised as one.
    ///
    /// `accessibility` stays `false`: this backend publishes no AT-SPI tree, so a `true` would
    /// promise a screen-reader bridge that does not exist. The flag escapes the process through
    /// `rw_platform_capabilities()`, so a host does not offer an affordance that cannot answer.
    ///
    /// # Why `dpi_scaling` stays `true`
    ///
    /// It is the one of the three with an override behind it: [`Platform::dpi_scale_factor`]
    /// reads `GDK_SCALE` / `scale factor` / `RUST_WIDGETS_DPI_SCALE` and returns a real
    /// number. Its values come from the *environment* rather than from the compositor, which is
    /// weaker than the GTK backend's — but it is a measurement of the host, not a fabricated
    /// constant, so the flag is honest (principle #37 draws the line at a value that was never
    /// obtained, not at one obtained by a less direct route).
    ///
    /// # Why `native_menu` stays `false`
    ///
    /// Wayland has no menu protocol, so the menu tree this backend keeps is in-process data the
    /// host renders and feeds back as injected triggers. Advertising a native menu would be false.
    /// This was the only one of the five the backend had actually reasoned about before; the
    /// comment above it was true and the two beside it were not, which is what made the pair easy
    /// to miss.
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities {
            dpi_scaling: true,
            // A live `zwp_text_input_v3` exists only when the compositor advertises the
            // text-input manager (B28.12).
            ime: self.ime.available(),
            accessibility: false,
            native_menu: false,
            typed_widget_trigger: true,
            // A live `wl_data_device` is created from the session's `wl_seat` and
            // `wl_data_device_manager`; until that session exists there is no system clipboard and
            // the backend still answers the in-process record (B28.04).
            clipboard: self.clipboard.has_channel(),
            // `open_external` spawns `xdg-open`, the same handler the GTK backend uses.
            open_external: true,
            // No picker: this backend has no `xdg-desktop-portal` binding, and the portal is the
            // only way a Wayland client may present a file chooser.
            file_dialog: false,
            // `mini` compiles out the fontconfig enumerator entirely.
            system_fonts: cfg!(not(alloc_frugal)),
        }
    }

    /// Wayland does not lay system UI over a toplevel's client area.
    ///
    /// The compositor's panels and the desktop's chrome live outside the client area, so all four
    /// distances are zero — a measurement, not a fallback. `Some(zeros)` keeps the widget layer
    /// from substituting its portrait-phone default, and matches winit's Wayland backend
    /// (`PhysicalInsets::new(0, 0, 0, 0)`).
    fn safe_area_insets(
        &self,
        _window_id: ObjectId,
    ) -> Option<crate::platform::types::SafeAreaInsets> {
        Some(crate::platform::types::SafeAreaInsets { top: 0, bottom: 0, left: 0, right: 0 })
    }

    /// Hand a URL or path to `xdg-open`, the desktop's handler.
    ///
    /// The validation is shared with the other Unix backends (`OpenError::InvalidTarget` for an
    /// empty or option-shaped target), so Wayland does not grow a second rule.
    fn open_external(&self, target: &str) -> Result<(), crate::platform::OpenError> {
        crate::platform::external::spawn_handler("xdg-open", &[], target)
    }

    /// Whether `xdg-open` is on this host's `PATH`.
    fn has_external_handler(&self) -> bool {
        crate::platform::external::program_is_on_path("xdg-open")
    }

    /// No Wayland core protocol exposes a high-contrast preference.
    ///
    /// The XDG portal does (`org.freedesktop.appearance` key `contrast`), and that is what this
    /// answers when the session has one. A headless compositor has no portal, so the accessor
    /// honestly returns `None` rather than a fabricated `false`.
    fn high_contrast(&self) -> Option<bool> {
        #[cfg(all(feature = "wayland-portal", unix_desktop))]
        {
            crate::platform::wayland::portal::contrast()
        }
        #[cfg(not(all(feature = "wayland-portal", unix_desktop)))]
        {
            None
        }
    }

    /// No Wayland core protocol exposes a reduced-motion preference.
    ///
    /// The portal has no standard key for it either, so this stays `None` rather than reading a
    /// private desktop-specific name.
    fn reduce_motion(&self) -> Option<bool> {
        None
    }

    /// The desktop's colour scheme from the XDG portal (`org.freedesktop.appearance`).
    ///
    /// `Some(true)` is dark and `Some(false)` is light. A no-preference answer (`0`) and a
    /// session with no portal both return `None`.
    fn system_theme(&self) -> Option<bool> {
        #[cfg(all(feature = "wayland-portal", unix_desktop))]
        {
            crate::platform::wayland::portal::color_scheme()
        }
        #[cfg(not(all(feature = "wayland-portal", unix_desktop)))]
        {
            None
        }
    }

    /// The locale named by the process environment, cached for one second.
    ///
    /// Wayland has no locale protocol; the POSIX variables are the same source every other
    /// process on the session reads. The value is interned once and reused, so the four
    /// `std::env::var` reads and the normalization are not paid on every 250 ms environment poll
    /// (P-02/P-04).
    fn system_locale(&self) -> Option<&'static str> {
        crate::platform::locale::interned_from_environment()
    }

    /// A revision of the environment facts, derived from their current values.
    ///
    /// See [`crate::platform::locale::environment_revision`]: the shared accessor hashes the
    /// complete fact set the style snapshot reads (P-03/P-06).
    fn environment_generation(&self) -> u64 {
        crate::platform::locale::environment_revision(self)
    }

    /// The installed families from fontconfig (`fc-list`); empty when it is absent.
    #[cfg(not(alloc_frugal))]
    fn system_fonts(&self) -> Vec<crate::platform::types::SystemFont> {
        crate::platform::fonts_unix::system_fonts()
    }

    #[cfg(alloc_frugal)]
    fn system_fonts(&self) -> Vec<crate::platform::types::SystemFont> {
        Vec::new()
    }

    fn displays(&self) -> Vec<crate::platform::Display> {
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        {
            if let Some(display) = session_output(self) {
                return crate::compat::vec![display];
            }
        }
        Vec::new()
    }

    /// The one output this backend tracks is the display for every window it owns.
    fn display_of_window(&self, window_id: ObjectId) -> Option<crate::platform::DisplayId> {
        if !self.state.is_kind(window_id, WaylandHandleKind::Window) {
            return None;
        }
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        {
            if let Some(display) = session_output(self) {
                return Some(display.id);
            }
        }
        None
    }

    /// A revision bumped by `wl_output` geometry/mode/scale events.
    fn display_generation(&self) -> u64 {
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        {
            if let Ok(guard) = self.native_session.lock() {
                if let Some(session) = guard.as_ref() {
                    return session.state.output_generation;
                }
            }
        }
        0
    }

    /// Metadata of the tracked output.
    fn display_info(
        &self,
        display: crate::platform::DisplayId,
    ) -> Option<crate::platform::types::DisplayInfo> {
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        {
            let item = session_output(self)?;
            if item.id != display {
                return None;
            }
            let refresh = {
                let guard = self.native_session.lock().ok()?;
                guard.as_ref()?.state.output_refresh_mhz
            };
            Some(crate::platform::types::DisplayInfo {
                refresh_rate_mhz: refresh,
                orientation: Some(if item.bounds.width >= item.bounds.height {
                    crate::core::Orientation::Horizontal
                } else {
                    crate::core::Orientation::Vertical
                }),
                color_space: None,
                hdr: None,
            })
        }
        #[cfg(not(all(feature = "wayland-native", unix_desktop)))]
        {
            let _ = display;
            None
        }
    }

    /// The tracked output's scale, when a native session exists; environment fallback otherwise.
    fn dpi_scale_factor(&self) -> f32 {
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        {
            if let Some(display) = session_output(self) {
                return display.scale;
            }
        }
        for variable in ["GDK_SCALE", "QT_SCALE_FACTOR", "RUST_WIDGETS_DPI_SCALE"] {
            if let Ok(value) = std::env::var(variable) {
                match value.parse::<f32>() {
                    Ok(scale) if scale.is_finite() && scale > 0.0 => return scale,
                    _ => log::warn!("[Wayland] Ignoring invalid {variable} DPI scale"),
                }
            }
        }
        // Fallback: assume 96 DPI (1.0 scale factor).
        // When wayland-native feature is active, check the native session
        // for wl_output scale factor obtained from the compositor.
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        {
            if let Ok(guard) = self.native_session.lock() {
                if let Some(ref session) = *guard {
                    let scale = session.state.dpi_scale;
                    if scale.is_finite() && scale > 0.0 {
                        return scale;
                    }
                    log::warn!("[Wayland] Ignoring invalid compositor DPI scale");
                }
            }
        }
        1.0
    }

    // -----------------------------------------------------------------------
    // Initialization / lifecycle
    // -----------------------------------------------------------------------

    fn init(&self) {
        self.runtime.initialized.store(true, std::sync::atomic::Ordering::SeqCst);
        log::info!("[wayland] Platform initialized (state-only backend).");
    }

    fn run(&self) {
        self.runtime.running.store(true, std::sync::atomic::Ordering::SeqCst);
        let _running = RunGuard(&self.runtime.running);
        // Check environment to provide diagnostics about Wayland session state.
        let wayland_display =
            std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| String::from("wayland-0"));
        let xdg_session =
            std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| String::from("unknown"));
        log::info!(
            "[wayland] Platform running: XDG_SESSION_TYPE={}, WAYLAND_DISPLAY={}",
            xdg_session,
            wayland_display
        );

        // The native loop already dispatches protocol events and drives frames on this thread.
        // Starting another pump would dispatch into a different thread-local widget registry.
        #[cfg(all(feature = "wayland-native", not(alloc_frugal), unix_desktop))]
        self.run_native_event_loop();

        #[cfg(not(all(feature = "wayland-native", not(alloc_frugal), unix_desktop)))]
        while self.runtime.running.load(std::sync::atomic::Ordering::SeqCst) {
            // The library-painted path's frame loop. This used to be `sleep(16)` and nothing
            // else, so no trigger was drained and no control advanced: resizes were never
            // applied and every animation stayed frozen. Advance the frame exactly as the
            // Linux backend's state-only loop does, then block when no frame is owed.
            let outcome = crate::drive_frame(FRAME_INTERVAL_MS);
            crate::platform::frame_wait::pause_between_frames(outcome.wants_fast_cadence());
        }
    }

    fn quit(&self) -> bool {
        self.runtime.running.store(false, std::sync::atomic::Ordering::SeqCst);
        // The native loop blocks in `poll()` (and, when no session exists, in
        // `pause_between_frames`), so storing the flag alone would delay the stop until the
        // idle timeout expires. Waking the frame wait makes the request visible immediately.
        crate::platform::frame_wait::wake();
        log::info!("[wayland] Platform quit.");
        // The loop reads `running` each tick, so the request is honoured from any thread.
        true
    }

    /// Release every registry entry the backend holds for `widget_id`.
    ///
    /// Beyond the authoritative `BackendState` record, the Wayland backend keeps
    /// per-widget entries in the menu bookkeeping (`menus`: the attachment map,
    /// the menu tree and the queued triggers). All must be purged, otherwise a UI
    /// rebuilt in a create/destroy loop would leak one entry per discarded widget.
    /// Every lock is scoped to its own statement so no two guards are ever held at
    /// the same time.
    ///
    fn destroy_widget(&self, widget_id: ObjectId) -> bool {
        if let Ok(mut menus) = self.menus.lock() {
            // Both directions of the attached-bar map, the menu subtree and the queues are
            // cleared by the shared rule (PLAT-08).
            menus.purge(widget_id);
        } else {
            log::error!("[wayland] destroy_widget: menu mutex poisoned");
        }

        if !self.state.destroy_widget(widget_id) {
            return false;
        }
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        {
            let mut windows = self.native_windows.lock().unwrap_or_else(|poisoned| {
                log::error!("[wayland] native window lifecycle mutex poisoned");
                poisoned.into_inner()
            });
            if windows.live.remove(&widget_id) {
                windows.pending_destroy.push(widget_id);
            }
            drop(windows);
            let guard = match self.native_session.try_lock() {
                Ok(guard) => Some(guard),
                Err(std::sync::TryLockError::WouldBlock) => None,
                Err(std::sync::TryLockError::Poisoned(poisoned)) => {
                    log::error!(
                        "[wayland] native session mutex poisoned during window destruction"
                    );
                    Some(poisoned.into_inner())
                }
            };
            if let Some(mut guard) = guard {
                if let Some(session) = guard.as_mut() {
                    self.release_destroyed_windows(session);
                }
            }
        }
        true
    }

    fn create_window(&self, title: &str, x: i32, y: i32, width: u32, height: u32) -> ObjectId {
        if native_buffer_layout(width, height).is_none() {
            log::error!("[wayland] invalid native window dimensions: {width}x{height}");
            return 0;
        }
        // Try native Wayland surface creation when the wayland-native feature is active
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        match self.try_create_native_window(title, x, y, width, height) {
            Ok(Some(id)) => return id,
            Ok(None) => {}
            Err(()) => return 0,
        }
        // Fallback: state-only window
        self.insert_widget(WaylandHandleKind::Window, title, x, y, width, height)
    }

    // -----------------------------------------------------------------------
    // Menu system
    // -----------------------------------------------------------------------

    /// Creates the root of the in-process menu model and attaches nothing to the
    /// compositor.
    ///
    /// Wayland has no menu protocol, so this is a model node rather than a
    /// compositor object. Without this producer the consumers below
    /// (`attach_menu_bar_to_window`, `menu_add_item`, `inject_menu_trigger`) could
    /// never succeed: they all validate the parent's kind first, and no `MenuBar`
    /// was ever inserted, so each returned `false`/`0` unconditionally. That was an
    /// unfinished part of the BLUE15 migration rather than a Wayland limitation —
    /// the model is exactly the mechanism this backend is supposed to offer.
    fn create_menu_bar(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        // A menu bar hangs off a window; without one there is nothing to attach to.
        if !matches!(self.state.kind_of(parent), Some(WaylandHandleKind::Window)) {
            return 0;
        }
        let id = self.insert_widget(WaylandHandleKind::MenuBar, "", x, y, width, height);
        if let Ok(mut menus) = self.menus.lock() {
            menus.attached_menu_bar.insert(parent, id);
        } else {
            log::error!("[wayland] create_menu_bar: mutex poisoned");
        }
        id
    }

    /// Creates a dropdown `WaylandHandleKind::Menu` node under `parent`.
    ///
    /// `parent` may be a menu bar (a top-level menu) or another menu (a submenu),
    /// which is what makes arbitrarily nested menus expressible. The child link is
    /// recorded so a host walking the model can render the hierarchy.
    fn create_menu(
        &self,
        parent: ObjectId,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        if !matches!(
            self.state.kind_of(parent),
            Some(WaylandHandleKind::MenuBar | WaylandHandleKind::Menu)
        ) {
            return 0;
        }
        let id = self.insert_widget(WaylandHandleKind::Menu, text, x, y, width, height);
        if let Ok(mut menus) = self.menus.lock() {
            menus.menu_children.entry(parent).or_default().push(id);
        } else {
            log::error!("[wayland] create_menu: mutex poisoned");
        }
        id
    }

    /// Attach a menu bar to a window.
    ///
    /// Wayland has no menu protocol at all: `xdg_shell` models toplevels and
    /// popups, and neither carries menu chrome. A `MenuBar`/`Menu`/`MenuItem` here
    /// is therefore an **in-process data model**, not a control the compositor
    /// builds — which is why this method survives the BLUE15 control-construction
    /// removal while every `create_<control>` override around it does not.
    ///
    /// This is an injectable event capability: the attachment only records which
    /// menu bar belongs to which window so the host can render the menu itself and
    /// feed activations back through [`Platform::inject_menu_trigger`]. It creates
    /// nothing in the compositor. A menu bar can only be attached in-process, so
    /// `capabilities().native_menu` is advertised as `false`; claiming otherwise
    /// would be the exact lie BLUE15 removes.
    fn attach_menu_bar_to_window(&self, window: ObjectId, menu_bar: ObjectId) -> bool {
        // Both the window and the menu bar must be live widgets of the right
        // kind, otherwise the attachment map would hold an invalid pair.
        if !matches!(self.state.kind_of(window), Some(WaylandHandleKind::Window)) {
            return false;
        }
        if !matches!(self.state.kind_of(menu_bar), Some(WaylandHandleKind::MenuBar)) {
            return false;
        }
        if let Ok(mut menus) = self.menus.lock() {
            menus.attached_menu_bar.insert(window, menu_bar);
            true
        } else {
            log::error!("[wayland] attach_menu_bar_to_window: mutex poisoned");
            false
        }
    }

    fn menu_add_item(&self, parent_menu: ObjectId, text: &str, shortcut: Option<&str>) -> ObjectId {
        if !matches!(self.state.kind_of(parent_menu), Some(WaylandHandleKind::Menu)) {
            return 0;
        }
        let display = if let Some(shortcut) = shortcut {
            format!("{}\t{}", text, shortcut)
        } else {
            text.to_string()
        };
        // The item text carries the shortcut in its display form. No accelerator is
        // registered with the compositor: Wayland has no menu protocol, so the
        // library renders the text and the host routes activations back in.
        let id = self.insert_widget(WaylandHandleKind::MenuItem, &display, 0, 0, 0, 0);
        if let Ok(mut menus) = self.menus.lock() {
            menus.menu_children.entry(parent_menu).or_default().push(id);
        }
        id
    }

    fn poll_menu_triggered(&self) -> Option<ObjectId> {
        if let Ok(mut menus) = self.menus.lock() {
            menus.pending_menu_events.pop_front()
        } else {
            log::error!("[wayland] poll_menu_triggered: mutex poisoned");
            None
        }
    }

    fn inject_menu_trigger(&self, menu_item_id: ObjectId) -> bool {
        // Only a menu item may produce a menu trigger.
        if !matches!(self.state.kind_of(menu_item_id), Some(WaylandHandleKind::MenuItem)) {
            return false;
        }
        if let Ok(mut menus) = self.menus.lock() {
            menus.pending_menu_events.push_back(menu_item_id);
            true
        } else {
            log::error!("[wayland] inject_menu_trigger: mutex poisoned");
            false
        }
    }

    // -----------------------------------------------------------------------
    // Widget trigger events
    // -----------------------------------------------------------------------

    fn poll_widget_triggered(&self) -> Option<ObjectId> {
        if let Ok(mut menus) = self.menus.lock() {
            menus.pending_widget_events.pop_front().map(|e| e.widget_id)
        } else {
            log::error!("[wayland] poll_widget_triggered: mutex poisoned");
            None
        }
    }

    fn poll_widget_trigger_event(&self) -> Option<WidgetTriggerEvent> {
        if let Ok(mut menus) = self.menus.lock() {
            menus.pending_widget_events.pop_front()
        } else {
            log::error!("[wayland] poll_widget_trigger_event: mutex poisoned");
            None
        }
    }

    fn inject_widget_trigger_event(&self, widget_id: ObjectId, kind: WidgetTriggerKind) -> bool {
        if !self.state.contains_widget(widget_id) {
            return false;
        }
        if let Ok(mut menus) = self.menus.lock() {
            menus.pending_widget_events.push_back(WidgetTriggerEvent { widget_id, kind });
            true
        } else {
            log::error!("[wayland] inject_widget_trigger_event: mutex poisoned");
            false
        }
    }

    /// The window's current client size, as last reported by the host.
    ///
    /// Falls back to the size the window was created with. `None` for an id this backend
    /// does not know, so a caller can tell "no such window" from "a size I can use".
    fn window_client_size(&self, window_id: ObjectId) -> Option<(u32, u32)> {
        // Ask the control backend, which owns the window and is therefore the only
        // store that knows the size a resize reported.
        crate::window_client_size(window_id).or_else(|| self.state.window_size(window_id))
    }

    /// Reports a container's new client size and queues a `Resized` trigger.
    fn queue_resize_trigger(&self, window_id: ObjectId, width: u32, height: u32) -> bool {
        // Forward to the control backend, which owns the window and the queue the app
        // polls. Writing to the platform's own state would land in a store the host
        // never reads, because `create_window` goes through the control backend.
        crate::queue_resize_trigger(window_id, width, height)
    }

    // -----------------------------------------------------------------------
    // Widget surfaces
    // -----------------------------------------------------------------------

    /// Whether this backend can host library-painted widgets.
    ///
    /// # Why this was `false` and is now `true`
    ///
    /// This backend inherited the trait's `false` because it implemented no surface method at
    /// all — no `mount_surface`, `resize_surface`, `unmount_surface` or `invalidate_surface`. It
    /// therefore could not display a library-painted control, even though it is otherwise a
    /// complete backend: it talks to a real compositor, creates a real surface and reports its
    /// size, and its **host** feeds pointer and key input back in through the injected-trigger
    /// channel.
    ///
    /// That last clause is deliberately not "it reports input". This backend binds no
    /// `wl_seat`, so it receives no pointer or keyboard events of its own; the host application
    /// owns them and routes them to the widget layer. Saying it "reports input" attributed to
    /// the backend a capability that lives in the host, which is the same class of claim
    /// `capabilities` above had to correct for `ime`/`accessibility`.
    ///
    /// The gap was only the per-widget table. A Wayland window's pixels come from the same
    /// record-plus-queue shape every other non-desktop backend uses ([`BackendState`]), and this
    /// backend already owns a `BackendState` — so the fix is the table, not a new mechanism.
    ///
    /// # What a host does with it
    ///
    /// Mount each widget, then each frame/redraw call [`crate::take_pending_repaint`] to learn
    /// which went stale and `widget::runtime::render_frame_cached` to get its RGBA for the
    /// `wl_shm` buffer. `true` says the mount will succeed; it promises nothing about how the
    /// compositor presents the buffer.
    ///
    /// [`BackendState`]: crate::platform::state::BackendState
    fn supports_surfaces(&self) -> bool {
        true
    }

    /// Mounts a widget onto a surface this backend will present.
    ///
    /// `false` for an id this backend did not create, so a host is told rather than recorded
    /// into a table nothing can render.
    fn mount_surface(&self, _parent: ObjectId, id: ObjectId, rect: crate::core::Rect) -> bool {
        self.state.mount_surface_record(id, rect)
    }

    /// Updates the rect of a mounted surface. `false` when `id` is not mounted.
    fn resize_surface(&self, id: ObjectId, rect: crate::core::Rect) -> bool {
        self.state.resize_surface_record(id, rect)
    }

    /// Releases a mounted surface.
    fn unmount_surface(&self, id: ObjectId) -> bool {
        self.state.unmount_surface_record(id)
    }

    /// Queues a repaint for the compositor loop to pick up. `false` when `id` is unknown.
    ///
    /// A **window** id is accepted as well as a mounted surface's: the library repaints a window
    /// to reveal the ordinary children drawn into that window's frame, and answering only for
    /// mounted surfaces made those requests silent no-ops on every record-backed backend.
    fn invalidate_surface(&self, id: ObjectId) -> bool {
        self.state.record_repaint_request(id)
    }

    /// Pops the next widget awaiting a repaint.
    ///
    /// The drain half of [`Self::invalidate_surface`]: without it the queue would grow without
    /// bound and the compositor would never learn what to redraw.
    fn take_pending_repaint(&self) -> Option<ObjectId> {
        self.state.take_pending_repaint()
    }

    // -----------------------------------------------------------------------
    // Widget lifecycle operations
    // -----------------------------------------------------------------------

    // -----------------------------------------------------------------------
    // IME / Accessibility
    // -----------------------------------------------------------------------

    // -----------------------------------------------------------------------
    // Clipboard
    // -----------------------------------------------------------------------

    fn set_clipboard_text(&self, text: &str) -> bool {
        // The record keeps the last value this process wrote, so a read before the compositor
        // hands the selection back still answers what was copied; the rich backend is what
        // actually reaches the system clipboard.
        let stored = self.state.set_clipboard_text(text);
        let published = self
            .clipboard
            .set_contents(crate::platform::clipboard::ClipboardContent::Text(text.to_string()));
        stored && published
    }

    fn get_clipboard_text(&self) -> String {
        self.clipboard.text().unwrap_or_else(|| self.state.clipboard_text())
    }

    /// The `wl_data_device` clipboard backend (B28.04).
    ///
    /// Present in every build of this module; its writes fall back to the in-process record when
    /// no live session exists, which is the `capabilities().clipboard == false` case.
    fn clipboard_backend(&self) -> Option<&dyn crate::platform::clipboard::RichClipboardBackend> {
        Some(&self.clipboard)
    }

    /// A revision bumped by selection changes and by writes through this backend.
    fn clipboard_generation(&self) -> u64 {
        self.clipboard.generation()
    }

    /// The `text-input-v3` IME bridge (B28.12).
    ///
    /// Present in every build of this module; `capabilities().ime` is true only when the
    /// compositor actually advertised `zwp_text_input_manager_v3`.
    fn ime_bridge(&self) -> Option<&dyn crate::platform::ime::ImeBridge> {
        Some(&self.ime)
    }

    /// Asks the compositor for a frame callback for `window` (B28.42).
    ///
    /// The callback is delivered to [`WlCallback`]'s dispatch impl on the loop thread; this method
    /// never starts a frame loop of its own. When the session is checked out for dispatch the
    /// request is skipped — the loop is already servicing the compositor and will schedule the
    /// next frame on its own tick.
    fn pre_present_notify(&self, window: ObjectId) {
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        {
            let Ok(mut guard) = self.native_session.try_lock() else { return };
            let Some(session) = guard.as_mut() else { return };
            let Some(surface) = session.state.surfaces.get(&window).cloned() else { return };
            let qh = session.event_queue.handle();
            let _callback = surface.frame(&qh, ());
            if let Err(e) = session.event_queue.flush() {
                log::warn!("[wayland] frame request flush failed: {e}");
            }
        }
    }

    // -----------------------------------------------------------------------
    // Drag and drop
    // -----------------------------------------------------------------------
}

// ---------------------------------------------------------------------------
// Native Wayland window creation (gated by "wayland-native" feature)
// ---------------------------------------------------------------------------

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl WaylandPlatform {
    /// Run the real Wayland event loop.
    ///
    /// Blocks on the connection's socket via `prepare_read()` → `poll()` so the
    /// thread sleeps until the compositor actually sends something, instead of
    /// busy-waiting. A `poll` timeout bounds how long the loop can sit idle
    /// before re-checking the `running` flag, so `quit()` is honoured promptly
    /// even with no incoming events.
    ///
    /// Falls back to the timed polling loop when no Wayland session exists
    /// (headless CI), which keeps `run()`/`quit()` semantics identical.
    #[cfg(all(feature = "wayland-native", not(alloc_frugal), unix_desktop))]
    fn run_native_event_loop(&self) {
        use std::os::fd::AsRawFd;

        // Idle timeout: bounds quit latency when the compositor is silent.
        const IDLE_TIMEOUT_MS: i32 = 50;
        // How long the socket wait may block. A frame that owed another one shortens it to this
        // backend's frame step, so an animation is paced by the loop rather than by the idle
        // backstop (PL3-2's rule applied to the one loop whose wait is `poll`, not
        // `pause_between_frames`).
        const FAST_TIMEOUT_MS: i32 = 1;
        let mut poll_timeout_ms = FAST_TIMEOUT_MS;

        log::info!("[wayland] Entering native fd-based event loop");
        loop {
            if !self.runtime.running.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }

            // Move the session out of the mutex for this iteration so the dispatch below —
            // which runs compositor callbacks, including a close handler that may open a new
            // window — can re-enter `native_session` without deadlocking on this non-recursive
            // mutex. It is returned at the end of the iteration.
            let mut session = match CheckedOutSession::take(self) {
                Some(session) => session,
                None => {
                    // No native session yet (no window created): stay responsive to
                    // quit without spinning.
                    // The drain still runs: a trigger can be queued before a session exists
                    // (a host reporting a size for a window it manages itself), and leaving it
                    // in the queue until a session appears would delay a layout run for as long
                    // as the window is absent. See `crate::drain_triggers`.
                    //
                    // `crate::drive_frame` rather than the bare drain: the animation step has to
                    // run even in this session-less arm, or a transition that started before the
                    // window appeared would freeze instead of finishing (BLUE24 §0A.1
                    // measurement 1).
                    let outcome = crate::drive_frame(FRAME_INTERVAL_MS);
                    // Same wait entry point as every other backend: an owed frame wakes
                    // immediately, an idle loop blocks until an event or the bounded timeout.
                    // The raw `sleep(16)` was a busy-wait that also discarded the driver's
                    // "another frame owed" answer.
                    crate::platform::frame_wait::pause_between_frames(outcome.wants_fast_cadence());
                    continue;
                }
            };

            if session.owner_thread != std::thread::current().id() && !session.wrong_thread_warned {
                log::warn!(
                    "[wayland] native loop is not on the session owner thread; \
                     thread-local widget callbacks may not be delivered"
                );
                session.wrong_thread_warned = true;
            }
            self.release_destroyed_windows(&mut session);
            // Publish the checked-out session so a re-entrant `create_window` reuses this
            // connection rather than opening a second one. Cleared before the session is
            // returned to the mutex below.
            let dispatching = DispatchingSessionGuard::new(self, &mut session);

            let dispatch_session = &mut *session;
            if let Err(e) =
                dispatch_session.event_queue.dispatch_pending(&mut dispatch_session.state)
            {
                log::warn!("[wayland] dispatch failed: {e}");
            }

            // Flush any queued requests before waiting for the reply.
            if let Err(e) = session.event_queue.flush() {
                log::warn!("[wayland] flush failed: {e}");
            }

            // Block until either the socket is readable or the timeout expires.
            let dispatch_session = &mut *session;
            match dispatch_session.event_queue.prepare_read() {
                Some(read_guard) => {
                    let fd = read_guard.connection_fd().as_raw_fd();
                    let mut pollfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                    // SAFETY: `pollfd` is a valid stack local and the call touches only this thread's fd set.
                    let rc = unsafe { libc::poll(&mut pollfd, 1, poll_timeout_ms) };
                    if rc > 0 {
                        // Data available: read it, then dispatch to handlers.
                        if let Err(e) = read_guard.read() {
                            log::warn!("[wayland] read failed: {e}");
                        }
                        if let Err(e) = dispatch_session
                            .event_queue
                            .dispatch_pending(&mut dispatch_session.state)
                        {
                            log::warn!("[wayland] dispatch failed: {e}");
                        }
                    } else if rc < 0 {
                        let err = std::io::Error::last_os_error();
                        log::warn!("[wayland] poll failed: {err}");
                        crate::platform::frame_wait::pause_between_frames(false);
                    }
                    // rc == 0: idle timeout, loop to re-check `running`.
                }
                None => {
                    // Events are already buffered; drain them without blocking.
                    let _ =
                        dispatch_session.event_queue.dispatch_pending(&mut dispatch_session.state);
                }
            }

            // Return the session before running the library frame, so a frame that
            // re-enters `native_session` (positions a widget, opens a window) never
            // deadlocks on the mutex the dispatch above has already released.
            drop(dispatching);
            self.release_destroyed_windows(&mut session);
            drop(session);

            // One library frame after the protocol dispatch for this iteration.
            //
            // Without the drain, a `Resized` event queued by a host never reached a window
            // layout — the protocol events were dispatched and the library's own queue was
            // never read. Without the animation step that follows it, every hover fade and
            // caret blink was inert on this backend for the same reason it was on the
            // others (BLUE24 §0A.1 measurement 1). See `crate::drive_frame`.
            //
            // The outcome decides the next socket wait: an owed frame (or a dispatched trigger,
            // see `wants_fast_cadence`) shortens it to one millisecond; a still window returns to
            // the idle backstop. The timeout is stored for the next `poll` above, so the first
            // iteration waits one millisecond and every later one follows the previous frame's
            // demand.
            let outcome = crate::drive_frame(FRAME_INTERVAL_MS);
            poll_timeout_ms =
                if outcome.wants_fast_cadence() { FAST_TIMEOUT_MS } else { IDLE_TIMEOUT_MS };
        }
        log::info!("[wayland] Native event loop exited");
    }

    /// Dispatch pending native Wayland events.
    ///
    /// Intended to be called from an `EventLoop` native pump callback
    /// on each iteration so that Wayland protocol events are dispatched
    /// without a separate blocking `run()` loop.
    #[cfg(not(alloc_frugal))]
    pub(crate) fn dispatch_native_events(&self) {
        // Move the session out for the dispatch so a compositor callback that opens a
        // window can re-enter `native_session` without deadlocking (the same rule the
        // `run()` loop follows). Returned before the frame, which is the pump-callback
        // spelling of the same tick, animation step included.
        let Some(mut session) = CheckedOutSession::take(self) else {
            if !self.runtime.running.load(std::sync::atomic::Ordering::SeqCst) {
                crate::drive_frame(FRAME_INTERVAL_MS);
            }
            return;
        };
        if session.owner_thread != std::thread::current().id() {
            if !session.wrong_thread_warned {
                log::warn!("[wayland] native pump called outside the session owner thread");
                session.wrong_thread_warned = true;
            }
            return;
        }
        session.wrong_thread_warned = false;
        self.release_destroyed_windows(&mut session);
        let dispatching = DispatchingSessionGuard::new(self, &mut session);
        let dispatch_session = &mut *session;
        let _ = dispatch_session.event_queue.dispatch_pending(&mut dispatch_session.state);
        drop(dispatching);
        self.release_destroyed_windows(&mut session);
        drop(session);
        crate::drive_frame(FRAME_INTERVAL_MS);
    }

    /// Attempt to create a native Wayland xdg_toplevel for this window.
    /// An absent connection permits state-only creation; a failure on a live session does not.
    fn try_create_native_window(
        &self,
        title: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> Result<Option<ObjectId>, ()> {
        // An unavailable compositor permits state-only operation, unlike a broken session.
        fn connect_wayland(
            clipboard: super::clipboard::WaylandClipboard,
            ime: super::ime::WaylandIme,
        ) -> Result<Option<WaylandSession>, ()> {
            let conn = match wl_client::Connection::connect_to_env() {
                Ok(conn) => conn,
                Err(wl_client::ConnectError::NoCompositor) => {
                    log::warn!("[wayland] no compositor available");
                    return Ok(None);
                }
                Err(error) => {
                    log::error!("[wayland] failed to connect to Wayland display: {error}");
                    return Err(());
                }
            };
            let display = conn.display();
            let mut event_queue = conn.new_event_queue();
            let qh = event_queue.handle();
            let _registry = display.get_registry(&qh, ());

            clipboard.clear_channel();
            ime.clear_channel();
            let mut state = WaylandSessionState::new(clipboard, ime);
            if let Err(error) = event_queue.roundtrip(&mut state) {
                log::error!("[wayland] registry roundtrip failed: {error}");
                state.clipboard.clear_channel();
                state.ime.clear_channel();
                return Err(());
            }

            if state.compositor.is_none() {
                log::error!("[wayland] wl_compositor global not available");
                state.clipboard.clear_channel();
                state.ime.clear_channel();
                return Err(());
            }
            if state.xdg_wm_base.is_none() {
                log::error!("[wayland] xdg_wm_base global not available");
                state.clipboard.clear_channel();
                state.ime.clear_channel();
                return Err(());
            }

            log::info!("[wayland] Connected to display; compositor and xdg_wm_base bound.");
            Ok(Some(WaylandSession {
                conn,
                event_queue,
                state,
                owner_thread: std::thread::current().id(),
                wrong_thread_warned: false,
            }))
        }

        // If the event loop has the session checked out for a dispatch pass, a re-entrant
        // `create_window` (e.g. from a close handler) must reuse it: locking `native_session`
        // here would deadlock, and opening a second session would create a window whose
        // events no loop ever reads.
        let reentrant = dispatching_session(self);
        if let Some(ptr) = reentrant {
            // SAFETY: `ptr` names the session owned by `run_native_event_loop` /
            // `dispatch_native_events` on this same thread, live for the whole dispatch
            // window (the slot is cleared before the session returns to the mutex).
            let session = unsafe { &mut *ptr };
            return self.create_toplevel(session, title, x, y, width, height).map(Some);
        }

        // Obtain or create the persistent Wayland session.
        let mut guard = self.native_session.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.is_none() {
            *guard = connect_wayland(self.clipboard.clone(), self.ime.clone())?;
        }
        let Some(session) = guard.as_mut() else { return Ok(None) };
        self.create_toplevel(session, title, x, y, width, height).map(Some)
    }

    /// Creates an `xdg_toplevel` on `session` and registers it in the state backend.
    ///
    /// Split out of [`Self::try_create_native_window`] so both the lock-holding path and
    /// the re-entrant (session-checked-out) path share one toplevel construction.
    fn create_toplevel(
        &self,
        session: &mut WaylandSession,
        title: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> Result<ObjectId, ()> {
        // 5. Create wl_surface, xdg_surface, and xdg_toplevel
        let Some(compositor) = session.state.compositor.as_ref() else {
            log::error!("[wayland] cannot create a window without wl_compositor");
            return Err(());
        };
        let Some(xdg_wm_base) = session.state.xdg_wm_base.as_ref() else {
            log::error!("[wayland] cannot create a window without xdg_wm_base");
            return Err(());
        };
        if session.state.shm.is_none() {
            log::error!("[wayland] cannot map a native window without wl_shm");
            return Err(());
        }
        let qh = session.event_queue.handle();

        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = xdg_wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());

        // 6. Set window properties
        toplevel.set_title(title.to_string());
        toplevel.set_app_id("rust_widgets".to_string());
        if width > 0 && height > 0 {
            toplevel.set_min_size(width as i32, height as i32);
        }

        // 7. Commit the surface to make the compositor aware of it
        surface.commit();

        // 8. Roundtrip to process the xdg_surface.configure event
        let configured = session.event_queue.roundtrip(&mut session.state);
        self.release_destroyed_windows(session);
        if let Err(error) = configured {
            log::error!("[wayland] native window configuration failed: {error}");
            Self::release_failed_toplevel(session, &surface, &xdg_surface, &toplevel);
            return Err(());
        }

        log::info!("[wayland] Created xdg_toplevel '{}' ({}x{})", title, width, height);

        let id = self.insert_widget(WaylandHandleKind::Window, title, x, y, width, height);
        // Keep the surface so `pre_present_notify` can request a `wl_surface.frame` callback for
        // this window (B28.42). A clone shares the same protocol object.
        if !session.state.attach_placeholder_buffer(&surface, &qh, id, width, height) {
            log::error!("[wayland] failed to attach a shared-memory buffer for window {id}");
            if !self.state.destroy_widget(id) {
                log::error!("[wayland] failed to remove rejected window {id}");
            }
            Self::release_failed_toplevel(session, &surface, &xdg_surface, &toplevel);
            return Err(());
        }
        session.state.surfaces.insert(id, surface.clone());
        log::info!("[wayland] Window {} registered with state backend", id);

        record_configured_window(&mut session.state, &toplevel, id);
        session.state.native_toplevels.insert(id, (toplevel, xdg_surface));
        self.native_windows
            .lock()
            .unwrap_or_else(|poisoned| {
                log::error!("[wayland] native window lifecycle mutex poisoned");
                poisoned.into_inner()
            })
            .live
            .insert(id);

        Ok(id)
    }

    fn release_failed_toplevel(
        session: &mut WaylandSession,
        surface: &wl_client::protocol::wl_surface::WlSurface,
        xdg_surface: &wl_protocols::xdg::shell::client::xdg_surface::XdgSurface,
        toplevel: &wl_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel,
    ) {
        toplevel.destroy();
        xdg_surface.destroy();
        surface.destroy();
        if let Err(error) = session.event_queue.flush() {
            log::warn!("[wayland] failed to flush rejected window destruction: {error}");
        }
    }

    fn release_destroyed_windows(&self, session: &mut WaylandSession) {
        let pending = {
            let mut windows = self.native_windows.lock().unwrap_or_else(|poisoned| {
                log::error!("[wayland] native window lifecycle mutex poisoned");
                poisoned.into_inner()
            });
            core::mem::take(&mut windows.pending_destroy)
        };
        let had_pending = !pending.is_empty();
        for id in pending {
            if let Some((toplevel, xdg_surface)) = session.state.native_toplevels.remove(&id) {
                use wl_client::Proxy;
                session.state.configured_windows.remove(&toplevel.id());
                toplevel.destroy();
                xdg_surface.destroy();
            }
            if let Some(surface) = session.state.surfaces.remove(&id) {
                surface.destroy();
            }
            session.state.shm_surfaces.remove(&id);
        }
        if had_pending {
            if let Err(error) = session.event_queue.flush() {
                log::warn!("[wayland] failed to flush window destruction: {error}");
            }
        }
    }
}

// The session checked out by the event loop for a dispatch pass.
//
// While `run_native_event_loop` or `dispatch_native_events` is dispatching compositor events, the
// session is moved out of `native_session` so a re-entrant `create_window` (a close handler that
// opens a new window) can reach it without deadlocking on the same non-recursive mutex. This
// thread-local lets that call reuse the checked-out session instead of opening a second connection
// whose events nobody would dispatch.
//
// Written as `//` rather than `///`: a doc comment on a `thread_local!` invocation documents
// nothing, and rustdoc says so (`unused_doc_comments`) — the note belongs in the source, not in a
// doc block attached to a macro.
#[cfg(all(feature = "wayland-native", unix_desktop))]
thread_local! {
    static DISPATCHING_SESSION: core::cell::RefCell<
        Option<(*const WaylandPlatform, *mut WaylandSession)>
    > =
        const { core::cell::RefCell::new(None) };
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
fn dispatching_session(platform: &WaylandPlatform) -> Option<*mut WaylandSession> {
    DISPATCHING_SESSION.with(|slot| {
        slot.borrow().and_then(|(owner, session)| core::ptr::eq(owner, platform).then_some(session))
    })
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
struct CheckedOutSession<'a> {
    platform: &'a WaylandPlatform,
    session: Option<WaylandSession>,
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl<'a> CheckedOutSession<'a> {
    fn take(platform: &'a WaylandPlatform) -> Option<Self> {
        let session = platform
            .native_session
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()?;
        Some(Self { platform, session: Some(session) })
    }
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl core::ops::Deref for CheckedOutSession<'_> {
    type Target = WaylandSession;

    fn deref(&self) -> &Self::Target {
        self.session.as_ref().expect("checked-out session")
    }
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl core::ops::DerefMut for CheckedOutSession<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.session.as_mut().expect("checked-out session")
    }
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl Drop for CheckedOutSession<'_> {
    fn drop(&mut self) {
        let mut guard =
            self.platform.native_session.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if std::thread::panicking() && guard.is_some() {
            log::error!("[wayland] cannot restore checked-out session after panic: slot occupied");
        } else {
            *guard = self.session.take();
        }
    }
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
struct DispatchingSessionGuard(Option<(*const WaylandPlatform, *mut WaylandSession)>);

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl DispatchingSessionGuard {
    fn new(platform: &WaylandPlatform, session: &mut WaylandSession) -> Self {
        let previous = DISPATCHING_SESSION.with(|slot| {
            slot.replace(Some((platform as *const WaylandPlatform, session as *mut WaylandSession)))
        });
        Self(previous)
    }
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl Drop for DispatchingSessionGuard {
    fn drop(&mut self) {
        DISPATCHING_SESSION.with(|slot| {
            slot.replace(self.0);
        });
    }
}

/// Records that `proxy`'s configure events describe the widget `id`.
///
#[cfg(all(feature = "wayland-native", unix_desktop))]
fn record_configured_window(
    state: &mut WaylandSessionState,
    proxy: &impl wl_client::Proxy,
    id: ObjectId,
) {
    state.configured_windows.insert(proxy.id(), id);
}

/// The window to report a configure event against, if one is known.
#[cfg(all(feature = "wayland-native", unix_desktop))]
fn configured_window_id(
    state: &WaylandSessionState,
    proxy: &impl wl_client::Proxy,
) -> Option<ObjectId> {
    state.configured_windows.get(&proxy.id()).copied()
}

// ---------------------------------------------------------------------------
// Wayland session state & dispatch implementations
// ---------------------------------------------------------------------------

/// Dispatch state for the Wayland session.
/// Holds the global proxies obtained from the registry.
#[cfg(all(feature = "wayland-native", unix_desktop))]
pub(crate) struct WaylandSessionState {
    pub(crate) compositor: Option<wl_client::protocol::wl_compositor::WlCompositor>,
    pub(crate) xdg_wm_base: Option<wl_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase>,
    /// The seat the data device (and the serials `set_selection` needs) come from.
    pub(crate) seat: Option<wl_client::protocol::wl_seat::WlSeat>,
    pub(crate) seat_globals: std::vec::Vec<(u32, u32)>,
    /// Creates data sources and the data device.
    pub(crate) data_device_manager:
        Option<wl_client::protocol::wl_data_device_manager::WlDataDeviceManager>,
    pub(crate) data_device_manager_globals: std::vec::Vec<(u32, u32)>,
    /// The selection channel; only present when both globals above were bound.
    pub(crate) data_device: Option<wl_client::protocol::wl_data_device::WlDataDevice>,
    /// Bound to receive keyboard serials; the library does not route its events.
    #[allow(dead_code)]
    pub(crate) keyboard: Option<wl_client::protocol::wl_keyboard::WlKeyboard>,
    /// Bound to receive pointer serials; the library does not route its events.
    #[allow(dead_code)]
    pub(crate) pointer: Option<wl_client::protocol::wl_pointer::WlPointer>,
    /// The clipboard state shared with the platform and the data-device dispatch.
    pub(crate) clipboard: super::clipboard::WaylandClipboard,
    /// The text-input manager, when the compositor advertises `text-input-v3`.
    pub(crate) text_input_manager: Option<
        wl_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3,
    >,
    pub(crate) text_input_manager_globals: std::vec::Vec<(u32, u32)>,
    /// The seat's text-input object.
    pub(crate) text_input:
        Option<wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::ZwpTextInputV3>,
    /// The IME state shared with the platform and the text-input dispatch.
    pub(crate) ime: super::ime::WaylandIme,
    /// The `wl_surface` of every window this session created, for `pre_present_notify`.
    pub(crate) surfaces: std::collections::HashMap<u64, wl_client::protocol::wl_surface::WlSurface>,
    /// Host windows keyed by toplevel object within this session.
    configured_windows: std::collections::HashMap<wl_client::backend::ObjectId, ObjectId>,
    native_toplevels: std::collections::HashMap<
        ObjectId,
        (
            wl_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel,
            wl_protocols::xdg::shell::client::xdg_surface::XdgSurface,
        ),
    >,
    /// Shared-memory global, used to give a window a mapped buffer.
    ///
    /// A Wayland toplevel with no attached buffer is never mapped, so it never receives
    /// keyboard focus, so its `wl_data_device` never receives a `selection` event. That made the
    /// clipboard advertise a live channel it could not actually read from. A minimal opaque
    /// buffer makes the surface real for focus purposes; the library still paints through its
    /// control backend.
    pub(crate) shm: Option<wl_client::protocol::wl_shm::WlShm>,
    /// Placeholder buffers kept alive for as long as their window exists.
    pub(crate) shm_surfaces: std::collections::HashMap<u64, ShmSurface>,
    /// Bumped by every `wl_callback.done`; a frame callback landed.
    pub(crate) frame_done_generation: u64,
    /// wl_output proxy for DPI scale detection.
    pub(crate) wl_output: Option<wl_client::protocol::wl_output::WlOutput>,
    /// Logical-to-physical scale reported by the compositor. It scales the
    /// drawing surface and so the input-coordinate mapping, and is set by the
    /// `wl_output::scale` event; it stays 1.0 until then.
    pub(crate) dpi_scale: f32,
    /// The output's desktop position from `wl_output.geometry`.
    pub(crate) output_x: i32,
    /// The output's desktop position from `wl_output.geometry`.
    pub(crate) output_y: i32,
    /// The current mode's pixel width (`wl_output.mode`).
    pub(crate) output_width: u32,
    /// The current mode's pixel height (`wl_output.mode`).
    pub(crate) output_height: u32,
    /// The current mode's refresh rate in millihertz.
    pub(crate) output_refresh_mhz: Option<u32>,
    /// Whether a current mode has been reported, so a zero size is not mistaken for a display.
    pub(crate) output_ready: bool,
    /// A revision bumped by every geometry/mode/scale change, for `display_generation`.
    pub(crate) output_generation: u64,
}

/// A mapped placeholder buffer: the shm pool and buffer proxies plus the mapping to release.
#[cfg(all(feature = "wayland-native", unix_desktop))]
pub(crate) struct ShmSurface {
    _pool: wl_client::protocol::wl_shm_pool::WlShmPool,
    _buffer: wl_client::protocol::wl_buffer::WlBuffer,
    /// Address and length of the `mmap` that backs the pool. Stored as integers so the state
    /// stays `Send`; the memory is only ever unmapped in `Drop`.
    address: usize,
    len: usize,
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl Drop for ShmSurface {
    fn drop(&mut self) {
        self._buffer.destroy();
        self._pool.destroy();
        if self.address != 0 && self.len != 0 {
            // SAFETY: `address`/`len` are exactly the mapping created in
            // `attach_placeholder_buffer`, and this `Drop` runs once.
            unsafe {
                libc::munmap(self.address as *mut libc::c_void, self.len);
            }
        }
    }
}

/// A persistent Wayland session containing the connection, event queue,
/// and proxy state. Stored inside `WaylandPlatform.native_session`.
///
/// This is one object per connection, shared by every window — not a per-widget
/// registry — so no per-widget protocol object is kept here. Widgets other than the
/// window are painted by the library, so the host has nothing to create for them.
#[cfg(all(feature = "wayland-native", unix_desktop))]
pub(crate) struct WaylandSession {
    /// The Wayland connection. Must stay alive while `event_queue` is in use.
    #[allow(dead_code)]
    pub(crate) conn: wl_client::Connection,
    owner_thread: std::thread::ThreadId,
    wrong_thread_warned: bool,
    pub(crate) event_queue: wl_client::EventQueue<WaylandSessionState>,
    pub(crate) state: WaylandSessionState,
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl WaylandSessionState {
    pub(crate) fn new(
        clipboard: super::clipboard::WaylandClipboard,
        ime: super::ime::WaylandIme,
    ) -> Self {
        Self {
            compositor: None,
            xdg_wm_base: None,
            seat: None,
            seat_globals: Default::default(),
            data_device_manager: None,
            data_device_manager_globals: Default::default(),
            data_device: None,
            keyboard: None,
            pointer: None,
            clipboard,
            text_input_manager: None,
            text_input_manager_globals: Default::default(),
            text_input: None,
            ime,
            surfaces: std::collections::HashMap::new(),
            configured_windows: std::collections::HashMap::new(),
            native_toplevels: std::collections::HashMap::new(),
            shm: None,
            shm_surfaces: std::collections::HashMap::new(),
            frame_done_generation: 0,
            wl_output: None,
            dpi_scale: 1.0,
            output_x: 0,
            output_y: 0,
            output_width: 0,
            output_height: 0,
            output_refresh_mhz: None,
            output_ready: false,
            output_generation: 0,
        }
    }

    fn bind_service_globals(
        &mut self,
        registry: &wl_client::protocol::wl_registry::WlRegistry,
        qh: &wl_client::QueueHandle<Self>,
        conn: &wl_client::Connection,
    ) {
        if self.seat.is_none() {
            if let Some(&(name, version)) = self.seat_globals.first() {
                self.seat = Some(registry.bind(name, version.min(7), qh, ()));
            }
        }
        if self.data_device_manager.is_none() {
            if let Some(&(name, version)) = self.data_device_manager_globals.first() {
                self.data_device_manager = Some(registry.bind(name, version.min(3), qh, ()));
            }
        }
        if self.text_input_manager.is_none() {
            if let Some(&(name, version)) = self.text_input_manager_globals.first() {
                self.text_input_manager = Some(registry.bind(name, version.min(1), qh, ()));
            }
        }
        self.ensure_data_device(qh, conn);
        self.ensure_text_input(qh, conn);
    }

    fn remove_service_global(
        &mut self,
        name: u32,
        registry: &wl_client::protocol::wl_registry::WlRegistry,
        qh: &wl_client::QueueHandle<Self>,
        conn: &wl_client::Connection,
    ) {
        use wl_client::Proxy;

        let seat_removed = self.seat_globals.first().is_some_and(|global| global.0 == name);
        let clipboard_removed =
            self.data_device_manager_globals.first().is_some_and(|global| global.0 == name);
        let ime_removed =
            self.text_input_manager_globals.first().is_some_and(|global| global.0 == name);
        self.seat_globals.retain(|global| global.0 != name);
        self.data_device_manager_globals.retain(|global| global.0 != name);
        self.text_input_manager_globals.retain(|global| global.0 != name);

        if seat_removed || ime_removed {
            self.ime.clear_channel();
            if let Some(text_input) = self.text_input.take() {
                text_input.destroy();
            }
        }
        if seat_removed || clipboard_removed {
            self.clipboard.clear_channel();
            if let Some(device) = self.data_device.take() {
                if device.version() >= 2 {
                    device.release();
                }
            }
        }
        if seat_removed {
            if let Some(keyboard) = self.keyboard.take() {
                if keyboard.version() >= 3 {
                    keyboard.release();
                }
            }
            if let Some(pointer) = self.pointer.take() {
                if pointer.version() >= 3 {
                    pointer.release();
                }
            }
            if let Some(seat) = self.seat.take() {
                if seat.version() >= 5 {
                    seat.release();
                }
            }
        }
        if ime_removed {
            if let Some(manager) = self.text_input_manager.take() {
                manager.destroy();
            }
        }
        if clipboard_removed {
            self.data_device_manager = None;
        }
        if seat_removed || clipboard_removed || ime_removed {
            self.bind_service_globals(registry, qh, conn);
        }
    }

    /// Attaches a minimal opaque buffer so the toplevel is mapped and can take focus.
    ///
    /// # Why this is necessary for the clipboard
    ///
    /// Wayland sends `wl_data_device.selection` only to clients with keyboard focus, and a
    /// toplevel with no buffer is never mapped, so it never gets focus. Without this the backend
    /// advertised `clipboard: true` but could never read an external selection. The buffer is
    /// deliberately a flat opaque fill: the host paints controls through the control backend, and
    /// this surface exists for focus/selection semantics rather than pixels.
    fn attach_placeholder_buffer(
        &mut self,
        surface: &wl_client::protocol::wl_surface::WlSurface,
        qh: &wl_client::QueueHandle<WaylandSessionState>,
        id: ObjectId,
        width: u32,
        height: u32,
    ) -> bool {
        use std::os::fd::{AsFd, FromRawFd, OwnedFd};

        let Some(shm) = self.shm.clone() else {
            return false;
        };
        let Some((stride, size)) = native_buffer_layout(width, height) else {
            log::error!("[wayland] invalid shared-memory buffer dimensions: {width}x{height}");
            return false;
        };
        let width = width.max(1);
        let height = height.max(1);
        let len = size as usize;

        // POSIX shared memory: create a uniquely named object, unlink it immediately (the fd is
        // the only handle), size it, then map it for the compositor to read.
        let name = format!("/rw-wl-{}-{id}", std::process::id());
        let Ok(name) = std::ffi::CString::new(name) else {
            return false;
        };
        // SAFETY: the name is a valid NUL-terminated string and the flags are a valid `open`
        // combination for `shm_open`.
        let fd = unsafe {
            libc::shm_open(name.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_RDWR, 0o600)
        };
        if fd < 0 {
            log::warn!("[wayland] shm_open failed for the placeholder buffer");
            return false;
        }
        // SAFETY: `fd` is our fresh descriptor; unlinking the name after creation is the usual
        // way to make it private without leaking a filesystem entry.
        unsafe {
            libc::shm_unlink(name.as_ptr());
        }
        // SAFETY: `fd` is valid and `len` is the requested size.
        if unsafe { libc::ftruncate(fd, len as libc::off_t) } != 0 {
            // SAFETY: `fd` is owned here and not wrapped anywhere yet.
            unsafe { libc::close(fd) };
            return false;
        }
        // SAFETY: `fd` is valid, `len` > 0, and the mapping is released in `ShmSurface::drop`.
        let address = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if address == libc::MAP_FAILED {
            // SAFETY: `fd` is owned here and not wrapped anywhere yet.
            unsafe { libc::close(fd) };
            return false;
        }
        // SAFETY: the mapping is `len` bytes and writable; filling it makes the surface opaque.
        unsafe {
            core::ptr::write_bytes(address as *mut u8, 0xFF, len);
        }
        // SAFETY: `fd` is a fresh descriptor whose ownership moves into `OwnedFd` exactly once.
        let owned = unsafe { OwnedFd::from_raw_fd(fd) };
        let pool = shm.create_pool(owned.as_fd(), len as i32, qh, ());
        let buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            stride,
            wl_client::protocol::wl_shm::Format::Argb8888,
            qh,
            (),
        );
        surface.attach(Some(&buffer), 0, 0);
        surface.damage(0, 0, width as i32, height as i32);
        surface.commit();
        self.shm_surfaces.insert(
            id,
            ShmSurface { _pool: pool, _buffer: buffer, address: address as usize, len },
        );
        log::debug!("[wayland] attached placeholder buffer {width}x{height} for window {id}");
        true
    }

    /// Creates the `wl_data_device` once both the seat and the manager are known.
    ///
    /// The registry may deliver either global first, so both arms call this after binding; it is
    /// idempotent and does nothing until the pair exists.
    fn ensure_data_device(
        &mut self,
        qh: &wl_client::QueueHandle<WaylandSessionState>,
        conn: &wl_client::Connection,
    ) {
        if self.data_device.is_some() {
            return;
        }
        let (Some(manager), Some(seat)) = (self.data_device_manager.as_ref(), self.seat.as_ref())
        else {
            return;
        };
        let device = manager.get_data_device(seat, qh, ());
        self.clipboard.attach_channel(manager.clone(), device.clone(), qh.clone(), conn.clone());
        self.data_device = Some(device);
        log::info!("[wayland] clipboard: wl_data_device created");
    }

    /// Binds the seat's input objects so their serials can gate `set_selection`.
    fn bind_seat_input(
        &mut self,
        qh: &wl_client::QueueHandle<WaylandSessionState>,
        capabilities: wl_client::WEnum<wl_client::protocol::wl_seat::Capability>,
    ) {
        use wl_client::Proxy;
        let wl_client::WEnum::Value(capabilities) = capabilities else {
            return;
        };
        let Some(seat) = self.seat.as_ref() else { return };
        if capabilities.contains(wl_client::protocol::wl_seat::Capability::Keyboard)
            && self.keyboard.is_none()
        {
            self.keyboard = Some(seat.get_keyboard(qh, ()));
        } else if !capabilities.contains(wl_client::protocol::wl_seat::Capability::Keyboard) {
            if let Some(keyboard) = self.keyboard.take() {
                if keyboard.version() >= 3 {
                    keyboard.release();
                }
            }
        }
        if capabilities.contains(wl_client::protocol::wl_seat::Capability::Pointer)
            && self.pointer.is_none()
        {
            self.pointer = Some(seat.get_pointer(qh, ()));
        } else if !capabilities.contains(wl_client::protocol::wl_seat::Capability::Pointer) {
            if let Some(pointer) = self.pointer.take() {
                if pointer.version() >= 3 {
                    pointer.release();
                }
            }
        }
        if self.keyboard.is_none() && self.pointer.is_none() {
            self.clipboard.clear_input_serial();
        }
    }

    /// Creates the `zwp_text_input_v3` once the manager and seat are both known.
    fn ensure_text_input(
        &mut self,
        qh: &wl_client::QueueHandle<WaylandSessionState>,
        conn: &wl_client::Connection,
    ) {
        if self.text_input.is_some() {
            return;
        }
        let (Some(manager), Some(seat)) = (self.text_input_manager.as_ref(), self.seat.as_ref())
        else {
            return;
        };
        let text_input = super::ime::create_text_input(&self.ime, manager, seat, qh, conn);
        self.text_input = Some(text_input);
        log::info!("[wayland] IME: text-input-v3 object created");
    }
}

// ---------------------------------------------------------------------------
// EventLoop native pump integration
// ---------------------------------------------------------------------------

/// Create a native platform event pump for the Wayland backend.
///
/// Returns a closure suitable for `EventLoop::set_native_pump()`.
/// When called, it looks up the global `WaylandPlatform` singleton and
/// dispatches pending Wayland events through `dispatch_pending()`.
///
/// Returns `None` if the active platform is not Wayland.
#[cfg(all(feature = "wayland-native", not(alloc_frugal), unix_desktop))]
pub fn create_event_loop_pump() -> Option<Box<dyn Fn() + Send + Sync>> {
    let platform = crate::platform::runtime::get_platform();
    let wayland = platform.as_any().downcast_ref::<WaylandPlatform>()?;
    Some(Box::new(move || {
        wayland.dispatch_native_events();
    }))
}

// --- Registry global discovery ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_registry::WlRegistry, ()> for WaylandSessionState {
    fn event(
        state: &mut Self,
        registry: &wl_client::protocol::wl_registry::WlRegistry,
        event: wl_client::protocol::wl_registry::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::protocol::wl_registry::Event;
        if let Event::Global { name, interface, version } = event {
            log::debug!(
                "[wayland] Registry global: interface='{}', version={}",
                interface,
                version
            );
            match interface.as_str() {
                "wl_compositor" => {
                    let comp = registry
                        .bind::<wl_client::protocol::wl_compositor::WlCompositor, _, _>(
                            name,
                            version.min(4),
                            _qh,
                            (),
                        );
                    state.compositor = Some(comp);
                    log::info!("[wayland] Bound wl_compositor (v{})", version);
                }
                "xdg_wm_base" => {
                    let xdg = registry
                        .bind::<wl_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase, _, _>(
                            name,
                            version.min(6),
                            _qh,
                            (),
                        );
                    state.xdg_wm_base = Some(xdg);
                    log::info!("[wayland] Bound xdg_wm_base (v{})", version);
                }
                "wl_output" => {
                    let output = registry.bind::<wl_client::protocol::wl_output::WlOutput, _, _>(
                        name,
                        version.min(4),
                        _qh,
                        (),
                    );
                    state.wl_output = Some(output);
                    log::info!("[wayland] Bound wl_output (v{})", version);
                }
                "wl_seat" => {
                    state.seat_globals.push((name, version));
                    state.bind_service_globals(registry, _qh, _conn);
                }
                "wl_shm" => {
                    let shm = registry.bind::<wl_client::protocol::wl_shm::WlShm, _, _>(
                        name,
                        version.min(1),
                        _qh,
                        (),
                    );
                    state.shm = Some(shm);
                    log::info!("[wayland] Bound wl_shm (v{})", version);
                }
                "wl_data_device_manager" => {
                    state.data_device_manager_globals.push((name, version));
                    state.bind_service_globals(registry, _qh, _conn);
                }
                "zwp_text_input_manager_v3" => {
                    state.text_input_manager_globals.push((name, version));
                    state.bind_service_globals(registry, _qh, _conn);
                }
                _ => { /* Other globals need no special handling */ }
            }
        } else if let Event::GlobalRemove { name } = event {
            state.remove_service_global(name, registry, _qh, _conn);
        }
    }
}

// --- wl_compositor (no events) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_compositor::WlCompositor, ()>
    for WaylandSessionState
{
    fn event(
        _state: &mut Self,
        _proxy: &wl_client::protocol::wl_compositor::WlCompositor,
        _event: wl_client::protocol::wl_compositor::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        // wl_compositor has no server-to-client events.
    }
}

// --- wl_output (handle scale events for DPI detection) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_output::WlOutput, ()> for WaylandSessionState {
    fn event(
        state: &mut Self,
        _proxy: &wl_client::protocol::wl_output::WlOutput,
        event: wl_client::protocol::wl_output::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::protocol::wl_output::Event;
        match event {
            Event::Scale { factor } => {
                state.dpi_scale = factor as f32;
                state.output_generation = state.output_generation.wrapping_add(1);
                log::info!("[wayland] wl_output scale factor: {} (DPI: {})", factor, factor * 96);
            }
            Event::Geometry { x, y, .. } => {
                state.output_x = x;
                state.output_y = y;
                state.output_generation = state.output_generation.wrapping_add(1);
            }
            Event::Mode { flags, width, height, refresh } => {
                if matches!(
                    flags,
                    wayland_client::WEnum::Value(
                        wayland_client::protocol::wl_output::Mode::Current
                    )
                ) {
                    state.output_width = width.max(0) as u32;
                    state.output_height = height.max(0) as u32;
                    state.output_refresh_mhz = (refresh > 0).then_some(refresh as u32);
                    state.output_ready = true;
                    state.output_generation = state.output_generation.wrapping_add(1);
                }
            }
            Event::Done => {
                log::trace!("[wayland] wl_output done");
            }
            Event::Name { .. } | Event::Description { .. } => {
                log::trace!("[wayland] wl_output event: {:?}", event);
            }
            _ => {
                log::trace!("[wayland] wl_output unhandled event: {:?}", event);
            }
        }
    }
}

// --- wl_shm / wl_shm_pool / wl_buffer (placeholder mapping) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_shm::WlShm, ()> for WaylandSessionState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_client::protocol::wl_shm::WlShm,
        _event: wl_client::protocol::wl_shm::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        log::trace!("[wayland] wl_shm event: {_event:?}");
    }
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_shm_pool::WlShmPool, ()> for WaylandSessionState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_client::protocol::wl_shm_pool::WlShmPool,
        _event: wl_client::protocol::wl_shm_pool::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
    }
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_buffer::WlBuffer, ()> for WaylandSessionState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_client::protocol::wl_buffer::WlBuffer,
        event: wl_client::protocol::wl_buffer::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        log::trace!("[wayland] wl_buffer event: {event:?}");
    }
}

// --- wl_surface (surface enter/leave events) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_surface::WlSurface, ()> for WaylandSessionState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_client::protocol::wl_surface::WlSurface,
        _event: wl_client::protocol::wl_surface::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        // wl_surface events (enter/leave/frame/etc.) are logged but not acted upon:
        // the compositor side of a surface needs no bookkeeping here.
        log::trace!("[wayland] wl_surface event: {:?}", _event);
    }
}

// --- wl_seat (bind keyboard/pointer for serials) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_seat::WlSeat, ()> for WaylandSessionState {
    fn event(
        state: &mut Self,
        proxy: &wl_client::protocol::wl_seat::WlSeat,
        event: wl_client::protocol::wl_seat::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::protocol::wl_seat::Event;
        use wl_client::Proxy;
        if state.seat.as_ref().is_none_or(|seat| seat.id() != proxy.id()) {
            return;
        }
        match event {
            Event::Capabilities { capabilities } => state.bind_seat_input(qh, capabilities),
            Event::Name { name } => log::debug!("[wayland] seat name: {name}"),
            _ => log::trace!("[wayland] wl_seat event: {:?}", event),
        }
    }
}

// --- wl_keyboard (serial only; the host owns input routing) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_keyboard::WlKeyboard, ()> for WaylandSessionState {
    fn event(
        state: &mut Self,
        proxy: &wl_client::protocol::wl_keyboard::WlKeyboard,
        event: wl_client::protocol::wl_keyboard::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::protocol::wl_keyboard::Event;
        use wl_client::Proxy;
        if state.keyboard.as_ref().is_none_or(|keyboard| keyboard.id() != proxy.id()) {
            return;
        }
        match event {
            Event::Key { serial, .. } => state.clipboard.note_serial(serial),
            Event::Enter { serial, surface, .. } => {
                state.clipboard.note_serial(serial);
                // PL2-01: a keyboard `enter` is the compositor saying this window became the
                // active one. The library's `ACTIVE_WINDOW` mirror is fed only by this
                // notification, so without it `App::active_window()` answered `None` forever.
                if let Some(host) = window_id_for_surface(state, &surface) {
                    if let Some(window) = crate::widget::runtime::widget_id_for_host_window(host) {
                        crate::platform::window_control::notify_window_focus(window, true);
                    } else {
                        log::warn!("[wayland] keyboard enter for unmapped host window {host}");
                    }
                }
            }
            Event::Leave { serial, surface } => {
                state.clipboard.note_serial(serial);
                if let Some(host) = window_id_for_surface(state, &surface) {
                    if let Some(window) = crate::widget::runtime::widget_id_for_host_window(host) {
                        crate::platform::window_control::notify_window_focus(window, false);
                    } else {
                        log::warn!("[wayland] keyboard leave for unmapped host window {host}");
                    }
                }
            }
            _ => log::trace!("[wayland] wl_keyboard event: {:?}", event),
        }
    }
}

/// The window this session created for `surface`, for translating focus notifications.
#[cfg(all(feature = "wayland-native", unix_desktop))]
fn window_id_for_surface(
    state: &WaylandSessionState,
    surface: &wl_client::protocol::wl_surface::WlSurface,
) -> Option<ObjectId> {
    // `id()` and `protocol_id()` are trait methods, not inherent ones. Without this import the
    // function compiled only where the wayland backend is compiled out, so `--features
    // wayland-native` failed with `no method named id` — the PL2-01 focus wiring never built on
    // its own target. The import is local because every other use here names the protocol modules
    // directly.
    use wl_client::Proxy as _;
    let target = surface.id().protocol_id();
    state
        .surfaces
        .iter()
        .find_map(|(window, known)| (known.id().protocol_id() == target).then_some(*window))
}

// --- wl_pointer (serial only; the host owns input routing) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_pointer::WlPointer, ()> for WaylandSessionState {
    fn event(
        state: &mut Self,
        proxy: &wl_client::protocol::wl_pointer::WlPointer,
        event: wl_client::protocol::wl_pointer::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::protocol::wl_pointer::Event;
        use wl_client::Proxy;
        if state.pointer.as_ref().is_none_or(|pointer| pointer.id() != proxy.id()) {
            return;
        }
        match event {
            Event::Enter { serial, .. } | Event::Button { serial, .. } => {
                state.clipboard.note_serial(serial);
            }
            _ => log::trace!("[wayland] wl_pointer event: {:?}", event),
        }
    }
}

// --- wl_data_device_manager (no events) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_data_device_manager::WlDataDeviceManager, ()>
    for WaylandSessionState
{
    fn event(
        _state: &mut Self,
        _proxy: &wl_client::protocol::wl_data_device_manager::WlDataDeviceManager,
        _event: wl_client::protocol::wl_data_device_manager::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        // `wl_data_device_manager` has no server-to-client events.
    }
}

// --- wl_data_device (selection offers) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_data_device::WlDataDevice, ()>
    for WaylandSessionState
{
    fn event(
        state: &mut Self,
        proxy: &wl_client::protocol::wl_data_device::WlDataDevice,
        event: wl_client::protocol::wl_data_device::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::protocol::wl_data_device::Event;
        use wl_client::Proxy;
        if state.data_device.as_ref().is_none_or(|device| device.id() != proxy.id()) {
            if let Event::DataOffer { id } = event {
                id.destroy();
            }
            return;
        }
        match event {
            Event::DataOffer { id } => state.clipboard.note_offer(id),
            Event::Selection { id } => state.clipboard.note_selection(id),
            Event::Enter { id, .. } => state.clipboard.note_drag_enter(id),
            Event::Leave => state.clipboard.note_drag_leave(),
            // Drag-and-drop has its own host-supplied `DropEvent`; the pointer-focused offers are
            // not selection changes and must not replace the clipboard.
            Event::Motion { .. } | Event::Drop => {
                log::trace!("[wayland] wl_data_device dnd event: {:?}", event)
            }
            _ => log::trace!("[wayland] wl_data_device event: {:?}", event),
        }
    }

    // A `selection`/`data_offer` event creates a child `wl_data_offer`. Without this override
    // the generated default panics ("Missing event_created_child specialization"), which is
    // exactly what a real compositor hit as soon as it delivered an external selection.
    wl_client::event_created_child!(WaylandSessionState, wl_client::protocol::wl_data_device::WlDataDevice, [
        0 => (wl_client::protocol::wl_data_offer::WlDataOffer, ()),
    ]);
}

// --- wl_data_offer (advertised MIME types) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_data_offer::WlDataOffer, ()>
    for WaylandSessionState
{
    fn event(
        state: &mut Self,
        proxy: &wl_client::protocol::wl_data_offer::WlDataOffer,
        event: wl_client::protocol::wl_data_offer::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::protocol::wl_data_offer::Event;
        match event {
            Event::Offer { mime_type } => state.clipboard.note_mime(proxy, &mime_type),
            _ => log::trace!("[wayland] wl_data_offer event: {:?}", event),
        }
    }
}

// --- wl_data_source (serve the selection) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_data_source::WlDataSource, ()>
    for WaylandSessionState
{
    fn event(
        state: &mut Self,
        proxy: &wl_client::protocol::wl_data_source::WlDataSource,
        event: wl_client::protocol::wl_data_source::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::protocol::wl_data_source::Event;
        match event {
            Event::Send { mime_type, fd } => state.clipboard.serve(proxy, &mime_type, fd),
            Event::Cancelled => {
                log::debug!("[wayland] clipboard: selection was replaced");
                state.clipboard.cancel_source(proxy);
            }
            Event::Target { mime_type } => {
                log::trace!("[wayland] clipboard: target {mime_type:?}");
            }
            _ => log::trace!("[wayland] wl_data_source event: {:?}", event),
        }
    }
}

// --- zwp_text_input_manager_v3 (no events) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl
    wl_client::Dispatch<
        wl_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        (),
    > for WaylandSessionState
{
    fn event(
        _state: &mut Self,
        _proxy: &wl_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        _event: wl_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        // The manager has no server-to-client events.
    }
}

// --- zwp_text_input_v3 (composition and commit) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl
    wl_client::Dispatch<
        wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::ZwpTextInputV3,
        (),
    > for WaylandSessionState
{
    fn event(
        state: &mut Self,
        proxy: &wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::ZwpTextInputV3,
        event: wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::Proxy;
        use wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::Event;
        if state.text_input.as_ref().is_none_or(|input| input.id() != proxy.id()) {
            return;
        }
        match event {
            Event::Enter { .. } => state.ime.set_active(true),
            Event::Leave { .. } => state.ime.set_active(false),
            Event::PreeditString { text, cursor_begin, cursor_end } => {
                state.ime.queue_preedit(text.unwrap_or_default(), cursor_begin, cursor_end);
            }
            Event::CommitString { text } => {
                state.ime.queue_commit(text.unwrap_or_default());
            }
            Event::Done { serial } => state.ime.done(serial),
            Event::DeleteSurroundingText { before_length, after_length } => {
                state.ime.queue_delete_surrounding(before_length, after_length);
            }
            _ => log::trace!("[wayland] text-input unhandled event: {:?}", event),
        }
    }
}

// --- wl_callback (frame presented) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_client::protocol::wl_callback::WlCallback, ()> for WaylandSessionState {
    fn event(
        state: &mut Self,
        _proxy: &wl_client::protocol::wl_callback::WlCallback,
        event: wl_client::protocol::wl_callback::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_client::protocol::wl_callback::Event;
        if let Event::Done { callback_data } = event {
            state.frame_done_generation = state.frame_done_generation.wrapping_add(1);
            log::trace!("[wayland] frame presented (callback_data={callback_data})");
        }
    }
}

// --- xdg_wm_base (handle ping events) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase, ()>
    for WaylandSessionState
{
    fn event(
        _state: &mut Self,
        proxy: &wl_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase,
        event: <wl_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase as wl_client::Proxy>::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_protocols::xdg::shell::client::xdg_wm_base::Event;
        if let Event::Ping { serial } = event {
            proxy.pong(serial);
            log::trace!("[wayland] xdg_wm_base ping/pong (serial={})", serial);
        }
    }
}

// --- xdg_surface (acknowledge configure events) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_protocols::xdg::shell::client::xdg_surface::XdgSurface, ()>
    for WaylandSessionState
{
    fn event(
        _state: &mut Self,
        proxy: &wl_protocols::xdg::shell::client::xdg_surface::XdgSurface,
        event: <wl_protocols::xdg::shell::client::xdg_surface::XdgSurface as wl_client::Proxy>::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_protocols::xdg::shell::client::xdg_surface::Event;
        if let Event::Configure { serial } = event {
            proxy.ack_configure(serial);
            log::trace!("[wayland] xdg_surface configure ack (serial={})", serial);
        }
    }
}

// --- xdg_toplevel (handle configure / close) ---

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl wl_client::Dispatch<wl_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel, ()>
    for WaylandSessionState
{
    fn event(
        state: &mut Self,
        proxy: &wl_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel,
        event: <wl_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel as wl_client::Proxy>::Event,
        _data: &(),
        _conn: &wl_client::Connection,
        _qh: &wl_client::QueueHandle<WaylandSessionState>,
    ) {
        use wl_protocols::xdg::shell::client::xdg_toplevel::Event;
        match event {
            Event::Configure { width, height, states } => {
                log::trace!(
                    "[wayland] xdg_toplevel configure: {}x{}, states={:?}",
                    width,
                    height,
                    states
                );
                // The compositor told us the new size — this is Wayland's equivalent of
                // a user dragging the window edge, so it must reach the layout. A zero
                // dimension means "you choose", not a real size, so it is not reported.
                //
                // `proxy` is the toplevel the compositor named, so the id is looked up
                // from *this* window rather than from a single remembered one.
                //
                // PL2-01: xdg-shell reports size only. A toplevel's absolute origin is the
                // compositor's business, so there is no move notification to forward and
                // `notify_window_moved` is deliberately not called — the position mirror keeps the
                // last value the host set rather than a guess. `Platform::reports_window_moves`
                // answers `false` here, which is how a host tells this apart from "not moved".
                if width > 0 && height > 0 {
                    if let Some(host) = configured_window_id(state, proxy) {
                        if let Some(window) =
                            crate::widget::runtime::widget_id_for_host_window(host)
                        {
                            if !crate::queue_resize_trigger(window, width as u32, height as u32) {
                                log::warn!("[wayland] resize rejected for window widget {window}");
                            }
                        } else {
                            log::warn!("[wayland] configure for unmapped host window {host}");
                        }
                    }
                }
            }
            Event::Close => {
                // The compositor asked this window to close (the user clicked the title-bar close
                // button, or the compositor is shutting down). This must be **honoured**, not merely
                // logged: without a consumer, clicking close left the window on screen and the
                // library running, so the close was a dead end from the user's point of view.
                //
                // The library's one close path is `crate::close_widget`, which emits the widget's
                // `closed` signal so every `on_close`/`events:{"closed":…}` handler fires, exactly
                // as the Win32 `WM_CLOSE` arm does. The id is resolved from *this* toplevel's proxy
                // rather than from a single remembered window, so a multi-window app closes the
                // window the compositor named.
                if let Some(window_id) = configured_window_id(state, proxy)
                    .and_then(crate::widget::runtime::widget_id_for_host_window)
                {
                    // PL2-01: a close is a proposal, exactly as it is on the other backends — the
                    // host's close handler and a consuming `WindowCloseRequest` may refuse it.
                    if !crate::platform::window_control::request_window_close(window_id) {
                        log::debug!(
                            "[wayland] close for window widget {window_id} refused by the host"
                        );
                    } else if !crate::close_widget(window_id) {
                        log::error!(
                            "[wayland] close requested for window widget {window_id}, which is not \
                             a live widget; no close callback was run"
                        );
                    }
                } else {
                    // An unregistered toplevel: the compositor named a window this backend does not
                    // track. Reported rather than ignored, because a close that runs nothing is the
                    // silent failure this arm exists to remove.
                    log::warn!(
                        "[wayland] close requested for an unregistered xdg_toplevel; no window \
                         callback was run"
                    );
                }
            }
            Event::ConfigureBounds { .. } | Event::WmCapabilities { .. } => {
                log::trace!("[wayland] xdg_toplevel event: {:?}", event);
            }
            _ => {
                log::trace!("[wayland] xdg_toplevel unhandled event: {:?}", event);
            }
        }
    }
}

#[cfg(all(test, not(alloc_frugal)))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use wayland_client::{Connection, Dispatch, Proxy};
    use wayland_protocols::xdg::shell::client::xdg_toplevel::{Event, XdgToplevel};

    fn native_window_fixture() -> (
        WaylandPlatform,
        ObjectId,
        wl_client::protocol::wl_surface::WlSurface,
        wl_protocols::xdg::shell::client::xdg_surface::XdgSurface,
        XdgToplevel,
        UnixStream,
    ) {
        let platform = WaylandPlatform::new();
        let host = platform.insert_widget(WaylandHandleKind::Window, "window", 0, 0, 100, 80);
        let (client, server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let surface =
            registry.bind::<wl_client::protocol::wl_surface::WlSurface, _, _>(1, 1, &qh, ());
        let xdg_surface = registry
            .bind::<wl_protocols::xdg::shell::client::xdg_surface::XdgSurface, _, _>(2, 1, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        let mut state = WaylandSessionState::new(platform.clipboard.clone(), platform.ime.clone());
        state.surfaces.insert(host, surface.clone());
        record_configured_window(&mut state, &toplevel, host);
        state.native_toplevels.insert(host, (toplevel.clone(), xdg_surface.clone()));
        platform.native_windows.lock().expect("native window lock").live.insert(host);
        *platform.native_session.lock().expect("native session lock") = Some(WaylandSession {
            conn,
            event_queue: queue,
            state,
            owner_thread: std::thread::current().id(),
            wrong_thread_warned: false,
        });
        (platform, host, surface, xdg_surface, toplevel, server)
    }

    #[test]
    fn destroying_a_native_window_releases_its_session_objects() {
        let (platform, host, surface, xdg_surface, toplevel, _server) = native_window_fixture();
        assert!(platform.destroy_widget(host));
        assert!(!platform.destroy_widget(host), "destroy must not succeed twice");
        let guard = platform.native_session.lock().expect("native session lock");
        let state = &guard.as_ref().expect("native session").state;
        assert!(!state.surfaces.contains_key(&host), "destroyed surface remains registered");
        assert!(!state.native_toplevels.contains_key(&host));
        assert_eq!(configured_window_id(state, &toplevel), None);
        assert!(!surface.is_alive(), "destroyed surface remains alive");
        assert!(!xdg_surface.is_alive(), "destroyed xdg_surface remains alive");
        assert!(!toplevel.is_alive(), "destroyed toplevel remains alive");
    }

    #[test]
    fn invalid_native_window_buffer_dimensions_are_rejected() {
        let (platform, _host, surface, _xdg_surface, _toplevel, _server) = native_window_fixture();
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            let qh = session.event_queue.handle();
            let registry = session.conn.display().get_registry(&qh, ());
            session.state.shm =
                Some(registry.bind::<wl_client::protocol::wl_shm::WlShm, _, _>(4, 1, &qh, ()));
            assert!(!session.state.attach_placeholder_buffer(&surface, &qh, 123, u32::MAX, 1));
            assert!(!session.state.attach_placeholder_buffer(&surface, &qh, 124, 1, u32::MAX));
            assert!(!session.state.attach_placeholder_buffer(&surface, &qh, 125, 65536, 65536));
        }
        assert_eq!(platform.create_window("invalid", 0, 0, u32::MAX, 1), 0);
        assert_eq!(platform.create_window("invalid", 0, 0, 1, u32::MAX), 0);
        assert_eq!(platform.create_window("invalid", 0, 0, 65536, 65536), 0);
        assert_eq!(native_buffer_layout(536_870_911, 1), Some((2_147_483_644, 2_147_483_644)));
        assert_eq!(native_buffer_layout(536_870_912, 1), None);
        assert_eq!(native_buffer_layout(16_384, 32_767), Some((65_536, 2_147_418_112)));
        assert_eq!(native_buffer_layout(16_384, 32_768), None);
    }

    #[test]
    fn failed_native_window_roundtrip_does_not_create_state_only_window() {
        let (platform, _host, _surface, _xdg_surface, _toplevel, server) = native_window_fixture();
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            let qh = session.event_queue.handle();
            let registry = session.conn.display().get_registry(&qh, ());
            session.state.compositor =
                Some(registry.bind::<wl_client::protocol::wl_compositor::WlCompositor, _, _>(
                    4,
                    1,
                    &qh,
                    (),
                ));
            session.state.xdg_wm_base = Some(
                registry.bind::<wl_protocols::xdg::shell::client::xdg_wm_base::XdgWmBase, _, _>(
                    5,
                    1,
                    &qh,
                    (),
                ),
            );
            session.state.shm =
                Some(registry.bind::<wl_client::protocol::wl_shm::WlShm, _, _>(6, 1, &qh, ()));
        }
        server.shutdown(std::net::Shutdown::Both).expect("disconnect compositor");
        assert_eq!(platform.create_window("disconnected", 0, 0, 80, 60), 0);
    }

    #[test]
    fn failed_initial_wayland_roundtrip_does_not_create_state_only_window() {
        const CHILD: &str = "RW_TEST_WAYLAND_FAILED_INITIAL_ROUNDTRIP";
        if std::env::var_os(CHILD).is_some() {
            let platform = WaylandPlatform::new();
            assert_eq!(platform.create_window("disconnected", 0, 0, 80, 60), 0);
            assert!(!platform.capabilities().clipboard);
            assert!(!platform.capabilities().ime);
            return;
        }

        let directory = tempfile::tempdir().expect("private runtime directory");
        let listener =
            std::os::unix::net::UnixListener::bind(directory.path().join("wayland-test"))
                .expect("private Wayland socket");
        let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "platform::wayland::platform_impl::tests::failed_initial_wayland_roundtrip_does_not_create_state_only_window",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("XDG_RUNTIME_DIR", directory.path())
            .env("WAYLAND_DISPLAY", "wayland-test")
            .env_remove("WAYLAND_SOCKET")
            .spawn()
            .expect("launch isolated Wayland client");
        let (connection, _) = listener.accept().expect("accept Wayland client");
        drop(connection);
        assert!(child.wait().expect("wait for isolated client").success());
    }

    #[test]
    fn invalid_wayland_socket_does_not_create_state_only_window() {
        const CHILD: &str = "RW_TEST_WAYLAND_INVALID_SOCKET";
        if std::env::var_os(CHILD).is_some() {
            let platform = WaylandPlatform::new();
            assert_eq!(platform.create_window("invalid socket", 0, 0, 80, 60), 0);
            return;
        }
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "platform::wayland::platform_impl::tests::invalid_wayland_socket_does_not_create_state_only_window",
            ])
            .env(CHILD, "1")
            .env("WAYLAND_SOCKET", "not-a-file-descriptor")
            .status()
            .expect("run isolated Wayland client");
        assert!(status.success());
    }

    #[test]
    fn missing_required_wayland_global_clears_attached_service_channels() {
        use std::io::{Read, Write};

        const CHILD: &str = "RW_TEST_WAYLAND_MISSING_GLOBAL";
        if std::env::var_os(CHILD).is_some() {
            let platform = WaylandPlatform::new();
            assert_eq!(platform.create_window("missing global", 0, 0, 80, 60), 0);
            let capabilities = platform.capabilities();
            assert_eq!(
                (capabilities.clipboard, capabilities.ime),
                (false, false),
                "service channels survived rejection"
            );
            return;
        }

        for supplied_global in ["wl_compositor", "xdg_wm_base"] {
            let directory = tempfile::tempdir().expect("private runtime directory");
            let listener =
                std::os::unix::net::UnixListener::bind(directory.path().join("wayland-test"))
                    .expect("private Wayland socket");
            let mut child =
                std::process::Command::new(std::env::current_exe().expect("test binary"))
                    .args([
                        "--exact",
                        "platform::wayland::platform_impl::tests::missing_required_wayland_global_clears_attached_service_channels",
                        "--nocapture",
                    ])
                    .env(CHILD, supplied_global)
                    .env("XDG_RUNTIME_DIR", directory.path())
                    .env("WAYLAND_DISPLAY", "wayland-test")
                    .env_remove("WAYLAND_SOCKET")
                    .spawn()
                    .expect("launch isolated Wayland client");
            let (mut connection, _) = listener.accept().expect("accept Wayland client");
            connection
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .expect("set read timeout");
            let mut request = [0u8; 12];
            connection.read_exact(&mut request).expect("registry request");
            assert_eq!(u32::from_ne_bytes(request[0..4].try_into().unwrap()), 1);
            assert_eq!(u32::from_ne_bytes(request[4..8].try_into().unwrap()), (12 << 16) | 1);
            let registry = u32::from_ne_bytes(request[8..12].try_into().unwrap());
            connection.read_exact(&mut request).expect("sync request");
            assert_eq!(u32::from_ne_bytes(request[0..4].try_into().unwrap()), 1);
            assert_eq!(u32::from_ne_bytes(request[4..8].try_into().unwrap()), 12 << 16);
            let callback = u32::from_ne_bytes(request[8..12].try_into().unwrap());

            for (index, interface) in
                ["wl_seat", "wl_data_device_manager", "zwp_text_input_manager_v3", supplied_global]
                    .iter()
                    .enumerate()
            {
                let mut name = interface.as_bytes().to_vec();
                name.push(0);
                let name_len = name.len() as u32;
                while name.len() % 4 != 0 {
                    name.push(0);
                }
                let size = 8 + 4 + 4 + name.len() + 4;
                connection.write_all(&registry.to_ne_bytes()).expect("registry id");
                connection.write_all(&((size as u32) << 16).to_ne_bytes()).expect("global header");
                connection.write_all(&((index as u32) + 1).to_ne_bytes()).expect("global name");
                connection.write_all(&name_len.to_ne_bytes()).expect("interface length");
                connection.write_all(&name).expect("interface");
                connection.write_all(&1u32.to_ne_bytes()).expect("version");
            }
            connection.write_all(&callback.to_ne_bytes()).expect("callback id");
            connection.write_all(&(12u32 << 16).to_ne_bytes()).expect("done header");
            connection.write_all(&0u32.to_ne_bytes()).expect("done serial");
            assert!(child.wait().expect("wait for isolated client").success(), "{supplied_global}");
        }
    }

    #[test]
    fn destroying_a_native_window_during_dispatch_defers_protocol_cleanup() {
        let (platform, host, surface, xdg_surface, toplevel, _server) = native_window_fixture();
        let session = platform
            .native_session
            .lock()
            .expect("native session lock")
            .take()
            .expect("native session");
        assert!(platform.destroy_widget(host));
        assert!(surface.is_alive(), "the checked-out session must not be accessed");
        *platform.native_session.lock().expect("native session lock") = Some(session);
        platform.dispatch_native_events();
        let guard = platform.native_session.lock().expect("native session lock");
        let state = &guard.as_ref().expect("native session").state;
        assert!(!state.surfaces.contains_key(&host), "deferred surface cleanup was lost");
        assert!(!state.native_toplevels.contains_key(&host));
        assert_eq!(configured_window_id(state, &toplevel), None);
        assert!(!surface.is_alive());
        assert!(!xdg_surface.is_alive());
        assert!(!toplevel.is_alive());
    }

    #[test]
    fn destroying_a_native_window_flushes_protocol_requests() {
        use std::io::Read;

        let (platform, host, surface, xdg_surface, toplevel, mut server) = native_window_fixture();
        server.set_nonblocking(true).expect("nonblocking server socket");
        platform
            .native_session
            .lock()
            .expect("native session lock")
            .as_mut()
            .expect("native session")
            .event_queue
            .flush()
            .expect("flush setup");
        let mut bytes = [0u8; 1024];
        loop {
            match server.read(&mut bytes) {
                Ok(0) => panic!("client disconnected"),
                Ok(_) => continue,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => panic!("read setup: {error}"),
            }
        }
        let expected = [
            toplevel.id().protocol_id(),
            xdg_surface.id().protocol_id(),
            surface.id().protocol_id(),
        ];
        server.set_nonblocking(false).expect("blocking server socket");
        server.set_read_timeout(Some(std::time::Duration::from_secs(1))).expect("read timeout");
        assert!(platform.destroy_widget(host));
        let count = 3 * 8;
        server.read_exact(&mut bytes[..count]).expect("destroy requests must be flushed");
        let mut ids = Vec::new();
        let mut offset = 0;
        while offset < count {
            assert!(count - offset >= 8, "truncated protocol header");
            let id = u32::from_ne_bytes(bytes[offset..offset + 4].try_into().expect("object id"));
            let header =
                u32::from_ne_bytes(bytes[offset + 4..offset + 8].try_into().expect("header"));
            let size = (header >> 16) as usize;
            assert!((8..=count - offset).contains(&size), "invalid protocol message size");
            assert_eq!(header & 0xffff, 0, "expected destroy request");
            ids.push(id);
            offset += size;
        }
        assert_eq!(ids, expected);
    }

    #[test]
    fn compositor_close_callback_can_destroy_its_native_window() {
        use std::io::Write;
        use std::sync::atomic::AtomicBool;

        let (platform, host, surface, xdg_surface, toplevel, mut server) = native_window_fixture();
        let platform = Arc::new(platform);
        let destroyed = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&destroyed);
        let callback_platform = Arc::clone(&platform);
        let window =
            crate::widget::Window::new("close".to_string(), crate::core::Rect::new(0, 0, 100, 80));
        window.closed.connect(move || {
            observed.store(callback_platform.destroy_widget(host), Ordering::SeqCst);
        });
        let widget = crate::widget::runtime::register(Box::new(window)).expect("window widget");
        assert!(crate::widget::runtime::set_host_window(widget, host));
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            server.write_all(&toplevel.id().protocol_id().to_ne_bytes()).expect("write object id");
            server.write_all(&((8u32 << 16) | 1).to_ne_bytes()).expect("write close event");
            session
                .event_queue
                .prepare_read()
                .expect("prepare protocol read")
                .read()
                .expect("read close event");
        }
        platform.dispatch_native_events();
        assert!(
            destroyed.load(Ordering::SeqCst),
            "close callback did not destroy the native window"
        );
        assert!(!surface.is_alive());
        assert!(!xdg_surface.is_alive());
        assert!(!toplevel.is_alive());
        let guard = platform.native_session.lock().expect("native session lock");
        let state = &guard.as_ref().expect("native session").state;
        assert!(!state.surfaces.contains_key(&host));
        assert!(!state.native_toplevels.contains_key(&host));
        assert_eq!(configured_window_id(state, &toplevel), None);
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[test]
    fn checked_out_session_belongs_only_to_its_platform() {
        use std::io::Write;
        use std::sync::atomic::AtomicBool;

        let (platform, host, _surface, _xdg_surface, toplevel, mut server) =
            native_window_fixture();
        let platform = Arc::new(platform);
        let other = Arc::new(WaylandPlatform::new());
        let observed = Arc::new(AtomicBool::new(false));
        let callback_platform = Arc::clone(&platform);
        let callback_other = Arc::clone(&other);
        let callback_observed = Arc::clone(&observed);
        let window =
            crate::widget::Window::new("close".to_string(), crate::core::Rect::new(0, 0, 100, 80));
        window.closed.connect(move || {
            assert!(dispatching_session(&callback_platform).is_some());
            assert!(dispatching_session(&callback_other).is_none());
            callback_observed.store(true, Ordering::SeqCst);
        });
        let widget = crate::widget::runtime::register(Box::new(window)).expect("window widget");
        assert!(crate::widget::runtime::set_host_window(widget, host));
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            server.write_all(&toplevel.id().protocol_id().to_ne_bytes()).expect("write object id");
            server.write_all(&((8u32 << 16) | 1).to_ne_bytes()).expect("write close event");
            session
                .event_queue
                .prepare_read()
                .expect("prepare protocol read")
                .read()
                .expect("read close event");
        }
        platform.dispatch_native_events();
        assert!(observed.load(Ordering::SeqCst), "close callback did not run");
        assert!(dispatching_session(&platform).is_none());
        assert!(crate::widget::runtime::unregister(widget));
    }

    fn assert_panicking_close_callback_restores_native_session(run_loop: bool) {
        use std::io::Write;

        let (platform, host, surface, _xdg_surface, toplevel, mut server) = native_window_fixture();
        let window =
            crate::widget::Window::new("close".to_string(), crate::core::Rect::new(0, 0, 100, 80));
        window.closed.connect(|| panic!("close callback panic"));
        let widget = crate::widget::runtime::register(Box::new(window)).expect("window widget");
        assert!(crate::widget::runtime::set_host_window(widget, host));
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            server.write_all(&toplevel.id().protocol_id().to_ne_bytes()).expect("write object id");
            server.write_all(&((8u32 << 16) | 1).to_ne_bytes()).expect("write close event");
            session
                .event_queue
                .prepare_read()
                .expect("prepare protocol read")
                .read()
                .expect("read close event");
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if run_loop {
                platform.run();
            } else {
                platform.dispatch_native_events();
            }
        }));
        assert!(result.is_err(), "close callback must unwind");
        assert!(
            !platform.runtime.running.load(Ordering::SeqCst),
            "native loop remains marked running after callback panic"
        );
        let cleared = DISPATCHING_SESSION.with(|slot| slot.borrow().is_none());
        let restored = platform.native_session.lock().expect("native session lock").is_some();
        assert!(cleared, "dispatch session pointer survives the callback panic");
        assert!(restored, "native session is lost when the callback panics");
        assert!(surface.is_alive(), "native surface is lost when the callback panics");
        let mut guard = platform.native_session.lock().expect("native session lock");
        let session = guard.as_mut().expect("restored native session");
        server.write_all(&toplevel.id().protocol_id().to_ne_bytes()).expect("write object id");
        server.write_all(&((8u32 << 16) | 1).to_ne_bytes()).expect("write close event");
        session
            .event_queue
            .prepare_read()
            .expect("prepare protocol read after panic")
            .read()
            .expect("read close event after panic");
        assert_eq!(
            session.event_queue.dispatch_pending(&mut session.state).expect("dispatch after panic"),
            1
        );
    }

    #[test]
    fn panicking_close_callback_restores_native_session() {
        assert_panicking_close_callback_restores_native_session(false);
    }

    #[test]
    fn panicking_close_callback_restores_native_loop_session() {
        assert_panicking_close_callback_restores_native_session(true);
    }

    #[test]
    fn native_loop_dispatches_events_buffered_before_it_starts() {
        use std::io::Write;
        use std::sync::atomic::AtomicBool;

        let (platform, host, _surface, _xdg_surface, toplevel, mut server) =
            native_window_fixture();
        let platform = Arc::new(platform);
        let closed = Arc::new(AtomicBool::new(false));
        let observed = Arc::clone(&closed);
        let callback_platform = Arc::clone(&platform);
        let window =
            crate::widget::Window::new("close".to_string(), crate::core::Rect::new(0, 0, 100, 80));
        window.closed.connect(move || {
            observed.store(true, Ordering::SeqCst);
            assert!(callback_platform.quit());
        });
        let widget = crate::widget::runtime::register(Box::new(window)).expect("window widget");
        assert!(crate::widget::runtime::set_host_window(widget, host));
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            server.write_all(&toplevel.id().protocol_id().to_ne_bytes()).expect("write object id");
            server.write_all(&((8u32 << 16) | 1).to_ne_bytes()).expect("write close event");
            session
                .event_queue
                .prepare_read()
                .expect("prepare protocol read")
                .read()
                .expect("read close event");
        }
        platform.run();
        assert!(closed.load(Ordering::SeqCst), "buffered close event was not delivered");
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[test]
    fn concurrent_window_creation_waits_for_the_checked_out_session() {
        use std::io::Write;
        use std::sync::atomic::AtomicBool;
        use std::time::{Duration, Instant};

        let (platform, host, _surface, _xdg_surface, toplevel, mut server) =
            native_window_fixture();
        let platform = Arc::new(platform);
        let worker = Arc::new(std::sync::Mutex::new(None));
        let returned_early = Arc::new(AtomicBool::new(false));
        let callback_platform = Arc::clone(&platform);
        let callback_worker = Arc::clone(&worker);
        let callback_early = Arc::clone(&returned_early);
        let window =
            crate::widget::Window::new("close".to_string(), crate::core::Rect::new(0, 0, 100, 80));
        window.closed.connect(move || {
            let started = Arc::new(AtomicBool::new(false));
            let finished = Arc::new(AtomicBool::new(false));
            let worker_started = Arc::clone(&started);
            let worker_finished = Arc::clone(&finished);
            let worker_platform = Arc::clone(&callback_platform);
            let handle = std::thread::spawn(move || {
                worker_started.store(true, Ordering::SeqCst);
                let id = worker_platform.create_window("concurrent", 0, 0, 100, 80);
                worker_finished.store(true, Ordering::SeqCst);
                id
            });
            *callback_worker.lock().expect("worker lock") = Some(handle);
            let deadline = Instant::now() + Duration::from_secs(2);
            while !started.load(Ordering::SeqCst) && Instant::now() < deadline {
                std::thread::yield_now();
            }
            assert!(started.load(Ordering::SeqCst), "worker did not start");
            std::thread::sleep(Duration::from_millis(200));
            callback_early.store(finished.load(Ordering::SeqCst), Ordering::SeqCst);
        });
        let widget = crate::widget::runtime::register(Box::new(window)).expect("window widget");
        assert!(crate::widget::runtime::set_host_window(widget, host));
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            server.write_all(&toplevel.id().protocol_id().to_ne_bytes()).expect("write object id");
            server.write_all(&((8u32 << 16) | 1).to_ne_bytes()).expect("write close event");
            session
                .event_queue
                .prepare_read()
                .expect("prepare protocol read")
                .read()
                .expect("read close event");
        }
        platform.dispatch_native_events();
        let child = worker
            .lock()
            .expect("worker lock")
            .take()
            .expect("worker")
            .join()
            .expect("concurrent creation");
        assert!(!returned_early.load(Ordering::SeqCst), "creation used a checked-out session slot");
        assert!(platform.destroy_widget(child));
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[test]
    fn native_pump_keeps_widget_events_on_the_owner_thread() {
        use std::io::Write;
        use wl_client::protocol::wl_seat::WlSeat;

        let (platform, host, surface, _xdg_surface, _toplevel, mut server) =
            native_window_fixture();
        let widget = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "owner".to_string(),
            crate::core::Rect::new(0, 0, 100, 80),
        )))
        .expect("window widget");
        assert!(crate::widget::runtime::set_host_window(widget, host));
        let platform = Arc::new(platform);
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            let qh = session.event_queue.handle();
            let registry = session.conn.display().get_registry(&qh, ());
            let keyboard = registry.bind::<WlSeat, _, _>(3, 1, &qh, ()).get_keyboard(&qh, ());
            session.state.keyboard = Some(keyboard.clone());
            let words =
                [keyboard.id().protocol_id(), (20u32 << 16) | 1, 1, surface.id().protocol_id(), 0];
            for word in words {
                server.write_all(&word.to_ne_bytes()).expect("write keyboard enter");
            }
            session
                .event_queue
                .prepare_read()
                .expect("prepare protocol read")
                .read()
                .expect("read keyboard enter");
        }
        let worker = Arc::clone(&platform);
        std::thread::spawn(move || worker.dispatch_native_events())
            .join()
            .expect("background pump");
        assert_eq!(crate::platform::window_control::active_window_id(), None);
        platform.dispatch_native_events();
        assert_eq!(crate::platform::window_control::active_window_id(), Some(widget));
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[test]
    fn native_loop_supports_a_background_host_without_widget_callbacks() {
        let (platform, _host, surface, _xdg_surface, _toplevel, _server) = native_window_fixture();
        let platform = Arc::new(platform);
        let runner = Arc::clone(&platform);
        let thread = std::thread::spawn(move || runner.run());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !platform.runtime.running.load(std::sync::atomic::Ordering::SeqCst) {
            assert!(std::time::Instant::now() < deadline, "native loop did not start");
            std::thread::yield_now();
        }
        assert!(platform.quit());
        thread.join().expect("background event loop");
        assert!(surface.is_alive());
        assert!(platform.native_session.lock().expect("native session lock").is_some());
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_window_creation_fails_when_shared_memory_is_unavailable() {
        let platform = WaylandPlatform::new();
        let first = platform.create_window("first", 0, 0, 100, 80);
        let shm = {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let state = &mut guard.as_mut().expect("native session").state;
            assert!(state.native_toplevels.contains_key(&first), "first window must be native");
            state.shm.take().expect("compositor must support shared memory")
        };
        let rejected = platform.create_window("no shm", 0, 0, 100, 80);
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            guard.as_mut().expect("native session").state.shm = Some(shm);
        }
        if rejected != 0 {
            assert!(platform.destroy_widget(rejected));
        }
        assert!(platform.destroy_widget(first));
        assert_eq!(rejected, 0, "window without a usable buffer must fail");
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_window_creation_cleans_up_after_buffer_allocation_failure() {
        use std::os::fd::{FromRawFd, OwnedFd};

        struct Collision {
            name: std::ffi::CString,
            _fd: OwnedFd,
        }
        impl Drop for Collision {
            fn drop(&mut self) {
                // SAFETY: name is a valid C string created by this test.
                unsafe { libc::shm_unlink(self.name.as_ptr()) };
            }
        }

        let platform = WaylandPlatform::new();
        let first = platform.create_window("first", 0, 0, 100, 80);
        assert_eq!(first, 1, "first native window id");
        let name = std::ffi::CString::new(format!("/rw-wl-{}-2", std::process::id()))
            .expect("shared-memory name");
        // SAFETY: name is a valid C string and O_EXCL prevents replacing an existing object.
        let fd = unsafe {
            libc::shm_open(name.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_RDWR, 0o600)
        };
        assert!(fd >= 0, "create shared-memory collision: {}", std::io::Error::last_os_error());
        // SAFETY: fd is a newly opened descriptor whose ownership moves into OwnedFd.
        let collision = Collision { name, _fd: unsafe { OwnedFd::from_raw_fd(fd) } };
        let rejected = platform.create_window("allocation fails", 0, 0, 100, 80);
        drop(collision);
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            session.event_queue.roundtrip(&mut session.state).expect("roundtrip after rejection");
            assert!(session.state.native_toplevels.contains_key(&first));
            assert!(!session.state.native_toplevels.contains_key(&2));
            assert!(!session.state.surfaces.contains_key(&2));
        }
        assert!(!platform.state.is_kind(2, WaylandHandleKind::Window));
        assert!(platform.destroy_widget(first));
        assert_eq!(rejected, 0, "buffer allocation failure must reject the window");
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_concurrent_creation_preserves_both_native_windows() {
        use std::sync::mpsc;
        use std::time::Duration;

        let platform = Arc::new(WaylandPlatform::new());
        let first = platform.create_window("first", 0, 0, 100, 80);
        {
            let guard = platform.native_session.lock().expect("native session lock");
            let state = &guard.as_ref().expect("native session").state;
            assert!(state.native_toplevels.contains_key(&first), "first window must be native");
        }
        let session = CheckedOutSession::take(&platform).expect("checkout native session");
        let worker_platform = Arc::clone(&platform);
        let (sender, receiver) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let child = worker_platform.create_window("concurrent", 0, 0, 100, 80);
            sender.send(child).expect("send child id");
        });
        let early = receiver.recv_timeout(Duration::from_secs(2));
        drop(session);
        let child = match early {
            Ok(child) => child,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                receiver.recv_timeout(Duration::from_secs(5)).expect("window creation after return")
            }
            Err(error) => panic!("window creation channel failed: {error}"),
        };
        worker.join().expect("concurrent creation thread");
        {
            let guard = platform.native_session.lock().expect("native session lock");
            let state = &guard.as_ref().expect("native session").state;
            assert!(state.native_toplevels.contains_key(&first), "first native window was lost");
            assert!(
                state.native_toplevels.contains_key(&child),
                "concurrent native window was lost when the session returned"
            );
        }
        assert!(platform.destroy_widget(child));
        assert!(platform.destroy_widget(first));
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_destroy_one_of_two_native_windows_keeps_session_usable() {
        let platform = WaylandPlatform::new();
        let first = platform.create_window("first", 0, 0, 100, 80);
        let second = platform.create_window("second", 0, 0, 100, 80);
        let (surface, xdg_surface, toplevel, buffer, pool) = {
            let guard = platform.native_session.lock().expect("native session lock");
            let state = &guard.as_ref().expect("native session").state;
            let (toplevel, xdg_surface) =
                state.native_toplevels.get(&first).expect("first toplevel");
            let shm = state.shm_surfaces.get(&first).expect("first mapped buffer");
            (
                state.surfaces.get(&first).expect("first surface").clone(),
                xdg_surface.clone(),
                toplevel.clone(),
                shm._buffer.clone(),
                shm._pool.clone(),
            )
        };
        assert!(platform.destroy_widget(first));
        assert!(!surface.is_alive());
        assert!(!xdg_surface.is_alive());
        assert!(!toplevel.is_alive());
        assert!(!buffer.is_alive());
        assert!(!pool.is_alive());
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            assert!(!session.state.surfaces.contains_key(&first));
            assert!(session.state.surfaces.contains_key(&second));
            session.event_queue.roundtrip(&mut session.state).expect("roundtrip after destroy");
        }
        let third = platform.create_window("third", 0, 0, 100, 80);
        assert!(
            platform
                .native_session
                .lock()
                .expect("native session lock")
                .as_ref()
                .expect("native session")
                .state
                .native_toplevels
                .contains_key(&third),
            "third window must also be native"
        );
        assert!(platform.destroy_widget(second));
        assert!(platform.destroy_widget(third));
        let mut guard = platform.native_session.lock().expect("native session lock");
        let session = guard.as_mut().expect("native session");
        session.event_queue.roundtrip(&mut session.state).expect("roundtrip after final destroy");
        assert!(session.state.surfaces.is_empty());
        assert!(session.state.native_toplevels.is_empty());
        assert!(session.state.shm_surfaces.is_empty());
    }

    #[test]
    fn configured_windows_do_not_collide_across_wayland_connections() {
        let (client_a, _server_a) = UnixStream::pair().expect("first protocol socket");
        let (client_b, _server_b) = UnixStream::pair().expect("second protocol socket");
        let first = Connection::from_socket(client_a).expect("first connection");
        let second = Connection::from_socket(client_b).expect("second connection");
        let queue_a = first.new_event_queue::<WaylandSessionState>();
        let queue_b = second.new_event_queue::<WaylandSessionState>();
        let first_proxy = first
            .display()
            .get_registry(&queue_a.handle(), ())
            .bind::<XdgToplevel, _, _>(1, 1, &queue_a.handle(), ());
        let second_proxy = second
            .display()
            .get_registry(&queue_b.handle(), ())
            .bind::<XdgToplevel, _, _>(1, 1, &queue_b.handle(), ());
        let mut state_a = WaylandSessionState::new(
            super::super::clipboard::WaylandClipboard::new(),
            super::super::ime::WaylandIme::new(),
        );
        let mut state_b = WaylandSessionState::new(
            super::super::clipboard::WaylandClipboard::new(),
            super::super::ime::WaylandIme::new(),
        );
        record_configured_window(&mut state_a, &first_proxy, 7);
        record_configured_window(&mut state_b, &second_proxy, 8);
        assert_eq!(configured_window_id(&state_a, &first_proxy), Some(7));
        assert_eq!(configured_window_id(&state_b, &second_proxy), Some(8));
        std::thread::spawn(move || {
            assert_eq!(configured_window_id(&state_a, &first_proxy), Some(7));
        })
        .join()
        .expect("session lookup on another thread");
    }

    #[test]
    fn toplevel_resize_and_close_use_widget_window_ids() {
        let closed = Arc::new(AtomicUsize::new(0));
        let first =
            crate::widget::Window::new("first".to_string(), crate::core::Rect::new(0, 0, 100, 80));
        let observed = closed.clone();
        first.closed.connect(move || {
            observed.fetch_add(1, Ordering::SeqCst);
        });
        let first = crate::widget::runtime::register(Box::new(first)).expect("first window");
        let second = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "second".to_string(),
            crate::core::Rect::new(0, 0, 100, 80),
        )))
        .expect("second window");
        assert!(crate::widget::runtime::set_host_window(first, 7));
        assert!(crate::widget::runtime::set_host_window(second, 8));
        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let first_proxy = registry.bind::<XdgToplevel, _, _>(1, 1, &qh, ());
        let second_proxy = registry.bind::<XdgToplevel, _, _>(2, 1, &qh, ());
        let unmapped_proxy = registry.bind::<XdgToplevel, _, _>(3, 1, &qh, ());
        let mut state = WaylandSessionState::new(
            super::super::clipboard::WaylandClipboard::new(),
            super::super::ime::WaylandIme::new(),
        );
        record_configured_window(&mut state, &first_proxy, 7);
        record_configured_window(&mut state, &second_proxy, 8);
        assert_ne!(first, 7);
        assert_ne!(first, 8);
        record_configured_window(&mut state, &unmapped_proxy, first);
        let mut send = |proxy: &XdgToplevel, event| {
            <WaylandSessionState as Dispatch<XdgToplevel, ()>>::event(
                &mut state,
                proxy,
                event,
                &(),
                &conn,
                &qh,
            );
        };
        send(&first_proxy, Event::Configure { width: 321, height: 123, states: vec![] });
        send(&second_proxy, Event::Configure { width: 456, height: 234, states: vec![] });
        assert_eq!(crate::window_client_size(first), Some((321, 123)));
        assert_eq!(crate::window_client_size(second), Some((456, 234)));
        send(&unmapped_proxy, Event::Configure { width: 999, height: 999, states: vec![] });
        send(&unmapped_proxy, Event::Close);
        assert_eq!(crate::window_client_size(first), Some((321, 123)));
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        crate::platform::window_control::set_close_handler(first, Box::new(|| false));
        send(&first_proxy, Event::Close);
        assert_eq!(closed.load(Ordering::SeqCst), 0);
        assert!(crate::platform::window_control::clear_close_handler(first));
        send(&first_proxy, Event::Close);
        assert_eq!(closed.load(Ordering::SeqCst), 1);
        assert!(crate::widget::runtime::unregister(first));
        assert!(crate::widget::runtime::unregister(second));
    }
}
