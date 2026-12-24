// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Platform runtime initialization, backend selection, and lifecycle management.
//!
//! Provides `init()`, `run()`, `quit()`, `get_platform()`, and DPI scale factor
//! querying.  Platform backends are selected at compile time based on `target_os`
//! and feature flags, then cached in a global singleton.

#[cfg(not(alloc_frugal))]
use crate::compat::OnceLock;
// `lock_guard` is an extension trait, so it has to be in scope for the recorder's
// `Mutex` to be usable without an `unwrap` on every call. Gated with the recorder:
// the alloc-frugal profile compiles no recorder, so the trait would be unused there.
#[cfg(not(alloc_frugal))]
use crate::core::MutexExt as _;
// The recorder implements `Platform`, so the trait must be nameable here. Gated with
// the recorder itself: `mini` compiles this module but not the desktop backend set.
#[cfg(all(target_os = "android", not(alloc_frugal), not(embedded_surface)))]
use crate::platform::android::AndroidPlatform;
#[cfg(all(
    any(target_env = "ohos", feature = "harmony"),
    not(target_os = "android"),
    not(alloc_frugal),
    not(embedded_surface)
))]
use crate::platform::harmony::HarmonyPlatform;
#[cfg(all(not(alloc_frugal), apple_uikit, not(embedded_surface)))]
use crate::platform::ios::IosMobilePlatform;
#[cfg(all(
    unix_desktop,
    not(target_env = "ohos"),
    not(alloc_frugal),
    not(embedded_surface),
    not(feature = "harmony")
))]
use crate::platform::linux::LinuxPlatform;
#[cfg(all(
    not(alloc_frugal),
    target_os = "macos",
    not(embedded_surface),
    any(feature = "macos", feature = "cocoa-legacy"),
    // Must mirror the `create_native_platform` gate below exactly: this import has
    // no other user, so if the two ever diverge the build warns about an unused
    // import (or fails outright).
    not(feature = "harmony")
))]
use crate::platform::macos::macos_bridge::SelectedMacOSPlatform;
#[cfg(all(not(embedded_surface), feature = "mobile-api"))]
use crate::platform::mobile;
// The trait has to be nameable here because both arms of `mobile_attach_to_native_view`
// call one of its methods, including the trait-object arm. It used to arrive through the
// `types::*` wildcard this module no longer forwards (HX-07).
#[cfg(all(feature = "mobile-api", not(alloc_frugal)))]
use crate::platform::types::MobilePlatformExtension;
// This module used to forward `platform::types::*`. Nothing outside reached it —
// `contract` is a private module and `runtime` is `pub(crate)` — so the wildcard only
// widened an internal surface without an owner (HX-07). Names are imported where used.
#[cfg(not(alloc_frugal))]
use crate::platform::types::PlatformCapabilities;
#[cfg(all(
    unix_desktop,
    not(target_env = "ohos"),
    not(embedded_surface),
    feature = "wayland-native",
    not(feature = "harmony")
))]
use crate::platform::wayland::WaylandPlatform;
#[cfg(all(
    not(alloc_frugal),
    target_os = "windows",
    not(embedded_surface),
    // Must mirror its only user, `create_native_platform`, exactly.
    not(feature = "harmony")
))]
use crate::platform::windows::WindowsPlatform;
#[cfg(not(alloc_frugal))]
use crate::platform::Platform;

// ---------------------------------------------------------------------------
// Linux runtime auto-detection: Wayland vs X11/GTK
// ---------------------------------------------------------------------------

/// Returns `true` when the process is running under a Wayland display server.
///
/// Detection strategy (tiered):
///  1. `$WAYLAND_DISPLAY` environment variable is set → Wayland
///  2. `$XDG_SESSION_TYPE` equals `"wayland"` → Wayland
///  3. Otherwise → assume X11/"plain" Linux
#[cfg(all(
    unix_desktop,
    not(target_env = "ohos"),
    not(embedded_surface),
    feature = "wayland-native",
    not(feature = "harmony")
))]
fn is_wayland_session() -> bool {
    std::env::var("WAYLAND_DISPLAY").is_ok()
        || std::env::var("XDG_SESSION_TYPE")
            .map(|t| t.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Platform constructor (auto-detect on Linux)
// ---------------------------------------------------------------------------

/// Embedded: stripped-down render-engine-only runtime.
#[cfg(all(not(alloc_frugal), embedded_surface))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(crate::platform::stub::StubPlatform::new(
        "embedded-runtime-stub",
        crate::core::PlatformFamily::Embedded,
    ))
}

