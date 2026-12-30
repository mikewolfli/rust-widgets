// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The traits a platform backend implements.

// The contract's own vocabulary: `Platform` names these types in its signatures, and they live in
// the sibling `values` module.
use super::values::*;
use crate::compat::{String, Vec};
use crate::core::{ObjectId, Orientation, PlatformFamily};
use std::time::Instant;

/// Platform backend contract used by widget/runtime layers.
///
/// Core lifecycle methods are required. Optional capabilities (IME,
/// accessibility, drag-and-drop) have default no-op implementations
/// on the Platform trait itself — backends override them when supported.
pub trait Platform: Send + Sync {
    /// Returns self as a `&dyn Any` for downcasting.
    fn as_any(&self) -> &dyn core::any::Any {
        // Safe fallback — unsized coercion on a unit type avoids panicking.
        // Concrete backends should override with a self-referencing impl.
        static UNIT: () = ();
        &UNIT as &dyn core::any::Any
    }
    /// Returns the mobile backend extension when this platform drives a mobile
    /// native view.
    ///
    /// Mobile runtimes (Android/iOS) override this so the `mobile-*` runtime
    /// helpers configure the *same* platform instance that `get_platform()`
    /// returns, instead of a separate preview singleton. Desktop/stub backends
    /// keep the default `None`.
    #[cfg(feature = "mobile-api")]
    fn mobile_extension(&self) -> Option<&dyn MobilePlatformExtension> {
        None
    }
    /// Returns backend identifier string.
    fn backend_name(&self) -> &'static str;
    /// Returns platform family classification.
    fn family(&self) -> PlatformFamily;
    /// Runtime capabilities exposed by the current backend.
    ///
    /// # What the default answers, and why it is not inferred
    ///
    /// The honest default is **no host integration at all**: a backend that does not override
    /// this reports `false` for `dpi_scaling`, `ime`, `accessibility` and `native_menu`, and
    /// `true` only for `typed_widget_trigger` — which is implemented by the library, not the
    /// host, so it cannot be absent.
    ///
    /// # Why the family no longer decides it
    ///
    /// It used to report the four host integrations as `true` iff `self.family()` was
    /// `PlatformFamily::Desktop`. That is an **inference from a classification to a capability**:
    /// a family says what kind of machine this is, not which integrations the build actually
    /// wired up. A backend that forgot to override inherited `true` and silently claimed a
    /// native menu it does not honour — the exact "plausible fake value" rule #37 forbids. Each
    /// backend already states its own answer where it is true; a default of `false` makes a
    /// forgotten override **under-claim** (a missing feature) instead of **over-claiming** (a
    /// feature that fails at runtime), which is the direction a default must err.
    ///
    /// The capability-matrix gate compares what each backend claims against this default, so a
    /// backend that reports `false` here on purpose is visible rather than merely quiet.
    fn capabilities(&self) -> PlatformCapabilities {
        // One definition for the honest default. This used to spell the literal out again
        // beside `default_capabilities_for`, which is the same flags written twice — the
        // drift shape principle #54 forbids, and the one the capability-matrix gate reads.
        default_capabilities_for(self.family())
    }
    /// Hosted capability contract published by desktop-capable runtimes.
    fn hosted_capability_contract(&self) -> Option<HostedCapabilityContract> {
        if matches!(self.family(), PlatformFamily::Desktop) {
            // The two types are one alias, so the backend's own report *is* the
            // contract — there is nothing to convert and nothing to keep in sync.
            Some(self.capabilities())
        } else {
            None
        }
    }

