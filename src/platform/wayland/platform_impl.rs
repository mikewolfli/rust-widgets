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

#[cfg(all(feature = "wayland-native", unix_desktop))]
static NEXT_SHM_NAME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(all(feature = "wayland-native", unix_desktop))]
const SHM_NAME_ATTEMPTS: usize = 128;

fn native_buffer_layout(width: u32, height: u32) -> Option<(i32, i32)> {
    let width = i32::try_from(width.max(1)).ok()?;
    let height = i32::try_from(height.max(1)).ok()?;
    let stride = width.checked_mul(4)?;
    Some((stride, stride.checked_mul(height)?))
}

#[cfg(alloc_frugal)]
struct RunGuard<'a>(&'a std::sync::atomic::AtomicBool);

#[cfg(alloc_frugal)]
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
    output_snapshot(platform)?.display()
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
fn output_snapshot(platform: &WaylandPlatform) -> Option<WaylandOutputState> {
    let (connection, output) = platform
        .native_output
        .lock()
        .unwrap_or_else(|poisoned| {
            log::error!("[wayland] native output mutex poisoned");
            poisoned.into_inner()
        })
        .clone()?;
    if connection.backend().last_error().is_some() {
        return None;
    }
    let snapshot = *output.lock().unwrap_or_else(|poisoned| {
        log::error!("[wayland] output state mutex poisoned");
        poisoned.into_inner()
    });
    Some(snapshot)
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl WaylandOutputState {
    fn display(&self) -> Option<crate::platform::Display> {
        let state = self;
        if !state.output_ready || state.output_width == 0 || state.output_height == 0 {
            return None;
        }
        let scale = if state.dpi_scale.is_finite() && state.dpi_scale > 0.0 {
            state.dpi_scale
        } else {
            1.0
        };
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
    /// `zwp_text_input_manager_v3` was actually bound and events can be delivered. The mini
    /// profile requires a host-registered handler because it has no widget runtime.
    /// `clipboard` follows a live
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
            // text-input manager and this profile can deliver widget events (B28.12).
            ime: self.ime.capability_available(),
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
            if let Some(output) = output_snapshot(self) {
                return output.output_generation;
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
            let output = output_snapshot(self)?;
            let item = output.display()?;
            if item.id != display {
                return None;
            }
            Some(crate::platform::types::DisplayInfo {
                refresh_rate_mhz: output.output_refresh_mhz,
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
            if let Some(output) = output_snapshot(self) {
                let scale = output.dpi_scale;
                if scale.is_finite() && scale > 0.0 {
                    return scale;
                }
                log::warn!("[Wayland] Ignoring invalid compositor DPI scale");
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
        #[cfg(not(alloc_frugal))]
        let Some(_session) = crate::platform::main_thread::begin_session(&self.runtime.running) else {
            log::error!("[wayland] run: loop is already running");
            return;
        };
        #[cfg(alloc_frugal)]
        self.runtime.running.store(true, std::sync::atomic::Ordering::SeqCst);
        #[cfg(alloc_frugal)]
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
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        self.run_native_event_loop();

        #[cfg(not(all(feature = "wayland-native", unix_desktop)))]
        while self.runtime.running.load(std::sync::atomic::Ordering::SeqCst) {
            #[cfg(not(alloc_frugal))]
            if !_session.is_current() {
                break;
            }
            // The library-painted path's frame loop. This used to be `sleep(16)` and nothing
            // else, so no trigger was drained and no control advanced: resizes were never
            // applied and every animation stayed frozen. Advance the frame exactly as the
            // Linux backend's state-only loop does, then block when no frame is owed.
            let outcome = crate::drive_frame(FRAME_INTERVAL_MS);
            crate::platform::frame_wait::pause_between_frames(outcome.wants_fast_cadence());
        }
    }

    fn quit(&self) -> bool {
        #[cfg(not(alloc_frugal))]
        crate::platform::main_thread::end_session(&self.runtime.running);
        #[cfg(alloc_frugal)]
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
            if !self.state.destroy_widget(widget_id) {
                return false;
            }
            menus.purge(widget_id);
        } else {
            log::error!("[wayland] destroy_widget: menu mutex poisoned");
            return false;
        }
        #[cfg(all(feature = "wayland-native", unix_desktop))]
        {
            let checked_out = {
                let mut windows = self.native_windows.lock().unwrap_or_else(|poisoned| {
                    log::error!("[wayland] native window lifecycle mutex poisoned");
                    poisoned.into_inner()
                });
                if !windows.live.remove(&widget_id) {
                    return true;
                }
                windows.pending_destroy.push(widget_id);
                self.native_session_checked_out.load(std::sync::atomic::Ordering::Acquire)
            };
            if !checked_out {
                let mut guard = self.native_session.lock().unwrap_or_else(|poisoned| {
                    log::error!(
                        "[wayland] native session mutex poisoned during window destruction"
                    );
                    poisoned.into_inner()
                });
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
        if let Ok(mut menus) = self.menus.lock() {
            if !self.state.contains_widget(widget_id) {
                return false;
            }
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
        #[cfg(not(alloc_frugal))]
        {
            crate::window_client_size(window_id).or_else(|| self.state.window_size(window_id))
        }
        #[cfg(alloc_frugal)]
        {
            self.state.window_size(window_id)
        }
    }

    /// Reports a container's new client size and queues a `Resized` trigger.
    fn queue_resize_trigger(&self, window_id: ObjectId, width: u32, height: u32) -> bool {
        // Forward to the control backend, which owns the window and the queue the app
        // polls. Writing to the platform's own state would land in a store the host
        // never reads, because `create_window` goes through the control backend.
        #[cfg(not(alloc_frugal))]
        {
            crate::queue_resize_trigger(window_id, width, height)
        }
        #[cfg(alloc_frugal)]
        {
            if !self.update_window_size(window_id, width, height) {
                return false;
            }
            self.inject_widget_trigger_event(window_id, WidgetTriggerKind::Resized)
        }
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
        self.clipboard.text().unwrap_or_default()
    }

    fn clipboard_text(&self) -> Option<String> {
        self.clipboard.text()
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
    /// compositor advertised `zwp_text_input_manager_v3` and a delivery path is available.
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
    #[cfg(alloc_frugal)]
    fn update_window_size(&self, window: ObjectId, width: u32, height: u32) -> bool {
        let Some((x, y, _, _)) = self.state.widget_geometry(window) else {
            return false;
        };
        self.state.is_kind(window, WaylandHandleKind::Window)
            && self.state.set_geometry(window, x, y, width, height)
    }

    #[cfg(alloc_frugal)]
    fn queue_window_event(&self, event: super::types::WaylandWindowEvent) {
        let mut menus = match self.menus.lock() {
            Ok(menus) => menus,
            Err(_) => {
                log::error!("[wayland] window event queue mutex poisoned");
                return;
            }
        };
        if self.state.is_kind(event.window(), WaylandHandleKind::Window) {
            menus.pending_window_events.push_back(event);
            crate::platform::frame_wait::wake();
        } else {
            log::warn!("[wayland] event for unknown host window {}", event.window());
        }
    }

    // User callbacks must run after the session is returned, and nested drains must not
    // overtake events already queued by the compositor.
    fn drain_native_events(&self) {
        use std::sync::atomic::Ordering;

        if self.native_events_draining.swap(true, Ordering::AcqRel) {
            return;
        }
        struct DrainGuard<'a>(&'a std::sync::atomic::AtomicBool);
        impl Drop for DrainGuard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _guard = DrainGuard(&self.native_events_draining);
        loop {
            let event = self
                .native_events
                .lock()
                .unwrap_or_else(|poisoned| {
                    log::error!("[wayland] native event queue mutex poisoned");
                    poisoned.into_inner()
                })
                .pop_front();
            let Some(event) = event else { break };
            event.deliver(&self.ime, Some(self));
        }
    }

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
    #[cfg(all(feature = "wayland-native", unix_desktop))]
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
            #[cfg(not(alloc_frugal))]
            if !crate::platform::main_thread::loop_is_current() {
                break;
            }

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
                    let pending = !self
                        .native_events
                        .lock()
                        .unwrap_or_else(|poisoned| {
                            log::error!("[wayland] native event queue mutex poisoned");
                            poisoned.into_inner()
                        })
                        .is_empty();
                    // SAFETY: `pollfd` is valid and the call touches only this thread's fd set.
                    let rc = unsafe {
                        libc::poll(&mut pollfd, 1, if pending { 0 } else { poll_timeout_ms })
                    };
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
            self.release_destroyed_windows(&mut session);
            drop(session);
            self.drain_native_events();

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
        let dispatch_session = &mut *session;
        let _ = dispatch_session.event_queue.dispatch_pending(&mut dispatch_session.state);
        self.release_destroyed_windows(&mut session);
        drop(session);
        self.drain_native_events();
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
            events: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<NativeEvent>>>,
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
            let mut state = WaylandSessionState::new(clipboard, ime);
            state.native_events = Some(events);
            state.emit(NativeEvent::ImeClear(RemovedTextInput { input: None, manager: None }));
            if let Err(error) = event_queue.roundtrip(&mut state) {
                log::error!("[wayland] registry roundtrip failed: {error}");
                state.clipboard.clear_channel();
                state.emit(NativeEvent::ImeClear(RemovedTextInput { input: None, manager: None }));
                return Err(());
            }

            if state.compositor.is_none() {
                log::error!("[wayland] wl_compositor global not available");
                state.clipboard.clear_channel();
                state.emit(NativeEvent::ImeClear(RemovedTextInput { input: None, manager: None }));
                return Err(());
            }
            if state.xdg_wm_base.is_none() {
                log::error!("[wayland] xdg_wm_base global not available");
                state.clipboard.clear_channel();
                state.emit(NativeEvent::ImeClear(RemovedTextInput { input: None, manager: None }));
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

        struct SessionWaiter<'a>(&'a std::sync::atomic::AtomicUsize);
        impl Drop for SessionWaiter<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
            }
        }

        self.native_session_waiters.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        let waiter = SessionWaiter(&self.native_session_waiters);
        let mut guard = self.native_session.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while self.native_session_checked_out.load(std::sync::atomic::Ordering::Acquire) {
            guard = self
                .native_session_ready
                .wait(guard)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        drop(waiter);
        let owner =
            guard.as_ref().map_or(std::thread::current().id(), |session| session.owner_thread);
        let result = (|| {
            if guard.is_none() {
                *guard = connect_wayland(
                    self.clipboard.clone(),
                    self.ime.clone(),
                    self.native_events.clone(),
                )?;
                if let Some(session) = guard.as_ref() {
                    *self.native_output.lock().unwrap_or_else(|poisoned| {
                        log::error!("[wayland] native output mutex poisoned");
                        poisoned.into_inner()
                    }) = Some((session.conn.clone(), session.state.output.clone()));
                }
            }
            let Some(session) = guard.as_mut() else { return Ok(None) };
            self.create_toplevel(session, title, x, y, width, height).map(Some)
        })();
        drop(guard);
        if owner == std::thread::current().id() {
            self.drain_native_events();
        }
        result
    }

    /// Creates an `xdg_toplevel` on `session` and registers it in the state backend.
    ///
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
        Self::release_pending_windows(session, pending);
    }

    fn release_pending_windows(session: &mut WaylandSession, pending: std::vec::Vec<ObjectId>) {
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

#[cfg(all(feature = "wayland-native", unix_desktop))]
struct CheckedOutSession<'a> {
    platform: &'a WaylandPlatform,
    session: Option<WaylandSession>,
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl<'a> CheckedOutSession<'a> {
    fn take(platform: &'a WaylandPlatform) -> Option<Self> {
        let mut guard =
            platform.native_session.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if platform.native_session_waiters.load(std::sync::atomic::Ordering::Acquire) != 0 {
            return None;
        }
        let session = guard.take()?;
        platform.native_session_checked_out.store(true, std::sync::atomic::Ordering::Release);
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
        let mut windows = self.platform.native_windows.lock().unwrap_or_else(|poisoned| {
            log::error!("[wayland] native window lifecycle mutex poisoned");
            poisoned.into_inner()
        });
        if let Some(session) = self.session.as_mut() {
            let pending = core::mem::take(&mut windows.pending_destroy);
            WaylandPlatform::release_pending_windows(session, pending);
        }
        debug_assert!(guard.is_none(), "checked-out session slot must remain empty");
        *guard = self.session.take();
        self.platform.native_session_checked_out.store(false, std::sync::atomic::Ordering::Release);
        drop(guard);
        drop(windows);
        self.platform.native_session_ready.notify_all();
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

#[cfg(all(feature = "wayland-native", unix_desktop))]
pub(crate) enum NativeEvent {
    Focus(ObjectId, bool),
    Resize(ObjectId, u32, u32),
    Close(ObjectId),
    ImeAttach(
        wl_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::ZwpTextInputV3,
        wl_client::Connection,
    ),
    ImeClear(RemovedTextInput),
    Ime(wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::Event),
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
pub(crate) struct RemovedTextInput {
    input: Option<wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::ZwpTextInputV3>,
    manager: Option<
        wl_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3,
    >,
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl Drop for RemovedTextInput {
    fn drop(&mut self) {
        if let Some(input) = self.input.take() {
            input.destroy();
        }
        if let Some(manager) = self.manager.take() {
            manager.destroy();
        }
    }
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl NativeEvent {
    fn deliver(self, ime: &super::ime::WaylandIme, platform: Option<&WaylandPlatform>) {
        #[cfg(not(alloc_frugal))]
        let _ = platform;
        match self {
            Self::Focus(host, focused) => {
                #[cfg(not(alloc_frugal))]
                if let Some(window) = crate::widget::runtime::widget_id_for_host_window(host) {
                    crate::platform::window_control::notify_window_focus(window, focused);
                } else {
                    log::warn!("[wayland] keyboard focus for unmapped host window {host}");
                }
                #[cfg(alloc_frugal)]
                if let Some(platform) = platform {
                    platform.queue_window_event(super::types::WaylandWindowEvent::Focus {
                        window: host,
                        focused,
                    });
                } else {
                    log::warn!("[wayland] cannot deliver focus without a host");
                }
            }
            Self::Resize(host, width, height) => {
                #[cfg(not(alloc_frugal))]
                if let Some(window) = crate::widget::runtime::widget_id_for_host_window(host) {
                    if !crate::queue_resize_trigger(window, width, height) {
                        log::warn!("[wayland] resize rejected for window widget {window}");
                    }
                } else {
                    log::warn!("[wayland] configure for unmapped host window {host}");
                }
                #[cfg(alloc_frugal)]
                if let Some(platform) = platform {
                    if platform.update_window_size(host, width, height) {
                        platform.queue_window_event(super::types::WaylandWindowEvent::Resize {
                            window: host,
                            width,
                            height,
                        });
                    } else {
                        log::warn!("[wayland] resize rejected for host window {host}");
                    }
                } else {
                    log::warn!("[wayland] cannot deliver resize without a host");
                }
            }
            Self::Close(host) => {
                #[cfg(not(alloc_frugal))]
                if let Some(window) = crate::widget::runtime::widget_id_for_host_window(host) {
                    if !crate::platform::window_control::request_window_close(window) {
                        log::debug!(
                            "[wayland] close for window widget {window} refused by the host"
                        );
                    } else if !crate::close_widget(window) {
                        log::error!(
                            "[wayland] close requested for non-live window widget {window}"
                        );
                    }
                } else {
                    log::warn!("[wayland] close requested for unmapped host window {host}");
                }
                #[cfg(alloc_frugal)]
                if let Some(platform) = platform {
                    platform.queue_window_event(super::types::WaylandWindowEvent::CloseRequested {
                        window: host,
                    });
                } else {
                    log::warn!("[wayland] cannot deliver close without a host");
                }
            }
            Self::ImeAttach(manager, input, conn) => ime.attach_channel(manager, input, conn),
            Self::ImeClear(removed) => {
                ime.clear_channel();
                drop(removed);
            }
            Self::Ime(event) => {
                use wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::Event;
                match event {
                    Event::Enter { .. } => ime.set_active(true),
                    Event::Leave { .. } => ime.set_active(false),
                    Event::PreeditString { text, cursor_begin, cursor_end } => {
                        ime.queue_preedit(text.unwrap_or_default(), cursor_begin, cursor_end);
                    }
                    Event::CommitString { text } => {
                        ime.queue_commit(text.unwrap_or_default());
                    }
                    Event::Done { serial } => {
                        ime.done(serial);
                    }
                    Event::DeleteSurroundingText { before_length, after_length } => {
                        ime.queue_delete_surrounding(before_length, after_length);
                    }
                    _ => log::trace!("[wayland] text-input unhandled event: {:?}", event),
                }
            }
        }
    }
}

/// Dispatch state for the Wayland session.
/// Holds the global proxies obtained from the registry.
#[cfg(all(feature = "wayland-native", unix_desktop))]
pub(crate) struct WaylandSessionState {
    native_events:
        Option<std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<NativeEvent>>>>,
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
    output_globals: std::vec::Vec<(u32, u32)>,
    /// Output facts shared with callers while the event loop owns this session.
    pub(crate) output: std::sync::Arc<std::sync::Mutex<WaylandOutputState>>,
}

#[cfg(all(feature = "wayland-native", unix_desktop))]
#[derive(Clone, Copy)]
pub(crate) struct WaylandOutputState {
    /// Logical-to-physical scale reported by the compositor.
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

#[cfg(all(feature = "wayland-native", unix_desktop))]
impl Default for WaylandOutputState {
    fn default() -> Self {
        Self {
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
            native_events: None,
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
            output_globals: std::vec::Vec::new(),
            output: std::sync::Arc::new(std::sync::Mutex::new(WaylandOutputState::default())),
        }
    }

    fn emit(&self, event: NativeEvent) {
        if let Some(events) = &self.native_events {
            events
                .lock()
                .unwrap_or_else(|poisoned| {
                    log::error!("[wayland] native event queue mutex poisoned");
                    poisoned.into_inner()
                })
                .push_back(event);
        } else {
            event.deliver(&self.ime, None);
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

        let output_removed = self.output_globals.last().is_some_and(|global| global.0 == name);
        self.output_globals.retain(|global| global.0 != name);
        if output_removed {
            if let Some(output) = self.wl_output.take() {
                if output.version() >= 3 {
                    output.release();
                }
            }
            {
                let mut output = self.output.lock().unwrap_or_else(|poisoned| {
                    log::error!("[wayland] output state mutex poisoned");
                    poisoned.into_inner()
                });
                let generation = output.output_generation.wrapping_add(1);
                *output = WaylandOutputState::default();
                output.output_generation = generation;
            }
            if let Some(&(name, version)) = self.output_globals.last() {
                self.wl_output = Some(registry.bind(name, version.min(4), qh, ()));
            }
        }

        let seat_removed = self.seat_globals.first().is_some_and(|global| global.0 == name);
        let clipboard_removed =
            self.data_device_manager_globals.first().is_some_and(|global| global.0 == name);
        let ime_removed =
            self.text_input_manager_globals.first().is_some_and(|global| global.0 == name);
        self.seat_globals.retain(|global| global.0 != name);
        self.data_device_manager_globals.retain(|global| global.0 != name);
        self.text_input_manager_globals.retain(|global| global.0 != name);

        if seat_removed || ime_removed {
            let input = self.text_input.take();
            let manager = if ime_removed { self.text_input_manager.take() } else { None };
            self.emit(NativeEvent::ImeClear(RemovedTextInput { input, manager }));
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

        let mut opened = None;
        for _ in 0..SHM_NAME_ATTEMPTS {
            let nonce = NEXT_SHM_NAME.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let name = format!("/rw-wl-{}-{id}-{nonce}", std::process::id());
            let Ok(name) = std::ffi::CString::new(name) else {
                log::error!("[wayland] invalid shared-memory name");
                return false;
            };
            // SAFETY: the name is NUL-terminated and the flags specify exclusive creation.
            let fd = unsafe {
                libc::shm_open(name.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_RDWR, 0o600)
            };
            if fd >= 0 {
                opened = Some((fd, name));
                break;
            }
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::AlreadyExists {
                log::error!("[wayland] shm_open failed for the placeholder buffer: {error}");
                return false;
            }
        }
        let Some((fd, name)) = opened else {
            log::error!("[wayland] could not find an unused shared-memory name");
            return false;
        };
        // SAFETY: `fd` is our fresh descriptor; unlinking the name after creation is the usual
        // way to make it private without leaking a filesystem entry.
        if unsafe { libc::shm_unlink(name.as_ptr()) } != 0 {
            let error = std::io::Error::last_os_error();
            // SAFETY: `fd` is owned here and has not been wrapped yet.
            unsafe { libc::close(fd) };
            log::error!("[wayland] failed to unlink shared-memory buffer name: {error}");
            return false;
        }
        // SAFETY: `fd` is valid and `len` is the requested size.
        if unsafe { libc::ftruncate(fd, len as libc::off_t) } != 0 {
            let error = std::io::Error::last_os_error();
            // SAFETY: `fd` is owned here and not wrapped anywhere yet.
            unsafe { libc::close(fd) };
            log::error!("[wayland] failed to size shared-memory buffer: {error}");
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
            let error = std::io::Error::last_os_error();
            // SAFETY: `fd` is owned here and not wrapped anywhere yet.
            unsafe { libc::close(fd) };
            log::error!("[wayland] failed to map shared-memory buffer: {error}");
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
        let text_input = manager.get_text_input(seat, qh, ());
        self.emit(NativeEvent::ImeAttach(manager.clone(), text_input.clone(), conn.clone()));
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
                    use wl_client::Proxy;
                    if let Some(output) = state.wl_output.take() {
                        if output.version() >= 3 {
                            output.release();
                        }
                    }
                    state.output_globals.push((name, version));
                    {
                        let mut output = state.output.lock().unwrap_or_else(|poisoned| {
                            log::error!("[wayland] output state mutex poisoned");
                            poisoned.into_inner()
                        });
                        let generation = output.output_generation.wrapping_add(1);
                        *output = WaylandOutputState::default();
                        output.output_generation = generation;
                    }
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
        use wl_client::Proxy;
        if state.wl_output.as_ref().map(Proxy::id) != Some(_proxy.id()) {
            return;
        }
        let mut output = state.output.lock().unwrap_or_else(|poisoned| {
            log::error!("[wayland] output state mutex poisoned");
            poisoned.into_inner()
        });
        match event {
            Event::Scale { factor } => {
                if factor <= 0 {
                    log::warn!("[wayland] ignoring invalid wl_output scale factor: {factor}");
                    return;
                }
                output.dpi_scale = factor as f32;
                output.output_generation = output.output_generation.wrapping_add(1);
                log::info!(
                    "[wayland] wl_output scale factor: {} (DPI: {})",
                    factor,
                    i64::from(factor) * 96
                );
            }
            Event::Geometry { x, y, .. } => {
                output.output_x = x;
                output.output_y = y;
                output.output_generation = output.output_generation.wrapping_add(1);
            }
            Event::Mode { flags, width, height, refresh } => {
                if matches!(
                    flags,
                    wayland_client::WEnum::Value(flags)
                        if flags.contains(wayland_client::protocol::wl_output::Mode::Current)
                ) {
                    output.output_width = width.max(0) as u32;
                    output.output_height = height.max(0) as u32;
                    output.output_refresh_mhz = (refresh > 0).then_some(refresh as u32);
                    output.output_ready = true;
                    output.output_generation = output.output_generation.wrapping_add(1);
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
                    state.emit(NativeEvent::Focus(host, true));
                }
            }
            Event::Leave { serial, surface } => {
                state.clipboard.note_serial(serial);
                if let Some(host) = window_id_for_surface(state, &surface) {
                    state.emit(NativeEvent::Focus(host, false));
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
        if state.text_input.as_ref().is_none_or(|input| input.id() != proxy.id()) {
            return;
        }
        state.emit(NativeEvent::Ime(event));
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
                        state.emit(NativeEvent::Resize(host, width as u32, height as u32));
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
                if let Some(host) = configured_window_id(state, proxy) {
                    state.emit(NativeEvent::Close(host));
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

#[cfg(all(test, feature = "wayland-native", unix_desktop))]
#[test]
#[ignore = "requires an isolated Wayland compositor with wl_output and wl_shm"]
fn live_display_facts_survive_session_checkout() {
    let platform = WaylandPlatform::new();
    let window = platform.create_window("display checkout", 0, 0, 100, 80);
    assert_ne!(window, 0, "native window creation failed");
    let displays = platform.displays();
    assert_eq!(displays.len(), 1, "compositor did not report a tracked display");
    let display = &displays[0];
    let info = platform.display_info(display.id).expect("display info");
    let generation = platform.display_generation();
    assert_ne!(generation, 0);
    assert_eq!(platform.display_of_window(window), Some(display.id));
    let session = CheckedOutSession::take(&platform).expect("native session");
    assert_eq!(platform.displays(), displays);
    assert_eq!(platform.display_info(display.id), Some(info));
    assert_eq!(platform.display_generation(), generation);
    assert_eq!(platform.display_of_window(window), Some(display.id));
    assert_eq!(platform.dpi_scale_factor(), display.scale);
    drop(session);
    assert!(platform.destroy_widget(window));
}

#[cfg(all(test, feature = "wayland-native", unix_desktop))]
#[test]
fn shared_memory_name_collision_does_not_reject_a_window_buffer() {
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use wl_client::protocol::{wl_shm::WlShm, wl_surface::WlSurface};

    const CHILD: &str = "RW_TEST_WAYLAND_SHM_COLLISION";
    if std::env::var_os(CHILD).is_some() {
        struct SharedName(std::ffi::CString);
        impl Drop for SharedName {
            fn drop(&mut self) {
                // SAFETY: this test created the NUL-terminated shared-memory name exclusively.
                if unsafe { libc::shm_unlink(self.0.as_ptr()) } != 0 {
                    eprintln!(
                        "failed to remove test shared memory: {}",
                        std::io::Error::last_os_error()
                    );
                }
            }
        }
        let name = std::ffi::CString::new(format!("/rw-wl-{}-1", std::process::id()))
            .expect("test shared-memory name");
        // SAFETY: the name is NUL-terminated and the flags specify exclusive creation.
        let fd = unsafe {
            libc::shm_open(name.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_RDWR, 0o600)
        };
        assert!(fd >= 0, "create occupied name: {}", std::io::Error::last_os_error());
        let _name = SharedName(name);
        // SAFETY: `fd` is a fresh descriptor and ownership moves to `OwnedFd` once.
        let _fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let next_name = std::ffi::CString::new(format!(
            "/rw-wl-{}-1-{}",
            std::process::id(),
            NEXT_SHM_NAME.load(std::sync::atomic::Ordering::Relaxed)
        ))
        .expect("next shared-memory name");
        // SAFETY: the name is NUL-terminated and the flags specify exclusive creation.
        let next_fd = unsafe {
            libc::shm_open(next_name.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_RDWR, 0o600)
        };
        assert!(next_fd >= 0, "occupy next name: {}", std::io::Error::last_os_error());
        let _next_name = SharedName(next_name);
        // SAFETY: `next_fd` is a fresh descriptor and ownership moves to `OwnedFd` once.
        let _next_fd = unsafe { OwnedFd::from_raw_fd(next_fd) };

        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = wl_client::Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let surface = registry.bind::<WlSurface, _, _>(1, 1, &qh, ());
        let mut state = WaylandSessionState::new(
            super::clipboard::WaylandClipboard::new(),
            super::ime::WaylandIme::new(),
        );
        state.shm = Some(registry.bind::<WlShm, _, _>(2, 1, &qh, ()));
        assert!(
            state.attach_placeholder_buffer(&surface, &qh, 1, 10, 10),
            "an occupied name from another backend must not reject the buffer"
        );
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "platform::wayland::platform_impl::shared_memory_name_collision_does_not_reject_a_window_buffer",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .expect("run isolated shared-memory test");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed; 0 failed"),
        "isolated shared-memory test failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(all(test, feature = "wayland-native", unix_desktop))]
#[test]
fn display_facts_remain_available_during_session_checkout() {
    use std::os::unix::net::UnixStream;
    use wl_client::protocol::wl_output::{Event, Mode, WlOutput};
    use wl_client::{Dispatch, WEnum};

    let platform = WaylandPlatform::new();
    let window = platform.insert_widget(WaylandHandleKind::Window, "window", 0, 0, 100, 80);
    let (client, server) = UnixStream::pair().expect("private protocol socket");
    let conn = wl_client::Connection::from_socket(client).expect("Wayland connection");
    let queue = conn.new_event_queue::<WaylandSessionState>();
    let qh = queue.handle();
    let registry = conn.display().get_registry(&qh, ());
    let output = registry.bind::<WlOutput, _, _>(1, 2, &qh, ());
    let mut state = WaylandSessionState::new(platform.clipboard.clone(), platform.ime.clone());
    state.wl_output = Some(output.clone());
    state.output_globals.push((1, 2));
    <WaylandSessionState as Dispatch<WlOutput, ()>>::event(
        &mut state,
        &output,
        Event::Mode {
            flags: WEnum::Value(Mode::Current | Mode::Preferred),
            width: 1920,
            height: 1080,
            refresh: 60000,
        },
        &(),
        &conn,
        &qh,
    );
    <WaylandSessionState as Dispatch<WlOutput, ()>>::event(
        &mut state,
        &output,
        Event::Scale { factor: 2 },
        &(),
        &conn,
        &qh,
    );
    *platform.native_output.lock().expect("native output lock") =
        Some((conn.clone(), state.output.clone()));
    *platform.native_session.lock().expect("native session lock") = Some(WaylandSession {
        conn,
        event_queue: queue,
        state,
        owner_thread: std::thread::current().id(),
        wrong_thread_warned: false,
    });

    let displays = platform.displays();
    assert_eq!(displays.len(), 1);
    let display = &displays[0];
    assert_eq!(display.scale, 2.0);
    let generation = platform.display_generation();
    let info = platform.display_info(display.id).expect("display info");
    assert_eq!(platform.display_of_window(window), Some(display.id));
    let mut session = CheckedOutSession::take(&platform).expect("checkout session");
    assert_eq!(platform.displays(), displays);
    assert_eq!(platform.display_generation(), generation);
    assert_eq!(platform.display_info(display.id), Some(info));
    assert_eq!(platform.display_of_window(window), Some(display.id));
    assert_eq!(platform.dpi_scale_factor(), 2.0);
    {
        let session = &mut *session;
        <WaylandSessionState as Dispatch<WlOutput, ()>>::event(
            &mut session.state,
            &output,
            Event::Scale { factor: 3 },
            &(),
            &session.conn,
            &qh,
        );
    }
    assert_eq!(platform.dpi_scale_factor(), 3.0);
    assert_ne!(platform.display_generation(), generation);
    assert_eq!(platform.displays()[0].scale, 3.0);
    {
        let session = &mut *session;
        <WaylandSessionState as Dispatch<wl_client::protocol::wl_registry::WlRegistry, ()>>::event(
            &mut session.state,
            &registry,
            wl_client::protocol::wl_registry::Event::GlobalRemove { name: 1 },
            &(),
            &session.conn,
            &qh,
        );
        <WaylandSessionState as Dispatch<WlOutput, ()>>::event(
            &mut session.state,
            &output,
            Event::Mode {
                flags: WEnum::Value(Mode::Current),
                width: 800,
                height: 600,
                refresh: 60000,
            },
            &(),
            &session.conn,
            &qh,
        );
    }
    assert!(platform.displays().is_empty(), "removed output must stay absent");
    assert_eq!(platform.display_info(display.id), None);
    assert_eq!(platform.display_of_window(window), None);
    {
        let session = &mut *session;
        <WaylandSessionState as Dispatch<wl_client::protocol::wl_registry::WlRegistry, ()>>::event(
            &mut session.state,
            &registry,
            wl_client::protocol::wl_registry::Event::Global {
                name: 2,
                interface: "wl_output".to_string(),
                version: 2,
            },
            &(),
            &session.conn,
            &qh,
        );
        let rebound = session.state.wl_output.clone().expect("rebound output");
        <WaylandSessionState as Dispatch<WlOutput, ()>>::event(
            &mut session.state,
            &rebound,
            Event::Mode {
                flags: WEnum::Value(Mode::Current | Mode::Preferred),
                width: 1280,
                height: 720,
                refresh: 60000,
            },
            &(),
            &session.conn,
            &qh,
        );
    }
    assert_eq!(platform.displays()[0].bounds.width, 1280);
    assert_eq!(platform.display_of_window(window), Some(display.id));
    {
        let session = &mut *session;
        let previous = session.state.wl_output.clone().expect("previous output");
        <WaylandSessionState as Dispatch<wl_client::protocol::wl_registry::WlRegistry, ()>>::event(
            &mut session.state,
            &registry,
            wl_client::protocol::wl_registry::Event::Global {
                name: 3,
                interface: "wl_output".to_string(),
                version: 2,
            },
            &(),
            &session.conn,
            &qh,
        );
        <WaylandSessionState as Dispatch<WlOutput, ()>>::event(
            &mut session.state,
            &previous,
            Event::Mode {
                flags: WEnum::Value(Mode::Current),
                width: 800,
                height: 600,
                refresh: 60000,
            },
            &(),
            &session.conn,
            &qh,
        );
    }
    assert!(platform.displays().is_empty(), "old output events must not fill a new output");
    {
        let session = &mut *session;
        <WaylandSessionState as Dispatch<wl_client::protocol::wl_registry::WlRegistry, ()>>::event(
            &mut session.state,
            &registry,
            wl_client::protocol::wl_registry::Event::GlobalRemove { name: 3 },
            &(),
            &session.conn,
            &qh,
        );
        let rebound = session.state.wl_output.clone().expect("remaining output rebound");
        <WaylandSessionState as Dispatch<WlOutput, ()>>::event(
            &mut session.state,
            &rebound,
            Event::Scale { factor: 0 },
            &(),
            &session.conn,
            &qh,
        );
        <WaylandSessionState as Dispatch<WlOutput, ()>>::event(
            &mut session.state,
            &rebound,
            Event::Mode {
                flags: WEnum::Value(Mode::Current),
                width: 1280,
                height: 720,
                refresh: 60000,
            },
            &(),
            &session.conn,
            &qh,
        );
    }
    assert_eq!(platform.displays()[0].scale, 1.0, "invalid scale must be ignored");
    server.shutdown(std::net::Shutdown::Both).expect("shut down private protocol socket");
    drop(server);
    assert!(session.event_queue.flush().is_err(), "closed connection must report an error");
    assert!(platform.displays().is_empty(), "disconnected output must not remain available");
    assert_eq!(platform.display_of_window(window), None);
    assert_eq!(platform.display_info(display.id), None);
    drop(session);
}

#[cfg(test)]
fn assert_live_concurrent_window_creation() {
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    let platform = Arc::new(WaylandPlatform::new());
    let first = platform.create_window("first", 0, 0, 100, 80);
    {
        let guard = platform.native_session.lock().expect("native session lock");
        let state = &guard.as_ref().expect("native session").state;
        assert!(state.native_toplevels.contains_key(&first), "first window must be native");
    }
    let session = CheckedOutSession::take(&platform).expect("checkout native session");
    let started = Arc::new(std::sync::Barrier::new(5));
    let (sender, receiver) = mpsc::channel();
    let mut workers = std::vec::Vec::new();
    for _ in 0..4 {
        let worker_platform = Arc::clone(&platform);
        let started = Arc::clone(&started);
        let sender = sender.clone();
        workers.push(std::thread::spawn(move || {
            started.wait();
            let child = worker_platform.create_window("concurrent", 0, 0, 100, 80);
            sender.send(child).expect("send child id");
        }));
    }
    drop(sender);
    started.wait();
    let early = receiver.recv_timeout(Duration::from_millis(200));
    drop(session);
    assert!(
        matches!(early, Err(mpsc::RecvTimeoutError::Timeout)),
        "session used while checked out"
    );
    let children: std::vec::Vec<_> = (0..4)
        .map(|_| {
            receiver.recv_timeout(Duration::from_secs(5)).expect("window creation after return")
        })
        .collect();
    for worker in workers {
        worker.join().expect("concurrent creation thread");
    }
    {
        let guard = platform.native_session.lock().expect("native session lock");
        let state = &guard.as_ref().expect("native session").state;
        assert!(state.native_toplevels.contains_key(&first), "first native window was lost");
        for child in &children {
            assert_ne!(*child, 0, "concurrent creation failed");
            assert!(
                state.native_toplevels.contains_key(child),
                "concurrent native window was lost when the session returned"
            );
        }
    }
    for child in children {
        assert!(platform.destroy_widget(child));
    }
    assert!(platform.destroy_widget(first));
}

#[cfg(test)]
fn assert_live_destroy_during_session_checkout() {
    use std::sync::Arc;

    let platform = Arc::new(WaylandPlatform::new());
    let window = platform.create_window("destroy during checkout", 0, 0, 100, 80);
    assert_ne!(window, 0);
    let session = CheckedOutSession::take(&platform).expect("checkout native session");
    let worker_platform = Arc::clone(&platform);
    let worker = std::thread::spawn(move || worker_platform.destroy_widget(window));
    assert!(worker.join().expect("destroy worker"));
    drop(session);

    let guard = platform.native_session.lock().expect("native session lock");
    let session = guard.as_ref().expect("native session");
    assert!(!session.state.native_toplevels.contains_key(&window), "native toplevel leaked");
    assert!(!session.state.surfaces.contains_key(&window), "native surface leaked");
    assert!(!session.state.shm_surfaces.contains_key(&window), "shared-memory surface leaked");
}

#[cfg(test)]
fn assert_live_destroy_during_session_lock() {
    use std::sync::{mpsc, Arc, Barrier};
    use std::time::Duration;

    let platform = Arc::new(WaylandPlatform::new());
    let window = platform.create_window("destroy during session lock", 0, 0, 100, 80);
    assert_ne!(window, 0);
    let guard = platform.native_session.lock().expect("native session lock");
    let started = Arc::new(Barrier::new(2));
    let worker_platform = Arc::clone(&platform);
    let worker_started = Arc::clone(&started);
    let (sender, receiver) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        worker_started.wait();
        sender.send(worker_platform.destroy_widget(window)).expect("send destroy result");
    });
    started.wait();
    let early = receiver.recv_timeout(Duration::from_millis(200));
    drop(guard);
    assert!(matches!(early, Err(mpsc::RecvTimeoutError::Timeout)), "destroy returned too early");
    assert!(receiver.recv_timeout(Duration::from_secs(5)).expect("destroy result"));
    worker.join().expect("destroy worker");
    let guard = platform.native_session.lock().expect("native session lock");
    let session = guard.as_ref().expect("native session");
    assert!(!session.state.native_toplevels.contains_key(&window), "native toplevel leaked");
    assert!(!session.state.surfaces.contains_key(&window), "native surface leaked");
    assert!(!session.state.shm_surfaces.contains_key(&window), "shared-memory surface leaked");
}

#[cfg(all(test, alloc_frugal))]
mod mini_tests {
    use super::*;
    use crate::platform::wayland::WaylandWindowEvent;

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_concurrent_creation_preserves_both_native_windows() {
        super::assert_live_concurrent_window_creation();
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_destroy_during_session_checkout_releases_native_window() {
        super::assert_live_destroy_during_session_checkout();
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_destroy_during_session_lock_releases_native_window() {
        super::assert_live_destroy_during_session_lock();
    }

    #[test]
    fn concurrent_window_events_do_not_survive_destruction() {
        use std::sync::{mpsc, Arc, Barrier};

        let platform = Arc::new(WaylandPlatform::new());
        for _ in 0..32 {
            let window = platform.insert_widget(WaylandHandleKind::Window, "mini", 0, 0, 80, 60);
            platform.queue_window_event(WaylandWindowEvent::Focus { window, focused: true });
            let barrier = Arc::new(Barrier::new(2));
            let producer_platform = Arc::clone(&platform);
            let producer_barrier = Arc::clone(&barrier);
            let (sender, receiver) = mpsc::channel();
            let producer = std::thread::spawn(move || {
                producer_barrier.wait();
                for width in 1..=16 {
                    NativeEvent::Resize(window, width, 20)
                        .deliver(&producer_platform.ime, Some(&producer_platform));
                }
                receiver.recv().expect("window destroyed");
                NativeEvent::Close(window)
                    .deliver(&producer_platform.ime, Some(&producer_platform));
            });
            barrier.wait();
            assert!(platform.destroy_widget(window));
            sender.send(()).expect("signal destruction");
            producer.join().expect("event producer");
            assert_eq!(platform.poll_window_event(), None, "destroyed window event remained");
            assert_eq!(platform.window_client_size(window), None);
        }
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_running_host_creates_and_destroys_windows_across_threads() {
        use std::sync::{mpsc, Arc, Barrier};
        use std::time::{Duration, Instant};

        let platform = Arc::new(WaylandPlatform::new());
        let root = platform.create_window("running root", 0, 0, 100, 80);
        assert_ne!(root, 0);
        let worker_platform = Arc::clone(&platform);
        let worker = std::thread::spawn(move || {
            struct QuitOnDrop(Arc<WaylandPlatform>);
            impl Drop for QuitOnDrop {
                fn drop(&mut self) {
                    self.0.quit();
                }
            }
            let _quit = QuitOnDrop(Arc::clone(&worker_platform));
            let deadline = Instant::now() + Duration::from_secs(5);
            let observed_checkout = loop {
                if worker_platform.runtime.running.load(std::sync::atomic::Ordering::SeqCst)
                    && worker_platform
                        .native_session_checked_out
                        .load(std::sync::atomic::Ordering::Acquire)
                {
                    break true;
                }
                if Instant::now() >= deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            assert!(observed_checkout, "running loop never checked out its session");
            let started = Arc::new(Barrier::new(5));
            let (sender, receiver) = mpsc::channel();
            let mut workers = std::vec::Vec::new();
            for _ in 0..4 {
                let host = Arc::clone(&worker_platform);
                let started = Arc::clone(&started);
                let sender = sender.clone();
                workers.push(std::thread::spawn(move || {
                    started.wait();
                    sender.send(host.create_window("running child", 0, 0, 100, 80)).unwrap();
                }));
            }
            drop(sender);
            started.wait();
            let children: std::vec::Vec<_> = (0..4)
                .map(|_| {
                    receiver.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|error| {
                        let slot = match worker_platform.native_session.try_lock() {
                            Ok(guard) if guard.is_some() => "available",
                            Ok(_) => "checked out",
                            Err(_) => "locked",
                        };
                        panic!(
                            "child window: {error}; session slot {slot}, checked_out={}",
                            worker_platform
                                .native_session_checked_out
                                .load(std::sync::atomic::Ordering::Acquire)
                        );
                    })
                })
                .collect();
            for worker in workers {
                worker.join().expect("creation worker");
            }
            let mut unique = std::collections::HashSet::new();
            for &window in &children {
                assert_ne!(window, 0);
                assert_ne!(window, root);
                assert!(unique.insert(window), "duplicate native window id");
                worker_platform.queue_window_event(WaylandWindowEvent::CloseRequested { window });
            }
            for &window in &children[..2] {
                assert!(worker_platform.destroy_widget(window));
                NativeEvent::Focus(window, true)
                    .deliver(&worker_platform.ime, Some(&worker_platform));
            }
            children
        });
        platform.run();
        let children = worker.join().expect("host worker");
        {
            let guard = platform.native_session.lock().expect("native session lock");
            let state = &guard.as_ref().expect("native session").state;
            assert!(state.native_toplevels.contains_key(&root));
            for &window in &children[..2] {
                assert!(!state.native_toplevels.contains_key(&window), "destroyed window retained");
            }
            for &window in &children[2..] {
                assert!(state.native_toplevels.contains_key(&window), "live window lost");
            }
        }
        let mut close_requests = std::vec::Vec::new();
        while let Some(event) = platform.poll_window_event() {
            assert!(!children[..2].contains(&event.window()), "destroyed window event retained");
            if let WaylandWindowEvent::CloseRequested { window } = event {
                close_requests.push(window);
            }
        }
        for &window in &children[2..] {
            assert!(close_requests.contains(&window), "live window close request lost");
            assert!(platform.destroy_widget(window));
        }
        assert!(platform.destroy_widget(root));
    }

    fn attach_test_ime(platform: &WaylandPlatform) -> std::os::unix::net::UnixStream {
        use std::os::unix::net::UnixStream;
        use wayland_client::protocol::wl_seat::WlSeat;
        use wayland_client::Connection;
        use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;

        let (client, server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let input = manager.get_text_input(&seat, &qh, ());
        platform.ime.attach_channel(manager, input, conn);
        server
    }

    #[test]
    fn ime_handler_routes_preedit_and_commit_to_host_owned_widget() {
        use crate::event::EventHandler;
        use crate::widget::input_widgets::lineedit::LineEdit;
        use crate::widget::Widget;
        use std::os::unix::net::UnixStream;
        use std::sync::{mpsc, Arc};
        use wayland_client::protocol::wl_seat::WlSeat;
        use wayland_client::Connection;
        use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;

        let platform = WaylandPlatform::new();
        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let input = manager.get_text_input(&seat, &qh, ());
        platform.ime.attach_channel(manager, input, conn);
        assert!(!platform.capabilities().ime);
        let mut field = LineEdit::new(crate::core::Rect::new(0, 0, 100, 24));
        field.set_focused(true);
        let widget = field.base().id();
        let (sender, receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |id, event| {
            id == widget && sender.send(event.clone()).is_ok()
        })));
        assert!(platform.capabilities().ime);
        let bridge = platform.ime_bridge().expect("IME bridge");
        bridge.focus_in(widget);
        platform.ime.set_active(true);
        assert!(bridge.is_active());
        platform.ime.queue_preedit("ni".into(), 2, 2);
        platform.ime.done(1);
        field.handle_event(&receiver.try_recv().expect("preedit"));
        assert_eq!(field.composition(), Some("ni"));
        assert_eq!(field.text(), "");
        platform.ime.queue_commit("你".into());
        platform.ime.done(1);
        field.handle_event(&receiver.try_recv().expect("preedit clear"));
        field.handle_event(&receiver.try_recv().expect("commit"));
        assert_eq!(field.composition(), None);
        assert_eq!(field.text(), "你");
        platform.ime.queue_preedit("好".into(), 3, 3);
        platform.ime.done(1);
        let event = receiver.try_recv().expect("UTF-8 preedit");
        assert!(matches!(
            &event,
            crate::event::Event::ImePreedit { text, cursor: Some(3) } if text == "好"
        ));
        field.handle_event(&event);
        assert_eq!(field.composition(), Some("好"));
        // A non-zero surrounding deletion is applied through the control's edit path, before the
        // transaction's commit: the new preedit is discarded, the character before the caret goes,
        // and the commit lands where it was.
        platform.ime.queue_delete_surrounding(0, 0);
        platform.ime.queue_delete_surrounding(3, 0);
        platform.ime.queue_commit("好".into());
        platform.ime.done(1);
        field.handle_event(&receiver.try_recv().expect("surrounding transaction clear"));
        field.handle_event(&receiver.try_recv().expect("surrounding deletion"));
        field.handle_event(&receiver.try_recv().expect("commit after deletion"));
        assert_eq!(field.text(), "好");
        assert_eq!(field.composition(), None);
        assert!(receiver.try_recv().is_err());
        platform.ime.queue_delete_surrounding(1, 1);
        platform.ime.queue_delete_surrounding(0, 0);
        platform.ime.queue_commit("吗".into());
        platform.ime.done(1);
        field.handle_event(&receiver.try_recv().expect("preedit clear"));
        field.handle_event(&receiver.try_recv().expect("commit after zero deletion"));
        assert_eq!(field.text(), "好吗");
        field.set_read_only(true);
        platform.ime.queue_commit("ignored".into());
        platform.ime.done(1);
        field.handle_event(&receiver.try_recv().expect("read-only preedit clear"));
        field.handle_event(&receiver.try_recv().expect("read-only commit"));
        assert_eq!(field.text(), "好吗");
        field.set_read_only(false);
        platform.set_ime_event_handler(None);
        field.handle_event(&receiver.try_recv().expect("detach clear"));
        assert!(!platform.capabilities().ime);
        assert!(!bridge.is_active());
        assert!(receiver.try_recv().is_err());
        let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = Arc::clone(&attempts);
        platform.set_ime_event_handler(Some(Arc::new(move |_, _| {
            observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            false
        })));
        platform.ime.queue_preedit("no host".into(), 7, 7);
        platform.ime.done(3);
        assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 1);
        platform.set_ime_event_handler(None);
    }

    #[test]
    fn ime_handler_can_clear_focus_reentrantly() {
        use crate::event::Event;
        use std::sync::{mpsc, Arc};

        let platform = Arc::new(WaylandPlatform::new());
        let _server = attach_test_ime(&platform);
        let weak = Arc::downgrade(&platform);
        let (sender, receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |widget, event| {
            if sender.send(event.clone()).is_err() {
                return false;
            }
            if matches!(event, Event::ImePreedit { text, .. } if text == "ni") {
                let platform = weak.upgrade().expect("platform");
                platform.ime_bridge().expect("IME bridge").focus_out(widget);
            }
            true
        })));
        platform.ime_bridge().expect("IME bridge").focus_in(42);
        platform.ime.set_active(true);
        platform.ime.queue_preedit("ni".into(), 2, 2);
        platform.ime.done(1);
        assert!(matches!(receiver.try_recv(), Ok(Event::ImePreedit { text, .. }) if text == "ni"));
        assert!(
            matches!(receiver.try_recv(), Ok(Event::ImePreedit { text, .. }) if text.is_empty())
        );
        platform.ime.queue_commit("stale".into());
        platform.ime.done(1);
        assert!(
            matches!(receiver.try_recv(), Ok(Event::ImePreedit { text, .. }) if text.is_empty())
        );
        assert!(matches!(receiver.try_recv(), Ok(Event::ImeCommit { text }) if text == "stale"));
        assert!(receiver.try_recv().is_err());
        platform.set_ime_event_handler(None);
    }

    #[test]
    fn replacing_ime_handler_routes_each_transaction_by_protocol_serial() {
        use crate::event::Event;
        use std::sync::{mpsc, Arc};

        let platform = WaylandPlatform::new();
        let _server = attach_test_ime(&platform);
        let (old_sender, old_receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |_, event| {
            old_sender.send(event.clone()).is_ok()
        })));
        platform.ime_bridge().expect("IME bridge").focus_in(42);
        platform.ime.set_active(true);
        platform.ime.queue_preedit("stale".into(), 5, 5);
        let (new_sender, new_receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |_, event| {
            new_sender.send(event.clone()).is_ok()
        })));
        assert!(
            matches!(old_receiver.try_recv(), Ok(Event::ImePreedit { text, .. }) if text.is_empty())
        );
        platform.ime.done(1);
        assert!(new_receiver.try_recv().is_err());
        platform.ime.queue_commit("new".into());
        platform.ime.done(3);
        assert!(
            matches!(new_receiver.try_recv(), Ok(Event::ImePreedit { text, .. }) if text.is_empty())
        );
        assert!(matches!(new_receiver.try_recv(), Ok(Event::ImeCommit { text }) if text == "new"));
        platform.set_ime_event_handler(None);
        assert!(
            matches!(new_receiver.try_recv(), Ok(Event::ImePreedit { text, .. }) if text.is_empty())
        );
        assert!(new_receiver.try_recv().is_err());
    }

    #[test]
    fn replacing_ime_handler_does_not_deliver_already_queued_protocol_events_to_new_host() {
        use crate::event::Event;
        use std::sync::{mpsc, Arc};
        use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::Event as ProtocolEvent;

        let platform = WaylandPlatform::new();
        let _server = attach_test_ime(&platform);
        let (old_sender, old_receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |_, event| {
            old_sender.send(event.clone()).is_ok()
        })));
        platform.ime_bridge().expect("IME bridge").focus_in(42);
        platform.ime.set_active(true);
        {
            let mut queue = platform.native_events.lock().expect("native event queue");
            queue.push_back(NativeEvent::Ime(ProtocolEvent::PreeditString {
                text: Some("stale".into()),
                cursor_begin: 5,
                cursor_end: 5,
            }));
            queue.push_back(NativeEvent::Ime(ProtocolEvent::CommitString {
                text: Some("stale".into()),
            }));
            queue.push_back(NativeEvent::Ime(ProtocolEvent::Done { serial: 1 }));
        }
        let (sender, receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |_, event| {
            sender.send(event.clone()).is_ok()
        })));
        platform.drain_native_events();
        assert!(old_receiver
            .try_iter()
            .any(|event| matches!(event, Event::ImeCommit { text } if text == "stale")));
        assert!(
            !receiver.try_iter().any(|event| matches!(
                event,
                Event::ImePreedit { text, .. } | Event::ImeCommit { text } if text == "stale"
            )),
            "events queued for the old handler must not reach the new host"
        );
    }

    #[test]
    fn replacing_handler_during_commit_keeps_transaction_on_original_handler() {
        use crate::event::Event;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Arc};

        let platform = Arc::new(WaylandPlatform::new());
        let _server = attach_test_ime(&platform);
        let weak = Arc::downgrade(&platform);
        let replaced = Arc::new(AtomicBool::new(false));
        let (old_sender, old_receiver) = mpsc::channel();
        let (new_sender, new_receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |_, event| {
            if old_sender.send(event.clone()).is_err() {
                return false;
            }
            if matches!(event, Event::ImePreedit { text, .. } if text.is_empty())
                && !replaced.swap(true, Ordering::SeqCst)
            {
                let new_sender = new_sender.clone();
                weak.upgrade().expect("platform").set_ime_event_handler(Some(Arc::new(
                    move |_, event| new_sender.send(event.clone()).is_ok(),
                )));
            }
            true
        })));
        platform.ime_bridge().expect("IME bridge").focus_in(42);
        platform.ime.set_active(true);
        platform.ime.queue_commit("old".into());
        platform.ime.done(1);
        assert!(old_receiver
            .try_iter()
            .any(|event| matches!(event, Event::ImeCommit { text } if text == "old")));
        assert!(new_receiver.try_recv().is_err(), "old transaction reached new handler");
        platform.set_ime_event_handler(None);
    }

    #[test]
    fn replacing_handler_does_not_deliver_unread_old_protocol_transaction_to_new_host() {
        use crate::event::Event;
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        use std::sync::{mpsc, Arc};
        use wayland_client::protocol::wl_seat::WlSeat;
        use wayland_client::{Connection, Proxy};
        use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;

        let platform = WaylandPlatform::new();
        let (client, mut server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let mut queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<ZwpTextInputManagerV3, _, _>(2, 1, &qh, ());
        let input = manager.get_text_input(&seat, &qh, ());
        let id = input.id().protocol_id();
        platform.ime.attach_channel(manager, input.clone(), conn.clone());
        let (old_sender, old_receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |_, event| {
            old_sender.send(event.clone()).is_ok()
        })));
        platform.ime_bridge().expect("IME bridge").focus_in(42);
        platform.ime.set_active(true);
        let mut state = WaylandSessionState::new(platform.clipboard.clone(), platform.ime.clone());
        state.text_input = Some(input);
        state.native_events = Some(Arc::clone(&platform.native_events));
        let mut wire = std::vec::Vec::new();
        wire.extend_from_slice(&id.to_ne_bytes());
        wire.extend_from_slice(&((28u32 << 16) | 2).to_ne_bytes());
        wire.extend_from_slice(&6u32.to_ne_bytes());
        wire.extend_from_slice(b"stale\0\0\0");
        wire.extend_from_slice(&5i32.to_ne_bytes());
        wire.extend_from_slice(&5i32.to_ne_bytes());
        wire.extend_from_slice(&id.to_ne_bytes());
        wire.extend_from_slice(&((16u32 << 16) | 3).to_ne_bytes());
        wire.extend_from_slice(&4u32.to_ne_bytes());
        wire.extend_from_slice(b"old\0");
        wire.extend_from_slice(&id.to_ne_bytes());
        wire.extend_from_slice(&((12u32 << 16) | 5).to_ne_bytes());
        wire.extend_from_slice(&1u32.to_ne_bytes());
        server.write_all(&wire).expect("send old transaction");
        let (sender, receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |_, event| {
            sender.send(event.clone()).is_ok()
        })));
        queue.prepare_read().expect("prepare read").read().expect("read old transaction");
        queue.dispatch_pending(&mut state).expect("dispatch old transaction");
        platform.drain_native_events();
        assert!(old_receiver
            .try_iter()
            .any(|event| matches!(event, Event::ImeCommit { text } if text == "old")));
        assert!(
            !receiver.try_iter().any(|event| matches!(
                event,
                Event::ImePreedit { text, .. } | Event::ImeCommit { text } if text == "stale"
            )),
            "an unread transaction for the old handler reached the new host"
        );
    }

    #[test]
    #[ignore = "requires isolated Sway, Fcitx5, D-Bus, and RW_WTYPE"]
    fn live_mini_ime_reaches_host_owned_line_edit() {
        use crate::event::{Event, EventHandler};
        use crate::widget::input_widgets::lineedit::LineEdit;
        use crate::widget::Widget;
        use std::sync::{mpsc, Arc};
        use std::time::{Duration, Instant};

        let platform = Arc::new(WaylandPlatform::new());
        platform.init();
        let window = platform.create_window("LiveMiniIme", 0, 0, 200, 120);
        assert_ne!(window, 0);
        assert!(platform.show_widget(window));
        let host = Arc::clone(&platform);
        let worker = std::thread::spawn(move || {
            struct QuitOnDrop(Arc<WaylandPlatform>);
            impl Drop for QuitOnDrop {
                fn drop(&mut self) {
                    self.0.quit();
                }
            }
            let _quit = QuitOnDrop(Arc::clone(&host));
            let mut field = LineEdit::new(crate::core::Rect::new(0, 0, 100, 24));
            field.set_focused(true);
            let widget = field.base().id();
            let (sender, receiver) = mpsc::channel();
            host.set_ime_event_handler(Some(Arc::new(move |id, event| {
                id == widget && sender.send(event.clone()).is_ok()
            })));
            let ime = host.ime_bridge().expect("IME bridge");
            ime.focus_in(widget);
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ime.is_active() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(ime.is_active(), "text-input did not enter the surface");
            assert!(host.capabilities().ime);
            std::thread::sleep(Duration::from_millis(300));
            let select = std::process::Command::new("fcitx5-remote")
                .args(["-s", "pinyin"])
                .output()
                .expect("select pinyin");
            assert!(select.status.success(), "fcitx5-remote failed: {select:?}");
            let wtype = std::env::var_os("RW_WTYPE").expect("RW_WTYPE");
            let typed = std::process::Command::new(&wtype)
                .args(["-d", "30", "ni"])
                .output()
                .expect("type pinyin");
            assert!(typed.status.success(), "wtype failed: {typed:?}");
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut preedit = false;
            while Instant::now() < deadline {
                if let Ok(event) = receiver.recv_timeout(Duration::from_millis(20)) {
                    preedit |= matches!(&event, Event::ImePreedit { text, .. } if text == "ni");
                    field.handle_event(&event);
                    if preedit {
                        break;
                    }
                }
            }
            assert!(preedit, "pinyin preedit did not reach the host-owned field");
            assert_eq!(field.composition(), Some("ni"));
            let commit = std::process::Command::new(&wtype)
                .args(["-k", "space"])
                .output()
                .expect("commit pinyin");
            assert!(commit.status.success(), "wtype commit failed: {commit:?}");
            let deadline = Instant::now() + Duration::from_secs(5);
            while field.text() != "你" && Instant::now() < deadline {
                if let Ok(event) = receiver.recv_timeout(Duration::from_millis(20)) {
                    field.handle_event(&event);
                }
            }
            assert_eq!(field.text(), "你");
            assert_eq!(field.composition(), None);
            ime.focus_out(widget);
            host.set_ime_event_handler(None);
        });
        platform.run();
        worker.join().expect("host worker");
        assert!(platform.destroy_widget(window));
    }

    #[test]
    fn window_events_reach_the_mini_host_and_destroy_purges_them() {
        let platform = WaylandPlatform::new();
        let window = platform.insert_widget(WaylandHandleKind::Window, "mini", 7, 9, 80, 60);
        NativeEvent::Focus(window, true).deliver(&platform.ime, Some(&platform));
        NativeEvent::Resize(window, 120, 90).deliver(&platform.ime, Some(&platform));
        NativeEvent::Close(window).deliver(&platform.ime, Some(&platform));
        assert_eq!(
            platform.poll_window_event(),
            Some(WaylandWindowEvent::Focus { window, focused: true })
        );
        assert_eq!(
            platform.poll_window_event(),
            Some(WaylandWindowEvent::Resize { window, width: 120, height: 90 })
        );
        assert_eq!(platform.window_client_size(window), Some((120, 90)));
        assert_eq!(platform.state.widget_geometry(window), Some((7, 9, 120, 90)));
        assert_eq!(platform.poll_widget_trigger_event(), None);
        assert_eq!(
            platform.poll_window_event(),
            Some(WaylandWindowEvent::CloseRequested { window })
        );
        assert!(!platform.queue_resize_trigger(0, 1, 1));
        assert!(platform.queue_resize_trigger(window, 130, 100));
        assert_eq!(
            platform.poll_widget_trigger_event(),
            Some(WidgetTriggerEvent { widget_id: window, kind: WidgetTriggerKind::Resized })
        );
        assert_eq!(platform.window_client_size(window), Some((130, 100)));
        NativeEvent::Focus(window, false).deliver(&platform.ime, Some(&platform));
        assert!(platform.destroy_widget(window));
        assert_eq!(platform.poll_window_event(), None);
        assert!(!platform.capabilities().ime);
    }

    #[test]
    #[ignore = "requires isolated Sway, SWAYSOCK, and RW_SWAYMSG"]
    fn live_compositor_events_reach_the_mini_host() {
        use std::sync::Arc;
        use std::time::{Duration, Instant};

        let platform = Arc::new(WaylandPlatform::new());
        let title = format!("rw-mini-close-{}", std::process::id());
        let window = platform.create_window(&title, 0, 0, 100, 80);
        assert_ne!(window, 0);
        {
            let guard = platform.native_session.lock().expect("session lock");
            let session = guard.as_ref().expect("native session");
            session.conn.roundtrip().expect("map window");
        }
        let worker_platform = Arc::clone(&platform);
        let worker = std::thread::spawn(move || {
            struct QuitOnDrop(Arc<WaylandPlatform>);
            impl Drop for QuitOnDrop {
                fn drop(&mut self) {
                    self.0.quit();
                }
            }
            let _quit = QuitOnDrop(Arc::clone(&worker_platform));
            let swaymsg = std::env::var("RW_SWAYMSG").expect("RW_SWAYMSG");
            let resize = std::process::Command::new(&swaymsg)
                .arg(format!(
                    "[title=\"{title}\"] floating enable, resize set width 250 px height 180 px"
                ))
                .output()
                .expect("request resize");
            assert!(resize.status.success(), "swaymsg resize failed: {resize:?}");
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut sizes = std::vec::Vec::new();
            let mut focused = false;
            while Instant::now() < deadline {
                match worker_platform.poll_window_event() {
                    Some(WaylandWindowEvent::Resize { window: id, width, height })
                        if id == window =>
                    {
                        sizes.push((width, height));
                        if (width, height) == (250, 180) {
                            break;
                        }
                    }
                    Some(WaylandWindowEvent::Focus { window: id, focused: value })
                        if id == window =>
                    {
                        focused = value;
                    }
                    _ => {}
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(sizes.last(), Some(&(250, 180)), "unexpected compositor sizes: {sizes:?}");
            assert_eq!(worker_platform.window_client_size(window), Some((250, 180)));
            let keyboard = std::env::var("RW_WTYPE").expect("RW_WTYPE");
            let output = std::process::Command::new(keyboard)
                .args(["-k", "Escape"])
                .output()
                .expect("send keyboard input");
            assert!(output.status.success(), "virtual keyboard failed: {output:?}");
            let deadline = Instant::now() + Duration::from_secs(5);
            while !focused && Instant::now() < deadline {
                if let Some(WaylandWindowEvent::Focus { window: id, focused: value }) =
                    worker_platform.poll_window_event()
                {
                    if id == window {
                        focused = value;
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(focused, "compositor keyboard focus was not delivered");
            let output = std::process::Command::new(swaymsg)
                .arg(format!("[title=\"{title}\"] kill"))
                .output()
                .expect("request close");
            assert!(output.status.success(), "swaymsg close failed: {output:?}");
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut found = false;
            while Instant::now() < deadline {
                if worker_platform.poll_window_event()
                    == Some(WaylandWindowEvent::CloseRequested { window })
                {
                    found = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            found
        });
        platform.run();
        assert!(worker.join().expect("worker"), "compositor close was not delivered");
        assert!(platform.destroy_widget(window));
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
        state.native_events = Some(platform.native_events.clone());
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
    fn callbacks_run_after_the_session_is_returned() {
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
            assert!(callback_platform.native_session.try_lock().expect("session lock").is_some());
            assert!(callback_other.native_session.try_lock().expect("other lock").is_none());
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
        assert!(!platform.native_session_checked_out.load(Ordering::SeqCst));
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[test]
    fn queued_ime_events_preserve_order_across_channel_rebinding() {
        use crate::platform::ime::ImeBridge;
        use crate::widget::input_widgets::lineedit::LineEdit;
        use std::cell::RefCell;
        use std::rc::Rc;
        use wl_client::protocol::wl_registry::{Event as RegistryEvent, WlRegistry};
        use wl_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
            Event as ImeEvent, ZwpTextInputV3,
        };

        let platform = WaylandPlatform::new();
        let widget = crate::widget::runtime::register(Box::new(LineEdit::new(
            crate::core::Rect::new(0, 0, 10, 10),
        )))
        .expect("text widget");
        let observed = Rc::new(RefCell::new(Vec::new()));
        let preedits = observed.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(widget, move |text, _| {
            preedits.borrow_mut().push(text.to_string());
        }));
        platform.ime.focus_in(widget);
        let (client, _server) = UnixStream::pair().expect("private protocol socket");
        let conn = Connection::from_socket(client).expect("Wayland connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let surface =
            registry.bind::<wl_client::protocol::wl_surface::WlSurface, _, _>(10, 1, &qh, ());
        let mut state = WaylandSessionState::new(platform.clipboard.clone(), platform.ime.clone());
        state.native_events = Some(platform.native_events.clone());
        let global = |state: &mut WaylandSessionState, name, interface: &str| {
            <WaylandSessionState as Dispatch<WlRegistry, ()>>::event(
                state,
                &registry,
                RegistryEvent::Global { name, interface: interface.to_string(), version: 1 },
                &(),
                &conn,
                &qh,
            );
        };
        let ime_event = |state: &mut WaylandSessionState, input: &ZwpTextInputV3, event| {
            <WaylandSessionState as Dispatch<ZwpTextInputV3, ()>>::event(
                state,
                input,
                event,
                &(),
                &conn,
                &qh,
            );
        };

        global(&mut state, 1, "wl_seat");
        global(&mut state, 2, "zwp_text_input_manager_v3");
        let old = state.text_input.clone().expect("old input");
        ime_event(&mut state, &old, ImeEvent::Enter { surface: surface.clone() });
        ime_event(
            &mut state,
            &old,
            ImeEvent::PreeditString { text: Some("old".into()), cursor_begin: 3, cursor_end: 3 },
        );
        ime_event(&mut state, &old, ImeEvent::Done { serial: 1 });
        <WaylandSessionState as Dispatch<WlRegistry, ()>>::event(
            &mut state,
            &registry,
            RegistryEvent::GlobalRemove { name: 2 },
            &(),
            &conn,
            &qh,
        );
        global(&mut state, 3, "zwp_text_input_manager_v3");
        let new = state.text_input.clone().expect("new input");
        ime_event(&mut state, &new, ImeEvent::Enter { surface });
        ime_event(
            &mut state,
            &new,
            ImeEvent::PreeditString { text: Some("new".into()), cursor_begin: 3, cursor_end: 3 },
        );
        ime_event(&mut state, &new, ImeEvent::Done { serial: 1 });
        assert!(old.is_alive(), "old input must survive until its queued events are delivered");
        assert!(observed.borrow().is_empty());

        platform.drain_native_events();
        assert_eq!(&*observed.borrow(), &["old", "", "new"]);
        assert!(!old.is_alive());
        assert!(new.is_alive());
        assert!(platform.ime.available());
        platform.ime.focus_out(widget);
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[test]
    fn reentrant_native_event_drain_preserves_callback_order() {
        let platform = Arc::new(WaylandPlatform::new());
        let hosts: Vec<_> = (0..3)
            .map(|_| platform.insert_widget(WaylandHandleKind::Window, "window", 0, 0, 10, 10))
            .collect();
        let observed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let callback_platform = Arc::clone(&platform);
        let first_observed = Arc::clone(&observed);
        let third_host = hosts[2];
        let first =
            crate::widget::Window::new("first".into(), crate::core::Rect::new(0, 0, 10, 10));
        first.closed.connect(move || {
            first_observed.lock().expect("observed").push(1);
            callback_platform
                .native_events
                .lock()
                .expect("events")
                .push_back(NativeEvent::Close(third_host));
            callback_platform.drain_native_events();
            first_observed.lock().expect("observed").push(2);
        });
        let second =
            crate::widget::Window::new("second".into(), crate::core::Rect::new(0, 0, 10, 10));
        let second_observed = Arc::clone(&observed);
        second.closed.connect(move || second_observed.lock().expect("observed").push(3));
        let third =
            crate::widget::Window::new("third".into(), crate::core::Rect::new(0, 0, 10, 10));
        let third_observed = Arc::clone(&observed);
        third.closed.connect(move || third_observed.lock().expect("observed").push(4));
        let widgets: Vec<_> = [first, second, third]
            .into_iter()
            .zip(hosts.iter())
            .map(|(window, host)| {
                let widget = crate::widget::runtime::register(Box::new(window)).expect("window");
                assert!(crate::widget::runtime::set_host_window(widget, *host));
                widget
            })
            .collect();
        {
            let mut events = platform.native_events.lock().expect("events");
            events.push_back(NativeEvent::Close(hosts[0]));
            events.push_back(NativeEvent::Close(hosts[1]));
        }
        platform.drain_native_events();
        assert_eq!(&*observed.lock().expect("observed"), &[1, 2, 3, 4]);
        for widget in widgets {
            assert!(crate::widget::runtime::unregister(widget));
        }
    }

    #[test]
    fn pending_native_events_survive_a_callback_panic() {
        let platform = WaylandPlatform::new();
        let first_host = platform.insert_widget(WaylandHandleKind::Window, "first", 0, 0, 10, 10);
        let second_host = platform.insert_widget(WaylandHandleKind::Window, "second", 0, 0, 10, 10);
        let first =
            crate::widget::Window::new("first".into(), crate::core::Rect::new(0, 0, 10, 10));
        first.closed.connect(|| panic!("test callback unwind"));
        let second =
            crate::widget::Window::new("second".into(), crate::core::Rect::new(0, 0, 10, 10));
        let delivered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let observed = Arc::clone(&delivered);
        second.closed.connect(move || observed.store(true, Ordering::SeqCst));
        let first_id = crate::widget::runtime::register(Box::new(first)).expect("first window");
        let second_id = crate::widget::runtime::register(Box::new(second)).expect("second window");
        assert!(crate::widget::runtime::set_host_window(first_id, first_host));
        assert!(crate::widget::runtime::set_host_window(second_id, second_host));
        {
            let mut events = platform.native_events.lock().expect("events");
            events.push_back(NativeEvent::Close(first_host));
            events.push_back(NativeEvent::Close(second_host));
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            platform.drain_native_events();
        }));
        assert!(result.is_err());
        assert!(!delivered.load(Ordering::SeqCst));
        platform.drain_native_events();
        assert!(delivered.load(Ordering::SeqCst));
        assert!(!crate::widget::runtime::unregister(first_id));
        assert!(crate::widget::runtime::unregister(second_id));
    }

    #[test]
    fn checked_out_session_returns_and_wakes_waiters_during_panic() {
        use std::sync::mpsc;
        use std::time::Duration;

        let (platform, _host, _surface, _xdg_surface, _toplevel, _server) = native_window_fixture();
        let platform = Arc::new(platform);
        let session = CheckedOutSession::take(&platform).expect("checkout session");
        let worker_platform = Arc::clone(&platform);
        let (started_tx, started_rx) = mpsc::channel();
        let (result_tx, result_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).expect("worker started");
            let result = worker_platform.create_window("concurrent", 0, 0, 10, 10);
            result_tx.send(result).expect("worker result");
        });
        started_rx.recv_timeout(Duration::from_secs(2)).expect("worker started");
        assert!(matches!(
            result_rx.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _session = session;
            panic!("test session unwind");
        }));
        assert!(result.is_err());
        assert_eq!(result_rx.recv_timeout(Duration::from_secs(2)).expect("worker unblocked"), 0);
        worker.join().expect("worker thread");
        assert!(!platform.native_session_checked_out.load(Ordering::SeqCst));
        assert!(platform.native_session.lock().expect("session lock").is_some());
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
        let restored = platform.native_session.lock().expect("native session lock").is_some();
        assert!(!platform.native_session_checked_out.load(Ordering::SeqCst));
        assert!(!platform.native_events_draining.load(Ordering::SeqCst));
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
    fn close_callback_can_wait_for_concurrent_window_creation() {
        use std::io::Write;
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;

        let (platform, host, _surface, _xdg_surface, toplevel, mut server) =
            native_window_fixture();
        let platform = Arc::new(platform);
        let completed = Arc::new(AtomicBool::new(false));
        let callback_platform = Arc::clone(&platform);
        let callback_completed = Arc::clone(&completed);
        let window =
            crate::widget::Window::new("close".to_string(), crate::core::Rect::new(0, 0, 100, 80));
        window.closed.connect(move || {
            let (sender, receiver) = std::sync::mpsc::channel();
            let worker_platform = Arc::clone(&callback_platform);
            let handle = std::thread::spawn(move || {
                let id = worker_platform.create_window("concurrent", 0, 0, 100, 80);
                sender.send(id).expect("send child id");
            });
            let child = receiver.recv_timeout(Duration::from_secs(2)).expect("worker completed");
            assert_eq!(child, 0, "private fixture has no compositor");
            handle.join().expect("worker thread");
            callback_completed.store(true, Ordering::SeqCst);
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
        assert!(completed.load(Ordering::SeqCst));
        assert!(platform.native_session.lock().expect("session lock").is_some());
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

        const CHILD: &str = "RW_TEST_WAYLAND_SHM_EXHAUSTION";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "platform::wayland::platform_impl::tests::live_window_creation_cleans_up_after_buffer_allocation_failure",
                    "--ignored",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .output()
                .expect("run isolated allocation failure test");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed; 0 failed"),
                "isolated allocation failure test failed:\n{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        struct Collision {
            name: std::ffi::CString,
            _fd: OwnedFd,
        }
        impl Drop for Collision {
            fn drop(&mut self) {
                // SAFETY: name is a valid C string created by this test.
                if unsafe { libc::shm_unlink(self.name.as_ptr()) } != 0 {
                    eprintln!(
                        "failed to remove test shared memory: {}",
                        std::io::Error::last_os_error()
                    );
                }
            }
        }

        let platform = WaylandPlatform::new();
        let first = platform.create_window("first", 0, 0, 100, 80);
        assert_eq!(first, 1, "first native window id");
        let next = super::NEXT_SHM_NAME.load(std::sync::atomic::Ordering::Relaxed);
        let mut collisions = Vec::with_capacity(super::SHM_NAME_ATTEMPTS);
        for offset in 0..super::SHM_NAME_ATTEMPTS {
            let nonce = next.wrapping_add(offset as u64);
            let name = std::ffi::CString::new(format!("/rw-wl-{}-2-{nonce}", std::process::id()))
                .expect("shared-memory name");
            // SAFETY: name is a valid C string and O_EXCL prevents replacing an existing object.
            let fd = unsafe {
                libc::shm_open(name.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_RDWR, 0o600)
            };
            assert!(fd >= 0, "create shared-memory collision: {}", std::io::Error::last_os_error());
            // SAFETY: fd is a newly opened descriptor whose ownership moves into OwnedFd.
            collisions.push(Collision { name, _fd: unsafe { OwnedFd::from_raw_fd(fd) } });
        }
        let rejected = platform.create_window("allocation fails", 0, 0, 100, 80);
        drop(collisions);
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
        super::assert_live_concurrent_window_creation();
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_destroy_during_session_checkout_releases_native_window() {
        super::assert_live_destroy_during_session_checkout();
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_destroy_during_session_lock_releases_native_window() {
        super::assert_live_destroy_during_session_lock();
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_running_loop_services_concurrent_window_creation() {
        use std::sync::{mpsc, Barrier};
        use std::time::{Duration, Instant};

        let platform = Arc::new(WaylandPlatform::new());
        let root = platform.create_window("running root", 0, 0, 100, 80);
        assert_ne!(root, 0);
        let host = Arc::clone(&platform);
        let coordinator = std::thread::spawn(move || {
            struct QuitOnDrop(Arc<WaylandPlatform>);
            impl Drop for QuitOnDrop {
                fn drop(&mut self) {
                    self.0.quit();
                }
            }
            let _quit = QuitOnDrop(Arc::clone(&host));
            let deadline = Instant::now() + Duration::from_secs(5);
            let observed_checkout = loop {
                if host.runtime.running.load(Ordering::SeqCst)
                    && host.native_session_checked_out.load(Ordering::Acquire)
                {
                    break true;
                }
                if Instant::now() >= deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            assert!(observed_checkout, "running loop never checked out its session");
            let barrier = Arc::new(Barrier::new(5));
            let (sender, receiver) = mpsc::channel();
            let mut workers = Vec::new();
            for _ in 0..4 {
                let host = Arc::clone(&host);
                let barrier = Arc::clone(&barrier);
                let sender = sender.clone();
                workers.push(std::thread::spawn(move || {
                    barrier.wait();
                    sender.send(host.create_window("running child", 0, 0, 100, 80)).unwrap();
                }));
            }
            drop(sender);
            barrier.wait();
            let children: Vec<_> = (0..4)
                .map(|_| receiver.recv_timeout(Duration::from_secs(10)).expect("child window"))
                .collect();
            for worker in workers {
                worker.join().expect("creation worker");
            }
            children
        });
        platform.run();
        let children = coordinator.join().expect("coordinator");
        {
            let guard = platform.native_session.lock().expect("native session lock");
            let state = &guard.as_ref().expect("native session").state;
            let mut unique = std::collections::HashSet::new();
            for &window in &children {
                assert_ne!(window, 0);
                assert_ne!(window, root);
                assert!(unique.insert(window));
                assert!(state.native_toplevels.contains_key(&window));
            }
            assert!(state.native_toplevels.contains_key(&root));
        }
        for window in children {
            assert!(platform.destroy_widget(window));
        }
        assert!(platform.destroy_widget(root));
    }

    #[test]
    #[ignore = "requires an isolated Wayland compositor with wl_shm"]
    fn live_close_callback_can_create_windows_on_both_threads() {
        use std::sync::mpsc;
        use std::time::Duration;

        let platform = Arc::new(WaylandPlatform::new());
        let host = platform.create_window("first", 0, 0, 100, 80);
        assert_ne!(host, 0);
        let created = Arc::new(std::sync::Mutex::new(Vec::new()));
        let callback_platform = Arc::clone(&platform);
        let callback_created = Arc::clone(&created);
        let window =
            crate::widget::Window::new("close".to_string(), crate::core::Rect::new(0, 0, 100, 80));
        window.closed.connect(move || {
            let local = callback_platform.create_window("reentrant", 0, 0, 100, 80);
            let worker_platform = Arc::clone(&callback_platform);
            let (sender, receiver) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                let child = worker_platform.create_window("worker", 0, 0, 100, 80);
                sender.send(child).expect("send child id");
            });
            let child = receiver.recv_timeout(Duration::from_secs(5)).expect("worker creation");
            worker.join().expect("worker thread");
            callback_created.lock().expect("created lock").extend([local, child]);
        });
        let widget = crate::widget::runtime::register(Box::new(window)).expect("window widget");
        assert!(crate::widget::runtime::set_host_window(widget, host));
        {
            let mut guard = platform.native_session.lock().expect("native session lock");
            let session = guard.as_mut().expect("native session");
            let toplevel = session.state.native_toplevels.get(&host).expect("toplevel").0.clone();
            let qh = session.event_queue.handle();
            <WaylandSessionState as Dispatch<XdgToplevel, ()>>::event(
                &mut session.state,
                &toplevel,
                Event::Close,
                &(),
                &session.conn,
                &qh,
            );
        }
        platform.dispatch_native_events();
        let created = created.lock().expect("created lock").clone();
        assert_eq!(created.len(), 2, "close callback must run");
        {
            let guard = platform.native_session.lock().expect("native session lock");
            let state = &guard.as_ref().expect("native session").state;
            for id in std::iter::once(&host).chain(created.iter()) {
                assert_ne!(*id, 0);
                assert!(state.native_toplevels.contains_key(id), "native window lost: {id}");
            }
        }
        for id in created {
            assert!(platform.destroy_widget(id));
        }
        assert!(platform.destroy_widget(host));
        assert!(crate::widget::runtime::unregister(widget));
    }

    #[test]
    #[ignore = "requires isolated Sway, SWAYSOCK, and RW_SWAYMSG"]
    fn live_close_during_window_creation_can_wait_for_a_worker() {
        use std::sync::mpsc;
        use std::time::Duration;

        let platform = Arc::new(WaylandPlatform::new());
        let title = format!("rw-close-during-create-{}", std::process::id());
        let host = platform.create_window(&title, 0, 0, 100, 80);
        assert_ne!(host, 0);
        let child = Arc::new(std::sync::Mutex::new(None));
        let callback_child = Arc::clone(&child);
        let callback_platform = Arc::clone(&platform);
        let window =
            crate::widget::Window::new("close".to_string(), crate::core::Rect::new(0, 0, 100, 80));
        window.closed.connect(move || {
            let worker_platform = Arc::clone(&callback_platform);
            let (sender, receiver) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                let id = worker_platform.create_window("worker", 0, 0, 100, 80);
                sender.send(id).expect("send child id");
            });
            let id = receiver.recv_timeout(Duration::from_secs(5)).expect("worker creation");
            worker.join().expect("worker thread");
            *callback_child.lock().expect("child lock") = Some(id);
        });
        let widget = crate::widget::runtime::register(Box::new(window)).expect("window widget");
        assert!(crate::widget::runtime::set_host_window(widget, host));
        {
            let guard = platform.native_session.lock().expect("native session lock");
            guard.as_ref().expect("native session").conn.roundtrip().expect("map window");
        }
        let swaymsg = std::env::var("RW_SWAYMSG").expect("RW_SWAYMSG");
        let output = std::process::Command::new(swaymsg)
            .arg(format!("[title=\"{title}\"] kill"))
            .output()
            .expect("request compositor close");
        assert!(output.status.success(), "swaymsg failed: {:?}", output);
        {
            let guard = platform.native_session.lock().expect("native session lock");
            guard.as_ref().expect("native session").conn.roundtrip().expect("read close request");
        }
        let outer = platform.create_window("outer", 0, 0, 100, 80);
        let child = child.lock().expect("child lock").expect("close callback ran");
        {
            let guard = platform.native_session.lock().expect("native session lock");
            let state = &guard.as_ref().expect("native session").state;
            for id in [host, outer, child] {
                assert_ne!(id, 0);
                assert!(state.native_toplevels.contains_key(&id), "native window lost: {id}");
            }
        }
        assert!(platform.destroy_widget(child));
        assert!(platform.destroy_widget(outer));
        assert!(platform.destroy_widget(host));
        assert!(crate::widget::runtime::unregister(widget));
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