#[cfg(all(
    not(alloc_frugal),
    target_os = "windows",
    not(embedded_surface),
    // Mirrors the macOS/Linux/iOS arms: the `harmony` preview backend must win on
    // any host, otherwise `--features full` defines this function twice.
    not(feature = "harmony")
))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(WindowsPlatform::new())
}

/// Select macOS backend via the bridge (BLUE11 R1.5).
/// The bridge dispatches to objc2 or cocoa based on feature flags.
///
/// The `harmony` feature excludes this arm (as it already does for the Linux
/// arms): enabling the Harmony preview backend must select `HarmonyPlatform`,
/// otherwise `--features full` (which turns on every OS feature) would define
/// `create_native_platform` twice on a macOS host.
#[cfg(all(
    not(alloc_frugal),
    target_os = "macos",
    not(embedded_surface),
    any(feature = "macos", feature = "cocoa-legacy"),
    not(feature = "harmony")
))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(SelectedMacOSPlatform::new())
}

/// macOS fallback when no macos/macos-legacy backend feature is active.
#[cfg(all(
    not(alloc_frugal),
    target_os = "macos",
    not(embedded_surface),
    not(any(feature = "macos", feature = "cocoa-legacy")),
    not(feature = "harmony")
))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(crate::platform::stub::StubPlatform::new(
        "macos-fallback-stub",
        crate::core::PlatformFamily::Desktop,
    ))
}

/// Linux runtime auto-detection:
///   - Wayland session → WaylandPlatform (when wayland-native feature enabled)
///   - Otherwise → LinuxPlatform (GTK or state-backed)
///
/// `not(target_env = "ohos")` keeps this arm off OpenHarmony, which reports
/// `target_os = "linux"` and must select `HarmonyPlatform` instead (see below).
#[cfg(all(
    not(alloc_frugal),
    unix_desktop,
    not(target_env = "ohos"),
    not(embedded_surface),
    feature = "wayland-native",
    not(feature = "harmony")
))]
fn create_native_platform() -> Box<dyn Platform> {
    if is_wayland_session() {
        Box::new(WaylandPlatform::new())
    } else {
        Box::new(LinuxPlatform::new())
    }
}

/// Linux without wayland-native feature → always use LinuxPlatform.
///
/// Both the `harmony` feature and the OpenHarmony target exclude this arm: either
/// must select `HarmonyPlatform`, matching the `any(target_env = "ohos",
/// feature = "harmony")` arm below. Without the `target_env` test the two arms
/// would both match on OpenHarmony and `create_native_platform` would be defined
/// twice — a hard error, not a silent fallback.
#[cfg(all(
    not(alloc_frugal),
    unix_desktop,
    not(target_env = "ohos"),
    not(embedded_surface),
    not(feature = "wayland-native"),
    not(feature = "harmony")
))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(LinuxPlatform::new())
}

/// Android platform backend (state-driven, optionally JNI-backed).
#[cfg(all(
    not(alloc_frugal),
    target_os = "android",
    not(embedded_surface),
    // Mirrors the HarmonyOS arm's own `not(target_os = "android")` exclusion, and
    // keeps the two mutually exclusive when the feature is set on an Android host.
    not(feature = "harmony")
))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(AndroidPlatform::new())
}

/// HarmonyOS (OpenHarmony `ohos` target, or the `harmony` preview feature on
/// any host). Falls back to the state-backed Harmony backend.
///
/// The target test is `target_env`, not `target_os`: `*-unknown-linux-ohos`
/// targets report `target_os = "linux"`, so a `target_os = "ohos"` arm here
/// would never be reached and OpenHarmony builds would silently get
/// `LinuxPlatform` (which requires GTK, absent on OpenHarmony).
#[cfg(all(
    any(target_env = "ohos", feature = "harmony"),
    not(target_os = "android"),
    not(alloc_frugal),
    not(embedded_surface)
))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(HarmonyPlatform::new())
}

/// iOS state-backed platform backend.
#[cfg(all(not(alloc_frugal), apple_uikit, not(embedded_surface), not(feature = "harmony")))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(IosMobilePlatform::new())
}

