// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `Platform` trait implementation for the WASM backend.

use super::types::{WasmHandleKind, WasmPlatform};
use crate::compat::atomic::Ordering;
// `Vec` is needed by both arms of `displays`: the browser arm builds one entry and the host
// arm answers an empty list. The import used to be `wasm32`-only, so a host build with the
// `wasm` feature (and `mini`, which removes the prelude) failed with `cannot find type Vec`.
use crate::compat::Vec;
use crate::compat::{format, String};
use crate::core::PlatformFamily;
use crate::platform::{Platform, PlatformCapabilities};

/// The **delta** this backend advances the library by, in milliseconds.
///
/// The same value as every other backend's twin constant, and named here for the same
/// reason: a transition must take the time its theme asked for. It is the delta handed to
/// [`crate::drive_frame`] on every tick, including an idle tick; the loop's **wake cadence**
/// is decided by the frame outcome through
/// `platform::frame_wait::pause_between_frames`, never by this number (PL3-1). A backend that
/// later runs at the display's own rate changes exactly this value. Both arms of `run` read it: the host polling loop and the
/// browser's `requestAnimationFrame` callback.
const FRAME_INTERVAL_MS: u64 = crate::platform::types::FRAME_INTERVAL_MS;

#[cfg(wasm_browser)]
type RafCallback =
    std::rc::Rc<core::cell::RefCell<Option<wasm_bindgen::closure::Closure<dyn FnMut()>>>>;

#[cfg(wasm_browser)]
struct RafLoop {
    running: std::sync::Arc<core::sync::atomic::AtomicBool>,
    window: web_sys::Window,
    callback: RafCallback,
    pending: std::rc::Rc<core::cell::Cell<Option<i32>>>,
    executing: std::rc::Rc<core::cell::Cell<bool>>,
}

#[cfg(wasm_browser)]
thread_local! {
    static RAF_LOOPS: core::cell::RefCell<Vec<RafLoop>> = const { core::cell::RefCell::new(Vec::new()) };
}

#[cfg(wasm_browser)]
fn retire_raf_loop(callback: &RafCallback) {
    use wasm_bindgen::JsCast;

    let entry = RAF_LOOPS.with(|loops| {
        let mut loops = loops.borrow_mut();
        loops
            .iter()
            .position(|entry| std::rc::Rc::ptr_eq(&entry.callback, callback))
            .map(|index| loops.swap_remove(index))
    });
    let Some(entry) = entry else {
        return;
    };
    if let Some(id) = entry.pending.take() {
        if let Err(error) = entry.window.cancel_animation_frame(id) {
            log::error!("[wasm] cancelAnimationFrame failed: {error:?}");
            // A callback the browser still owns must stay alive until it has had a chance to run.
            RAF_LOOPS.with(|loops| loops.borrow_mut().push(entry));
            return;
        }
    }
    if entry.executing.get() {
        let window = entry.window.clone();
        let cleanup = wasm_bindgen::closure::Closure::once_into_js(move || drop(entry));
        window.queue_microtask(cleanup.unchecked_ref());
    }
}

#[cfg(wasm_browser)]
fn raf_callback_for(
    running: &std::sync::Arc<core::sync::atomic::AtomicBool>,
) -> Option<RafCallback> {
    RAF_LOOPS.with(|loops| {
        loops
            .borrow()
            .iter()
            .find(|entry| std::sync::Arc::ptr_eq(&entry.running, running))
            .map(|entry| std::rc::Rc::clone(&entry.callback))
    })
}

/// Installs the browser frame loop: one `requestAnimationFrame` per frame.
///
/// On `wasm32` the browser owns the event loop, so `run` cannot block. Without this chain the
/// backend only set `running = true` and returned: triggers were never drained and animations
/// never advanced, so a wasm application froze after `run()` (PL-06). The callback drives one
/// frame and re-requests itself while `running` stays true.
#[cfg(wasm_browser)]
fn start_raf_loop(
    running: std::sync::Arc<core::sync::atomic::AtomicBool>,
    #[cfg(not(alloc_frugal))] session: crate::platform::main_thread::SessionToken,
) -> bool {
    use wasm_bindgen::JsCast;

    let Some(window) = web_sys::window() else {
        log::error!("[wasm] requestAnimationFrame: the page has no window object");
        return false;
    };
    let holder: RafCallback = std::rc::Rc::new(core::cell::RefCell::new(None));
    let holder_for_callback = std::rc::Rc::downgrade(&holder);
    let pending = std::rc::Rc::new(core::cell::Cell::new(None));
    let pending_for_callback = std::rc::Rc::clone(&pending);
    let executing = std::rc::Rc::new(core::cell::Cell::new(false));
    let executing_for_callback = std::rc::Rc::clone(&executing);
    let window_for_callback = window.clone();
    let running_for_callback = std::sync::Arc::clone(&running);
    *holder.borrow_mut() = Some(wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
        let Some(holder) = holder_for_callback.upgrade() else {
            return;
        };
        pending_for_callback.set(None);
        executing_for_callback.set(true);
        if !running_for_callback.load(core::sync::atomic::Ordering::SeqCst) {
            retire_raf_loop(&holder);
            executing_for_callback.set(false);
            return;
        }
        #[cfg(not(alloc_frugal))]
        if !session.is_current() {
            session.end(&running_for_callback);
            retire_raf_loop(&holder);
            executing_for_callback.set(false);
            return;
        }
        #[cfg(not(alloc_frugal))]
        session.with_frame(|| crate::drive_frame(FRAME_INTERVAL_MS as u32));
        #[cfg(alloc_frugal)]
        crate::drive_frame(FRAME_INTERVAL_MS as u32);
        if !running_for_callback.load(core::sync::atomic::Ordering::SeqCst) {
            retire_raf_loop(&holder);
            executing_for_callback.set(false);
            return;
        }
        #[cfg(not(alloc_frugal))]
        if !session.is_current() {
            session.end(&running_for_callback);
            retire_raf_loop(&holder);
            executing_for_callback.set(false);
            return;
        }
        if let Some(callback) = holder.borrow().as_ref() {
            let callback: &js_sys::Function = callback.as_ref().unchecked_ref();
            match window_for_callback.request_animation_frame(callback) {
                Ok(id) => pending_for_callback.set(Some(id)),
                Err(error) => {
                    log::error!("[wasm] requestAnimationFrame rejected the next frame: {error:?}");
                    #[cfg(not(alloc_frugal))]
                    session.end(&running_for_callback);
                    #[cfg(alloc_frugal)]
                    running_for_callback.store(false, core::sync::atomic::Ordering::SeqCst);
                    retire_raf_loop(&holder);
                }
            }
        }
        executing_for_callback.set(false);
    }));
    if let Some(callback) = holder.borrow().as_ref() {
        let callback: &js_sys::Function = callback.as_ref().unchecked_ref();
        match window.request_animation_frame(callback) {
            Ok(id) => pending.set(Some(id)),
            Err(error) => {
                log::error!("[wasm] requestAnimationFrame rejected the frame loop: {error:?}");
                return false;
            }
        }
    }
    RAF_LOOPS.with(|loops| {
        loops.borrow_mut().push(RafLoop { running, window, callback: holder, pending, executing });
    });
    true
}