    /// Legacy mechanism-vocabulary spelling of [`Self::hosted_capability_contract`].
    #[deprecated(
        note = "use `hosted_capability_contract`; the contract describes a hosted backend, not a mechanism"
    )]
    fn native_capability_contract(&self) -> Option<HostedCapabilityContract> {
        self.hosted_capability_contract()
    }
    /// Embedded capability contract published by constrained runtimes.
    ///
    /// `low_memory_mode` is `false` by default — the same rule [`Self::capabilities`] states: the
    /// default must not claim a mode this backend has not declared. An embedded backend that
    /// really runs under a memory budget overrides and says so.
    fn embedded_capability_contract(&self) -> Option<EmbeddedCapabilityContract> {
        if matches!(self.family(), PlatformFamily::Embedded) {
            Some(EmbeddedCapabilityContract {
                fixed_dpi: self.dpi_scale_factor() == 1.0,
                low_memory_mode: false,
                typed_widget_trigger: self.capabilities().typed_widget_trigger,
            })
        } else {
            None
        }
    }
    /// Logical DPI scale factor for coordinate transforms.
    fn dpi_scale_factor(&self) -> f32 {
        1.0
    }

    /// The DPI scale factor of the display a specific window is on.
    ///
    /// The default delegates to [`Self::dpi_scale_factor`], which is the honest answer for a
    /// backend whose scale is a single host-wide value. A backend that can resolve a window's own
    /// monitor (Win32's `GetDpiForWindow`) overrides this so a window dragged across a mixed-DPI
    /// desktop reports the monitor it is actually on rather than the primary monitor's scale.
    fn dpi_scale_factor_for_window(&self, _window_id: ObjectId) -> f32 {
        self.dpi_scale_factor()
    }
    /// The displays this host can place windows on, in the backend's own order.
    ///
    /// # What an empty list means
    ///
    /// `Vec::new()` is the default, and it says "this backend reports no displays" — a state-only
    /// backend genuinely has none, and a backend that does not enumerate them reports the same
    /// honest absence rather than a made-up screen (principle #37; the same direction every default
    /// on this trait errs). A host that needs to know the difference before it relies on the list
    /// pairs it with [`PlatformCapabilities::dpi_scaling`], which is `false` on exactly the
    /// backends whose display facts are not measured here.
    ///
    /// # What a backend that implements it must be able to answer
    ///
    /// At least one entry on a real desktop session, the entry's `scale` changing when the
    /// display's DPI changes, and the list shrinking when a display is unplugged. The Linux/GTK
    /// backend reads these from GDK's monitor list; see its override for the mechanics.
    fn displays(&self) -> Vec<Display> {
        Vec::new()
    }
    /// Identifies the display a window currently occupies, or `None` when that cannot be answered.
    ///
    /// `None` is the default for the same reason [`Self::displays`] is empty by default: a backend
    /// that does not track window placement reports an honest absence. A backend that implements it
    /// answers from the window's own position against [`Self::displays`].
    fn display_of_window(&self, _window_id: ObjectId) -> Option<DisplayId> {
        None
    }
    /// A value that changes when the set of displays changes (a display attached or removed, the
    /// primary display changed, or a display's DPI changed).
    ///
    /// # Why a re-readable counter and not a callback
    ///
    /// The library cannot deliver a callback on a thread the host is not running, and a host that
    /// does not own the loop cannot be *pushed* an event. What it can be given is a value it
    /// compares against the one it saw last — the same shape [`crate::asset::AssetWatcher`] uses for
    /// its change signal. `0` means "this backend does not report display changes", the honest
    /// default; a host that reads a non-zero value must treat equality as "nothing changed" only
    /// within one backend, so the two are compared with each other, never to `0`.
    ///
    /// A backend may derive this from the current configuration (so it is a *revision* rather than a
    /// pushed notification) or bump it from a native signal; either way the contract is only that a
    /// different value means ["re-read `displays()`"].
    ///
    /// ["re-read `displays()`"]: Platform::displays
    fn display_generation(&self) -> u64 {
        0
    }

    /// Metadata about one display, beyond [`Display`]'s geometry.
    ///
    /// `None` when the id does not name a display this backend enumerated, or when the backend has
    /// no metadata source at all. A `Some` with every field `None` means the display exists but no
    /// optional fact is readable; that distinction is why the outer `Option` is kept.
    fn display_info(&self, _display: DisplayId) -> Option<DisplayInfo> {
        None
    }

    /// Whether this backend can pace the frame loop against the display's presentation clock.
    ///
    /// `false` is the default, and it means the caller keeps the fixed frame-interval grid. A
    /// backend that answers `true` also implements [`Self::next_vsync_deadline`], which is the
    /// only value the loop consumes; no native display-link object crosses this boundary.
    fn supports_vsync_frame(&self) -> bool {
        false
    }

    /// The next instant at which the display is expected to present a frame, when known.
    ///
    /// `None` is the honest default and the answer while a supporting backend has not received
    /// its first presentation callback yet. The value is a plain [`Instant`] so the frame loop
    /// can wait for it without knowing which native signal produced it.
    ///
    /// A backend that reports a deadline must keep it current: a stale deadline is worse than
    /// `None` because the loop would schedule against a moment that has already passed.
    fn next_vsync_deadline(&self) -> Option<Instant> {
        None
    }

    /// Called immediately before the host presents a frame, so a compositor-backed backend can
    /// align its frame callback with the presentation (BLUE28 B28.42).
    ///
    /// The default is a no-op: a backend whose presentation is synchronous (Win32, AppKit, GTK's
    /// drawing area) already has nothing to wait for. The library never starts a frame loop of its
    /// own from here; the host drives the loop and calls this at the point it is about to blit.
    fn pre_present_notify(&self, _window: ObjectId) {}

    /// Whether this backend can deliver `window`'s frames through the presentation path.
    ///
    /// # Why the question is per window
    ///
    /// The capability is exactly "can this backend name a native target for *this* window right
    /// now", so the honest implementation is
    /// `raw_window_handle(window).is_some()` — a backend that owns no live window answers `false`,
    /// and one whose window was destroyed answers `false` again. Asking once per process would
    /// answer for a window that may no longer exist (BLUE29 B29.07).
    ///
    /// `false` is the default and means "this host keeps its existing frame delivery". A caller
    /// that receives `false` must leave the window on
    /// [`FramePresentation::Default`](crate::render::present::FramePresentation); switching the
    /// picture anyway would be the silent change B29.16 forbids.
    ///
    /// This is a *runtime* question, never a `cfg` branch at the call site (principles #41/#53).
    fn frame_presentation_supported(&self, _window: ObjectId) -> bool {
        false
    }

    /// Whether this backend's own paint path consumes a frame-presentation intent.
    ///
    /// [`Self::frame_presentation_supported`] answers "can this window be presented into";
    /// this answers the different question "will the canvas actually do it when the host asks".
    /// They are separate because a backend can have a perfectly good native handle while its
    /// canvas still blits every frame — that is the state of every backend that has not been
    /// wired yet, and a host that was told `true` there would see nothing change (BLUE29 B29.13).
    ///
    /// `false` is the honest default. A backend overrides it only after its paint callback
    /// ([`Self::pre_present_notify`]'s neighbourhood: the `drawRect:` / paint hook) has been made
    /// to offer frames to [`crate::render::present`].
    fn canvas_presents_frames(&self) -> bool {
        false
    }
    /// The safe-area insets of a window, in logical pixels.
    ///
    /// # What the three answers mean
    ///
    /// * `Some(insets)` — the host reported the window's actual insets. Zero values are a real
    ///   measurement (a desktop window has no system UI over it).
    /// * `None` — this backend cannot read them: no window exists, the call is made from a thread
    ///   the toolkit does not allow, or the OS API is absent. The caller must **not** substitute
    ///   [`SafeAreaInsets::default`] without saying so, because that value fabricates a notch.
    ///
    /// # Why this is on the platform trait
    ///
    /// The insets are OS knowledge (iOS `UIView.safeAreaInsets`, Android `WindowInsets`). A middle
    /// layer that read them would have to know each platform's spelling, which is the layering
    /// rule #36 keeps inside the backends. winit exposes the same fact as `Window::safe_area()`;
    /// the widget-layer [`SafeArea`](crate::widget::SafeArea) is this crate's consumer.
    ///
    /// # Implemented so far
    ///
    /// The UIKit backend (iOS/tvOS/visionOS) reads the recorded `UIWindow`'s `safeAreaInsets` on the
    /// main thread; both macOS backends read `NSView.safeAreaInsets` from the window's content view;
    /// Android reads `WindowManager.getCurrentWindowMetrics().getWindowInsets()` (API 30+).
    /// Windows, GTK/X11, Wayland and Orbital report `Some(zeros)` — their client area has no system
    /// UI over it, which is a measurement rather than an absence. HarmonyOS and the state-only/Web
    /// backends inherit `None`, the honest answer: they cannot name a window whose insets to read.
    fn safe_area_insets(&self, _window_id: ObjectId) -> Option<SafeAreaInsets> {
        None
    }
    /// The host's text-size preference, as a multiplier on the nominal font size.
    ///
    /// A backend would answer this from its own platform's setting — Android's `fontScale`, iOS's
    /// `UIContentSizeCategory`, Windows' text-scaling percentage. The paragraph below is what the
    /// method is *for*; see "Implemented so far" for the backends that currently bind it. (This
    /// doc used to list the three platform settings as though they were implemented, which is the
    /// "documentation describes behaviour the code does not have" shape.)
    ///
    /// # Behaviour of the default
    ///
    /// The default of `1.0` means "this backend does not report a preference", which is honest
    /// rather than fabricated: a layout that assumed a scaling factor nobody supplied would place
    /// text in a space it does not occupy. [`crate::platform::profile::text_scale`] clamps whatever
    /// arrives into `1.0..=3.0` and is the accessor the layout and theme layers actually call.
    ///
    /// # Why it is on this trait rather than read from the environment
    ///
    /// The value is OS knowledge. A middle layer that read it would have to know each platform's
    /// spelling of the setting, which is exactly the layering rule #36 keeps inside the backends.
    ///
    /// # What implementing it requires
    ///
    /// A backend that binds the real setting: on Windows the text-scaling percentage is a
    /// registered accessibility value, on iOS `UIContentSizeCategory` is on the trait's own
    /// `UIApplication` object, and on Android `fontScale` is on the `Configuration` the Activity
    /// holds. Each is a per-backend query, which is why the method is here and not in a shared
    /// helper.
    ///
    /// # Implemented so far
    ///
    /// `WindowsPlatform` reads
    /// `HKCU\Software\Microsoft\Accessibility\TextScaleFactor` and reports the user's chosen
    /// percentage; `AndroidPlatform` reads `Configuration.fontScale` through the JNI bridge; the
    /// Linux/GTK backend derives it from `gtk-xft-dpi` (the Xft DPI divided by the nominal 96).
    /// The remaining backends report `1.0`, which says "no preference reported" rather than "the
    /// user chose 100%". Those two facts are different and only the first is a safe default — see
    /// the Windows override for why the DPI override is *not* the same setting, and this method's
    /// sibling [`Self::dpi_scale_factor`] for the layout scale. iOS's `UIContentSizeCategory` is
    /// deliberately not read: it is a *category* name rather than a multiplier, and mapping it
    /// needs the app's preferred content size, which this backend cannot observe.
    fn text_scale(&self) -> f32 {
        1.0
    }

    /// Whether the host asks for increased contrast.
    ///
    /// `None` is the honest answer for a backend with no such system setting, and is distinct from
    /// `Some(false)`: the latter says the user has seen the setting and left it off. A widget that
    /// prefers an outline over a shadow when this is `Some(true)` should keep its existing
    /// appearance for `None` rather than assuming the user chose normal contrast.
    ///
    /// Sources: Windows `SPI_GETHIGHCONTRAST`, macOS
    /// `NSWorkspace.accessibilityDisplayShouldIncreaseContrast`, iOS
    /// `UIAccessibility.isDarkerSystemColorsEnabled`, Android
    /// `AccessibilityManager.isHighTextContrastEnabled`, GTK's theme-name heuristic (documented
    /// as a heuristic, not a measurement).
    fn high_contrast(&self) -> Option<bool> {
        None
    }

    /// Whether the host asks for reduced motion.
    ///
    /// The style layer collapses animation durations to zero when this is `Some(true)`; `None`
    /// keeps the authored motion. Sources: Windows `SPI_GETCLIENTAREAANIMATION`, macOS
    /// `NSWorkspace.accessibilityDisplayShouldReduceMotion`, iOS
    /// `UIAccessibility.isReduceMotionEnabled`, Android `animator_duration_scale`, GTK's
    /// `gtk-enable-animations`.
    fn reduce_motion(&self) -> Option<bool> {
        None
    }

    /// Whether the host asks for translucent materials to be reduced.
    ///
    /// `None` is the honest answer for a backend with no such system setting, and is distinct from
    /// `Some(false)`: the latter says the setting was observed and is off. A caller that draws a
    /// material should treat `Some(true)` as "use an opaque surface" and keep its existing
    /// appearance for `None` rather than assuming the user turned transparency off.
    ///
    /// Source: macOS `NSWorkspace.accessibilityDisplayShouldReduceTransparency`. Other backends
    /// answer `None` until they have a source.
    fn reduce_transparency(&self) -> Option<bool> {
        None
    }

    /// The host's current accent colour, when it offers a user-selectable one.
    ///
    /// # Why a colour rather than a name
    ///
    /// A backend's job is to report what the host resolved; naming an accent is a theme-layer
    /// decision, and the set of names is not universal. The theme layer maps a reported colour to
    /// its own named accents and records which one it used.
    ///
    /// `None` means the backend cannot report one — not the default blue. Source: macOS
    /// `NSColor.controlAccentColor`.
    fn accent_color(&self) -> Option<crate::core::Color> {
        None
    }

    /// The interface locale as a BCP-47 tag, or `None` when this backend cannot read one.
    ///
    /// The value is interned once per distinct locale (see `platform::locale`), so the caller can
    /// hold it as a `&'static str` in the style layer's environment snapshot without allocating on
    /// every frame. A backend whose locale can change mid-session returns the new tag; the
    /// interner replaces its single cached value rather than growing.
    fn system_locale(&self) -> Option<&'static str> {
        None
    }

    /// A revision of the environment facts (appearance, contrast, motion, locale, accent colour
    /// and reduced transparency).
    ///
    /// Same polling contract as [`Self::display_generation`]: `0` means this backend does not
    /// report changes. A host that reads a non-zero value compares consecutive readings; a
    /// different value means "re-read the facts". Backends without a native change signal derive
    /// it from the current values, which is a revision rather than a pushed notification.
    ///
    /// # The fact set must match the consumer's
    ///
    /// `crate::style::environment` reads six facts to build its snapshot and reuses the snapshot
    /// whenever this revision is unchanged. A backend that hashes only some of them leaves the
    /// rest undetectable: a change in the accent colour or in the reduced-transparency preference
    /// kept the old snapshot indefinitely (P-03).
    ///
    /// `crate::platform::locale::environment_revision` is the shared accessor that hashes the
    /// complete set; a backend whose revision is derived should answer
    /// `crate::platform::locale::environment_revision(self)` rather than spell the facts out
    /// (P-06).
    fn environment_generation(&self) -> u64 {
        0
    }

    /// Tells the platform that a host notification says the environment facts changed.
    ///
    /// # What an implementation does
    ///
    /// Bumps `crate::platform::environment_notify`'s revision (the default) and, when the backend
    /// caches the facts, drops that cache so the next read goes to the host. A backend that has a
    /// native notification source calls this from its observer callback; a host that learns about
    /// a settings change some other way can call it directly. The call is a *statement* that the
    /// facts may have changed, not a request to re-read them now — the style layer reads them on
    /// its next frame, which is the only thread-safe moment for many of these APIs.
    ///
    /// The default is deliberately a real implementation rather than a no-op: the revision is
    /// process-wide, and a backend that inherits it still gives the watcher the signal it needs.
    fn notify_environment_changed(&self) {
        crate::platform::environment_notify::bump();
    }

    /// Applies a cursor shape to a window.
    ///
    /// The runtime calls this once when the hovered control changes, not per motion event. A
    /// backend that has no cursor API answers `false`, which is the same honest-absence rule as
    /// the other optional methods. A window id that is not a live window also answers `false`.
    fn set_cursor(&self, _window: ObjectId, _icon: CursorIcon) -> bool {
        false
    }

    /// Shows or hides the pointer over a window, when the platform can.
    ///
    /// Kept separate from [`Self::set_cursor`] because hiding is not a shape: a host that hides
    /// the pointer for a video surface still expects the shape to be restored when it returns.
    fn set_cursor_visible(&self, _window: ObjectId, _visible: bool) -> bool {
        false
    }

    /// The pointer's position in the host's global screen space, when the backend can report it.
    ///
    /// `None` is the honest default: a backend whose compositor does not expose a global pointer
    /// (Wayland hands a client no pointer position it did not receive itself) says so rather than
    /// guessing from the last motion event over one of its own windows. The coordinate space is
    /// the same one [`Self::sample_screen_color`] reads, so the two answers can be combined — that
    /// is what a full-screen eyedropper needs (SP-119).
    fn global_pointer_position(&self) -> Option<crate::core::Point> {
        None
    }

    /// The colour of the screen at `position`, when the backend can read it.
    ///
    /// `position` is in the same global screen space as [`Self::global_pointer_position`].
    ///
    /// `None` means "this backend cannot answer", which is the default and the whole contract:
    /// a host that has not been granted screen-capture permission, a compositor that never hands
    /// out another application's pixels, and a backend with no screen at all all answer the same
    /// way, and a caller must fall back to sampling its own painted surface. Returning a made-up
    /// colour would be worse than the absence, because a picker would silently hand the user a
    /// value no pixel on screen has.
    fn sample_screen_color(&self, _position: crate::core::Point) -> Option<crate::core::Color> {
        None
    }

    /// The installed font families this host can render with.
    ///
    /// An empty list is the honest default: a backend that has not bound an enumeration API reports
    /// "none known" rather than a made-up family. Pair it with
    /// [`PlatformCapabilities::system_fonts`] to distinguish "no enumerator" from "an empty
    /// system". A caller that needs bytes filters on [`SystemFont::source`].
    fn system_fonts(&self) -> Vec<SystemFont> {
        Vec::new()
    }
    /// Whether the host's system theme is currently dark.
    ///
    /// # Why `Option<bool>` rather than a theme enum
    ///
    /// The answer is one bit of OS state. [`ThemeMode`](crate::style::ThemeMode) is a *policy*
    /// (`Light`, `Dark`, `Auto`) that lives in the style layer, and a platform that returned it
    /// would be deciding policy from OS knowledge — the inversion rule #36 forbids. The style
    /// layer's `environment` converts `Some(true)` to `Dark` and
    /// `Some(false)` to `Light`.
    ///
    /// # What each answer means
    ///
    /// * `Some(true)` — the OS's app appearance is dark.
    /// * `Some(false)` — the OS's app appearance is light.
    /// * `None` — this backend cannot ask, or the call is made from a thread the toolkit does not
    ///   allow. The caller keeps its neutral default; it must not treat `None` as "light".
    ///
    /// # Implemented so far
    ///
    /// Windows reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\
    /// AppsUseLightTheme`, macOS reads `NSApplication.effectiveAppearance` on the main thread (both
    /// the cocoa and objc2 backends), the UIKit backend reads
    /// `UITraitCollection.currentTraitCollection().userInterfaceStyle`, Android reads
    /// `Configuration.uiMode`, GTK/X11 reads `gtk-application-prefer-dark-theme`, and Wayland reads
    /// the XDG portal's `org.freedesktop.appearance` key. Redox, HarmonyOS and the Web backend
    /// answer `None`.
    fn system_theme(&self) -> Option<bool> {
        None
    }
    /// Initialises the backend, acquiring whatever host resources it needs.
    ///
    /// Called once before any widget is created. A backend that fails here has
    /// no way to report it through this signature, so implementations should
    /// make failures observable (log, or expose a queryable status) rather than
    /// silently degrading.
    fn init(&self);
    /// Runs the backend's event loop until [`Platform::quit`] or the host closes
    /// the last window.
    ///
    /// This blocks; it is the top of the stack for a host that lets the platform
    /// own the main loop. Backends whose loop is externally driven may treat it
    /// as returning immediately.
    ///
    /// Custom backends that drive [`crate::drive_frame`] should register their loop with
    /// [`crate::platform::main_thread::begin_session`] and use the returned guard for its
    /// lifetime. An externally driven loop must detach the guard and enter each callback with
    /// its token. These helpers are available when the main-thread queue is compiled.
    fn run(&self);
    /// Requests that the event loop started by [`Platform::run`] terminate.
    ///
    /// A request, not a synchronous stop: the loop exits at its next
    /// opportunity, so state may still be delivered after this returns.
    ///
    /// # Why this returns `bool`
    ///
    /// Some toolkits accept a stop request only from the thread that runs the loop. AppKit is
    /// the case in point: `-[NSApplication stop:]` is main-thread-only, so a backend reached
    /// from another thread cannot honour the request. That backend used to log the refusal and
    /// return `()`, which made "I asked it to stop" and "it will stop" indistinguishable to a
    /// caller — the quiet no-op principle #53 rules out. The return value is the fact the
    /// caller needs: `true` means the request was delivered to the loop's own thread and the
    /// loop will stop; `false` means this backend cannot deliver it from here, and a caller
    /// that needs a hard stop must arrange one itself (for example by ending the process).
    ///
    /// # Stopping from another thread
    ///
    /// This method is the *perform it now* half, so a backend that the toolkit restricts answers
    /// `false` when the call reaches it from a thread the toolkit would refuse. A caller that is
    /// not the loop's driver — a smoke test, CI, a scripted demo — should call
    /// [`crate::platform::quit`] instead: it records a request that the loop reads at its own
    /// next frame tick, where every toolkit permits the stop, so the session can end without a
    /// cross-thread toolkit call and without `std::process::exit`. See
    /// [`crate::platform::stop`] for that seam.
    ///
    /// A custom backend that registered a session must call
    /// [`crate::platform::main_thread::end_session`] only when it accepts the stop. This
    /// cancels unstarted work once and keeps work scheduled for the next session.
    fn quit(&self) -> bool;

    /// Destroy a widget and release the resources associated with it.
    ///
    /// Returns `true` when the widget existed and was torn down.
    ///
    /// Implementations must release **everything** they registered for the
    /// widget: the backend state record, any native-object registry entry (and
    /// where the platform requires it, the underlying OS object itself), and any
    /// per-widget side tables (list/combo box items, selections, menu ownership).
    ///
    /// # Long-running applications
    ///
    /// Before this method existed, a backend's registries could only grow: a UI
    /// that is rebuilt (create/discard cycles) leaked one state record plus one
    /// native handle per discarded widget, without bound. A 8000-widget churn
    /// loop measured +49 MB RSS on the macOS objc2 backend.
    ///
    /// The default implementation returns `false` so that third-party backends
    /// written against an earlier version keep compiling; every in-tree backend
    /// overrides it.
    fn destroy_widget(&self, _widget_id: ObjectId) -> bool {
        false
    }

    /// Mounts a widget onto a surface supplied by this backend.
    ///
    /// # Why this is one method and not one per widget kind
    ///
    /// Every widget is painted by the library (BLUE15 rule #55), so there is no
    /// per-kind OS control for a `create_*` method to map onto. What the backend
    /// owes a widget is exactly one thing: a surface that calls back into the
    /// process-wide widget registry whenever the host wants a repaint.
    /// `mount_surface` is that surface.
    ///
    /// The caller registers the widget first
    /// (`widget::runtime::register`) and passes the resulting id here
    /// together with the parent window and the desired rectangle. The backend
    /// must not take ownership of the widget: it lives in the registry for as
    /// long as the mount exists.
    ///
    /// # Callers never name the mechanism
    ///
    /// The surface is whatever this backend uses — a child window, a drawing
    /// area, a view — and that is an implementation detail of `src/platform/`.
    /// Upper layers ask only "can you display this widget?"
    /// ([`Platform::supports_surfaces`]) and otherwise stay free of
    /// per-OS knowledge.
    ///
    /// # Return value
    ///
    /// `true` when a surface was created and will be repainted from the
    /// registry. `false` when this backend cannot display library-painted content —
    /// the default below. Callers must treat `false` as "cannot display here"
    /// and say so, rather than showing an empty window.
    fn mount_surface(&self, _parent: ObjectId, _id: ObjectId, _rect: crate::core::Rect) -> bool {
        false
    }

    /// Updates the rectangle of a previously mounted surface.
    ///
    /// Returns `false` when `id` is not mounted on this backend.
    fn resize_surface(&self, _id: ObjectId, _rect: crate::core::Rect) -> bool {
        false
    }

    /// Unmounts a surface and releases it.
    ///
    /// The widget stays in the process-wide registry; the caller decides when to
    /// drop it via `widget::runtime::unregister`.
    ///
    /// Returns `false` when `id` is not mounted on this backend.
    fn unmount_surface(&self, _id: ObjectId) -> bool {
        false
    }

    /// Reads back the current size of a window's usable client area.
    ///
    /// # Why this exists
    ///
    /// When the host resizes a window, the window's own geometry in this library's
    /// mirror is not updated — only the OS knows the new size. A caller that keeps a
    /// layout (`app::WindowHandle::set_layout`) therefore needs a way to ask "how big
    /// is this window now?" without knowing which toolkit is underneath.
    ///
    /// # Return value
    ///
    /// `Some((width, height))` in logical pixels when the backend knows the window and
    /// can report its client area; `None` when it does not — either the id addresses
    /// nothing, or this backend has no window to ask. The default is `None`, which is
    /// the honest answer rather than a fabricated size: a caller that receives it keeps
    /// the geometry it already had instead of laying out against a guess.
    fn window_client_size(&self, _window_id: ObjectId) -> Option<(u32, u32)> {
        None
    }

    /// Reports that a container's client area became `width` by `height`.
    ///
    /// # Who calls this
    ///
    /// Backends call it from their own resize callback (`configure-event` on GTK,
    /// `WM_SIZE` on Win32, `windowDidResize:` on AppKit), and a host that owns the event
    /// loop may call it for a resize it learns about by other means.
    ///
    /// The call has two effects: the size becomes answerable through
    /// [`Self::window_client_size`], and a [`WidgetTriggerKind::Resized`] event is queued
    /// so the app layer re-runs the window's layout. "Something resized" and "to what"
    /// travel separately on purpose — the event is a queue entry that gets consumed, the
    /// size is state that survives it.
    ///
    /// Returns `false` for an id this backend does not know, in which case neither is
    /// recorded and nothing is queued.
    ///
    /// [`WidgetTriggerKind::Resized`]: crate::platform::WidgetTriggerKind::Resized
    fn queue_resize_trigger(&self, _window_id: ObjectId, _width: u32, _height: u32) -> bool {
        false
    }

    /// Marks a mounted surface — or **a widget this backend draws as part of a
    /// container's frame** — as needing a repaint.
    ///
    /// # Why a window id is a legitimate argument
    ///
    /// Since 2.0 the library paints every `WidgetKind` itself, so an ordinary
    /// control has no surface of its own: it is drawn into the frame of the
    /// **window** it lives in. `widget::runtime::request_repaint_subtree` is the
    /// function that acts on that fact, and it invalidates the top-level window
    /// first and the control second — precisely because on a
    /// [`mount_surface`](Platform::mount_surface)-style backend the second call
    /// reaches nothing.
    ///
    /// A backend whose container really paints its children (the Windows window
    /// procedure's `WM_PAINT`, GTK's `connect_draw`, AppKit's `drawRect:`) must
    /// therefore accept a **window** id here and return `true`. A backend that
    /// only ever repaints what [`mount_surface`](Platform::mount_surface)
    /// registered is the honest exception, and answers `false` for a window.
    ///
    /// # Return value
    ///
    /// `true` when the backend accepted the request and will repaint. `false`
    /// when `id` names nothing this backend can repaint — a widget it does not
    /// know, or (for a surface-only host) a container it does not draw.
    ///
    /// # Why the default is the shared surface record
    ///
    /// The default used to be a flat `false`. Because *every* hand-written loop
    /// in this file assigns into `Platform::invalidate_surface`, that made a
    /// library-driven repaint a silent no-op on every host that mounts surfaces
    /// only — `mobile`, `harmony`, `macos_objc2`, `portable` — while the same
    /// call worked on the three desktop backends. Nothing reported the failure:
    /// the control answered its event, the frame ledger counted the submission,
    /// and the screen never changed.
    ///
    /// The shared [`BackendState`](crate::platform::state::BackendState) already
    /// records which widgets this backend mounted and queues a repaint the host
    /// drains ([`take_pending_repaint`](crate::platform::state::BackendState::take_pending_repaint)),
    /// so a backend with no painter of its own inherits one honest definition of
    /// "this surface is stale" instead of a stub that discards it. It stays an
    /// *optional* method (principle #53), and it answers `false` for an id this
    /// backend never mounted rather than claiming a repaint it cannot make.
    ///
    /// The three desktop backends override it with their real invalidation and
    /// are unaffected; a backend that overrides it for another reason keeps its
    /// own behaviour untouched.
    fn invalidate_surface(&self, id: ObjectId) -> bool {
        let _ = id;
        false
    }

    /// Records a repaint against whatever this backend uses as its surface store.
    ///
    /// Provided for the backends that keep their surfaces in
    /// [`BackendState`](crate::platform::state::BackendState) and used by the trait's
    /// own default for [`Self::invalidate_surface`]. See that method for why a window
    /// id — not only a mounted surface — is a legitimate argument.
    ///
    /// # Why this is a doc comment on the *next* method and not a declaration of its own
    ///
    /// It describes a *helper* (`BackendState::mark_needs_repaint`) rather than a trait method, so
    /// there is no item for it to attach to. Left as written it was a doc comment followed by a
    /// blank line and then another doc comment — which is what `clippy::empty_line_after_doc_comments`
    /// flags, and, more importantly, what makes the next method's own documentation read as if it
    /// belonged to this paragraph. The trait-method documentation is below; the helper's rationale
    /// lives beside the helper.
    ///
    /// Marks a *rectangle* of a mounted surface as needing a repaint.
    ///
    /// # Why this is a separate method rather than a parameter
    ///
    /// `invalidate_surface` is implemented by every backend and is the one path every
    /// host goes through; changing its signature would touch ten backends for a
    /// capability most of them cannot express. A window toolkit that only offers
    /// "this control is dirty" (no sub-rectangle) is not broken by this method
    /// existing — it simply does not override it.
    ///
    /// # Return value
    ///
    /// `true` when the backend narrowed the repaint to `rect`.
    ///
    /// `false` — **including the default** — means "I could not narrow it", and the
    /// caller must then fall back to [`Self::invalidate_surface`], which repaints the
    /// whole control. Returning `false` rather than repainting inside this method is
    /// deliberate: a caller that ignored the answer would still get a correct frame,
    /// because the fallback is the call it already had. A backend that silently did
    /// nothing here would produce a stale surface instead, which is a much worse bug
    /// than an unused optimisation.
    fn invalidate_surface_rect(&self, _id: ObjectId, _rect: crate::core::Rect) -> bool {
        false
    }

    /// Removes and returns the next widget whose surface is awaiting a repaint.
    ///
    /// # Who drains this
    ///
    /// A host that owns its own event loop and drawing API — OpenHarmony (ArkUI),
    /// Android, iOS, the objc2 preview — cannot be called into by a toolkit's own
    /// "this window is dirty" notification, so the backend records the stale surfaces
    /// and the host pulls them through this method. On the desktop backends the
    /// library drives the loop instead, and this is not on the path: they invalidate
    /// the real window directly (see [`Self::invalidate_surface`]).
    ///
    /// # Return value
    ///
    /// `None` when nothing is pending. A widget already awaiting a repaint is not
    /// queued twice, so a burst of invalidations in one frame costs one entry.
    ///
    /// # Why the default is `None` and not a stored queue
    ///
    /// The shared [`BackendState`](crate::platform::state::BackendState) does keep such
    /// a queue, and the backends that mount surfaces override this to drain it. A
    /// backend that mounts none has no queue to answer from, and `None` is the truthful
    /// reply rather than a fabricated "nothing pending" over a store that does not
    /// exist.
    fn take_pending_repaint(&self) -> Option<ObjectId> {
        None
    }

    /// Returns `true` when this backend can host library-painted widgets.
    ///
    /// # What `true` promises
    ///
    /// The method this flag advertises is
    /// [`mount_surface`](Platform::mount_surface): `true` means "asking me to mount
    /// a widget will produce a surface that repaints". It says **nothing** about
    /// how a surface is presented, and it must not be read as "the container's
    /// frame shows its children" — a host answers that question with
    /// [`invalidate_surface`](Platform::invalidate_surface), which on some
    /// backends ([`portable`](crate::platform::portable), `harmony`, `mobile`,
    /// `macos_objc2`) repaints only what was mounted while a desktop backend also
    /// repaints a window's whole child list.
    ///
    /// Hosts ask before building a UI they could not display, so the answer must
    /// be the truth about this build: a backend that has no surface path returns
    /// the `false` default rather than promising one.
    fn supports_surfaces(&self) -> bool {
        false
    }

    /// Watches the window's drawing surface so a host resize reaches the layout layer.
    ///
    /// # What `true` promises
    ///
    /// That this backend installed an observation of `window_id`'s surface and will report
    /// every client-area change through [`Platform::queue_resize_trigger`], so a layout
    /// registered with the window is re-run without the host polling a size.
    ///
    /// # Why the desktop backends keep the `false` default
    ///
    /// They already receive the resize from the operating system's own window callback and
    /// queue it there; installing a second observer would be a second source for one fact
    /// (principles #54/#101). The browser backend is the one where the host owns the element
    /// and no window callback reports it, so it overrides this.
    ///
    /// A `false` answer is not a failure: it means the host reports the size itself (through
    /// [`crate::queue_resize_trigger`]), which is the same path a backend observation uses.
    fn observe_canvas_resize(&self, _window_id: ObjectId) -> bool {
        false
    }

    /// Returns `true` when this backend can deliver pointer/stylus events carrying pen
    /// pressure and tilt (D09-POINTER-01).
    ///
    /// # What `true` promises
    ///
    /// That the backend has a path from a real pen device to
    /// [`Event::PointerPress`](crate::event::Event::PointerPress)/
    /// [`PointerMove`](crate::event::Event::PointerMove)/
    /// [`PointerRelease`](crate::event::Event::PointerRelease), so a control that consumes
    /// them (a `SignaturePad`, a `Button`) receives real pen data rather than nothing.
    ///
    /// # Why the built-in backends answer `false`
    ///
    /// None of this crate's built-in backends can read a pen's pressure axis without
    /// reaching past the safe bindings they depend on — for example `gdk` 0.18 leaves
    /// `gdk_device_get_axis_value` unwrapped, so GTK's Linux backend has no *safe* way to
    /// turn a pen contact into a normalized pressure and must not fabricate one from the
    /// mouse it does receive (principle #37). The honest answer is therefore `false`, and
    /// the pen path is reached through the same host-injected [`Platform::route_pointer_event`]
    /// route a test uses: a host that *does* own a pen device (an Android `MotionEvent`, an
    /// iOS `UITouch`, an out-of-tree backend with a raw device handle) constructs the
    /// `PointerPress`/`PointerMove`/`PointerRelease` events itself and routes them here.
    ///
    /// A host should ask this before building a pen-only feature, so "this build cannot
    /// show you pen pressure" is answerable rather than silently degrading to a mouse line.
    fn supports_pen_input(&self) -> bool {
        false
    }

    /// Routes a pointer event that arrived at the surface `root` to the widget
    /// actually under `point`.
    ///
    /// # Why the backend owns this
    ///
    /// A mounted surface corresponds to one widget, but the user may click any
    /// widget nested inside it. Only the backend knows where its surface sits in the
    /// window, so only the backend can turn a surface-local position into the
    /// coordinate space the widget tree uses (which, in this library, is absolute —
    /// see `widget::runtime::widget_at`).
    ///
    /// The default implementation resolves the point against the widget tree rooted
    /// at `root` and delivers there, which is correct for any backend whose surface
    /// hosts a tree of widgets. A backend that already routes input itself (because
    /// its toolkit delivers per-child events) overrides this.
    ///
    /// # Naming
    ///
    /// The method describes the *intent* ("route this pointer event"), not the
    /// mechanism, so callers stay free of per-OS knowledge (BLUE15 rules #35/#52).
    ///
    /// # Stylus events
    ///
    /// The `PointerPress`/`PointerMove`/`PointerRelease` family routes through this same
    /// method (D09-POINTER-01), so a host that owns a pen device delivers real pen data by
    /// constructing those events and calling here. A control that consumes them (a
    /// `SignaturePad`'s ink, a `Button`'s activation) therefore works end to end through the
    /// public route whether the data came from a device or a test. [`Platform::supports_pen_input`]
    /// reports whether *this backend* has such a device path of its own.
    ///
    /// Returns whether a widget accepted the event.
    ///
    /// Under the alloc-frugal `mini` profile there is no widget registry (see
    /// `src/widget/mod.rs`), so no widget can be routed to and the honest answer is
    /// `false` — the same "this host cannot do it" reply every other optional method
    /// in this trait gives, rather than a silent no-op that looks like success.
    fn route_pointer_event(
        &self,
        root: ObjectId,
        event: &crate::event::Event,
        point: crate::core::Point,
    ) -> bool {
        #[cfg(alloc_frugal)]
        {
            let _ = (root, event, point);
            false
        }
        #[cfg(not(alloc_frugal))]
        {
            crate::widget::runtime::dispatch_pointer_event(root, event, point)
        }
    }

    /// Renders a shortcut in the notation this operating system uses in menus.
    ///
    /// macOS returns `⌘⇧Z`; Windows and Linux return `Ctrl+Shift+Z`. Callers use
    /// this for menu labels and tooltips so a single shortcut table reads
    /// natively everywhere, with no `cfg` in application code.
    ///
    /// This covers *display* only. Whether the accelerator is actually wired up
    /// to fire is [`Platform::menu_add_item`]'s responsibility.
    fn format_shortcut(&self, shortcut: &crate::shortcut::Shortcut) -> String {
        crate::shortcut::format_shortcut_for_platform(shortcut, self.shortcut_style())
    }

    /// How this backend's operating system spells shortcut glyphs.
    ///
    /// Lets the notation follow the *backend* rather than a compile-time `cfg` in
    /// the shortcut layer: the macOS backends answer `Mac` (`⌘⇧Z`) and every other
    /// backend answers `Desktop` (`Ctrl+Shift+Z`). The default derives from the
    /// build target so backends with no opinion — including out-of-tree ones — stay
    /// correct.
    ///
    /// See principle #35: menu notation is presented through a runtime query, not a
    /// `cfg!(target_os)` check in a middle layer.
    fn shortcut_style(&self) -> crate::shortcut::PlatformShortcutStyle {
        crate::shortcut::PlatformShortcutStyle::current()
    }

    /// Total physical memory installed on this machine, in mebibytes.
    ///
    /// Upper layers (menu/GPU adaptivity) need the *machine* memory to size
    /// their caches, and that figure is only obtainable through the host OS:
    /// `/proc/meminfo` on Linux, `sysctl hw.memsize` on macOS,
    /// `GlobalMemoryStatusEx` on Windows. Probing it in a middle layer would
    /// violate the platform-isolation rule (principle #36), so every backend
    /// answers here instead.
    ///
    /// Returns `None` when this backend cannot determine the value. Callers
    /// must treat `None` as "unknown" and degrade honestly — never substitute a
    /// made-up constant such as `4096`.
    fn total_memory_mb(&self) -> Option<u64> {
        None
    }

    /// Whether the machine is currently drawing power from its battery.
    ///
    /// Desktop towers and servers report `false`. Backends on hardware without
    /// a battery also report `false` — the question is "is a battery draining",
    /// not "does a battery exist". Platforms that cannot tell return `false`,
    /// which selects the *non*-throttled defaults; that is the safe direction,
    /// because a wrong "on battery" would silently strip animations.
    fn is_on_battery(&self) -> bool {
        false
    }

    /// This process's resident memory as a fraction of its reserved address
    /// space, clamped to `[0.0, 1.0]`.
    ///
    /// Used by the adaptive-quality monitor to decide when to shed caches. The
    /// figure comes from OS process accounting — `/proc/self/status`
    /// (`VmRSS`/`VmSize`) on Linux, `proc_pidinfo`/`ps` on macOS,
    /// `GetProcessMemoryInfo` on Windows — so it is answered by the backend and
    /// never probed from a middle layer (principle #36).
    ///
    /// Returns `None` when this backend has no process-memory source; callers
    /// treat that as "unknown" rather than zero.
    fn process_memory_utilization(&self) -> Option<f32> {
        None
    }

    /// This process's CPU utilization as a fraction `[0.0, 1.0]`.
    ///
    /// Like [`Platform::process_memory_utilization`], this is obtained from OS
    /// process accounting and therefore lives behind the backend. Returns `None`
    /// when the backend has no reliable source; callers must not interpret that
    /// as an idle system.
    fn process_cpu_utilization(&self) -> Option<f32> {
        None
    }

    /// Hands a rendered print job to the OS print subsystem.
    ///
    /// The job is passed as a file already serialized in the platform's own
    /// job format. Each backend invokes whatever mechanism its OS provides:
    /// `lpr`/`lp` on macOS and Linux, the shell `Print` verb on Windows. The
    /// file's lifetime is owned by the caller, which deletes it after this
    /// returns; the implementation must not retain the path.
    ///
    /// Returns `Err` with a human-readable reason when no print mechanism is
    /// available or all of them failed, so the caller can report it instead of
    /// pretending the job printed.
    fn spawn_print_job(&self, job_file: &std::path::Path) -> Result<(), String> {
        Err(format!("no system print backend is available for job file '{}': this platform does not expose a spooler this build can submit to; the platform backend must provide one", job_file.display()))
    }

    /// Whether the OS exposes a print spooler this backend can submit to.
    ///
    /// `PrintDialog::show` asks this before claiming a job can be printed, so a
    /// host without a spooler gets a truthful `false` instead of a dialog that
    /// silently discards the document. Probing for `lp`/`lpr`/`print` is an OS
    /// concern and therefore lives in the backend (principle #36).
    ///
    /// The default is `false`; backends with a spooler override it.
    fn has_print_support(&self) -> bool {
        false
    }

    // A `native_widget_kinds()` capability method used to sit here, asking which
    // `WidgetKind`s a backend could build as real OS controls. It was deleted for the
    // reason `control_backend/routing.rs` records in its own doc: there is one painting
    // mechanism now, so "which mechanism paints this kind?" no longer has two answers.
    // The method had zero production callers — `route_preference_for_widget_kind`
    // returns `CustomRequired` unconditionally, no backend overrode it, and its only
    // reference was the test asserting its default was empty (also removed). A runtime
    // capability question whose answer no caller can act on is a claim, not a
    // capability (principle #41/#53), and one that names a mechanism in the public
    // `Platform` trait is exactly what principle #52 forbids.

    /// Whether this backend can host a **real** web rendering engine.
    ///
    /// # Why this replaced `create_web_engine` (BLUE20 layer 5, ruling W1)
    ///
    /// The previous shape returned `Option<Box<dyn NativeWebEngine>>`, and its `None`
    /// conflated two different facts: "this backend has no engine" and "this backend's
    /// engine could not be constructed right now" (no display, GTK not initialised). A
    /// caller that needed to tell the user which happened could not — the doc said so in
    /// as many words. Reporting a *capability* answers the question a caller can act on,
    /// and it is the same shape as [`Platform::supports_surfaces`] next to it
    /// (principle #53: a capability difference is a runtime fact, not an API fork).
    ///
    /// The honest answer is `false` on **every** current backend. The one implementation
    /// that ever returned `true` was Linux behind the `webkit-engine` feature, and it was
    /// removed because it never displayed a page (see the note where `NativeWebEngine`
    /// was). Backends that gain one must override this *and* say so here.
    ///
    /// Callers use it to decide whether to present "rendered page" or "simulated
    /// navigation" affordances, which is the distinction that was previously
    /// unqueryable.
    fn supports_web_engine(&self) -> bool {
        false
    }

    /// Translates a shortcut into the backend's own accelerator representation.
    ///
    /// Returns `None` when this backend has no accelerator support, or when the
    /// shortcut uses a key the backend cannot express. Backends override this
    /// only when registering a menu item needs a representation other than the
    /// displayed text (for example a Win32 `ACCEL` table entry).
    /// Converts a shortcut into the backend's own native representation, when
    /// one is needed for registration.
    ///
    /// Returns `None` when the backend has no representation for shortcuts —
    /// which is the norm and the default, since most hosts register a shortcut
    /// by displayed text alone. `None` therefore means "register it by its text",
    /// not "this shortcut is unsupported"; the latter must be reported by the
    /// registration call itself.
    fn parse_shortcut(&self, _shortcut: &crate::shortcut::Shortcut) -> Option<String> {
        None
    }

    /// Creates a top-level window and returns its id, placing it at `(x, y)` in
    /// logical pixels with the given size.
    ///
    /// The returned id addresses the window in the same space as widget ids, so
    /// later calls ([`Platform::destroy_widget`], geometry updates) accept it.
    /// A backend unable to create a window has no failure channel through this
    /// signature; it should log rather than return a fabricated id.
    fn create_window(&self, title: &str, x: i32, y: i32, width: u32, height: u32) -> ObjectId;

    /// Whether this backend can own more than one top-level window at a time.
    ///
    /// The default is `true`: the desktop backends, iOS and Redox keep a window table. A backend
    /// whose host model is one Activity/one canvas (Android, HarmonyOS, Web) overrides this to
    /// `false` and makes a second [`Self::create_window`] return `0`, so a caller learns the limit
    /// at creation instead of silently receiving a second handle that paints into the first
    /// window's surface (BLUE28 B28.43).
    fn supports_multiple_windows(&self) -> bool {
        true
    }

    /// Creates a window with a set of attributes and reports what could not be applied.
    ///
    /// The default forwards to [`Self::create_window`] with the attributes' title/position/size,
    /// then applies each attribute through the existing trait methods. That means a backend gets
    /// the behaviour it already implements (min size, state, icon, visibility) for free, and every
    /// attribute with no trait method behind it is named in [`WindowCreation::unsupported`] rather
    /// than silently dropped. A backend that can apply transparent/always-on-top/theme at creation
    /// time overrides this and calls the same `apply_window_attributes` for the rest.
    fn create_window_with(&self, attributes: &WindowAttributes) -> WindowCreation {
        let (x, y) = attributes.position.unwrap_or((0, 0));
        let (width, height) = attributes.size.unwrap_or((800, 600));
        let window = self.create_window(&attributes.title, x, y, width, height);
        if window == 0 {
            let mut unsupported = Vec::new();
            if attributes.min_size.is_some() {
                unsupported.push("min_size");
            }
            if attributes.max_size.is_some() {
                unsupported.push("max_size");
            }
            for (value, name) in [
                (attributes.resizable, "resizable"),
                (attributes.decorations, "decorations"),
                (attributes.transparent, "transparent"),
                (attributes.visible, "visible"),
                (attributes.always_on_top, "always_on_top"),
                (attributes.fullscreen, "fullscreen"),
                (attributes.maximized, "maximized"),
                (attributes.preferred_theme, "preferred_theme"),
                (attributes.content_protected, "content_protected"),
            ] {
                if value.is_some() {
                    unsupported.push(name);
                }
            }
            if attributes.window_icon.is_some() {
                unsupported.push("window_icon");
            }
            return WindowCreation { window, unsupported };
        }
        let unsupported = self.apply_window_attributes(window, attributes);
        WindowCreation { window, unsupported }
    }

    /// Applies the attributes to an existing window, returning the ones this backend refused.
    ///
    /// Every attribute goes through the trait method that already owns that fact, so there is one
    /// implementation per attribute rather than a second one here. A backend that cannot express
    /// an attribute natively keeps the trait default (`false`) and the attribute is named in the
    /// returned list; that is the explicit unsupported answer rather than a silently dropped
    /// request.
    fn apply_window_attributes(
        &self,
        window: ObjectId,
        attributes: &WindowAttributes,
    ) -> Vec<&'static str> {
        let mut unsupported = Vec::new();
        if let Some((width, height)) = attributes.min_size {
            if !self.set_window_min_size(window, width, height) {
                unsupported.push("min_size");
            }
        }
        if let Some((width, height)) = attributes.max_size {
            if !self.set_window_max_size(window, width, height) {
                unsupported.push("max_size");
            }
        }
        for (value, flag, name) in [
            (attributes.resizable, WindowStateFlag::Resizable, "resizable"),
            (attributes.decorations, WindowStateFlag::Decorated, "decorations"),
            (attributes.fullscreen, WindowStateFlag::Fullscreen, "fullscreen"),
            (attributes.maximized, WindowStateFlag::Maximized, "maximized"),
        ] {
            if let Some(on) = value {
                if !self.set_window_state(window, flag, on) {
                    unsupported.push(name);
                }
            }
        }
        if let Some(on) = attributes.transparent {
            if !self.set_window_transparent(window, on) {
                unsupported.push("transparent");
            }
        }
        if let Some(on) = attributes.always_on_top {
            if !self.set_window_always_on_top(window, on) {
                unsupported.push("always_on_top");
            }
        }
        if let Some(dark) = attributes.preferred_theme {
            if !self.set_window_preferred_theme(window, dark) {
                unsupported.push("preferred_theme");
            }
        }
        if let Some(protected) = attributes.content_protected {
            if !self.set_window_content_protected(window, protected) {
                unsupported.push("content_protected");
            }
        }
        if let Some(path) = attributes.window_icon.as_deref() {
            if !self.set_window_icon(window, path) {
                unsupported.push("window_icon");
            }
        }
        if let Some(visible) = attributes.visible {
            // `set_widget_visible` has no result channel; a failed call is visible to the caller
            // by reading `is_widget_visible` afterwards.
            self.set_widget_visible(window, visible);
        }
        unsupported
    }

    // ── Control construction ────────────────────────────────────────────────
    //
    // Every method below has a default that reports "this host creates no such
    // control". That is the truthful answer now that the library paints every
    // `WidgetKind`: the host supplies a window and a drawing surface, not controls
    // (BLUE15 #55/#56). The declarations are kept rather than deleted so a backend
    // that genuinely owns a native primitive can still opt in — deliberately, in
    // one place — without an API change.
    //
    // A backend implementing one of these must make it return a real, usable id;
    // returning `0` while claiming support is the dishonesty this default removes.

    /// Creates a push button control.
    ///
    /// Default: no control is created, because the library paints buttons itself.
    fn create_button(
        &self,
        parent: ObjectId,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, text, x, y, width, height);
        0
    }
    /// Creates a check box control. See [`Platform::create_button`] for the default.
    fn create_checkbox(
        &self,
        parent: ObjectId,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, text, x, y, width, height);
        0
    }
    /// Creates a single-line text field. See [`Platform::create_button`].
    fn create_line_edit(
        &self,
        parent: ObjectId,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, text, x, y, width, height);
        0
    }
    /// Creates a static label. See [`Platform::create_button`].
    fn create_label(
        &self,
        parent: ObjectId,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, text, x, y, width, height);
        0
    }
    /// Creates a radio button. See [`Platform::create_button`].
    fn create_radio_button(
        &self,
        parent: ObjectId,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, text, x, y, width, height);
        0
    }
    /// Creates a slider. See [`Platform::create_button`].
    fn create_slider(&self, parent: ObjectId, x: i32, y: i32, width: u32, height: u32) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a progress bar. See [`Platform::create_button`].
    fn create_progress_bar(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a combo box. See [`Platform::create_button`].
    fn create_combo_box(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Appends an item to a combo box. Default: no storage, so nothing is added.
    fn combo_box_add_item(&self, combo_box: ObjectId, _text: &str) -> bool {
        let _ = combo_box;
        false
    }
    /// Clears a combo box's items. Default: no storage, so nothing changes.
    fn combo_box_clear_items(&self, combo_box: ObjectId) -> bool {
        let _ = combo_box;
        false
    }
    /// Selects a combo-box item. Default: no storage.
    fn combo_box_set_current_index(&self, combo_box: ObjectId, index: usize) -> bool {
        let _ = (combo_box, index);
        false
    }
    /// Returns the selected combo-box index. Default: none is tracked.
    fn combo_box_current_index(&self, combo_box: ObjectId) -> Option<usize> {
        let _ = combo_box;
        None
    }
    /// Returns how many items a combo box holds. Default: none are tracked.
    fn combo_box_item_count(&self, combo_box: ObjectId) -> usize {
        let _ = combo_box;
        0
    }
    /// Returns a combo-box item's text. Default: none are tracked.
    fn combo_box_item_text(&self, combo_box: ObjectId, index: usize) -> Option<String> {
        let _ = (combo_box, index);
        None
    }
    /// Creates a list box. See [`Platform::create_button`].
    fn create_list_box(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Appends an item to a list box. Default: no storage.
    fn list_box_add_item(&self, list_box: ObjectId, text: &str) -> bool {
        let _ = (list_box, text);
        false
    }
    /// Removes a list-box item. Default: no storage.
    fn list_box_remove_item(&self, list_box: ObjectId, index: usize) -> bool {
        let _ = (list_box, index);
        false
    }
    /// Clears a list box. Default: no storage.
    fn list_box_clear_items(&self, list_box: ObjectId) -> bool {
        let _ = list_box;
        false
    }
    /// Selects a list-box item. Default: no storage.
    fn list_box_set_current_index(&self, list_box: ObjectId, index: usize) -> bool {
        let _ = (list_box, index);
        false
    }
    /// Returns the selected list-box index. Default: none is tracked.
    fn list_box_current_index(&self, list_box: ObjectId) -> Option<usize> {
        let _ = list_box;
        None
    }
    /// Returns how many items a list box holds. Default: none are tracked.
    fn list_box_item_count(&self, list_box: ObjectId) -> usize {
        let _ = list_box;
        0
    }
    /// Returns a list-box item's text. Default: none are tracked.
    fn list_box_item_text(&self, list_box: ObjectId, index: usize) -> Option<String> {
        let _ = (list_box, index);
        None
    }
    /// Creates a container panel. See [`Platform::create_button`].
    fn create_panel(&self, parent: ObjectId, x: i32, y: i32, width: u32, height: u32) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a menu bar. See [`Platform::create_button`].
    fn create_menu_bar(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a menu. See [`Platform::create_button`].
    fn create_menu(
        &self,
        parent: ObjectId,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, text, x, y, width, height);
        0
    }
    /// Attaches a menu bar to a window. Default: no native menus are managed.
    fn attach_menu_bar_to_window(&self, window: ObjectId, menu_bar: ObjectId) -> bool {
        let _ = (window, menu_bar);
        false
    }
    /// Adds an item to a menu.
    ///
    /// # `shortcut`
    ///
    /// This parameter is the shortcut **as it should be displayed**:
    /// `"⌘⇧Z"` on macOS, `"Ctrl+Shift+Z"` on Windows and Linux. Passing `None`
    /// (or `""`) adds a plain item with no accelerator.
    ///
    /// Note the asymmetry with the rest of this crate, where an application
    /// action is declared once with a typed [`crate::shortcut::Shortcut`] and the
    /// platform decides its notation. A display string is the right contract for
    /// *this* method because the text is bound to a concrete menu item on one
    /// concrete OS: building it here keeps the platform-specific spelling out of
    /// the caller, and lets platforms that register accelerators separately (for
    /// example a Win32 `ACCEL` table) parse the text instead of re-deriving it.
    ///
    /// Default: no native menu exists, so no item is added.
    fn menu_add_item(&self, parent_menu: ObjectId, text: &str, shortcut: Option<&str>) -> ObjectId {
        let _ = (parent_menu, text, shortcut);
        0
    }
    /// Whether this platform can present an **icon** on a native menu item.
    ///
    /// # Why this is askable rather than implicit
    ///
    /// [`Platform::menu_add_item`] takes text and a shortcut and nothing else, so a caller holding an
    /// [`IconSource`](crate::widget::IconSource) has no way to pass it. Without this query the icon is
    /// simply *absent*, which is indistinguishable from "the icon resolved and painted nothing" —
    /// the conflation blue27 §19.13 case I15 exists to catch and §19.11 names as its rule: a native
    /// surface that cannot show a glyph must report **unsupported presentation**, and the caller keeps
    /// its text, rather than the framework pretending everything succeeded.
    ///
    /// # Why the default is `false` and no platform overrides it yet
    ///
    /// §19.11 forbids declaring support before the update/delete, DPI and thread behaviour of the OS
    /// image handle has been verified. No desktop backend in this crate has that path yet (macOS
    /// would need an `NSImage` built at the item's scale and released with the menu; Win32 a
    /// `HBITMAP`/`HICON` with an owner-draw item; GTK a `GtkImage`), so claiming `true` anywhere
    /// would be a claim with nothing behind it. Answering `false` is the accurate statement, and a
    /// caller that reads it can skip building the icon entirely.
    ///
    /// Window and installer icons are **not** this path: they keep the file-path contract of
    /// [`Platform::set_window_icon`] (§13), because an OS application icon is not an arbitrary glyph.
    fn supports_menu_item_icons(&self) -> bool {
        false
    }
    /// Returns the accelerator display text bound to a menu item.
    ///
    /// `None` when the id is not a menu item or it has no accelerator. Useful to
    /// assert that a shortcut was actually registered, rather than only rendered
    /// into a label.
    fn menu_item_shortcut(&self, _menu_item: ObjectId) -> Option<String> {
        None
    }
    /// Returns the backend's native handle for a widget, if it has one.
    ///
    /// The value is opaque and backend-specific: it is the platform's own object
    /// pointer or handle (`NSView*` on macOS, `HWND` on Windows, ...), not a
    /// cross-platform type. Backends that keep only logical state return `None`,
    /// which is also the answer for widgets created off the UI thread.
    ///
    /// This is the escape hatch for host code and integration tests that need to
    /// reach the underlying control; it must not be used for routine widget work.
    fn get_native_handle(&self, _widget: ObjectId) -> Option<usize> {
        None
    }

    /// The standard `raw-window-handle` 0.6 window handle for a window, when this backend owns a
    /// native object it can name.
    ///
    /// # What this is and is not
    ///
    /// This is the **read-only** interop adapter winit's `window_handle()` provides: a host that
    /// wants to create its own GPU surface with `wgpu` can pass it to `Surface::create`. It does
    /// not transfer ownership, it does not change [`Self::mount_surface`], and acquiring a handle
    /// does **not** entitle the host to bypass the library's painting — the same pixels are still
    /// produced by the widget tree. `None` is the honest answer for a backend with no such object
    /// (state-only, Redox, embedded).
    ///
    /// Gated on the `raw-window-handle` feature so the dependency stays opt-in (B28.40).
    #[cfg(feature = "raw-window-handle")]
    fn raw_window_handle(&self, _window: ObjectId) -> Option<raw_window_handle::RawWindowHandle> {
        None
    }

    /// The standard `raw-window-handle` 0.6 display handle, paired with
    /// [`Self::raw_window_handle`].
    ///
    /// `None` when the backend has no display object, or when the platform has no rwh variant
    /// (a host-only backend). The handle borrows nothing, so it is `Copy` and needs no lifetime.
    #[cfg(feature = "raw-window-handle")]
    fn raw_display_handle(&self) -> Option<raw_window_handle::RawDisplayHandle> {
        None
    }
    /// Returns the next pending menu activation. Default: none are produced.
    fn poll_menu_triggered(&self) -> Option<ObjectId> {
        None
    }
    /// Queues a menu activation as if the user had chosen it. Default: no queue.
    fn inject_menu_trigger(&self, menu_item_id: ObjectId) -> bool {
        let _ = menu_item_id;
        false
    }

    /// Activates a menu item through the host's own dispatch, as a click or a matched
    /// key equivalent would.
    ///
    /// Returns `true` when the backend performed the activation. The default answers
    /// `false`, which is the honest answer for a backend that keeps no native menu
    /// object to dispatch to — a caller must not read this as "the item did nothing",
    /// only as "this host has no native dispatch for it".
    ///
    /// This is what lets a runtime probe exercise the real menu route (AppKit's
    /// `performActionForItemAtIndex:`, for example) without the caller importing a
    /// platform toolkit or branching on `cfg(target_os)` itself.
    fn activate_menu_item(&self, _menu_item: ObjectId) -> bool {
        false
    }
    /// Returns the next pending widget activation. Default: none are produced.
    fn poll_widget_triggered(&self) -> Option<ObjectId> {
        None
    }
    /// Returns the next pending typed widget activation. Default: none are produced.
    fn poll_widget_trigger_event(&self) -> Option<WidgetTriggerEvent> {
        None
    }
    /// Removes the oldest queued activation belonging to `widget_id`, leaving other widgets' queued.
    ///
    /// Default: none, which is truthful for a platform that keeps no addressable queue -- the same
    /// reason [`Self::poll_widget_trigger_event`] defaults to none. See
    /// [`crate::drain_widget_triggers_for`] for why the targeted pop exists beside the FIFO one.
    fn pop_widget_trigger_event_for(&self, widget_id: ObjectId) -> Option<WidgetTriggerEvent> {
        let _ = widget_id;
        None
    }
    /// Queues a typed widget activation. Default: no queue.
    fn inject_widget_trigger_event(&self, widget_id: ObjectId, kind: WidgetTriggerKind) -> bool {
        let _ = (widget_id, kind);
        false
    }
    /// Creates a tool bar. See [`Platform::create_button`].
    fn create_tool_bar(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a status bar. See [`Platform::create_button`].
    fn create_status_bar(
        &self,
        parent: ObjectId,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, text, x, y, width, height);
        0
    }
    #[allow(clippy::too_many_arguments)]
    /// Creates a message box. See [`Platform::create_button`].
    fn create_message_box(
        &self,
        parent: ObjectId,
        title: &str,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, title, text, x, y, width, height);
        0
    }
    /// Creates a file chooser. See [`Platform::create_button`].
    fn create_file_dialog(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a colour chooser. See [`Platform::create_button`].
    fn create_color_dialog(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a font chooser. See [`Platform::create_button`].
    fn create_font_dialog(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a spin box. See [`Platform::create_button`].
    fn create_spin_box(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a list view. See [`Platform::create_button`].
    fn create_list_view(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }
    /// Creates a scrollable area. See [`Platform::create_button`].
    fn create_scroll_area(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a labelled group frame.
    ///
    /// The hybrid route sends `WidgetKind::GroupBox` to the library, so this only
    /// matters to a host that owns a dedicated group primitive. Default: none.
    fn create_group_box(
        &self,
        parent: ObjectId,
        title: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, title, x, y, width, height);
        0
    }

    /// Creates a plain bordered frame container. See [`Platform::create_button`].
    fn create_frame(&self, parent: ObjectId, x: i32, y: i32, width: u32, height: u32) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a tabbed container. See [`Platform::create_button`].
    fn create_tab_widget(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a draggable splitter. See [`Platform::create_button`].
    fn create_splitter(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a toggle button. See [`Platform::create_button`].
    fn create_toggle_button(
        &self,
        parent: ObjectId,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, text, x, y, width, height);
        0
    }

    /// Creates a calendar view. See [`Platform::create_button`].
    fn create_calendar(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a scroll bar. See [`Platform::create_button`].
    fn create_scroll_bar(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a fractional spin box. See [`Platform::create_button`].
    fn create_double_spin_box(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a font-family combo box. See [`Platform::create_button`].
    fn create_font_combo_box(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a context (on-demand) menu. See [`Platform::create_button`].
    fn create_context_menu(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a transient popup window. See [`Platform::create_button`].
    fn create_popup_window(
        &self,
        parent: ObjectId,
        title: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, title, x, y, width, height);
        0
    }

    /// Creates a generic dialog. See [`Platform::create_button`].
    fn create_dialog(
        &self,
        parent: ObjectId,
        title: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, title, x, y, width, height);
        0
    }

    /// Creates an input dialog. See [`Platform::create_button`].
    fn create_input_dialog(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a progress dialog. See [`Platform::create_button`].
    fn create_progress_dialog(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a directory chooser. See [`Platform::create_button`].
    fn create_directory_dialog(
        &self,
        parent: ObjectId,
        title: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, title, x, y, width, height);
        0
    }

    /// Creates a date picker. See [`Platform::create_button`].
    fn create_date_picker(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a time picker. See [`Platform::create_button`].
    fn create_time_picker(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a combined date+time picker. See [`Platform::create_button`].
    fn create_date_time_picker(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Creates a busy/activity indicator. See [`Platform::create_button`].
    fn create_activity_indicator(
        &self,
        parent: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> ObjectId {
        let _ = (parent, x, y, width, height);
        0
    }

    /// Shows a control, reporting whether the id named one this backend holds.
    ///
    /// Default: the host holds no controls to show, so the answer is `false`.
    ///
    /// # Why this returns `bool`
    ///
    /// It used to return `()`, so asking to show a control that does not exist was a silent
    /// no-op with no way to notice — the same "the caller cannot tell whether the write landed"
    /// shape the sibling setters (`set_widget_value`, `set_widget_checked`, …) already avoid. The
    /// answer keeps its existing meaning for a real id (`true`) and reports `false` for an unknown
    /// one; a caller that ignores it behaves exactly as before (P-203).
    fn show_widget(&self, widget_id: ObjectId) -> bool {
        let _ = widget_id;
        false
    }
    /// Hides a control, reporting whether the id named one this backend holds.
    /// See [`Self::show_widget`] for why the answer is a `bool`.
    fn hide_widget(&self, widget_id: ObjectId) -> bool {
        let _ = widget_id;
        false
    }
    /// Moves and resizes a control, reporting whether the id named one this backend holds.
    /// See [`Self::show_widget`] for why the answer is a `bool`.
    fn set_widget_geometry(
        &self,
        widget_id: ObjectId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> bool {
        let _ = (widget_id, x, y, width, height);
        false
    }
    /// Updates a control's label, reporting whether the id named one this backend holds.
    /// See [`Self::show_widget`] for why the answer is a `bool`.
    fn set_widget_text(&self, widget_id: ObjectId, text: &str) -> bool {
        let _ = (widget_id, text);
        false
    }
    /// Reads a control's label. Default: the host holds no controls.
    fn get_widget_text(&self, widget_id: ObjectId) -> String {
        let _ = widget_id;
        String::new()
    }
    /// Enables or disables a control. Default: the host holds no controls.
    fn set_widget_enabled(&self, widget_id: ObjectId, enabled: bool) {
        let _ = (widget_id, enabled);
    }
    /// Reports whether a control is enabled. Default: the host holds no controls.
    fn is_widget_enabled(&self, widget_id: ObjectId) -> bool {
        let _ = widget_id;
        false
    }
    /// Shows or hides a control, reporting whether the id named one this backend holds.
    /// See [`Self::show_widget`] for why the answer is a `bool`.
    fn set_widget_visible(&self, widget_id: ObjectId, visible: bool) -> bool {
        let _ = (widget_id, visible);
        false
    }
    /// Reports whether a control is visible. Default: the host holds no controls.
    fn is_widget_visible(&self, widget_id: ObjectId) -> bool {
        let _ = widget_id;
        false
    }

    // ─────────────────────────────────────────────────────────────
    // Uniform native-control properties (one API, every OS)
    // ─────────────────────────────────────────────────────────────
    //
    // Native controls carry more state than text: a slider has a value and a
    // range, a combo box has a selected index, a checkbox has a checked state.
    // Before these methods existed the only OS-independent way to reach that
    // state was [`Platform::set_widget_text`], which (on backends that support
    // it) parses the string into a number — lossy for any control whose payload
    // is not its display text, and unavailable for selection indices.
    //
    // These methods unify the *shape* of the call, not the capabilities of the
    // controls. Each backend maps them onto whatever its own native control
    // actually exposes and reports honestly when it cannot (see below). The
    // point is that a caller writes **one** expression — `set_widget_value(id,
    // v)` — and it compiles and runs on every OS without `cfg(target_os)` or a
    // per-OS `if`/`else`, which is the whole purpose of this trait (principle
    // #35/#36).
    //
    // # Per-OS capability differences are allowed
    //
    // A control may be value-carrying on one OS and not on another; that is a
    // genuine platform difference, not a defect. The defaults return `false` /
    // `None` — never a made-up value — so a backend that has no such property
    // reports it as *absent* (principle #37) and the caller branches on the
    // result at runtime if it cares. What is forbidden is a backend pretending
    // a write took effect when nothing changed.

    /// Set a control's primary numeric value (slider, progress bar, spin box,
    /// scroll bar, dial, ... wherever the OS control has one).
    ///
    /// Returns `true` when the backend wrote the value to a real native control
    /// (or an authoritative state model). Returns `false` when this backend's
    /// control has no numeric value, or the widget id is unknown; the caller
    /// must treat `false` as "the value did not change".
    fn set_widget_value(&self, _widget_id: ObjectId, _value: f64) -> bool {
        false
    }

    /// Read a control's primary numeric value.
    ///
    /// `None` when this backend's control has no numeric value (unknown id, or
    /// a control without one). When it returns `Some`, the value must reflect
    /// what the native control actually holds, not a cached default.
    fn widget_value(&self, _widget_id: ObjectId) -> Option<f64> {
        None
    }

    /// Set a control's `(min, max)` range (slider, spin box, scroll bar).
    ///
    /// Returns `false` when this backend's control has no range or the widget id
    /// is unknown. Clamping the current value against the new range is the
    /// backend's job, exactly as the native control does it.
    fn set_widget_range(&self, _widget_id: ObjectId, _min: f64, _max: f64) -> bool {
        false
    }

    /// Read a control's `(min, max)` range.
    fn widget_range(&self, _widget_id: ObjectId) -> Option<(f64, f64)> {
        None
    }

    /// Set a control's selection index (combo box, list box, tab widget).
    ///
    /// `index == None` clears the selection where this OS control supports it.
    /// Returns `false` when this backend's control has no selection model, the
    /// id is unknown, or the index is out of bounds.
    fn set_widget_selected_index(&self, _widget_id: ObjectId, _index: Option<usize>) -> bool {
        false
    }

    /// Read a control's current selection index.
    fn widget_selected_index(&self, _widget_id: ObjectId) -> Option<usize> {
        None
    }

    /// Set a checkable control's checked state (check box, radio button, toggle
    /// button).
    ///
    /// Returns `false` when this backend's control is not checkable or the id is
    /// unknown.
    fn set_widget_checked(&self, _widget_id: ObjectId, _checked: bool) -> bool {
        false
    }

    /// Read a checkable control's checked state.
    fn is_widget_checked(&self, _widget_id: ObjectId) -> Option<bool> {
        None
    }

    /// Set a control's increment step (slider, spin box, scroll bar).
    ///
    /// The step is how far a single keyboard/arrow interaction moves the value.
    /// Returns `false` when this backend's control has no settable step (a
    /// progress bar, for example) or the id is unknown.
    fn set_widget_step(&self, _widget_id: ObjectId, _step: f64) -> bool {
        false
    }

    /// Read a control's increment step.
    fn widget_step(&self, _widget_id: ObjectId) -> Option<f64> {
        None
    }

    /// Set an indeterminate (busy) state on a progress-style control.
    ///
    /// The three desktop toolkits all express this natively — AppKit
    /// `setIndeterminate:`, Win32 `PBS_MARQUEE`, GTK `pulse()` — so the control
    /// animates instead of showing a fixed fraction. Returns `false` when this
    /// backend's control has no indeterminate mode or the id is unknown.
    fn set_widget_indeterminate(&self, _widget_id: ObjectId, _indeterminate: bool) -> bool {
        false
    }

    /// Read a progress-style control's indeterminate state.
    fn is_widget_indeterminate(&self, _widget_id: ObjectId) -> Option<bool> {
        None
    }

    /// Set a text-entry control's read-only state.
    ///
    /// AppKit uses `setEditable:`, Win32 `EM_SETREADONLY`, GTK
    /// `set_editable(false)`. Returns `false` when this backend's control is not
    /// a text entry or the id is unknown.
    fn set_widget_read_only(&self, _widget_id: ObjectId, _read_only: bool) -> bool {
        false
    }

    /// Read a text-entry control's read-only state.
    fn is_widget_read_only(&self, _widget_id: ObjectId) -> Option<bool> {
        None
    }

    /// Set a text-entry control's maximum accepted length in characters.
    ///
    /// Win32 uses `EM_SETLIMITTEXT` and GTK `set_max_length`; AppKit's
    /// `NSTextField` has no direct equivalent (it is enforced through a delegate),
    /// so the macOS backend honestly returns `false` here. Callers that need the
    /// limit on every OS must enforce it themselves.
    fn set_widget_max_length(&self, _widget_id: ObjectId, _max_length: u32) -> bool {
        false
    }

    /// Read a text-entry control's maximum accepted length.
    fn widget_max_length(&self, _widget_id: ObjectId) -> Option<u32> {
        None
    }

    /// Apply or clear a window state (maximised, minimised, full-screen, ...).
    ///
    /// Returns `true` when the backend changed the real OS window. Returns
    /// `false` when the id is not a window, the state is not meaningful on this
    /// toolkit, or the window is state-only (created off the UI thread). The
    /// caller must treat `false` as "the window state did not change".
    ///
    /// Implemented natively by Win32 (`ShowWindow`, style masks), both macOS backends
    /// (`zoom:`/`performMiniaturize:`/`toggleFullScreen:`/`setStyleMask:`) and GTK
    /// (`maximize`/`iconify`/`fullscreen`/`set_resizable`/`set_decorated`). Wayland, Android,
    /// iOS, HarmonyOS, Redox and Web go through the shared state macro: the flag is recorded and
    /// the call reports whether the id names a window, but no OS window changes. A caller that
    /// needs to know whether the OS applied it reads [`Self::is_window_in_state`], which those
    /// backends answer from the record.
    fn set_window_state(&self, _widget_id: ObjectId, _flag: WindowStateFlag, _on: bool) -> bool {
        false
    }

    /// Read a window state.
    ///
    /// `None` when the id is not a window or the state is not meaningful on this
    /// toolkit (so it cannot be reported honestly).
    fn is_window_in_state(&self, _widget_id: ObjectId, _flag: WindowStateFlag) -> Option<bool> {
        None
    }

    /// Set a window's minimum content size.
    ///
    /// Implemented natively by AppKit (`setContentMinSize:`), Win32 (the
    /// `WM_GETMINMAXINFO` handler) and GTK (`set_geometry_hints` with
    /// `GDK_HINT_MIN_SIZE`). Returns `false` when the id is not a window, the
    /// window is state-only, or the backend has no native constraint mechanism.
    fn set_window_min_size(&self, _widget_id: ObjectId, _width: u32, _height: u32) -> bool {
        false
    }

    /// Read a window's minimum content size.
    ///
    /// `None` when the id is not a window. A window without an explicit minimum
    /// reports the platform default rather than a made-up zero, because `(0, 0)`
    /// is what the OS treats as "no constraint" and would be indistinguishable
    /// from a real request.
    fn window_min_size(&self, _widget_id: ObjectId) -> Option<(u32, u32)> {
        None
    }

    /// Set a window's maximum content size.
    ///
    /// Win32 consumes the value in its `WM_GETMINMAXINFO` handler (`ptMaxTrackSize`), AppKit uses
    /// `setContentMaxSize:`, and GTK applies it through `set_geometry_hints` with `MAX_SIZE`.
    /// Returns `false` when the id is not a window, the window is state-only, or the backend has no
    /// native constraint mechanism.
    fn set_window_max_size(&self, _widget_id: ObjectId, _width: u32, _height: u32) -> bool {
        false
    }

    /// Make a window's content transparent (or restore it to opaque).
    ///
    /// Win32 adds `WS_EX_LAYERED` and lets the DWM composite the window; AppKit clears
    /// `isOpaque` and the background colour; GTK applies a fully transparent opacity and paints
    /// the window itself. Returns `false` where the toolkit has no window-transparency concept.
    fn set_window_transparent(&self, _widget_id: ObjectId, _transparent: bool) -> bool {
        false
    }

    /// Keep a window above ordinary windows (or return it to the normal level).
    ///
    /// Win32 uses `SetWindowPos` with `HWND_TOPMOST`, AppKit sets the window level to
    /// `NSFloatingWindowLevel`, and GTK calls `set_keep_above`.
    fn set_window_always_on_top(&self, _widget_id: ObjectId, _on: bool) -> bool {
        false
    }

    /// Ask the OS to render one window in a light or dark appearance.
    ///
    /// Windows writes `DWMWA_USE_IMMERSIVE_DARK_MODE`, AppKit sets the window's `NSAppearance`,
    /// and GTK sets `gtk-application-prefer-dark-theme` on the shared `GtkSettings` (GTK 3 has no
    /// per-window appearance, so this is the application-wide preference). Returns `false` where
    /// no such control exists.
    fn set_window_preferred_theme(&self, _widget_id: ObjectId, _dark: bool) -> bool {
        false
    }

    /// Exclude a window from screen capture (or allow it again).
    ///
    /// Win32 uses `SetWindowDisplayAffinity` with `WDA_EXCLUDEFROMCAPTURE`, and AppKit uses
    /// `setSharingType:` with `NSWindowSharingNone`. GTK/X11 and Wayland expose no equivalent, so
    /// those backends keep the `false` default.
    fn set_window_content_protected(&self, _widget_id: ObjectId, _protected: bool) -> bool {
        false
    }

    /// Set a window's icon from a file path.
    ///
    /// Win32 loads an `HICON` with `LoadImageW` and sends `WM_SETICON`; GTK uses
    /// `set_icon_from_file`. The macOS backends answer `false`: an `NSWindow` has no icon, and the
    /// Dock/window-switcher image is the application bundle's `CFBundleIconFile`. Returns `false`
    /// when the id is not a window, the path cannot be loaded, or the backend has no icon concept.
    fn set_window_icon(&self, _widget_id: ObjectId, _path: &str) -> bool {
        false
    }

    /// Read a window's icon path, if one was set.
    ///
    /// This reports the *path the caller supplied*, not decoded pixels — no
    /// desktop toolkit hands an icon back as a path, so this is the state model's
    /// answer and is documented as such.
    fn window_icon(&self, _widget_id: ObjectId) -> Option<String> {
        None
    }

    /// Raise a window and give it the keyboard focus.
    ///
    /// This is the semantic "bring this window forward" request a host makes when a command
    /// activates a window that already exists. Win32 uses `SetForegroundWindow` (restoring a
    /// minimised window first), AppKit `makeKeyAndOrderFront:`, and GTK `present()`.
    ///
    /// Returns `false` when the id is not a window, the call is off the toolkit's thread, or the
    /// backend has no windowing system to raise. It does **not** report success merely because
    /// the id is known: a state-only backend has nothing to activate.
    fn activate_window(&self, _widget_id: ObjectId) -> bool {
        false
    }

    /// Read a window's top-left position in screen coordinates.
    ///
    /// `None` when the id is not a window, the backend has no windowing system, or the position
    /// cannot be read on this thread. A backend that answers `Some` must answer with the position
    /// the compositor reports, not a request it merely recorded.
    fn window_position(&self, _widget_id: ObjectId) -> Option<(i32, i32)> {
        None
    }

    /// Whether moves the **window manager** performs are reported as they happen.
    ///
    /// # Why this is a capability and not an assumption
    ///
    /// [`Self::window_position`] can answer "where the window is now" only if the backend's
    /// window system either lets the client read the frame at any time or delivers a move event
    /// when the user drags it. Some backends have neither: a Wayland toplevel has no
    /// absolute-position protocol at all (the compositor owns placement), and Redox's orbclient
    /// has no move event. On those, the position a host can read is the last one the library
    /// itself requested — a fallback, not a report.
    ///
    /// A host that needs to distinguish "the window is at X" from "X is the last position we
    /// asked for" must be able to ask. Without this flag the difference is only discoverable by
    /// noticing a stale coordinate, which is the silent-wrong-answer shape principle #37
    /// forbids. The honest default is `false`: a backend that has not wired a notification
    /// under-claims rather than over-claims.
    fn reports_window_moves(&self) -> bool {
        false
    }

    /// Move a window to `(x, y)` in screen coordinates without resizing or activating it.
    ///
    /// Returns `true` when the backend accepted the request. A backend with no windowing system
    /// returns `false` rather than pretending the position took effect; the handle layer keeps a
    /// mirror only for a successful call, which is what makes a later `position()` honest.
    fn set_window_position(&self, _widget_id: ObjectId, _x: i32, _y: i32) -> bool {
        false
    }

    /// Set a text entry's selection range as `(start, end)` character offsets.
    ///
    /// AppKit uses `setSelectedRange:` on the `NSTextView`, Win32 `EM_SETSEL`, GTK
    /// `select_region`. Returns `false` when the id is not a text entry, the range
    /// is inverted/out of bounds for this backend, or the window/control has no
    /// native selectable text.
    fn set_widget_selection(&self, _widget_id: ObjectId, _start: u32, _end: u32) -> bool {
        false
    }

    /// Read a text entry's selection range.
    ///
    /// `None` when the id is not a text entry or nothing is selected, so a caller
    /// can tell "no selection" from "selected the empty range at 0".
    fn widget_selection(&self, _widget_id: ObjectId) -> Option<(u32, u32)> {
        None
    }

    /// Set a text entry's placeholder (cue) text.
    ///
    /// Win32 uses `EM_SETCUEBANNER` and GTK `set_placeholder_text`. AppKit's
    /// `NSTextView` — which is what this crate's macOS line edit is built on — has
    /// **no** placeholder concept, so the macOS backend honestly returns `false`
    /// rather than pretending (principle #37).
    fn set_widget_placeholder(&self, _widget_id: ObjectId, _text: &str) -> bool {
        false
    }

    /// Read a text entry's placeholder text.
    fn widget_placeholder(&self, _widget_id: ObjectId) -> Option<String> {
        None
    }

    /// Set a text entry's echo mode.
    ///
    /// Win32 uses `EM_SETPASSWORDCHAR` and GTK `set_visibility`. AppKit expresses
    /// this by class choice (`NSSecureTextField` vs `NSTextField`), and this
    /// crate's macOS line edit is an `NSTextView`, so the macOS backend reports
    /// `false` — switching class would make windows re-parent an existing view,
    /// which is out of scope for an attribute write (principle #37).
    fn set_widget_echo_mode(&self, _widget_id: ObjectId, _mode: EchoMode) -> bool {
        false
    }

    /// Read a text entry's echo mode.
    fn widget_echo_mode(&self, _widget_id: ObjectId) -> Option<EchoMode> {
        None
    }

    /// Apply a slider's orientation.
    ///
    /// This is called **once, right after creation**, not as a general setter:
    /// Win32 fixes orientation with the `TBS_VERT` window style and has no
    /// `TBM_*` message to change it later, and AppKit configures the track
    /// direction when the slider is built. Only GTK can flip it live, so exposing
    /// this as a creation-time step is what makes one call site work on all three.
    ///
    /// Returns `false` when the id is not a slider on this backend or the change
    /// could not be applied.
    fn set_slider_orientation(&self, _widget_id: ObjectId, _orientation: Orientation) -> bool {
        false
    }

    /// Read a slider's orientation, when the backend tracks one.
    fn slider_orientation(&self, _widget_id: ObjectId) -> Option<Orientation> {
        None
    }

    /// Set a checkable control's tri-state mode.
    ///
    /// When enabled, the control accepts an indeterminate/partial state in
    /// addition to on/off. Win32 uses `BS_3STATE`/`BS_AUTO3STATE`, GTK
    /// `set_inconsistent`, and AppKit `setAllowsMixedState:` together with
    /// `NSControlStateValueMixed` — so all three desktops support it.
    ///
    /// Returns `false` when the id is not a checkable control on this backend.
    fn set_widget_tristate(&self, _widget_id: ObjectId, _enabled: bool) -> bool {
        false
    }

    /// Read a checkable control's tri-state mode.
    fn is_widget_tristate(&self, _widget_id: ObjectId) -> Option<bool> {
        None
    }

    /// Put a radio button into a named mutually-exclusive group.
    ///
    /// Selecting one member clears the others. GTK models this natively with
    /// `RadioButton::join_group`, Win32 with the `WS_GROUP` style that makes
    /// consecutive siblings mutually exclusive, and AppKit by making adjacent
    /// same-class buttons in one superview auto-exclusive. Returns `false` when
    /// the id is not a radio button on this backend.
    fn set_widget_group(&self, _widget_id: ObjectId, _group: &str) -> bool {
        false
    }

    /// Read a radio button's group name.
    fn widget_group(&self, _widget_id: ObjectId) -> Option<String> {
        None
    }

    /// Set a scrollable container's scroll offset in virtual pixels.
    ///
    /// Win32 uses `SetScrollPos` on the scroll styles of the container window,
    /// GTK drives the `hadjustment`/`vadjustment` pair, and AppKit scrolls the
    /// `NSClipView`. Returns `false` when the id is not a scroll area on this
    /// backend.
    fn set_widget_scroll_position(&self, _widget_id: ObjectId, _x: i32, _y: i32) -> bool {
        false
    }

    /// Read a scrollable container's scroll offset.
    fn widget_scroll_position(&self, _widget_id: ObjectId) -> Option<(i32, i32)> {
        None
    }

    /// Enable or disable IME input handling for a widget.
    fn set_widget_ime_enabled(&self, _widget_id: ObjectId, _enabled: bool) -> bool {
        false
    }
    /// Query IME enabled state for a widget.
    fn is_widget_ime_enabled(&self, _widget_id: ObjectId) -> bool {
        false
    }
    /// Returns a reference to the platform's IME bridge, if available.
    fn ime_bridge(&self) -> Option<&dyn crate::platform::ime::ImeBridge> {
        None
    }
    /// Set accessibility name/label for a widget.
    fn set_widget_accessibility_name(&self, _widget_id: ObjectId, _name: &str) -> bool {
        false
    }
    /// Read accessibility name/label for a widget.
    fn get_widget_accessibility_name(&self, _widget_id: ObjectId) -> String {
        String::new()
    }
    /// Returns a reference to the platform's accessibility bridge, if available.
    fn accessibility_bridge(
        &self,
    ) -> Option<&dyn crate::platform::accessibility::AccessibilityBridge> {
        None
    }

    /// Returns a reference to the platform's rich clipboard backend, if available.
    fn clipboard_backend(&self) -> Option<&dyn crate::platform::clipboard::RichClipboardBackend> {
        None
    }

    /// A value that changes when the system clipboard changes, or `0` when this backend cannot
    /// report it.
    ///
    /// Same polling contract as [`Self::display_generation`]: a host compares consecutive values
    /// and re-reads the clipboard when they differ. `0` is the honest "not reported" answer for a
    /// backend whose clipboard is an in-process record.
    fn clipboard_generation(&self) -> u64 {
        0
    }
    /// Set plain text clipboard content.
    ///
    /// # What `true` means depends on the backend
    ///
    /// This is a synchronous call, so a backend whose system write is asynchronous cannot answer
    /// with the final result. `true` therefore means "the backend accepted the write", with a
    /// weaker guarantee on the backends that cannot block:
    ///
    /// * **Windows, Wayland, Linux (GDK), macOS, iOS, Harmony:** the system clipboard operation
    ///   reported success. A host that cannot perform the write (no GDK display, an off-main-thread
    ///   AppKit call) falls back to the in-process record and reports that fallback instead of
    ///   claiming a system write.
    /// * **Android (`android-jni`):** the system write succeeded when the JNI bridge is ready. A
    ///   refused write answers `false`; when the bridge has not finished the VM/`Activity`
    ///   handshake the in-process record is updated instead.
    /// * **WASM (browser):** the write was **initiated** and the synchronous mirror was updated.
    ///   The returned promise can still be rejected later (no permission, lost user activation);
    ///   that rejection is logged, not returned. A `true` here does **not** mean the system
    ///   clipboard holds the text. [`Self::get_clipboard_text`] on this backend reads the mirror.
    /// * **Stub and other record-backed backends:** the in-process record was updated; there is no
    ///   system clipboard to write to.
    ///
    /// There is no separate write-result query: the asynchronous outcome is not retained, so a
    /// caller that needs the system clipboard to be authoritative must read it through the
    /// platform's own API (or use [`Self::clipboard_text`], which answers from the host where the
    /// backend has one).
    fn set_clipboard_text(&self, _text: &str) -> bool {
        false
    }
    /// Read plain text clipboard content.
    ///
    /// Returns `""` for three different situations — the clipboard holds no text, it holds a
    /// non-text format, or the read failed — so a caller that must tell them apart should use
    /// [`Platform::clipboard_text`] instead.
    fn get_clipboard_text(&self) -> String {
        String::new()
    }
    /// The clipboard's text, or `None` when there is no text to read.
    ///
    /// # Why this exists beside `get_clipboard_text`
    ///
    /// A host that wants to tell the user "the clipboard holds an image, not text" needs the
    /// distinction the `String` accessor deliberately collapses. `None` here means "there is no
    /// text" — the clipboard is empty, holds a non-text format, or this backend has no clipboard —
    /// which is exactly the fact a paste handler branches on.
    ///
    /// The default derives it from [`Platform::get_clipboard_text`] and therefore treats an empty
    /// string as "no text". That is the honest reading for a backend whose only source is the
    /// merging accessor; a backend with a richer clipboard overrides this to answer precisely.
    fn clipboard_text(&self) -> Option<String> {
        let text = self.get_clipboard_text();
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }
    /// Hands `target` — a URL or a filesystem path — to the host's default handler.
    ///
    /// # What this is for, and why it is on the trait
    ///
    /// Opening a file or a link in the user's own application is a host service, and each OS
    /// spells it differently (`open` on macOS, `xdg-open` on Linux, `cmd /C start` on Windows).
    /// Without this method every host re-derives the same `cfg(target_os)` ladder and re-handles
    /// the same argument-injection question, which spreads platform knowledge outside
    /// `src/platform/` (principles #35/#36) and gives each host its own subtly different bugs.
    ///
    /// Returns as soon as the request has been handed off, **not** when the target has been
    /// opened: the handler is a separate process with its own lifetime. A caller that needs to
    /// know the target was actually opened must not read this `Ok(())` as proof that it was.
    ///
    /// The default reports [`OpenError::Unsupported`], which pairs with a `false`
    /// [`PlatformCapabilities::open_external`].
    fn open_external(&self, _target: &str) -> Result<(), OpenError> {
        Err(OpenError::Unsupported)
    }
    /// Whether the host has a program installed that [`Platform::open_external`] can hand a target
    /// to.
    ///
    /// # Why this exists beside the capability flag
    ///
    /// [`PlatformCapabilities::open_external`] answers "does this backend *implement*
    /// [`Platform::open_external`]" — a fact about the backend, `true` on every desktop backend
    /// whether or not the machine actually has the handler program (`xdg-open` / `open` / `cmd`)
    /// installed. A caller that wants to attribute a failed "open this document" action — "this
    /// machine has no handler" versus "this target is malformed" — needs the **host-configuration**
    /// fact, and until this method existed the only way to learn it was [`OpenError::NoHandler`],
    /// which comes back only after a target is really handed over (that is, really opened). This
    /// query asks the same question without touching a target.
    ///
    /// # Why the default is `false`
    ///
    /// A backend that does not override this has no handler program to report, which is the honest
    /// absence (principle #37) — the same direction every other default on this trait errs. It is
    /// not a claim that the host has no handler in general; it is the backend saying "I do not know
    /// of one from here", which pairs with [`PlatformCapabilities::open_external`] being `false` on
    /// exactly the backends that reach this default.
    fn has_external_handler(&self) -> bool {
        false
    }
    /// Asks the host for a path, using the picker the user's own desktop provides.
    ///
    /// # Why a host needs this beside the library's own dialog
    ///
    /// [`crate::widget::dialog::file_dialog`] is painted by this library and **filled by the
    /// host**: it has no directory listing, so a host that has no list of its own can browse
    /// nothing with it. This request goes to the operating system's picker instead, which browses
    /// the filesystem itself — the difference between "here is a file selector you must feed" and
    /// "let the user pick a file" that the designer reported as missing.
    ///
    /// # Return value
    ///
    /// * `Ok(Some(path))` — the user chose that path.
    /// * `Ok(None)` — the user cancelled. A complete interaction, not a failure; see
    ///   [`PathPickerError`] for why it is not merged with the errors.
    /// * `Err(PathPickerError::Unavailable)` — this backend has a picker but cannot present it
    ///   here (no display session, or a thread the toolkit forbids a modal window on).
    /// * `Err(PathPickerError::Unsupported)` — this backend has none. That is the default below,
    ///   and [`PlatformCapabilities::file_dialog`] is the same fact queryable **before** the call,
    ///   so a host can choose its fallback without provoking the failure.
    ///
    /// # This call blocks
    ///
    /// A picker is modal on every desktop toolkit: it owns the user's input until it is answered.
    /// Call it from the thread that owns the event loop; the loop keeps running while the dialog
    /// is up, which is what makes the call safe from inside a callback as well.
    fn choose_path(
        &self,
        _purpose: PathPurpose,
        _title: &str,
    ) -> Result<Option<std::path::PathBuf>, PathPickerError> {
        Err(PathPickerError::Unsupported)
    }

    /// Asks the host for a path, offering `filters` in the picker's filter list.
    ///
    /// # Why this is a second method rather than a parameter on [`Self::choose_path`]
    ///
    /// `choose_path` is a published signature that every backend and the crate-level
    /// [`crate::choose_path`] already call; widening it would break each of them for a request
    /// most callers do not have. A method with a default keeps the old call working unchanged and
    /// lets exactly the backends whose picker has a filter control opt in.
    ///
    /// # The default is delegation, not silence
    ///
    /// The default forwards to [`Self::choose_path`] and therefore ignores `filters`. That is the
    /// honest answer for a backend with no filter control: the user still gets a picker, and a
    /// backend with no picker at all still answers [`PathPickerError::Unsupported`] rather than
    /// pretending a filter list made one appear. A caller that **requires** filtering can compare
    /// the two calls, but a host should treat the returned path as authoritative either way —
    /// filters constrain what the picker **offers**, not what the caller may accept.
    ///
    /// `filters` is meaningful for [`PathPurpose::OpenFile`] and [`PathPurpose::SaveFile`];
    /// [`PathPurpose::SelectDirectory`] selects a directory, so a backend ignores the list there.
    /// An empty list means "no preference" and is the same request as [`Self::choose_path`].
    fn choose_path_with_filters(
        &self,
        purpose: PathPurpose,
        title: &str,
        _filters: &[PathFilter],
    ) -> Result<Option<std::path::PathBuf>, PathPickerError> {
        self.choose_path(purpose, title)
    }

    /// Starts an asynchronous path request, returning `false` when this backend has no picker.
    ///
    /// This is the non-blocking half of the BLUE28 B28.08 contract. A mobile/Web host presents
    /// its picker from its own event loop; the answer is delivered later through the host's result
    /// callback (Android `onActivityResult`, iOS document-picker delegate, Harmony ArkTS result,
    /// Web promise) and retrieved through [`Self::take_path_choice`].
    ///
    /// `true` means the request was handed to the host, not that the user will choose a path. A
    /// backend that can only present the synchronous [`Self::choose_path`] answers `false` here.
    fn request_path(&self, _purpose: PathPurpose, _title: &str) -> bool {
        false
    }

    /// Takes the next completed asynchronous path request, if one has arrived.
    ///
    /// `None` means "no answer yet" (or no request was made); [`PathChoice::Cancelled`] and
    /// [`PathChoice::Failed`] are real answers and must not be collapsed into `None`.
    fn take_path_choice(&self) -> Option<PathChoice> {
        None
    }
    /// Start a drag operation from source widget.
    fn begin_drag(&self, _source_widget_id: ObjectId, _mime: &str, _payload: &[u8]) -> bool {
        false
    }
    /// Poll next drop event if available.
    fn poll_drop_event(&self) -> Option<DropEvent> {
        None
    }
    /// Inject drop event into backend queue.
    fn inject_drop_event(&self, _event: DropEvent) -> bool {
        false
    }
}
/// Optional mobile-specific extension contract.
pub trait MobilePlatformExtension: Send + Sync {
    /// Returns the active mobile backend family.
    fn mobile_backend(&self) -> MobileBackend;
    /// Attaches runtime to an externally provided native view handle.
    fn attach_to_native_view(&self, _native_handle: usize) -> bool;
    /// The device's current screen orientation, or `None` when the host has not reported one.
    fn orientation(&self) -> Option<ScreenOrientation> {
        None
    }
    /// A value that changes when the orientation changes.
    fn orientation_generation(&self) -> u64 {
        0
    }
    /// The host-reported lifecycle phase.
    fn lifecycle_state(&self) -> Option<MobileLifecycleState> {
        None
    }
    /// Tells the backend the app is entering the background.
    ///
    /// A backend that can stop its own frame loop does so and answers `true`; the default is the
    /// honest `false` for a host that owns the loop itself.
    fn suspend(&self) -> bool {
        false
    }
    /// Tells the backend the app is active again.
    fn resume(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod move_report_tests {
    use super::*;
    use crate::core::PlatformFamily;

    /// A backend that has wired nothing. It exists to pin the *default* answers: a backend that
    /// forgets a move notification must under-claim, never inherit a plausible `true`.
    struct MinimalPlatform;

    impl Platform for MinimalPlatform {
        fn backend_name(&self) -> &'static str {
            "minimal"
        }

        fn family(&self) -> PlatformFamily {
            PlatformFamily::Desktop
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
        ) -> ObjectId {
            0
        }
    }

    #[test]
    fn a_backend_without_a_move_notification_under_claims() {
        assert!(!MinimalPlatform.reports_window_moves());
        assert_eq!(MinimalPlatform.window_position(1), None);
        assert!(!MinimalPlatform.set_window_position(1, 0, 0));
    }
}