/// Redox OS backend over the Orbital display server.
///
/// Orbital is the only windowing protocol Redox has; the backend opens a real
/// `orbclient::Window` and paints the library's control tree into it. Gated on the target (not a
/// feature) because no other host can run Orbital.
#[cfg(all(
    not(alloc_frugal),
    target_os = "redox",
    not(embedded_surface),
    not(feature = "harmony")
))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(crate::platform::redox::OrbitalPlatform::new())
}

/// WASM backend — used on `wasm32` targets when the `wasm` feature is enabled and Harmony preview
/// is not overriding the runtime selection. On wasm32 the event loop is driven by
/// `request_animation_frame`; elsewhere the same backend uses a polling fallback
/// (used for development/testing).
#[cfg(all(
    not(alloc_frugal),
    not(embedded_surface),
    feature = "wasm",
    target_arch = "wasm32",
    not(feature = "harmony")
))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(crate::platform::wasm::WasmPlatform::default())
}

#[cfg(all(
    not(alloc_frugal),
    not(embedded_surface),
    not(all(feature = "wasm", target_arch = "wasm32")),
    not(target_os = "android"),
    not(any(target_env = "ohos", feature = "harmony")),
    not(any(
        target_os = "windows",
        target_os = "macos",
        unix_desktop,
        apple_uikit,
        target_os = "redox"
    ))
))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(crate::platform::stub::StubPlatform::new(
        "unknown-runtime-stub",
        crate::core::PlatformFamily::Desktop,
    ))
}

// ---------------------------------------------------------------------------
// Global platform singleton
// ---------------------------------------------------------------------------

/// A **fresh** instance of the backend this build resolves to, for tests that open windows.
///
/// # Why a second instance rather than the global one
///
/// The global backend is a `OnceLock`, so every test in the binary shares one window table. A host
/// whose model is one window (`harmony`, `android`, `wasm`) can therefore serve exactly one caller:
/// the second `create_window` answers `0` by design (BLUE28 B28.43), and a test that asks for a
/// window after any sibling test already opened one reports "this host cannot open a window" — a
/// false finding about a backend behaving as documented. Measured: `platform::contract_tests` and
/// `platform::teardown_tests` failed only under `--features full`, where the harmony preview backend
/// is resolved on a non-OpenHarmony host, while passing when run on their own.
///
/// What those tests are about is the **resolution**: which backend this host gets and what it can
/// do. `create_native_platform` is that resolution, and calling it a second time yields the same
/// backend type with an empty window table, so each test owns the host it asserts on without the
/// assertions being weakened. Serialising the tests on one shared host was the alternative and it
/// cannot work here: tests that mount a window widget (`ControlBackend::create_window` → the
/// host window) never touch that lock, so a window they leave behind would still be there.
#[cfg(all(test, not(alloc_frugal)))]
pub(crate) fn fresh_native_platform() -> Box<dyn Platform> {
    create_native_platform()
}

#[cfg(not(alloc_frugal))]
static PLATFORM: OnceLock<Box<dyn Platform>> = OnceLock::new();

/// Returns the process-global platform backend instance.
///
/// A thread-local override installed by [`with_recorded_invalidations`] takes
/// precedence, so a test can observe what the runtime asked a backend to do without
/// swapping the process-global singleton.
#[cfg(not(alloc_frugal))]
pub fn get_platform() -> &'static dyn Platform {
    if let Some(overridden) = PLATFORM_OVERRIDE.try_with(|slot| *slot.borrow()).ok().flatten() {
        return overridden;
    }
    PLATFORM.get_or_init(create_native_platform).as_ref()
}

/// A platform override that records what it was asked to invalidate.
///
/// # Why this exists
///
/// Whether the damage tracker actually *told the platform* about a region is the whole
/// question the partial-repaint wiring has to answer, and it is invisible from outside:
/// the tracker's state says what was recorded, not what the backend was asked to do.
/// The process-global platform is a `OnceLock`, so it cannot be swapped out per test,
/// and a test that reached the real backend would either do nothing (no window) or
/// touch a display.
///
/// So the override is thread-local and consulted by [`get_platform`] before the
/// singleton. It is `#[cfg(test)]` in effect — the type is public because the runtime
/// tests live in a different module, but nothing outside tests installs one.
///
/// Gated with the trait it implements: the alloc-frugal profile has no `Platform` to
/// implement, and no invalidation path to record.
#[cfg(not(alloc_frugal))]
pub struct RecordingInvalidations {
    calls:
        crate::compat::Mutex<alloc::vec::Vec<(crate::core::ObjectId, Option<crate::core::Rect>)>>,
    /// Whether to claim the narrowed repaint succeeded.
    ///
    /// `true` models a backend that can narrow (`GTK`'s `queue_draw_area`); `false`
    /// models one that cannot, which must drive the caller's fallback.
    narrows: core::sync::atomic::AtomicBool,
}