/// Evaluates a CSS media query in the browser, or `None` on a host build.
#[cfg(wasm_browser)]
fn match_media(query: &str) -> Option<bool> {
    web_sys::window()?.match_media(query).ok().flatten().map(|list| list.matches())
}

/// Forwards pointer and key events from the host canvas into the widget runtime.
///
/// BLUE28 B28.05/B28.26: a canvas that paints a widget tree without these listeners is a picture,
/// not an interface. The closures are forgotten because each backend owns exactly one canvas for
/// the life of the page; one leak per listener is the price of a `'static` listener the browser
/// can call after `create_window` returns.
///
/// Only compiled where the widget runtime exists. The `mini`/`embedded` profiles run with
/// `alloc_frugal`, which does not build `widget::runtime` at all (nor the platform singleton that
/// reaches this backend), so there is no dispatcher to forward to and the canvas stays a
/// presentation surface driven by its host. This is a profile boundary (`build.rs`), not a
/// capability the backend can query at runtime.
#[cfg(all(wasm_browser, not(alloc_frugal)))]
fn install_canvas_input(canvas: &web_sys::HtmlCanvasElement, window_id: u64) {
    use wasm_bindgen::JsCast;

    for (name, code) in [("pointerdown", 1_u32), ("pointerup", 2), ("pointermove", 3)] {
        let listener_canvas = canvas.clone();
        let handler = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::PointerEvent)>::new(
            move |event: web_sys::PointerEvent| {
                let rect = listener_canvas.get_bounding_client_rect();
                let x = (event.client_x() as f64 - rect.left()).round() as i32;
                let y = (event.client_y() as f64 - rect.top()).round() as i32;
                let point = crate::core::Point::new(x, y);
                let translated = match code {
                    1 => {
                        crate::event::Event::mouse_press(x, y, crate::event::mouse_button::PRIMARY)
                    }
                    2 => crate::event::Event::mouse_release(
                        x,
                        y,
                        crate::event::mouse_button::PRIMARY,
                        0,
                    ),
                    _ => crate::event::Event::mouse_move(x, y),
                };
                let _ =
                    crate::widget::runtime::dispatch_pointer_event(window_id, &translated, point);
                // A pointer event on the canvas should not also scroll/select the page.
                event.prevent_default();
            },
        );
        let _ = canvas.add_event_listener_with_callback(name, handler.as_ref().unchecked_ref());
        handler.forget();
    }

    if let Some(window) = web_sys::window() {
        let handler = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(
            move |event: web_sys::KeyboardEvent| {
                if event.ctrl_key() || event.meta_key() || event.alt_key() {
                    return;
                }
                let key = event.key();
                // A printable key is exactly one character after JS has applied the layout.
                if key.chars().count() == 1 {
                    let _ = crate::widget::runtime::dispatch_event(
                        window_id,
                        &crate::event::Event::text_input(key),
                    );
                    event.prevent_default();
                }
            },
        );
        let _ =
            window.add_event_listener_with_callback("keydown", handler.as_ref().unchecked_ref());
        handler.forget();

        // BLUE28 B28.26: a background tab must not keep animating. The flag feeds the same
        // animation clock the mobile lifecycle uses (B28.24), so `drive_frame` stops advancing
        // and resumes with a zero delta when the tab becomes visible again.
        if let Some(document) = window.document() {
            let visibility_document = document.clone();
            let handler = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
                crate::set_animation_suspended(visibility_document.hidden());
            });
            let _ = document.add_event_listener_with_callback(
                "visibilitychange",
                handler.as_ref().unchecked_ref(),
            );
            handler.forget();
        }
    }
}