#[cfg(not(alloc_frugal))]
impl RecordingInvalidations {
    /// A recorder that accepts narrowed repaints.
    pub fn new() -> Self {
        Self {
            calls: crate::compat::Mutex::new(alloc::vec::Vec::new()),
            narrows: core::sync::atomic::AtomicBool::new(true),
        }
    }

    /// A recorder that refuses narrowed repaints, modelling a backend without them.
    pub fn refusing_narrowing() -> Self {
        Self {
            calls: crate::compat::Mutex::new(alloc::vec::Vec::new()),
            narrows: core::sync::atomic::AtomicBool::new(false),
        }
    }

    /// What the backend was asked to invalidate, in order.
    ///
    /// An entry with `Some(rect)` is a narrowed repaint; `None` is a whole-surface
    /// one. Recording both in one list is what lets a test distinguish "narrowed" from
    /// "fell back".
    pub fn calls(&self) -> alloc::vec::Vec<(crate::core::ObjectId, Option<crate::core::Rect>)> {
        self.calls.lock_guard().clone()
    }

    /// Forgets every recorded call.
    pub fn clear(&self) {
        self.calls.lock_guard().clear();
    }
}

#[cfg(not(alloc_frugal))]
impl Default for RecordingInvalidations {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(alloc_frugal))]
impl Platform for RecordingInvalidations {
    fn backend_name(&self) -> &'static str {
        "recording-test-backend"
    }

    fn family(&self) -> crate::core::PlatformFamily {
        crate::core::PlatformFamily::Desktop
    }

    fn init(&self) {}

    fn run(&self) {}

    fn quit(&self) -> bool {
        true
    }

    fn create_window(
        &self,
        _title: &str,
        _x: i32,
        _y: i32,
        _width: u32,
        _height: u32,
    ) -> crate::core::ObjectId {
        0
    }

    fn invalidate_surface(&self, id: crate::core::ObjectId) -> bool {
        self.calls.lock_guard().push((id, None));
        true
    }

    fn invalidate_surface_rect(&self, id: crate::core::ObjectId, rect: crate::core::Rect) -> bool {
        if !self.narrows.load(core::sync::atomic::Ordering::SeqCst) {
            // The contract: `false` means "I did not narrow it", and the caller falls
            // back. Recording nothing is deliberate — a backend that claims to fail
            // must not also have queued a repaint.
            return false;
        }
        self.calls.lock_guard().push((id, Some(rect)));
        true
    }
}

#[cfg(not(alloc_frugal))]
thread_local! {
    /// Per-thread platform override installed by [`with_recorded_invalidations`].
    #[allow(clippy::missing_const_for_thread_local)]
    static PLATFORM_OVERRIDE: core::cell::RefCell<Option<&'static dyn Platform>> =
        core::cell::RefCell::new(None);
}

/// Runs `f` with `recorder` as the active platform.
///
/// Restores the previous override even when `f` panics, so a failing test cannot leak
/// its recorder into whatever runs next on the same thread.
#[cfg(not(alloc_frugal))]
pub fn with_recorded_invalidations<R>(
    recorder: &'static RecordingInvalidations,
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<&'static dyn Platform>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0;
            let _ = PLATFORM_OVERRIDE.try_with(|slot| *slot.borrow_mut() = previous);
        }
    }

    let previous = PLATFORM_OVERRIDE
        .try_with(|slot| {
            let previous = *slot.borrow();
            *slot.borrow_mut() = Some(recorder);
            previous
        })
        .unwrap_or(None);
    let _restore = Restore(previous);
    f()
}

/// Runs `f` with `platform` as the active platform for this thread.
///
/// The general form of [`with_recorded_invalidations`]: an embedding host, or a test
/// that wants to drive a real backend (say the stub) while the process default is
/// something else, installs its backend here. The override is thread-local and scoped,
/// so concurrent tests on other threads keep the process default, and it is restored
/// even when `f` panics.
///
/// This exists because the platform singleton is `OnceLock`-memoized: without an
/// override there is no way to substitute a backend after the default one has been
/// created, which would make a backend unwirable in a test.
#[cfg(not(alloc_frugal))]
pub fn with_platform<R>(platform: &'static dyn Platform, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<&'static dyn Platform>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0;
            let _ = PLATFORM_OVERRIDE.try_with(|slot| *slot.borrow_mut() = previous);
        }
    }

    let previous = PLATFORM_OVERRIDE
        .try_with(|slot| {
            let previous = *slot.borrow();
            *slot.borrow_mut() = Some(platform);
            previous
        })
        .unwrap_or(None);
    let _restore = Restore(previous);
    f()
}

/// Initializes the platform backend.
#[cfg(not(alloc_frugal))]
pub fn init() {
    // Capability probes that spawn a child process run on their own threads (G-603); start them
    // here so a print dialog opened later reads a settled answer instead of starting the probe.
    crate::platform::types::warm_print_probes();
    get_platform().init();
}

/// Runs the platform main loop.
#[cfg(not(alloc_frugal))]
pub fn run() {
    get_platform().run();
    // A request made while this loop ran is spent once the loop is over: it asked *this* session
    // to stop, and this session has stopped. Clearing it here is what keeps one session's request
    // from ending the next one in the same process — a later `run` whose first frame reads a
    // leftover would stop immediately, which is the opposite of what its host asked for.
    //
    // The clearing is needed because a loop can leave without driving another frame (the state
    // backends' loops test their own exit condition, which a request also clears), so the tick
    // that normally consumes the request never runs again. `take` is a no-op in the case where the
    // tick did consume it, which is why this is unconditional rather than checked.
    let _ = crate::platform::stop::take();
}

/// Requests platform main loop shutdown, from any thread.
///
/// # What "from any thread" costs, and why it is free here
///
/// No toolkit accepts a stop from an arbitrary thread (`-[NSApplication stop:]` is
/// main-thread-only, `gtk_main_quit` walks a global main-loop stack only the loop's thread may
/// touch, `PostQuitMessage` is thread-affine). The immediate path is therefore tried first, on
/// the calling thread: on the loop's thread [`Platform::quit`] performs the toolkit's own stop
/// and this returns `true` without recording anything. When the backend refuses (`false`), this
/// records **one** request that the loop reads at its own next frame — never both, because the
/// GTK backend already records its own request when it is off the main thread, and a second
/// request would outlive the loop that consumed the first and stop the next session. See
/// [`crate::platform::stop`] for the seam and for the backends' tick.
///
/// # Return value
///
/// `true` when this call put the session on a path to ending, which is one of two facts:
///
/// * a loop in this process has driven a frame, so it reads the request at its next one and
///   stops ([`crate::platform::stop::loop_has_ticked`]); or
/// * the backend performed its own stop from here ([`Platform::quit`] — the state backends make
///   their loop's exit condition false, which any thread may do).
///
/// `false` means neither happened: no loop has ticked, and this thread could not perform the
/// backend's stop, so nothing is reading the request right now and a caller that needs the
/// session over must arrange that itself (`std::process::exit`, or a bounded wait). The request
/// is not discarded in that case: a loop started afterwards reads it at its first frame.
///
/// This is the entry a host should call when it is not driving the loop: it is the only one
/// that works from a thread the toolkit would refuse, and its answer is the fact such a host
/// needs ("will this session end?").
#[cfg(not(alloc_frugal))]
pub fn quit() -> bool {
    // Record at most **one** request. The backend may perform the stop itself (the state
    // backends, or a toolkit on its own thread), and the GTK backend records the request itself
    // when it is off the main thread; recording unconditionally here would arm a second request
    // that the current loop never consumes. Measured: `crate::quit()` from a non-GTK-main thread
    // left one request pending, which then stopped the *next* loop in the same process at its
    // first frame — the opposite of the documented "a request stops one loop".
    if get_platform().quit() {
        return true;
    }
    // The backend refused: no loop has necessarily ticked, so the answer is the honest fact a
    // caller needs before arranging its own ending.
    crate::platform::stop::request()
}

/// Returns runtime capabilities for the active backend.
#[cfg(not(alloc_frugal))]
pub fn capabilities() -> PlatformCapabilities {
    get_platform().capabilities()
}

/// Returns the backend name of the active platform (e.g. `"gtk"`, `"cocoa"`,
/// `"WindowsPlatform"`, `"wasm-state-backend"`).
#[cfg(not(alloc_frugal))]
pub fn backend_name() -> &'static str {
    get_platform().backend_name()
}