impl Platform for WasmPlatform {
    // The uniform widget-property methods are answered once, over `self.state`, by the
    // shared expansion in `platform::state_impl` rather than re-written per backend.
    crate::impl_platform_state_properties!();

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn backend_name(&self) -> &'static str {
        "wasm-state-backend"
    }

    /// The browser sandbox has no operating system to delegate to.
    ///
    /// This is `Embedded`, not `Desktop`, and the distinction is load-bearing:
    /// `capabilities()`'s trait default keys off the family, so reporting
    /// `Desktop` made this backend claim DPI scaling, IME, accessibility and a
    /// native menu — none of which a web page can obtain. It also contradicted
    /// [`crate::platform::portable`], the other hostless backend, which reports
    /// `Embedded` for exactly this reason. `README.md`'s published matrix has
    /// always said `Embedded | ❌ | ❌ | ❌ | ❌ | ❌`.
    fn family(&self) -> PlatformFamily {
        PlatformFamily::Embedded
    }

    /// Every host-provided flag is a truthful `false`.
    ///
    /// Stated explicitly rather than inherited: see [`WasmPlatform::family`]. The
    /// family now yields the same answer, but writing it out means a future edit
    /// to `default_capabilities_for` cannot silently re-grant a capability the
    /// sandbox does not have.
    fn capabilities(&self) -> PlatformCapabilities {
        // The browser answers `devicePixelRatio`, `matchMedia` and `window.open`, so those three
        // are real in a browser build and absent on the host build that compiles this module for
        // its tests. `clipboard`/`file_dialog`/`system_fonts` stay `false`: their web APIs are
        // promise-based and the synchronous trait cannot await them (BLUE28 B28.11/B28.39).
        let browser = cfg!(wasm_browser);
        PlatformCapabilities {
            dpi_scaling: browser,
            ime: false,
            accessibility: false,
            native_menu: false,
            typed_widget_trigger: true,
            clipboard: false,
            open_external: browser,
            file_dialog: false,
            system_fonts: false,
        }
    }

    /// `window.devicePixelRatio` in a browser; `1.0` on the host build.
    fn dpi_scale_factor(&self) -> f32 {
        #[cfg(wasm_browser)]
        {
            web_sys::window()
                .map(|window| window.device_pixel_ratio() as f32)
                .filter(|scale| scale.is_finite() && *scale > 0.0)
                .unwrap_or(1.0)
        }
        #[cfg(not(wasm_browser))]
        {
            1.0
        }
    }

    /// The browser screen as one primary display.
    ///
    /// `window.screen` reports CSS pixels; the trait's `Display` is in logical pixels, so the
    /// numbers transfer unchanged. `scale` is the device pixel ratio.
    fn displays(&self) -> Vec<crate::platform::Display> {
        #[cfg(wasm_browser)]
        {
            let Some(window) = web_sys::window() else {
                return Vec::new();
            };
            let Ok(screen) = window.screen() else {
                return Vec::new();
            };
            let width = screen.width().unwrap_or(0).max(0) as u32;
            let height = screen.height().unwrap_or(0).max(0) as u32;
            let avail_width = screen.avail_width().unwrap_or(width as i32).max(0) as u32;
            let avail_height = screen.avail_height().unwrap_or(height as i32).max(0) as u32;
            if width == 0 || height == 0 {
                return Vec::new();
            }
            let scale = self.dpi_scale_factor();
            crate::compat::vec![crate::platform::Display {
                id: crate::platform::DisplayId::new(0),
                bounds: crate::core::Rect::new(0, 0, width, height),
                work_area: crate::core::Rect::new(0, 0, avail_width, avail_height),
                scale,
                is_primary: true,
            }]
        }
        #[cfg(not(wasm_browser))]
        {
            Vec::new()
        }
    }

    /// The one browser screen is the display for every window this backend owns.
    fn display_of_window(&self, window_id: u64) -> Option<crate::platform::DisplayId> {
        if !self.state.is_kind(window_id, WasmHandleKind::Window) {
            return None;
        }
        self.displays().first().map(|display| display.id)
    }

    /// A revision derived from the screen fields and the pixel ratio.
    fn display_generation(&self) -> u64 {
        let displays = self.displays();
        if displays.is_empty() {
            return 0;
        }
        const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut hash = FNV_OFFSET;
        for display in displays {
            for part in [
                display.bounds.width as u64,
                display.bounds.height as u64,
                display.work_area.width as u64,
                display.work_area.height as u64,
                display.scale.to_bits() as u64,
            ] {
                hash ^= part;
                hash = hash.wrapping_mul(FNV_PRIME);
            }
        }
        hash
    }

    /// Metadata derived from the browser screen.
    fn display_info(
        &self,
        display: crate::platform::DisplayId,
    ) -> Option<crate::platform::types::DisplayInfo> {
        let item = self.displays().into_iter().find(|item| item.id == display)?;
        Some(crate::platform::types::DisplayInfo {
            refresh_rate_mhz: None,
            orientation: Some(if item.bounds.width >= item.bounds.height {
                crate::core::Orientation::Horizontal
            } else {
                crate::core::Orientation::Vertical
            }),
            color_space: None,
            hdr: None,
        })
    }

    /// `prefers-color-scheme: dark`.
    fn system_theme(&self) -> Option<bool> {
        #[cfg(wasm_browser)]
        {
            return match_media("(prefers-color-scheme: dark)");
        }
        #[cfg(not(wasm_browser))]
        {
            None
        }
    }

    /// `prefers-contrast: more`, with `forced-colors: active` as the same fact.
    fn high_contrast(&self) -> Option<bool> {
        #[cfg(wasm_browser)]
        {
            return match_media("(prefers-contrast: more)")
                .or_else(|| match_media("(forced-colors: active)"));
        }
        #[cfg(not(wasm_browser))]
        {
            None
        }
    }

    /// `prefers-reduced-motion: reduce`.
    fn reduce_motion(&self) -> Option<bool> {
        #[cfg(wasm_browser)]
        {
            return match_media("(prefers-reduced-motion: reduce)");
        }
        #[cfg(not(wasm_browser))]
        {
            None
        }
    }

    /// `navigator.language`.
    fn system_locale(&self) -> Option<&'static str> {
        #[cfg(wasm_browser)]
        {
            let language = web_sys::window().map(|window| window.navigator().language());
            return crate::platform::locale::intern(language.flatten());
        }
        #[cfg(not(wasm_browser))]
        {
            None
        }
    }

    /// A revision of the environment facts.
    ///
    /// See [`crate::platform::locale::environment_revision`]: the shared accessor hashes the
    /// complete fact set the style snapshot reads (P-03/P-06). The Web backend cannot observe the
    /// accent colour or the transparency preference, so those two facts are `None` here — the same
    /// honest absence the trait default reports, not a fabricated value.
    fn environment_generation(&self) -> u64 {
        crate::platform::locale::environment_revision(self)
    }

    /// Safe-area insets from a hidden element whose padding uses `env(safe-area-inset-*)`.
    ///
    /// The browser only resolves those variables for a laid-out element, so the probe is appended
    /// to the document body, measured, and removed in the same call. `None` when there is no
    /// document or the computed style cannot be read.
    fn safe_area_insets(&self, _window_id: u64) -> Option<crate::platform::types::SafeAreaInsets> {
        #[cfg(wasm_browser)]
        {
            use wasm_bindgen::JsCast;
            let window = web_sys::window()?;
            let document = window.document()?;
            let body = document.body()?;
            let element = document.create_element("div").ok()?;
            let element = element.dyn_into::<web_sys::HtmlElement>().ok()?;
            let style = element.style();
            let _ = style.set_property("position", "fixed");
            let _ = style.set_property("visibility", "hidden");
            let _ = style.set_property("pointer-events", "none");
            let _ = style.set_property("padding-top", "env(safe-area-inset-top, 0px)");
            let _ = style.set_property("padding-right", "env(safe-area-inset-right, 0px)");
            let _ = style.set_property("padding-bottom", "env(safe-area-inset-bottom, 0px)");
            let _ = style.set_property("padding-left", "env(safe-area-inset-left, 0px)");
            body.append_child(&element).ok()?;
            let computed = window.get_computed_style(&element).ok().flatten();
            let read = |name: &str| {
                computed
                    .as_ref()
                    .and_then(|style| style.get_property_value(name).ok())
                    .and_then(|value| value.trim_end_matches("px").parse::<f64>().ok())
                    .map(|value| value.max(0.0).round() as u32)
                    .unwrap_or(0)
            };
            let insets = crate::platform::types::SafeAreaInsets {
                top: read("padding-top"),
                bottom: read("padding-bottom"),
                left: read("padding-left"),
                right: read("padding-right"),
            };
            let _ = element.remove();
            return Some(insets);
        }
        #[cfg(not(wasm_browser))]
        {
            None
        }
    }

    /// Opens an `http`/`https` URL in a new tab.
    ///
    /// Only those two schemes are accepted: `javascript:`/`data:` in `window.open` would execute
    /// content, and a relative path is not something a host handler can be given. The validation
    /// lives here, in the platform layer, so every caller gets the same rule.
    fn open_external(&self, target: &str) -> Result<(), crate::platform::OpenError> {
        let is_web = target.starts_with("http://") || target.starts_with("https://");
        if target.is_empty() || !is_web {
            return Err(crate::platform::OpenError::InvalidTarget);
        }
        #[cfg(wasm_browser)]
        {
            let window = web_sys::window().ok_or(crate::platform::OpenError::Unsupported)?;
            window
                .open_with_url_and_target(target, "_blank")
                .map(|_| ())
                .map_err(|_| crate::platform::OpenError::NoHandler)
        }
        #[cfg(not(wasm_browser))]
        {
            Err(crate::platform::OpenError::Unsupported)
        }
    }

    /// Whether `window.open` exists in this build.
    fn has_external_handler(&self) -> bool {
        cfg!(wasm_browser)
    }

    /// Sets the canvas's CSS `cursor` (BLUE28 B28.09).
    fn set_cursor(&self, _window: u64, icon: crate::platform::CursorIcon) -> bool {
        #[cfg(wasm_browser)]
        {
            use crate::platform::CursorIcon;
            use wasm_bindgen::JsCast;
            let Some(canvas) = web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.get_element_by_id(&self.canvas_id))
                .and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            else {
                return false;
            };
            let css = match icon {
                CursorIcon::Default => "default",
                CursorIcon::Pointer => "pointer",
                CursorIcon::Text => "text",
                CursorIcon::Crosshair => "crosshair",
                CursorIcon::Move => "move",
                CursorIcon::NotAllowed => "not-allowed",
                CursorIcon::ResizeHorizontal => "ew-resize",
                CursorIcon::ResizeVertical => "ns-resize",
                CursorIcon::ResizeNwSe => "nwse-resize",
                CursorIcon::ResizeNeSw => "nesw-resize",
                CursorIcon::Grab => "grab",
                CursorIcon::Grabbing => "grabbing",
                CursorIcon::Wait => "wait",
                CursorIcon::Progress => "progress",
                CursorIcon::Help => "help",
                CursorIcon::ZoomIn => "zoom-in",
                CursorIcon::ZoomOut => "zoom-out",
            };
            let _ = canvas.style().set_property("cursor", css);
            return true;
        }
        #[cfg(not(wasm_browser))]
        {
            let _ = icon;
            false
        }
    }

    /// Shows or hides the canvas pointer.
    fn set_cursor_visible(&self, _window: u64, visible: bool) -> bool {
        #[cfg(wasm_browser)]
        {
            use wasm_bindgen::JsCast;
            let Some(canvas) = web_sys::window()
                .and_then(|window| window.document())
                .and_then(|document| document.get_element_by_id(&self.canvas_id))
                .and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            else {
                return false;
            };
            let value = if visible { "default" } else { "none" };
            let _ = canvas.style().set_property("cursor", value);
            return true;
        }
        #[cfg(not(wasm_browser))]
        {
            let _ = visible;
            false
        }
    }

    /// The browser sandbox exposes no host memory figure to a synchronous query.
    fn total_memory_mb(&self) -> Option<u64> {
        None
    }

    /// Browsers do not report AC/battery state to web content.
    fn is_on_battery(&self) -> bool {
        false
    }

    /// `performance.memory` is a non-standard Chrome extension and the numbers it
    /// reports are not this process's RSS; the honest answer is `None`.
    fn process_memory_utilization(&self) -> Option<f32> {
        None
    }

    /// There is no printable document in the web sandbox.
    fn spawn_print_job(&self, _job_file: &std::path::Path) -> Result<(), String> {
        Err(format!(
            "printing is not available in a browser (job file '{}' was not printed): the \
             sandbox exposes no print spooler; the host page must call `window.print()`",
            _job_file.display()
        ))
    }

    fn has_print_support(&self) -> bool {
        false
    }

    fn init(&self) {
        self.runtime.initialized.store(true, Ordering::SeqCst);
    }

    /// Host-side busy loop.
    ///
    /// On a real `wasm32` target the browser owns the event loop, so this is a
    /// no-op; on a non-wasm host (unit tests) it pumps a bounded sleep loop so
    /// `run`/`quit` pairing can be exercised without a browser.
    fn run(&self) {
        #[cfg(not(alloc_frugal))]
        let Some(_session) = crate::platform::main_thread::begin_session(&self.runtime.running) else {
            log::error!("[wasm] run: loop is already running");
            return;
        };
        #[cfg(alloc_frugal)]
        self.runtime.running.store(true, Ordering::SeqCst);
        #[cfg(target_arch = "wasm32")]
        {
            // The browser owns the event loop: install a `requestAnimationFrame` chain instead
            // of blocking. `run` returns immediately; the page keeps calling the callback.
            #[cfg(all(wasm_browser, not(alloc_frugal)))]
            if start_raf_loop(std::sync::Arc::clone(&self.runtime.running), _session.token()) {
                _session.detach();
            }
            #[cfg(all(wasm_browser, alloc_frugal))]
            if !start_raf_loop(std::sync::Arc::clone(&self.runtime.running)) {
                self.runtime.running.store(false, Ordering::SeqCst);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // The loop has no native message pump of its own — a browser host drives the
            // events — so this is where the library's trigger queue is drained and its
            // animation bus is advanced. Draining alone left a `Resized` event reaching its
            // window layout but every animation unreachable, because nothing ran the
            // per-frame step (BLUE24 §0A.1 measurement 1). See `crate::drive_frame`.
            while self.runtime.running.load(Ordering::SeqCst) {
                #[cfg(not(alloc_frugal))]
                if !_session.is_current() {
                    break;
                }
                let outcome = crate::drive_frame(FRAME_INTERVAL_MS as u32);
                crate::platform::frame_wait::pause_between_frames(outcome.wants_fast_cadence());
            }
        }
    }

    fn quit(&self) -> bool {
        // The loop this backend runs reads `self.runtime.running` every tick, so a stop
        // request from any thread lands and is honoured; `true` reports that fact rather
        // than merely that the call was made.
        #[cfg(wasm_browser)]
        let callback = raf_callback_for(&self.runtime.running);
        #[cfg(not(alloc_frugal))]
        let stopped = crate::platform::main_thread::end_session(&self.runtime.running);
        #[cfg(all(not(alloc_frugal), not(wasm_browser)))]
        let _ = stopped;
        #[cfg(alloc_frugal)]
        self.runtime.running.store(false, Ordering::SeqCst);
        #[cfg(all(wasm_browser, not(alloc_frugal)))]
        if stopped {
            if let Some(callback) = callback {
                retire_raf_loop(&callback);
            }
        }
        #[cfg(all(wasm_browser, alloc_frugal))]
        if let Some(callback) = callback {
            retire_raf_loop(&callback);
        }
        // The loop may be parked in `pause_between_frames`; wake it so the stop is immediate.
        crate::platform::frame_wait::wake();
        true
    }

    /// Release the state record for `widget_id`.
    ///
    /// The WASM backend is purely a state model: there is no native object to
    /// destroy and no side table keyed by widget id, so dropping the record is the
    /// whole teardown. `BackendState::destroy_widget` is the authority on whether
    /// the widget existed.
    /// Pops the next typed widget-trigger event from this backend's queue.
    ///
    /// # Why this backend must delegate
    ///
    /// [`PlatformCapabilities::typed_widget_trigger`] claims this backend produces and delivers
    /// typed triggers, and it holds a `BackendState<u64>` — the shared queue — exactly like
    /// `harmony`, `android`, `ios`, `wayland`, `windows` and `mobile`, all of which write these two
    /// lines. This backend did not, so both answered the trait defaults (`None` / `false`) while the
    /// flag said `true`.
    ///
    /// The gap is reachable: `NativeControlBackend` forwards both methods to `get_platform()`, so
    /// an injected trigger was accepted and then dropped on the floor — the "reported success for
    /// something that did not happen" shape the default is documented to avoid claiming.
    fn poll_widget_trigger_event(&self) -> Option<crate::platform::WidgetTriggerEvent> {
        self.state.pop_widget_trigger_event()
    }

    /// Pushes a typed widget-trigger event, refusing ids this backend never made.
    fn inject_widget_trigger_event(
        &self,
        widget_id: u64,
        kind: crate::platform::WidgetTriggerKind,
    ) -> bool {
        self.state.inject_widget_trigger_event(widget_id, kind)
    }

    /// Pops the next pending trigger as a bare id, over the same queue as the typed view.
    fn poll_widget_triggered(&self) -> Option<u64> {
        self.poll_widget_trigger_event().map(|event| event.widget_id)
    }

    fn destroy_widget(&self, widget_id: u64) -> bool {
        self.state.destroy_widget(widget_id)
    }

    /// Sizes the host `<canvas>` the backend paints into.
    ///
    /// The canvas is not a widget: it is the drawing surface identified by the id
    /// this platform was constructed with. A missing element or a non-canvas
    /// element with that id is reported as an error rather than ignored.
    /// The Web backend owns one canvas, so one window.
    fn supports_multiple_windows(&self) -> bool {
        false
    }

    fn create_window(&self, title: &str, x: i32, y: i32, width: u32, height: u32) -> u64 {
        if self.state.count_kind(WasmHandleKind::Window) > 0 {
            log::warn!(
                "[wasm] create_window: this backend owns one canvas; the second request returns 0
                 (BLUE28 B28.43)"
            );
            return 0;
        }
        let id = self.insert_widget(WasmHandleKind::Window, title, x, y, width, height);
        #[cfg(wasm_browser)]
        {
            use wasm_bindgen::JsCast;
            let window = web_sys::window().expect(
                "a canvas-backed WASM widget needs a browser global `window`, so this \
                     must run on the main thread of a browser document",
            );
            let document = window.document().expect("a canvas-backed WASM widget needs `window.document`; the global window must expose a document (it is not a worker scope)");
            match document.get_element_by_id(&self.canvas_id) {
                Some(canvas) => match canvas.dyn_into::<web_sys::HtmlCanvasElement>() {
                    Ok(html_canvas) => {
                        html_canvas.set_width(width);
                        html_canvas.set_height(height);
                        // `mini`/`embedded` have no widget runtime to forward to; see
                        // `install_canvas_input`.
                        #[cfg(not(alloc_frugal))]
                        install_canvas_input(&html_canvas, id);
                    }
                    Err(_) => log::error!(
                        "[wasm] create_window: element '{}' is not a canvas",
                        self.canvas_id
                    ),
                },
                None => {
                    log::error!("[wasm] create_window: no element with id '{}'", self.canvas_id)
                }
            }
        }
        let _ = (x, y);
        id
    }

    /// Whether this backend can host library-painted widgets.
    ///
    /// # Why this is `true` now, and was `false` before
    ///
    /// It was `false` because no surface method was implemented: the flag told a host "yes",
    /// the host built a widget tree, and the first mount came back
    /// `SurfaceMountError::RejectedByBackend` — the one thing `supports_surfaces` exists to let
    /// a host avoid. The doc on this method then said the flag would turn `true` "in the same
    /// commit as the implementation", and this is that commit.
    ///
    /// # What changed in the implementation
    ///
    /// The backend now implements the surface table over its own [`BackendState`] —
    /// `mount_surface`, `resize_surface`, `unmount_surface`, `invalidate_surface` and
    /// `take_pending_repaint` — which is the same record-plus-queue shape `harmony`, `android`,
    /// `ios` and `macos_objc2` use. That is exactly what this backend was missing: it already
    /// had a canvas to present into (`canvas_id`, the 2D context), and the trait's surface
    /// table is the per-widget half that tells the host *what* to draw.
    ///
    /// The distinction the old doc drew — "painting into its own canvas is the presentation
    /// path, while `supports_surfaces` asks about the per-widget surface table" — was correct,
    /// and it is precisely why the fix is to add the table rather than to re-argue the flag.
    ///
    /// # What a host does with it
    ///
    /// Mount each widget, then each frame call `rw_take_pending_repaint` to learn which went
    /// stale and `rw_render_surface_frame` to get its RGBA, blitting into the canvas. The
    /// browser's own `ResizeObserver` (see [`Self::observe_canvas_resize`]) keeps the size and
    /// the layout honest.
    fn supports_surfaces(&self) -> bool {
        true
    }

    /// Installs the canvas `ResizeObserver` for `window_id`.
    ///
    /// Delegates to [`WasmPlatform::observe_canvas_resize`], which is where the DOM work and
    /// its honest `false` answers (no canvas, no `ResizeObserver`, non-wasm host) live. The
    /// trait method exists so a host can reach the observation without naming this concrete
    /// backend — the desktop backends answer `false` because their OS already delivers the
    /// resize callback.
    fn observe_canvas_resize(&self, window_id: crate::core::ObjectId) -> bool {
        WasmPlatform::observe_canvas_resize(self, window_id)
    }

    /// Mounts a widget onto a surface this host will present.
    ///
    /// See [`Self::supports_surfaces`] for what changed and why the canvas alone was not
    /// enough. `false` for an id this backend did not create, so a host is told rather than
    /// recorded into a table nothing can render.
    fn mount_surface(&self, _parent: u64, id: u64, rect: crate::core::Rect) -> bool {
        self.state.mount_surface_record(id, rect)
    }

    /// Updates the rect of a mounted surface. `false` when `id` is not mounted.
    fn resize_surface(&self, id: u64, rect: crate::core::Rect) -> bool {
        self.state.resize_surface_record(id, rect)
    }

    /// Releases a mounted surface.
    fn unmount_surface(&self, id: u64) -> bool {
        self.state.unmount_surface_record(id)
    }

    /// Queues a repaint for the host to pick up. `false` when `id` is unknown.
    ///
    /// A **window** id is accepted as well as a mounted surface's, because the library repaints
    /// a window to reveal the ordinary children it draws into that window's frame — see
    /// [`Platform::invalidate_surface`]. Answering only for mounted surfaces made those requests
    /// silent no-ops on every record-backed backend.
    fn invalidate_surface(&self, id: u64) -> bool {
        self.state.record_repaint_request(id)
    }

    /// Pops the next widget awaiting a repaint, for the host page to render.
    ///
    /// This is the drain half of [`Self::invalidate_surface`]: the page learns which surface
    /// went stale and pulls its frame. Without it the queue would grow without bound and the
    /// canvas would never be told what to draw.
    fn take_pending_repaint(&self) -> Option<crate::core::ObjectId> {
        self.state.take_pending_repaint()
    }

    // ─── Widget mutation ───────────────────────────────────────────────────────

    fn set_clipboard_text(&self, text: &str) -> bool {
        #[cfg(wasm_browser)]
        {
            // `window()` returns `Option<Window>`; `navigator()` returns
            // `Navigator` directly, so use `map` (not `and_then`).
            if let Some(navigator) = web_sys::window().map(|w| w.navigator()) {
                // `clipboard()` returns `Clipboard` directly in this web-sys version.
                let clipboard = navigator.clipboard();
                // Update the synchronous mirror **now**, so a `get_clipboard_text()` immediately
                // after this call returns what was just written: the system write is asynchronous, but
                // the mirror is the memory the synchronous readback reads, and leaving it stale made a
                // successful write read back as the previous text (the defect the old body had, where
                // the promise was dropped and the mirror untouched).
                self.state.set_clipboard_text(text);
                let promise = clipboard.write_text(text);
                // The write can still be **rejected** (no permission, lost user activation). We cannot
                // block for the result here, so attach a rejection handler that reports it rather than
                // dropping the promise silently: a permission refusal then appears in the console
                // instead of being indistinguishable from success. The returned `true` means "the write
                // was initiated and mirrored", which is the strongest synchronous claim available —
                // and it is stated as such rather than pretending the system write already succeeded.
                wasm_bindgen_futures::spawn_local(async move {
                    if let Err(err) = wasm_bindgen_futures::JsFuture::from(promise).await {
                        log::warn!(
                            "[wasm] clipboard.writeText was rejected ({err:?}); the synchronous \
                             mirror already holds the text, but the system clipboard was not updated"
                        );
                    }
                });
                return true;
            }
        }
        // Fallback to in-memory clipboard when native API is unavailable.
        self.state.set_clipboard_text(text)
    }

    fn get_clipboard_text(&self) -> String {
        #[cfg(wasm_browser)]
        {
            // A **synchronous** read cannot await `clipboard.read_text()`'s promise, so this answers
            // from the mirror `set_clipboard_text` maintains. That mirror is updated at write time
            // (see `set_clipboard_text`), so a read after a successful local write returns the written
            // text rather than a stale value. A read of content written by *another* app is not
            // possible synchronously in a browser; the mirror is the honest boundary of what this API
            // can answer here.
        }
        self.state.clipboard_text()
    }

    /// The window's current client size, as last reported by the host page.
    ///
    /// Falls back to the size the window was created with, so a window that has never
    /// been resized answers with the size it was built for rather than claiming not to
    /// exist. `None` for an id this backend does not know.
    fn window_client_size(&self, window_id: u64) -> Option<(u32, u32)> {
        // The control backend owns the window, so it is the only store that knows a size
        // a resize reported. The platform's own record is the fallback for "never
        // resized", which a browser page that opened at a fixed canvas size will be.
        crate::window_client_size(window_id).or_else(|| self.state.window_size(window_id))
    }

    /// Reports that the drawing surface is now `width` x `height` CSS pixels.
    ///
    /// # Who calls this
    ///
    /// Two producers, both real:
    ///
    /// * [`WasmPlatform::observe_canvas_resize`], which attaches a `ResizeObserver` to the
    ///   canvas and reports every content-box change;
    /// * a host that already tracks its own layout and would rather report the size
    ///   itself than have the library observe the element.
    ///
    /// Returns `false` when the id addresses nothing **and** the crate queue refuses it, so a
    /// host that reports a resize for a window it already dropped is told rather than silently
    /// ignored.
    ///
    /// # Why this resolves two id spaces
    ///
    /// The other backends forward, because their `create_window` delegates to the control
    /// backend, which then owns the window and its size record. **This** backend creates its
    /// window in its own `BackendState` (see `create_window` above: it sizes the host canvas
    /// directly), so the control backend has never heard of the *host* id. A host normally
    /// holds the **widget** id instead, because that is what `rw_create_window` returns. Both
    /// arrive here, so [`resize_ids`] translates at this boundary.
    ///
    /// The size is recorded against this backend's own record — where the window actually
    /// lives — and the trigger is queued against the widget id, which is the id space the
    /// control backend's queue, `window_client_size` and the layout pass all use.
    ///
    /// A refusal from the crate queue is **not** dismissed as harmless: if no widget owns the
    /// id, no layout can follow the resize, and the `false` return says exactly that. The
    /// previous body claimed "the control backend queues its own event in that case", which was
    /// the opposite of what happened (the queue rejected the untranslated id and nothing was
    /// queued at all).
    fn queue_resize_trigger(&self, window_id: u64, width: u32, height: u32) -> bool {
        let (widget_id, host_id) = super::types::resize_ids(window_id);
        let Some((x, y, _, _)) = self.state.widget_geometry(host_id) else {
            // Not a window this backend created. Forwarding is still the right move: the id may
            // belong to a control-backend window, and there the queue is the authority.
            return crate::queue_resize_trigger(widget_id, width, height);
        };
        // Resize the record rather than adding a second size store: `window_size` reads
        // the record, so one write keeps the two views of "how big is this window"
        // (geometry and client size) from disagreeing.
        self.state.set_geometry(host_id, x, y, width, height);
        crate::queue_resize_trigger(widget_id, width, height)
    }
}