/// Runtime GUI mode contract used by demos/tools to explain visible behavior.
///
/// # Why this exists at all
///
/// A backend that compiles everywhere but creates no window is, on a host without its
/// native toolkit, indistinguishable from a working one *from the log*: the event loop
/// runs, the demo prints its progress, and no window appears. `runtime_gui_mode()` is
/// the one call a demo makes before `run()` so that failure is announced instead of
/// puzzled over. It is therefore a **user-visible contract**: a backend misclassified
/// here produces a wrong message at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeGuiMode {
    /// Backend is expected to create native windows and run an interactive event loop.
    NativeInteractive,
    /// Backend is preview/stub-like and may not render native windows.
    PreviewOrStub,
}

/// Resolve GUI mode for a specific platform backend.
///
/// # The evidence for "can open a window", and why it used to be a name
///
/// There is no `Platform::gui_mode()` method, and the string this used to match on is a *label*
/// the backend chooses for itself. Strings do not fail to compile when they go stale, which is
/// what happened here:
///
/// * `"harmony-desktop"` was still matched after the Harmony backend renamed itself to
///   `"harmony-state-backend"`, so one arm was dead. It was masked because the same arm
///   *also* listed the new name, and both answer `PreviewOrStub` — a coincidence, not a
///   design.
/// * `"android-state-backend"`, `"ios-state-backend"`, `"wasm-state-backend"`,
///   `"portable"` and the two macOS fallback names were **not** listed at all. They fell
///   through the `_` arm, which happens to answer `PreviewOrStub` — the *right* answer for
///   the wrong reason, and one that would break silently the day a backend's honest mode
///   becomes `NativeInteractive`.
/// * `"WindowsPlatform"` was listed instead of the lower-case capability-style name every
///   other backend reports, because that backend's `backend_name` returns its type name.
///   One table therefore encoded two naming conventions (P-204).
///
/// # What the evidence for "can open a window" actually is
///
/// The **first** attempt at a fix required `platform.capabilities().dpi_scaling` as runtime
/// evidence, on the reasoning that a backend with no display has nothing to scale against.
/// That was wrong, and it was wrong in the same shape as the bug it replaced. Two facts
/// conspired:
///
/// 1. The same round corrected the macOS backend's `capabilities()` to report
///    `dpi_scaling: false` — correctly, because `MacOSPlatform` never overrides
///    `dpi_scale_factor()` and so answers the trait default `1.0`.
/// 2. `"cocoa"` is that backend, it **does** open AppKit windows (`init()` calls
///    `NSApplication::sharedApplication`/`finishLaunching`; `run()` calls `NSApp().run()`),
///    and it is the backend the shipped `desktop` profile selects on macOS.
///
/// So the conjunction made the real, reachable macOS backend answer `PreviewOrStub`, and a
/// `desktop` build would have told every macOS user "no window will appear". Two individually
/// correct changes met at one predicate and produced a third behaviour neither had been
/// tested for — because both `cocoa` arms are `#[cfg]`-gated to a host that is not the one
/// the test ran on.
///
/// `dpi_scaling` answers "can this backend *ask the display* its scale factor". That is not
/// the question. The question is "is a native window path compiled in", and that is a
/// **compile-time** fact about the build.
///
/// # The rule
///
/// A backend is interactive when the native window path it is running is compiled into
/// **this** build. Two kinds of evidence express that, and neither is a name:
///
/// * **The backend's type.** `create_native_platform` constructs `SelectedMacOSPlatform` and
///   `WindowsPlatform`; those types only exist when their target and feature are both active, so
///   a successful downcast *is* the compile-time proof. This replaces the `"cocoa"` and
///   `"WindowsPlatform"` string arms, and it also covers the objc2 backend the `macos` feature
///   selects through the same constructor — a backend that bootstraps `NSApplication` and pumps
///   its run loop, so calling it a preview was the wrong answer for the right selector.
/// * **`cfg!` for the two Unix backends.** GTK and Wayland answer the same `backend_name()` from
///   a build with no toolkit behind them, so their name carries no evidence; the feature flag
///   does. They are the only two left, and they are compile-time constants rather than a runtime
///   table, so a new backend cannot be silently omitted from them.
///
/// Everything else is a preview. The fallback is the honest direction: telling a user "no
/// window will appear" about a backend that turns out to work costs a moment of confusion;
/// telling them a window will appear and having none costs the whole session.
#[cfg(not(alloc_frugal))]
pub fn runtime_gui_mode_for(platform: &dyn Platform) -> RuntimeGuiMode {
    // Type evidence. The gates mirror the imports and `create_native_platform` arms above exactly:
    // a build that cannot construct the type cannot downcast to it either.
    #[cfg(all(
        not(alloc_frugal),
        target_os = "macos",
        not(embedded_surface),
        any(feature = "macos", feature = "cocoa-legacy"),
        not(feature = "harmony")
    ))]
    if platform.as_any().downcast_ref::<SelectedMacOSPlatform>().is_some() {
        return RuntimeGuiMode::NativeInteractive;
    }
    #[cfg(all(
        not(alloc_frugal),
        target_os = "windows",
        not(embedded_surface),
        not(feature = "harmony")
    ))]
    if platform.as_any().downcast_ref::<WindowsPlatform>().is_some() {
        return RuntimeGuiMode::NativeInteractive;
    }

    // `gtk` and `wayland` are conditional on the target *and* on their native feature: the
    // same `backend_name()` is returned by a toolkit-less build (see
    // `linux/platform_impl.rs`), so the name alone is not enough for them.
    // `matches!` cannot express two arms whose value is `cfg!`-dependent; the macro suggestion
    // would report true for a wayland/gtk build without the corresponding native feature.
    #[allow(clippy::match_like_matches_macro)]
    let native_capable = match platform.backend_name() {
        "wayland" => cfg!(all(unix_desktop, feature = "wayland-native")),
        "gtk" => cfg!(all(unix_desktop, feature = "gtk-native")),
        _ => false,
    };
    if native_capable {
        RuntimeGuiMode::NativeInteractive
    } else {
        RuntimeGuiMode::PreviewOrStub
    }
}

/// Resolve GUI mode for the active process-global backend.
#[cfg(not(alloc_frugal))]
pub fn runtime_gui_mode() -> RuntimeGuiMode {
    runtime_gui_mode_for(get_platform())
}

/// Returns logical DPI scale factor for the active backend.
#[cfg(not(alloc_frugal))]
pub fn dpi_scale_factor() -> f32 {
    get_platform().dpi_scale_factor()
}

/// Returns the displays the active backend reports.
///
/// See [`Platform::displays`](crate::platform::Platform::displays) for what an empty list means.
#[cfg(not(alloc_frugal))]
pub fn displays() -> alloc::vec::Vec<crate::platform::types::Display> {
    get_platform().displays()
}

/// Returns which display a window is on, when the active backend can answer.
///
/// See [`Platform::display_of_window`](crate::platform::Platform::display_of_window).
#[cfg(not(alloc_frugal))]
pub fn display_of_window(
    window_id: crate::core::ObjectId,
) -> Option<crate::platform::types::DisplayId> {
    get_platform().display_of_window(window_id)
}

/// Returns a revision of the active backend's display set.
///
/// See [`Platform::display_generation`](crate::platform::Platform::display_generation).
#[cfg(not(alloc_frugal))]
pub fn display_generation() -> u64 {
    get_platform().display_generation()
}

// ---------------------------------------------------------------------------
// Mobile extension (not embedded)
// ---------------------------------------------------------------------------

/// Returns the mobile backend name.
#[cfg(feature = "mobile-api")]
pub fn mobile_backend_name() -> &'static str {
    #[cfg(not(embedded_surface))]
    {
        // Prefer the active platform's own mobile extension so the name matches
        // the backend `get_platform()` returns. Only fall back to the preview
        // singleton when the active platform is not a mobile backend (e.g. running
        // the mobile API on a desktop host for development).
        if let Some(ext) = get_platform().mobile_extension() {
            return match ext.mobile_backend() {
                crate::platform::types::MobileBackend::Android => "android-mobile",
                crate::platform::types::MobileBackend::Ios => "ios-mobile",
                crate::platform::types::MobileBackend::HarmonyMobile => "harmony-mobile",
            };
        }
        mobile::get_mobile_platform().backend_name()
    }
    #[cfg(embedded_surface)]
    {
        "embedded"
    }
}