// ─── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn make_platform() -> WasmPlatform {
        WasmPlatform::with_canvas("test-canvas")
    }

    #[test]
    fn backend_name_and_family() {
        let p = make_platform();
        assert_eq!(p.backend_name(), "wasm-state-backend");
        assert_eq!(p.family(), PlatformFamily::Embedded);
    }

    /// The browser sandbox must not advertise a single host capability.
    ///
    /// `family()` used to answer `Desktop`, which made the trait default claim DPI
    /// scaling, IME, accessibility and a native menu on a web page. This pins the
    /// published `README.md` row rather than the family default, so the two cannot
    /// drift apart again.
    #[test]
    fn host_capabilities_are_all_false() {
        let caps = make_platform().capabilities();
        assert!(!caps.dpi_scaling, "a browser page cannot query host DPI");
        assert!(!caps.ime, "the sandbox exposes no OS input-method bridge");
        assert!(!caps.accessibility, "the sandbox exposes no OS accessibility tree");
        assert!(!caps.native_menu, "a web page has no native menu bar");
        assert!(
            caps.typed_widget_trigger,
            "typed triggers are produced by the library, not granted by the host"
        );
    }

    /// A freshly created window is a plain state record, and the same handle is
    /// findable through the property API — the observable contract, rather than the
    /// internal handle-kind accessor this test used to reach for. That accessor is
    /// gone: it only existed so the deleted per-kind control creators could be
    /// asserted against, and a helper with no production caller is dead code.
    #[test]
    fn create_window_records_state_only() {
        let p = make_platform();
        let win = p.create_window("test", 0, 0, 800, 600);
        assert!(win > 0);
        p.set_widget_text(win, "probe");
        assert_eq!(p.get_widget_text(win), "probe");
    }

    /// The WASM backend advertises the per-widget surface capability, and the
    /// implementation behind it is real.
    ///
    /// # Why this assertion flipped
    ///
    /// It previously asserted `false`, on the reasoning that painting into the host canvas is
    /// this backend's own presentation path while [`Platform::supports_surfaces`] asks about
    /// the *per-widget surface table*. That reasoning was right, and it named the fix rather
    /// than a reason not to make it: the backend now **has** the table
    /// (`mount_surface`/`resize_surface`/`unmount_surface`/`invalidate_surface`/
    /// `take_pending_repaint` over its `BackendState`), so the flag and the methods agree.
    ///
    /// Asserting both halves together is the point: `true` alone would also be produced by a
    /// backend that merely claims the capability, so the mount, the repaint queue and the
    /// unmount are exercised too. This is the property the old test was protecting — that a
    /// capability flag is a promise — kept while the promise became keepable.
    #[test]
    fn the_surface_capability_is_advertised_and_backed_by_a_real_implementation() {
        let p = make_platform();
        assert!(
            p.supports_surfaces(),
            "the surface table is implemented, so the flag may promise one"
        );

        let window = p.create_window("wasm", 0, 0, 320, 240);
        let rect = crate::core::Rect::new(0, 0, 40, 20);
        assert!(p.mount_surface(window, window, rect), "a known id mounts");
        assert_eq!(p.state.surface_rect(window), Some(rect));

        // Invalidating queues exactly one repaint, which the host page then drains.
        assert!(p.invalidate_surface(window));
        assert!(p.invalidate_surface(window), "a second invalidate still reports the mount");
        assert_eq!(p.state.pending_repaint_count(), 1, "repaints are coalesced");
        assert_eq!(p.take_pending_repaint(), Some(window));

        // A window id is accepted for the same reason a mounted surface is: the library
        // repaints a window to reveal the ordinary children drawn into its frame.
        //
        // BLUE28 B28.43: this backend owns one canvas, so a second `create_window` must
        // report 0 rather than hand back a handle that would paint into the same canvas.
        assert_eq!(p.create_window("other", 0, 0, 10, 10), 0);
        assert!(!p.supports_multiple_windows());
        // # Why there is no child id to repaint
        //
        // This block used to create one with `create_button` and assert it was repaintable. Since
        // BLUE15 Phase B-1 every backend answers `0` for control creation — the library paints its
        // own controls — so a child is not an id the backend knows, and that assertion had become a
        // test of a contract that no longer exists. The property it protected is kept by the window
        // assertion above: the library repaints the **window** to reveal the children drawn into
        // its frame, which is what [`Platform::invalidate_surface`] documents.

        // A widget this backend never made is refused rather than recorded.
        assert!(!p.mount_surface(window, 9_999, rect));
        assert!(!p.invalidate_surface(9_999));

        assert!(p.unmount_surface(window));
        assert_eq!(p.state.surface_rect(window), None);
        assert!(!p.unmount_surface(window), "unmounting twice reports no-op");
    }

    /// Teardown must report whether the widget existed, and a second call must not
    /// claim success for an id that is already gone.
    #[test]
    fn destroy_widget_reports_existence() {
        let p = make_platform();
        let win = p.create_window("test", 0, 0, 800, 600);
        assert!(p.destroy_widget(win));
        assert!(!p.destroy_widget(win));
        assert!(!p.destroy_widget(4242));
    }

    #[test]
    fn run_reloads_runtime_flags_and_quit_stops_them() {
        let p = make_platform();
        assert!(!p.runtime.initialized.load(Ordering::SeqCst));
        p.init();
        assert!(p.runtime.initialized.load(Ordering::SeqCst));
        // `quit` before `run` leaves the loop flag clear, so a host that only
        // wants to tear down does not accidentally start the loop.
        p.quit();
        assert!(!p.runtime.running.load(Ordering::SeqCst));
    }

    #[test]
    fn print_is_reported_as_unavailable() {
        let p = make_platform();
        assert!(!p.has_print_support());
        assert!(p.spawn_print_job(std::path::Path::new("/tmp/x.txt")).is_err());
    }

    /// A window that has never been resized reports the size it was created with.
    ///
    /// The page can defer attaching the canvas observer, so this is the state every
    /// backend sits in until the first resize arrives: claiming `None` would make a
    /// host treat its own window as unknown.
    #[test]
    fn an_unresized_window_reports_its_created_size() {
        let p = make_platform();
        let win = p.create_window("test", 0, 0, 1024, 768);
        assert_eq!(p.window_client_size(win), Some((1024, 768)));
    }

    /// A resize reported through the backend must be readable back afterwards.
    ///
    /// The window here was created by the **backend**, so no widget owns it. The size is still
    /// recorded (the readback must answer), but the trigger queue refuses an id no widget
    /// backs — `false` is the honest answer, and the previous body's unconditional `true` was
    /// exactly the "reported success for something that did not happen" shape this backend has
    /// already been corrected for elsewhere.
    #[test]
    fn a_reported_resize_is_recorded_even_without_an_owning_widget() {
        let p = make_platform();
        let win = p.create_window("test", 0, 0, 800, 600);
        assert!(
            !p.queue_resize_trigger(win, 1200, 900),
            "a backend-created window has no widget, so no layout trigger can be queued"
        );
        assert_eq!(
            p.window_client_size(win),
            Some((1200, 900)),
            "the reported size must be what the backend answers with"
        );
    }

    /// A resize for an id this backend does not know must be refused.
    #[test]
    fn a_resize_for_an_unknown_window_is_refused() {
        let p = make_platform();
        assert!(!p.queue_resize_trigger(0x0BAD_1DEA, 100, 100));
        assert_eq!(p.window_client_size(0x0BAD_1DEA), None);
    }

    /// On a non-wasm host there is no DOM, so observing is reported as unavailable.
    ///
    /// The honest `false` matters: a host that read `true` here would attach nothing and
    /// then never receive a resize, with no way to tell that from an idle window.
    #[cfg(not(wasm_browser))]
    #[test]
    fn observing_a_canvas_is_unavailable_without_a_dom() {
        let p = make_platform();
        let win = p.create_window("test", 0, 0, 800, 600);
        assert!(
            !p.observe_canvas_resize(win),
            "a host with no DOM must be told observation is unavailable"
        );
    }
}