/// Attaches the mobile backend to a native view handle.
#[cfg(feature = "mobile-api")]
pub fn mobile_attach_to_native_view(native_handle: usize) -> bool {
    #[cfg(not(embedded_surface))]
    {
        // Route to the live platform's mobile extension first: on Android/iOS
        // this is the same instance widget creation uses, so the attached view
        // and the widget state stay in one object.
        if let Some(ext) = get_platform().mobile_extension() {
            return ext.attach_to_native_view(native_handle);
        }
        mobile::get_mobile_platform().attach_to_native_view(native_handle)
    }
    #[cfg(embedded_surface)]
    {
        let _ = native_handle;
        false
    }
}

#[cfg(all(test, not(alloc_frugal)))]
mod selection_tests {
    use super::*;
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test;

    fn assert_backend_type<T: 'static>(platform: &dyn Platform) {
        assert!(
            platform.as_any().downcast_ref::<T>().is_some(),
            "runtime selected unexpected backend type: {}",
            platform.backend_name()
        );
    }

    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn create_native_platform_constructs_the_backend_selected_by_target() {
        let platform = create_native_platform();

        #[cfg(embedded_surface)]
        {
            assert_backend_type::<crate::platform::stub::StubPlatform>(&*platform);
            assert_eq!(platform.backend_name(), "embedded-runtime-stub");
        }

        #[cfg(all(not(embedded_surface), target_os = "windows", not(feature = "harmony")))]
        assert_backend_type::<WindowsPlatform>(&*platform);

        #[cfg(all(
            not(embedded_surface),
            target_os = "macos",
            feature = "macos",
            not(feature = "harmony")
        ))]
        assert_backend_type::<crate::platform::macos_objc2::MacOSObjc2Platform>(&*platform);

        #[cfg(all(
            not(embedded_surface),
            target_os = "macos",
            not(feature = "macos"),
            feature = "cocoa-legacy",
            not(feature = "harmony")
        ))]
        assert_backend_type::<crate::platform::macos::MacOSPlatform>(&*platform);

        #[cfg(all(
            not(embedded_surface),
            target_os = "macos",
            not(any(feature = "macos", feature = "cocoa-legacy")),
            not(feature = "harmony")
        ))]
        {
            assert_backend_type::<crate::platform::stub::StubPlatform>(&*platform);
            assert_eq!(platform.backend_name(), "macos-fallback-stub");
        }

        #[cfg(all(
            not(embedded_surface),
            unix_desktop,
            not(target_env = "ohos"),
            feature = "wayland-native",
            not(feature = "harmony")
        ))]
        if is_wayland_session() {
            assert_backend_type::<WaylandPlatform>(&*platform);
        } else {
            assert_backend_type::<LinuxPlatform>(&*platform);
        }

        #[cfg(all(
            not(embedded_surface),
            unix_desktop,
            not(target_env = "ohos"),
            not(feature = "wayland-native"),
            not(feature = "harmony")
        ))]
        assert_backend_type::<LinuxPlatform>(&*platform);

        #[cfg(all(not(embedded_surface), target_os = "android", not(feature = "harmony")))]
        assert_backend_type::<AndroidPlatform>(&*platform);

        #[cfg(all(
            not(embedded_surface),
            any(target_env = "ohos", feature = "harmony"),
            not(target_os = "android")
        ))]
        assert_backend_type::<HarmonyPlatform>(&*platform);

        #[cfg(all(not(embedded_surface), apple_uikit, not(feature = "harmony")))]
        assert_backend_type::<IosMobilePlatform>(&*platform);

        #[cfg(all(not(embedded_surface), target_os = "redox", not(feature = "harmony")))]
        assert_backend_type::<crate::platform::redox::OrbitalPlatform>(&*platform);

        #[cfg(all(
            not(embedded_surface),
            target_arch = "wasm32",
            feature = "wasm",
            not(feature = "harmony")
        ))]
        assert_backend_type::<crate::platform::wasm::WasmPlatform>(&*platform);

        #[cfg(all(
            not(embedded_surface),
            not(all(feature = "wasm", target_arch = "wasm32")),
            not(target_os = "android"),
            not(any(target_env = "ohos", feature = "harmony")),
            not(any(
                target_os = "windows",
                target_os = "macos",
                unix_desktop,
                apple_uikit,
                target_os = "redox"
            ))
        ))]
        {
            assert_backend_type::<crate::platform::stub::StubPlatform>(&*platform);
            assert_eq!(platform.backend_name(), "unknown-runtime-stub");
        }
    }
}
