// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Native surface for **self-drawn** widgets on Windows.
//!
//! Registers a dedicated child window class (`RustWidgetsCanvasClass`) whose
//! window procedure paints the mounted widget and forwards input to it. A
//! distinct class is used rather than extending `RustWidgetsWindowClass`, so the
//! canvas message path stays independent of menu/control command routing.
//!
//! See `docs/plans/custom_widget_mounting.md`.
//!
//! # Feature gate
//!
//! This module renders through `crate::widget::runtime`, which `mini`/`embedded`
//! do not compile (see `src/widget/mod.rs`). The gate is applied here as well as
//! on the `target_os` so those profiles build without a widget registry, and
//! `supports_surfaces()` reports `false` instead of promising a surface that
//! cannot be painted.

#![cfg(all(target_os = "windows", widgets_unstripped))]

use crate::core::{MutexExt, ObjectId, Point, Rect};
use crate::event::Event;
use crate::platform::types::MousePhase;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use winapi::shared::minwindef::{DWORD, LPARAM, LRESULT, UINT, WPARAM};
use winapi::shared::windef::{HDC, HWND, RECT};
use winapi::um::imm::{ImmGetContext, ImmReleaseContext, HIMC};
use winapi::um::wingdi::{
    StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use winapi::um::winuser::{
    BeginPaint, CreateWindowExW, DefWindowProcW, EndPaint, GetClientRect, GetParent,
    InvalidateRect, LoadCursorW, RegisterClassW, SetFocus, SetWindowPos, TrackMouseEvent,
    UpdateWindow, CS_HREDRAW, CS_OWNDC, CS_VREDRAW, IDC_ARROW, PAINTSTRUCT, SWP_NOACTIVATE,
    SWP_NOZORDER, TME_LEAVE, TRACKMOUSEEVENT, WM_CHAR, WM_CLOSE, WM_ERASEBKGND, WM_KEYDOWN,
    WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL,
    WM_MOUSELEAVE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETFOCUS, WM_SIZE, WM_TOUCH, WM_UNICHAR, WNDCLASSW, WS_CHILD, WS_TABSTOP,
    WS_VISIBLE,
};
#[cfg(widgets_unstripped)]
use winapi::um::winuser::{WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION};
// Touch-only Win32 entry points. Grouped under one gate so a build without the
// `touch` capability does not import symbols it never calls (which would be an
// unused-import warning) and does not need `WM_TOUCH` handling at all.
#[cfg(feature = "touch")]
use winapi::um::winuser::{
    CloseTouchInputHandle, GetTouchInputInfo, RegisterTouchWindow, TOUCHEVENTF_DOWN,
    TOUCHEVENTF_MOVE, TOUCHEVENTF_UP, TOUCHINPUT, TWF_WANTPALM,
};

/// Child-window class name used for every self-drawn canvas.
const CANVAS_CLASS: &str = "RustWidgetsCanvasClass";

/// The mounted canvases, indexed in both directions: `HWND` → widget id, and widget id → `HWND`.
///
/// # Why two maps and one lock
///
/// Two questions are asked of this table on hot paths, from opposite ends:
///
/// - a window message arrives with an `HWND` and needs its widget id (`canvas_wnd_proc`,
///   `forward_mouse`, `paint_canvas`);
/// - an API call arrives with a widget id and needs its window (`resize_surface`,
///   `unmount_surface`, `invalidate_surface`, `invalidate_surface_rect`), and the last three are
///   on the per-frame damage path.
///
/// The first direction is the natural map key. The second used to scan the whole table by value
/// (`map.iter().find(|(_, widget)| **widget == id)`), which made every invalidation O(n) in the
/// number of mounted canvases and, worse, held the lock for the scan. Both directions are
/// therefore kept, under one mutex and written by exactly the two functions that create and
/// destroy a canvas ([`mount_canvas`], [`unmount_canvas`]), so the two halves can never disagree
/// about whether a widget has a surface.
///
/// # Lock policy
///
/// The writers go through [`MutexExt::lock_guard`], which recovers from a poisoned lock instead of
/// panicking. That is not a stylistic choice: these maps are read and written from
/// `canvas_wnd_proc`, and a panic raised inside an `extern "system"` callback cannot unwind across
/// the FFI boundary — Rust aborts the process. A poisoned map (some other thread panicked while
/// holding it) therefore used to turn a recoverable bookkeeping fault into a hard crash of the
/// whole application. The sibling module `windows::types` already answers a poisoned handle map by
/// logging and returning `None`; this module now follows the same policy, so the backend has one
/// answer to the question rather than two.
///
/// Only ids and handles are stored: geometry lives in `widget::runtime` (the widget owns it) and
/// the `HWND` itself is also kept on the window as `GWLP_USERDATA`, so a message handler can
/// recover the id without a map lookup if needed.
#[derive(Default)]
struct CanvasRegistry {
    /// `HWND` → widget id: what a window message needs.
    by_hwnd: HashMap<usize, ObjectId>,
    /// Widget id → `HWND`: what the invalidation/resize surface methods need.
    by_widget: HashMap<ObjectId, usize>,
}

impl CanvasRegistry {
    /// Records `hwnd` as the canvas of `id`, keeping the reverse index in step.
    ///
    /// A handle that was already recorded is overwritten rather than left pointing at two widgets;
    /// its previous widget keeps its reverse entry only if that entry still names this handle.
    fn insert(&mut self, hwnd: usize, id: ObjectId) {
        if let Some(previous) = self.by_hwnd.insert(hwnd, id) {
            if self.by_widget.get(&previous) == Some(&hwnd) {
                self.by_widget.remove(&previous);
            }
        }
        self.by_widget.insert(id, hwnd);
    }

    /// Forgets `hwnd`, answering whether it was recorded.
    ///
    /// The reverse entry is removed only when it still names this handle: a widget that was
    /// re-mounted onto another handle must keep resolving to the live one, not be erased by the
    /// removal of a stale canvas.
    fn remove(&mut self, hwnd: usize) -> bool {
        let Some(id) = self.by_hwnd.remove(&hwnd) else {
            return false;
        };
        if self.by_widget.get(&id) == Some(&hwnd) {
            self.by_widget.remove(&id);
        }
        true
    }

    /// The widget id a canvas paints, or `None` when the handle is not a mounted canvas.
    fn widget_of(&self, hwnd: usize) -> Option<ObjectId> {
        self.by_hwnd.get(&hwnd).copied()
    }

    /// The canvas window of a mounted widget, or `None` when the id has no surface.
    fn hwnd_of(&self, id: ObjectId) -> Option<usize> {
        self.by_widget.get(&id).copied()
    }
}

/// The process-wide canvas registry; see [`CanvasRegistry`] for the two directions.
fn canvases() -> &'static Mutex<CanvasRegistry> {
    static CANVASES: OnceLock<Mutex<CanvasRegistry>> = OnceLock::new();
    CANVASES.get_or_init(|| Mutex::new(CanvasRegistry::default()))
}

/// Returns the canvas's origin in its parent's client area.
///
/// # Why this is asked of Win32 rather than remembered
///
/// The origin used to be recorded at mount time and updated only by [`resize_canvas`].
/// That is correct for the two paths this module controls, and wrong for every other one: a
/// host that moves the child `HWND` through Win32 directly (`SetWindowPos` on a handle it
/// obtained from `get_native_handle`, a parent layout that repositions its children, a
/// platform that re-places child windows on a DPI change) moves the canvas without telling
/// this module, and the recorded origin goes stale.
///
/// Because widget geometry is **absolute**, a stale origin does not merely shift a
/// highlight — it delivers the press to whichever control happens to occupy the stale
/// point. Measured shape of the failure: with the canvas moved from `(0,0)` to `(200,0)` by
/// an out-of-band path, a control at absolute `x = 220` is reported at `x = 20`, so the press
/// runs a *different* control's `on_click`.
///
/// Asking Win32 removes the possibility: `MapWindowPoints` converts the canvas's own
/// client-area origin into the parent's coordinates, and it is correct after every move
/// however it happened. The macOS canvas already reads its origin live for this exact
/// reason (`macos/canvas.rs::view_origin` — "read live rather than cached because AppKit is
/// free to move the view ... without telling this module"); this is the Windows spelling of
/// the same rule.
///
/// `None` when Win32 cannot answer, which makes the callers drop the input rather than
/// dispatch it at a guessed position — a dropped click is recoverable, a misrouted one runs
/// the wrong handler.
fn canvas_origin(hwnd: HWND) -> Option<(i32, i32)> {
    use winapi::shared::windef::POINT;
    use winapi::um::errhandlingapi::{GetLastError, SetLastError};
    use winapi::um::winuser::{GetParent, MapWindowPoints};
    // SAFETY: `hwnd` is a live child window this module created; `MapWindowPoints` only reads
    // the point we pass and writes the converted value back into the same place.
    unsafe {
        let parent = GetParent(hwnd);
        if parent.is_null() {
            // A canvas always has a parent. Reporting that here beats dispatching input at
            // an origin this function cannot vouch for.
            log::error!("[windows] canvas_origin: hwnd {hwnd:?} has no parent window");
            return None;
        }
        // The canvas's own client origin, in parent-client coordinates.
        let mut origin = POINT { x: 0, y: 0 };
        // `MapWindowPoints` returns the pixel offset in the low/high words of its return
        // value, and `0` on failure. A canvas sitting exactly at its parent's client origin
        // is therefore a **legitimate** zero: the point did not move. The documented way to
        // tell that zero apart from a real failure is to clear the thread's last error
        // before the call and inspect it after (see the MapWindowPoints reference).
        SetLastError(0);
        let result = MapWindowPoints(hwnd, parent, &mut origin, 1);
        if map_failed(result, GetLastError()) {
            log::error!("[windows] canvas_origin: MapWindowPoints failed for hwnd {hwnd:?}");
            return None;
        }
        Some((origin.x, origin.y))
    }
}

/// Interprets `MapWindowPoints`'s return value.
///
/// A zero return is *not* enough to call failure: a zero horizontal and vertical
/// displacement (the canvas is at its parent's client origin) is reported the same way a
/// declined call is. Only "zero **and** a non-zero last error" is a failure.
fn map_failed(result: i32, last_error: u32) -> bool {
    result == 0 && last_error != 0
}

/// Encodes a Rust string as a NUL-terminated UTF-16 buffer for Win32 APIs.
///
/// Delegates to [`WindowsPlatform::to_wide`] rather than keeping a second
/// implementation: this file previously had its own `encode_utf16` copy, so the
/// same contract existed twice and could drift (the shared one uses
/// `OsStrExt::encode_wide`).
fn to_wide(value: &str) -> Vec<u16> {
    crate::platform::windows::types::WindowsPlatform::to_wide(value)
}

extern "system" {
    /// Returns the module handle of the calling process when passed null.
    fn GetModuleHandleW(lp_module_name: *const u16) -> *mut std::ffi::c_void;
}

/// Registers `RustWidgetsCanvasClass`. Safe to call repeatedly.
pub(crate) fn ensure_canvas_class_registered() {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    REGISTERED.get_or_init(|| {
        // SAFETY: RegisterClassW runs on the UI thread with a fully initialised
        // WNDCLASSW whose pointers outlive the call.
        unsafe {
            let class_name = to_wide(CANVAS_CLASS);
            let hinstance = GetModuleHandleW(std::ptr::null());
            let mut wnd_class: WNDCLASSW = std::mem::zeroed();
            // CS_OWNDC: the canvas owns its device context, so painting does not
            // contend with sibling controls for a shared DC.
            wnd_class.style = CS_HREDRAW | CS_VREDRAW | CS_OWNDC;
            wnd_class.lpfnWndProc = Some(canvas_wnd_proc);
            wnd_class.hInstance = hinstance as _;
            wnd_class.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
            wnd_class.lpszClassName = class_name.as_ptr();
            if RegisterClassW(&wnd_class) == 0 {
                log::error!("[windows] RegisterClassW failed for {CANVAS_CLASS}");
            }
        }
    });
}

/// Window procedure for canvas child windows.
unsafe extern "system" fn canvas_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint_canvas(hwnd);
            0
        }
        // Painting covers the whole client area, so let it erase too. Returning
        // non-zero skips the background fill and avoids a one-frame white flash.
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            // A canvas can be resized without this module's help — a host calling `SetWindowPos`
            // on a handle from `get_native_handle`, a parent relayout, a DPI change. The widget's
            // layout must follow that new client size, and only the trigger queue reaches the
            // layout layer (PL-07). The main window's `WM_SIZE` already works this way.
            if let Some(widget_id) = widget_id_of(hwnd) {
                if let Some((width, height)) = client_size(hwnd) {
                    crate::queue_resize_trigger(widget_id, width, height);
                }
            }
            invalidate_canvas(hwnd);
            0
        }
        WM_LBUTTONDOWN => {
            forward_mouse(hwnd, lparam, MousePhase::Press);
            0
        }
        WM_LBUTTONUP => {
            forward_mouse(hwnd, lparam, MousePhase::Release);
            0
        }
        WM_LBUTTONDBLCLK => {
            forward_mouse(hwnd, lparam, MousePhase::DoubleClick);
            0
        }
        WM_RBUTTONDOWN => {
            forward_mouse(hwnd, lparam, MousePhase::SecondaryPress);
            0
        }
        WM_RBUTTONUP => {
            forward_mouse(hwnd, lparam, MousePhase::SecondaryRelease);
            0
        }
        WM_MOUSEMOVE => {
            forward_mouse(hwnd, lparam, move_phase());
            0
        }
        // The wheel arrives with a *screen* point and its delta in `wParam`; see
        // `windows::types::forward_window_wheel` for the decoding, which this mirrors so a
        // canvas and a window scroll identically.
        WM_MOUSEWHEEL => {
            forward_wheel(hwnd, wparam, lparam, false);
            0
        }
        // A horizontal wheel (a tilt wheel or a trackpad's sideways gesture). Before this arm
        // existed the message fell through to `DefWindowProcW` and the horizontal component was
        // silently discarded, so a timeline or grid could not be panned with real input.
        WM_MOUSEHWHEEL => {
            forward_wheel(hwnd, wparam, lparam, true);
            0
        }
        // IME composition (P-201). A canvas hosts editable controls, so it must receive the
        // composition stream the same way a window does; before this arm a Windows IME sent its
        // messages to the child HWND and nothing in the library read them, so a composed string
        // never reached the focused control.
        WM_IME_STARTCOMPOSITION => {
            ime_composition_begin(hwnd);
            0
        }
        WM_IME_COMPOSITION => {
            ime_composition(hwnd, lparam);
            0
        }
        WM_IME_ENDCOMPOSITION => {
            ime_composition_begin(hwnd);
            0
        }
        // The produced character. A canvas hosts widgets that can be typed into exactly as a
        // window does, and forwarding only `WM_KEYDOWN`'s virtual-key code is what left a
        // mounted text control unable to accept a digit or any IME text — the same defect the
        // window procedure had.
        WM_CHAR | WM_UNICHAR => {
            forward_char(hwnd, wparam);
            0
        }
        WM_MOUSELEAVE => {
            // Win32 only sends this after the window asks for it, so the request is
            // (re)issued on every move (see `forward_mouse`). This is the one case the
            // coordinate-based hover transition cannot observe: the pointer is outside, so
            // the previously hovered control would otherwise stay highlighted.
            //
            // Routed as an event rather than applied with a global `clear_hover`, matching
            // `windows::types`' window procedure: the two surfaces of one window must agree
            // about what a leave means, and a global clear would also drop the highlight of a
            // control the pointer is still inside on the *other* surface.
            if let Some(widget_id) = widget_id_of(hwnd) {
                let Some(origin) = canvas_origin(hwnd) else {
                    return 0;
                };
                let position = Point::new(origin.0, origin.1);
                crate::platform::platform_facts().route_pointer_event(
                    widget_id,
                    &Event::MouseLeave { pos: position },
                    position,
                );
                invalidate_canvas(hwnd);
            }
            0
        }
        WM_TOUCH => {
            // `touch` is an independently composable capability, so a Windows build
            // without it has no `Event::Touch*` variants to build (they are gated in
            // `crate::event::types`). Fall through to `DefWindowProcW` rather than
            // referencing `forward_touch`, whose whole body would fail to resolve —
            // and note that `RegisterTouchWindow` below is gated the same way, so
            // Win32 never sends this message in that configuration either.
            #[cfg(feature = "touch")]
            {
                forward_touch(hwnd, wparam, lparam);
                0
            }
            #[cfg(not(feature = "touch"))]
            {
                let _ = (wparam, lparam);
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_KEYDOWN => {
            forward_key(hwnd, wparam);
            0
        }
        // The key came back up — see `forward_key_release` for why a surface needs this arm as
        // much as a window does.
        WM_KEYUP => {
            forward_key_release(hwnd, wparam);
            0
        }
        // The canvas regained the OS keyboard. The inverse of the `WM_KILLFOCUS` arm below, for
        // the same reason the window procedure now has one: clearing a focus fact without ever
        // restoring it leaves a control that can be typed into looking unfocused and routing keys
        // to the window instead. See `windows::types` for the full reasoning — the two surfaces of
        // one window must agree, which is exactly the asymmetry this arm removes.
        WM_SETFOCUS => {
            if let Some(widget_id) = widget_id_of(hwnd) {
                crate::widget::runtime::report_state(
                    widget_id,
                    crate::widget::runtime::StateFact::Focused(true),
                );
                invalidate_canvas(hwnd);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // The canvas lost the OS keyboard, so the library must stop believing a control
        // inside it is focused.
        //
        // # Why the canvas needs its own arm
        //
        // The canvas is created with `WS_TABSTOP` and calls `SetFocus` on every press
        // (see `forward_mouse`), so it really can hold the keyboard. Without this arm the
        // window arm's defect reappears one level down: click into a mounted text control,
        // alt-tab to another application, and the control keeps blinking its caret and
        // drawing its focus ring while the keystrokes go elsewhere. The window procedure was
        // fixed without its canvas half, which is exactly the asymmetry `blit_frame`'s own
        // doc warns about.
        WM_KILLFOCUS => {
            if let Some(widget_id) = widget_id_of(hwnd) {
                crate::widget::runtime::report_state(
                    widget_id,
                    crate::widget::runtime::StateFact::Focused(false),
                );
                invalidate_canvas(hwnd);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // A canvas is a child surface with no title bar and no system menu, so Win32 never
        // synthesizes `WM_CLOSE` for it — but `DefWindowProcW` would honour one arriving from
        // elsewhere and destroy the window.
        //
        // Swallowed rather than forwarded: a canvas is destroyed by
        // [`unmount_canvas`], which also releases the two registry entries that point at
        // this `HWND`. Letting the default handler run would destroy the child behind that
        // function's back and leave both maps holding a dead handle — a later
        // `hwnd_for_widget` would then hand out a dangling `HWND` that Win32 may have already
        // recycled for an unrelated window.
        WM_CLOSE => 0,
        // The canvas's own message ownership entry (recorded when `bind_native_handle` associated
        // it with the backend) and its entry in the canvas registry must not outlive the handle.
        // Normal teardown goes through `unmount_canvas` (which releases the registry entry before
        // destroying the window), but a parent window's destruction or the thread-exit teardown
        // takes the child down directly; this arm is what keeps `by_hwnd`/`by_widget` from then
        // handing out a dead `HWND`.
        WM_NCDESTROY => {
            super::notify::unregister_window_platform(hwnd);
            let _ = canvases().lock_guard().remove(hwnd as usize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Returns the widget id painted by `hwnd`.
fn widget_id_of(hwnd: HWND) -> Option<ObjectId> {
    canvases().lock().ok()?.widget_of(hwnd as usize)
}

/// Renders the mounted widget into the window's client area.
///
/// # Safety
/// Must run on the thread that owns `hwnd`; the handle must name a live window this backend created.
unsafe fn paint_canvas(hwnd: HWND) {
    let mut paint: PAINTSTRUCT = std::mem::zeroed();
    let hdc: HDC = BeginPaint(hwnd, &mut paint);

    let Some((width, height)) = client_size(hwnd) else {
        EndPaint(hwnd, &paint);
        return;
    };

    let Some(widget_id) = widget_id_of(hwnd) else {
        log::error!("[windows] canvas: WM_PAINT for an hwnd with no widget id");
        EndPaint(hwnd, &paint);
        return;
    };
    // `render_frame_cached` rather than `render_frame`: it carries the previous frame
    // forward and repaints only the damage, so a widget in `RepaintMode::Dirty` does
    // not re-rasterise every pixel on each `WM_PAINT`. The returned frame is complete,
    // but `BeginPaint`'s `rcPaint` is handed to `blit_frame_region`, so only the damaged
    // part of the cached frame is converted and transferred to the screen.
    // `render_frame_cached_shared`: an unchanged frame is the cache's own `Rc`, so this
    // paints it without duplicating the whole surface first.
    let Some(frame) = crate::widget::runtime::render_frame_cached_shared(
        widget_id,
        crate::core::Size::new(width, height),
        crate::core::Color::WHITE,
    ) else {
        log::error!(
            "[windows] canvas: widget id={widget_id} produced no frame \
             (unmounted, or it does not implement Draw)"
        );
        EndPaint(hwnd, &paint);
        return;
    };

    blit_frame_region(hdc, width, height, frame.as_slice(), paint.rcPaint);
    EndPaint(hwnd, &paint);
}

/// The client area of `hwnd` in pixels, or `None` when Win32 cannot answer.
///
/// Shared by the two painters so neither has to repeat the `GetClientRect` dance —
/// and so a zero-sized window is rejected in one place rather than in two.
///
/// # Safety
/// `hwnd` must be a live window handle owned by the calling thread.
pub(crate) unsafe fn client_size(hwnd: HWND) -> Option<(u32, u32)> {
    let mut rect: RECT = std::mem::zeroed();
    if GetClientRect(hwnd, &mut rect) == 0 {
        log::error!("[windows] GetClientRect failed");
        return None;
    }
    Some(((rect.right - rect.left).max(1) as u32, (rect.bottom - rect.top).max(1) as u32))
}

/// Blits a top-down RGBA frame into `hdc`, covering `width` x `height` pixels.
///
/// # Why this is one function rather than two copies
///
/// Two painters now present a frame on Windows: a mounted surface (its own child
/// `HWND`) and a window's whole widget tree. They must agree about channel order
/// and row order, and the only way to guarantee that is for one implementation to
/// be the one they both call — the same reasoning the Linux backend records for its
/// `blit_rgba`. A second copy would be correct on the day it was written and would
/// drift the first time either end was touched.
///
/// # Safety
/// `hdc` must be a live device context and `frame` must hold at least `width * height * 4` bytes.
pub(crate) unsafe fn blit_frame(hdc: HDC, width: u32, height: u32, frame: &[u8]) {
    blit_frame_region(
        hdc,
        width,
        height,
        frame,
        RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 },
    );
}

/// Blits the `region` of a top-down RGBA frame into `hdc`.
///
/// `region` is in the frame's own (client) coordinates. Only that region is converted to BGRA and
/// transferred (ENG-C2): the conversion buffer holds the region's rows, the DIB describes the
/// region's width, and `StretchDIBits` reads it at `(0, 0)` and writes it at `(left, top)`. A small
/// damage rectangle in a large window therefore costs its own pixels rather than the window's.
///
/// # Safety
/// `hdc` must be a live device context and `frame` must hold at least `width * height * 4` bytes.
pub(crate) unsafe fn blit_frame_region(
    hdc: HDC,
    width: u32,
    height: u32,
    frame: &[u8],
    region: RECT,
) {
    if width == 0 || height == 0 {
        return;
    }
    // Win32's `BITMAPINFOHEADER` and `StretchDIBits` take **signed** extents, and a
    // negative `biHeight` is the top-down flag. So a dimension above `i32::MAX` must be
    // refused rather than narrowed: a bare `as i32` turns such a width negative (the DIB
    // then describes a different image than the buffer) and turns such a height to
    // `i32::MIN`, whose negation overflows. Both ends of the call are checked here, before
    // any byte arithmetic, so the RGBA length below is computed in `usize` on validated
    // inputs.
    let (width_i32, height_i32) = match (i32::try_from(width), i32::try_from(height)) {
        (Ok(w), Ok(h)) => (w, h),
        _ => {
            log::error!(
                "[windows] blit_frame: {width}x{height} exceeds the Win32 DIB signed-extent \
                 limit (i32::MAX); refusing to blit"
            );
            return;
        }
    };
    let expected = (width as usize) * (height as usize) * 4;
    if frame.len() < expected {
        log::error!(
            "[windows] blit_frame: a {width}x{height} frame needs {expected} bytes, got {}",
            frame.len()
        );
        return;
    }

    // Clip the requested rectangle to the surface: Win32 can report damage that touches
    // the window border, and an empty rectangle means there is nothing to present.
    let left = region.left.max(0).min(width_i32);
    let top = region.top.max(0).min(height_i32);
    let right = region.right.max(0).min(width_i32);
    let bottom = region.bottom.max(0).min(height_i32);
    if right <= left || bottom <= top {
        return;
    }
    let region_width = right - left;
    let region_height = bottom - top;
    let region_width_usize = region_width as usize;
    let region_height_usize = region_height as usize;
    let region_bytes = region_width_usize * region_height_usize * 4;

    // 32-bit top-down BGRA. The frame is RGBA, so red and blue are swapped while
    // copying; alpha is forced opaque because StretchDIBits with BI_RGB ignores it.
    // The conversion buffer is retained per thread (G-601): a repaint used to allocate a
    // whole-window buffer every frame, which is the largest recurring cost of a 1:1 blit.
    // It now holds the **damaged region** rather than the whole frame (ENG-C2), which is what
    // the transfer below always limited itself to.
    BLIT_BUFFER.with(|buffer| {
        let mut buffer = buffer.borrow_mut();
        buffer.resize(region_bytes, 0);
        let src_stride = width as usize * 4;
        let dst_stride = region_width_usize * 4;
        let left_bytes = left as usize * 4;
        for row in 0..region_height_usize {
            let src_start = (top as usize + row) * src_stride + left_bytes;
            let src_end = src_start + dst_stride;
            let dst_start = row * dst_stride;
            for (dst, src) in buffer[dst_start..dst_start + dst_stride]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(frame[src_start..src_end].as_chunks::<4>().0)
            {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = 255;
            }
        }

        let mut info: BITMAPINFOHEADER = std::mem::zeroed();
        info.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.biWidth = region_width;
        // A negative height selects a top-down DIB, matching the frame's row order.
        // `checked_neg` cannot fail here because the conversion above rejects `i32::MIN`-scale
        // heights, but stating it keeps the negation total by construction.
        info.biHeight = region_height.checked_neg().unwrap_or(region_height);
        info.biPlanes = 1;
        info.biBitCount = 32;
        info.biCompression = BI_RGB;

        let scanned = StretchDIBits(
            hdc,
            left,
            top,
            region_width,
            region_height,
            0,
            0,
            region_width,
            region_height,
            buffer.as_ptr() as *const _,
            &info as *const _ as *const BITMAPINFO,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        if scanned == 0 {
            log::error!("[windows] blit_frame: StretchDIBits failed for {width}x{height}");
        }
    });
}

thread_local! {
    /// The BGRA conversion buffer reused by [`blit_frame`] (G-601).
    static BLIT_BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Marks the whole canvas as needing a repaint.
pub(crate) fn invalidate_canvas(hwnd: HWND) {
    // SAFETY: a null RECT invalidates the entire client area, which is intended.
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

/// Marks `hwnd` as needing a repaint, whichever kind of window it turns out to be.
///
/// # Why the hook is chosen here and not by the caller
///
/// `Platform::invalidate_surface` is handed an id, and this backend resolves it to a
/// canvas child or a toplevel before it knows which it found. The two are not
/// interchangeable: a canvas paints only its own client area, while a toplevel erases
/// its background (`WM_ERASEBKGND` returns 1) and repaints its whole child list — which
/// is what makes a repaint of the *window* the right response to a change in one of its
/// ordinary children, none of which owns an `HWND` (see `paint_window_tree`).
///
/// `GetParent` is exactly that distinction and is the driver's own answer to it, so the
/// caller does not have to carry a kind alongside the handle. A null parent means
/// toplevel; `InvalidateRect` is the same call either way, but the two doors are kept
/// distinct so a later change to one (a canvas that invalidates only its damage rect,
/// say) cannot silently change the other.
pub(crate) fn invalidate_for_handle(hwnd: HWND) {
    // SAFETY: `hwnd` is a live window handle this backend resolved from its own state;
    // `GetParent` only reads it and a null RECT (below) means "the whole client area".
    unsafe {
        if winapi::um::winuser::GetParent(hwnd).is_null() {
            // A toplevel: its paint procedure redraws the tree, so the whole client area
            // is the right damage.
            InvalidateRect(hwnd, std::ptr::null(), 0);
        } else {
            invalidate_canvas(hwnd);
        }
    }
}

/// Invalidates one rectangle of a canvas's client area.
///
/// # Why this rejects a rectangle outside the client area
///
/// `InvalidateRect` accepts any coordinates and simply unions them into the update
/// region; a rectangle wholly outside the window contributes nothing but is still
/// reported as accepted. Returning `true` for it would tell the caller its damage had
/// been delivered when the region is unchanged — so this checks first and reports
/// `false`, driving the caller's fallback to a whole-client invalidation.
///
/// Returns `false` when the rectangle is empty or lies wholly outside the client area,
/// or when the client rect cannot be queried.
pub(crate) fn invalidate_canvas_rect(hwnd: HWND, rect: Rect) -> bool {
    if rect.width == 0 || rect.height == 0 {
        return false;
    }

    let mut client: RECT = unsafe { core::mem::zeroed() };
    // SAFETY: `client` is a valid, writable RECT for the duration of the call.
    let have_client = unsafe { GetClientRect(hwnd, &mut client) != 0 };
    if !have_client {
        return false;
    }

    let x = rect.x;
    let y = rect.y;
    let right = rect.x.saturating_add(rect.width as i32);
    let bottom = rect.y.saturating_add(rect.height as i32);
    if x >= client.right || y >= client.bottom || right <= client.left || bottom <= client.top {
        return false;
    }

    let clip = RECT { left: x, top: y, right, bottom };
    // SAFETY: `clip` outlives the call and is a valid RECT; the HWND came from the
    // caller's canvas table, so it addresses a live child window.
    unsafe {
        InvalidateRect(hwnd, &clip, 0);
    }
    true
}

/// Returns the phase a `WM_MOUSEMOVE` should be reported as.
///
/// Win32 sends `WM_MOUSEMOVE` both for a plain hover and for a drag; the button
/// state is the only thing that tells them apart. Reporting a drag as a hover
/// would drop the `TME_LEAVE` request below and make the pointer stick to the
/// last hovered control, and reporting a hover as a drag defeats the
/// unchanged-hover early exit the runtime uses to skip a repaint.
///
/// # Safety
/// No caller invariants: the call only reads process-wide key state.
pub(crate) unsafe fn move_phase() -> MousePhase {
    use winapi::um::winuser::{GetKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
    // A negative result means the button is currently down.
    if GetKeyState(VK_LBUTTON) < 0 || GetKeyState(VK_RBUTTON) < 0 || GetKeyState(VK_MBUTTON) < 0 {
        MousePhase::Drag
    } else {
        MousePhase::Move
    }
}

/// Translates a Win32 mouse message into a widget event and delivers it.
///
/// The coordinates Win32 reports are relative to this child window, so they are
/// offset by the canvas origin to reach the absolute space the widget tree uses.
/// Routing then goes through the platform's hit test, so a click on a widget nested
/// inside the mounted one reaches that widget rather than the surface owner.
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn forward_mouse(hwnd: HWND, lparam: LPARAM, phase: MousePhase) {
    let Some(widget_id) = widget_id_of(hwnd) else {
        return;
    };
    // The low/high words of lparam hold signed client-area coordinates.
    let x = (lparam & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
    let Some((origin_x, origin_y)) = canvas_origin(hwnd) else {
        return;
    };
    let position = Point::new(origin_x + x, origin_y + y);
    let modifiers = current_modifiers();
    let event = match phase {
        MousePhase::Press => Event::mouse_press_with(
            position.x,
            position.y,
            crate::event::mouse_button::PRIMARY,
            modifiers,
        ),
        MousePhase::Release => Event::MouseRelease {
            pos: position,
            button: crate::event::mouse_button::PRIMARY,
            modifiers,
        },
        MousePhase::Drag | MousePhase::Move => Event::MouseMove { pos: position },
        MousePhase::SecondaryPress => Event::mouse_press_with(
            position.x,
            position.y,
            crate::event::mouse_button::SECONDARY,
            modifiers,
        ),
        MousePhase::SecondaryRelease => Event::MouseRelease {
            pos: position,
            button: crate::event::mouse_button::SECONDARY,
            modifiers,
        },
        MousePhase::DoubleClick => Event::mouse_double_click(
            position.x,
            position.y,
            crate::event::mouse_button::PRIMARY,
            modifiers,
        ),
    };
    let hover_before = if matches!(phase, MousePhase::Move) {
        crate::widget::runtime::hovered_widget()
    } else {
        None
    };
    let delivered =
        crate::platform::platform_facts().route_pointer_event(widget_id, &event, position);
    if matches!(phase, MousePhase::Drag | MousePhase::Move) {
        // Ask Win32 for a `WM_MOUSELEAVE` on the next exit. The request is consumed
        // by the event it produces, so it must be re-issued on every move — without
        // it the leave message never arrives and hover would stick.
        let mut track: TRACKMOUSEEVENT = std::mem::zeroed();
        track.cbSize = std::mem::size_of::<TRACKMOUSEEVENT>() as u32;
        track.dwFlags = TME_LEAVE;
        track.hwndTrack = hwnd;
        TrackMouseEvent(&mut track);
    }
    if delivered {
        if matches!(phase, MousePhase::Press | MousePhase::SecondaryPress | MousePhase::DoubleClick)
        {
            // A click can move focus to a nested control; give the canvas the
            // keyboard so subsequent keys are delivered here.
            SetFocus(hwnd);
        }
        // A hover that stayed inside the same control changed nothing on screen; every
        // other phase owes a repaint unconditionally. Without this a plain pointer move
        // over a large canvas cost a full frame per sample.
        let hover_changed = !matches!(phase, MousePhase::Move)
            || hover_before != crate::widget::runtime::hovered_widget();
        if hover_changed {
            invalidate_canvas(hwnd);
        }
    }
}

/// Translates a `WM_MOUSEWHEEL`/`WM_MOUSEHWHEEL` on a canvas into a widget wheel event and
/// delivers it.
///
/// Mirrors `windows::types::forward_window_wheel`, including the two Win32 quirks it
/// records: the delta is in `wParam`'s high word and the point is in *screen* space. The
/// only difference is the extra canvas origin, because widget geometry is absolute while
/// this child window's client area starts at its own corner.
///
/// `horizontal` selects the axis the delta belongs to. Both axes travel in one [`Event::Wheel`]
/// payload, so a diagonal trackpad gesture keeps the component it actually reported instead of
/// being flattened onto the vertical axis.
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn forward_wheel(hwnd: HWND, wparam: WPARAM, lparam: LPARAM, horizontal: bool) {
    use winapi::um::winuser::{GET_WHEEL_DELTA_WPARAM, WHEEL_DELTA};
    let Some(widget_id) = widget_id_of(hwnd) else {
        return;
    };
    let raw_delta = GET_WHEEL_DELTA_WPARAM(wparam);
    if raw_delta == 0 {
        return;
    }
    let mut screen = winapi::shared::windef::POINT {
        x: (lparam & 0xFFFF) as u16 as i16 as i32,
        y: ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32,
    };
    if winapi::um::winuser::ScreenToClient(hwnd, &mut screen) == 0 {
        return;
    }
    let Some((origin_x, origin_y)) = canvas_origin(hwnd) else {
        return;
    };
    let position = Point::new(origin_x + screen.x, origin_y + screen.y);
    // The widget layer speaks in whole notches with a downward-positive / right-positive
    // convention. A positive vertical Win32 delta means "away from the user", so the sign is
    // inverted; a positive horizontal delta means a tilt to the right, which already matches the
    // widget convention (positive x = content moves right).
    let notches = match raw_delta / WHEEL_DELTA {
        0 if raw_delta > 0 => 1,
        0 => -1,
        whole => whole as i32,
    };
    let delta = if horizontal { Point::new(notches, 0) } else { Point::new(0, -notches) };
    let event = Event::Wheel { delta, modifiers: current_modifiers() };
    if crate::platform::platform_facts().route_pointer_event(widget_id, &event, position) {
        invalidate_canvas(hwnd);
    }
}

/// Translates a `WM_TOUCH` message into widget touch events and delivers them.
///
/// # Why this exists
///
/// Without it the gesture engine never sees a `TouchBegin`: `is_touch()` accepts only
/// `Touch*` and gesture variants, so `GestureEngine::process` was never called with real
/// input and all eleven recognizers were reachable only from unit tests. Win32 reports
/// finger contacts as `WM_TOUCH` carrying *screen* coordinates and its own per-contact
/// ids; both are translated here.
///
/// # Coordinate space
///
/// `TOUCHINPUT` carries coordinates in *hundredths of a pixel* in *screen* space. They
/// are converted to whole pixels relative to this window, then offset by the canvas
/// origin to reach the absolute space the widget tree uses — the same space
/// `forward_mouse` produces, so a touch and a click at the same place agree.
///
/// # Feature gate
///
/// Compiled only with `touch`, because `Event::TouchBegin`/`TouchMove`/`TouchEnd`
/// are themselves gated in `crate::event::types`. The `WM_TOUCH` arm of `wnd_proc`
/// and the `RegisterTouchWindow` opt-in at mount time carry the same gate, so a
/// Windows build without the capability never reaches this function at all.
///
/// # One message, several contacts
///
/// A single `WM_TOUCH` can describe multiple simultaneous fingers — that is how the
/// backend feeds the two independent contacts `Pinch`/`Rotate` need. Each contact is
/// dispatched separately so the recognizers see one event per finger, which is the
/// shape their state machines expect.
#[cfg(feature = "touch")]
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn forward_touch(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    let input_count = (wparam & 0xFFFF) as u32;
    if input_count == 0 {
        return;
    }
    let mut inputs: Vec<TOUCHINPUT> = vec![std::mem::zeroed(); input_count as usize];
    let size = std::mem::size_of::<TOUCHINPUT>() as i32;
    if GetTouchInputInfo(lparam as *mut _, input_count, inputs.as_mut_ptr(), size) == 0 {
        // The handle must still be closed, or Win32 leaks it — but only on the path
        // where we are not going to inspect the contacts.
        CloseTouchInputHandle(lparam as *mut _);
        return;
    }

    let Some(widget_id) = widget_id_of(hwnd) else {
        CloseTouchInputHandle(lparam as *mut _);
        return;
    };
    let Some((origin_x, origin_y)) = canvas_origin(hwnd) else {
        // The contact handle was opened by the successful `GetTouchInputInfo` above, so
        // every early return after it must close it exactly once — this branch used to
        // fall through to `return` and leak one handle per `WM_TOUCH` when the window had
        // no mapped canvas.
        CloseTouchInputHandle(lparam as *mut _);
        return;
    };
    let mut delivered = false;

    for input in inputs.iter().take(input_count as usize) {
        // Hundredths of a pixel, screen-relative. `round()` rather than truncation so
        // a contact 1.6 px into a control is reported inside it, matching the pixel a
        // mouse click at the same place would hit.
        let local_x = (input.x as f32 / 100.0).round() as i32;
        let local_y = (input.y as f32 / 100.0).round() as i32;
        // `TOUCHINPUT` is in screen coordinates, so the canvas origin has to be added
        // before the window-relative conversion. `ScreenToClient` needs the point in
        // screen space, which is what we already have.
        let mut screen_point = winapi::shared::windef::POINT { x: local_x, y: local_y };
        if winapi::um::winuser::ScreenToClient(hwnd, &mut screen_point) == 0 {
            continue;
        }
        let position = Point::new(origin_x + screen_point.x, origin_y + screen_point.y);

        // `dwID` is Win32's per-contact identifier; it is stable for the whole
        // contact, which is exactly what `TouchId` must be for the recognizers to
        // track fingers across move/end.
        let touch_id = input.dwID as u64;
        let flags = input.dwFlags;
        let event = if flags & TOUCHEVENTF_DOWN != 0 {
            Event::TouchBegin { pos: position, touch_id }
        } else if flags & TOUCHEVENTF_UP != 0 {
            Event::TouchEnd { pos: position, touch_id }
        } else if flags & TOUCHEVENTF_MOVE != 0 {
            Event::TouchMove { pos: position, touch_id }
        } else {
            // Neither down, up nor move — nothing this layer can express.
            continue;
        };
        if crate::platform::platform_facts().route_pointer_event(widget_id, &event, position) {
            delivered = true;
        }
    }

    // The touch handle is owned by the caller of the window procedure, so it is
    // released exactly once, after every contact has been read from it.
    CloseTouchInputHandle(lparam as *mut _);

    if delivered {
        invalidate_canvas(hwnd);
    }
}

/// Translates a produced character into a widget text-input event and delivers it.
///
/// # Why a canvas needs this at all
///
/// `WM_KEYDOWN` carries a *virtual-key code*: `0x31` for the digit `1`, `0xBE` for `.`,
/// `0xE5` (`VK_PROCESSKEY`) for whatever an IME is composing. Forwarding that code as if
/// it were a character is what made a mounted text control print the wrong glyphs for
/// digits and punctuation and nothing at all for IME text. Win32 translates the key and
/// reposts it as `WM_CHAR`, which is the message text input must consume.
///
/// Control characters are dropped for the reason `windows::types::forward_window_char`
/// records: they are commands (`WM_KEYDOWN` already delivered them) rather than text.
///
/// # Safety
/// The `GCS_COMPSTR` bit of `WM_IME_COMPOSITION`'s `lParam`: the composition string changed.
const GCS_COMPSTR: DWORD = 0x0008;
/// The `GCS_CURSORPOS` bit: the composition cursor position is requested with the string.
const GCS_CURSORPOS: DWORD = 0x0080;
/// The `GCS_RESULTSTR` bit: the committed result string is available.
const GCS_RESULTSTR: DWORD = 0x0800;

// `ImmGetCompositionStringW`, which `winapi` 0.3 does not bind.
//
// # Safety
//
// `himc` must be a live input context from `ImmGetContext`, and `buffer` must be null or point
// at `length` writable bytes.
extern "system" {
    fn ImmGetCompositionStringW(
        himc: HIMC,
        index: DWORD,
        buffer: *mut core::ffi::c_void,
        length: DWORD,
    ) -> i32;
}

/// Reads one composition string (or the result string) from `himc`.
///
/// Returns `None` when the API reports an error. An empty string is a real answer: the IME is
/// running, but the user has not typed anything into the composition yet.
unsafe fn ime_string(himc: HIMC, which: DWORD) -> Option<String> {
    let bytes = ImmGetCompositionStringW(himc, which, core::ptr::null_mut(), 0);
    if bytes < 0 {
        return None;
    }
    if bytes == 0 {
        return Some(String::new());
    }
    let units = bytes as usize / 2;
    let mut buffer = vec![0u16; units];
    let written = ImmGetCompositionStringW(himc, which, buffer.as_mut_ptr().cast(), bytes as DWORD);
    if written < 0 {
        return None;
    }
    buffer.truncate(written as usize / 2);
    Some(String::from_utf16_lossy(&buffer))
}

/// The widget a canvas IME message belongs to: the library's focused control, or the canvas.
fn ime_target(hwnd: HWND) -> Option<ObjectId> {
    crate::widget::runtime::focused_widget().or_else(|| widget_id_of(hwnd))
}

/// Publishes an empty composition so a newly started (or ended) composition clears the preview.
pub(crate) unsafe fn ime_composition_begin(hwnd: HWND) {
    let Some(widget_id) = ime_target(hwnd) else {
        return;
    };
    let composition = crate::platform::ime::ImeComposition {
        text: String::new(),
        cursor_position: Some(0),
        selection_length: 0,
    };
    crate::platform::ime::deliver_composition_owned(widget_id, composition);
}

/// Routes `WM_IME_COMPOSITION`'s composition and result strings into the focused control.
pub(crate) unsafe fn ime_composition(hwnd: HWND, lparam: LPARAM) {
    let Some(widget_id) = ime_target(hwnd) else {
        return;
    };
    let flags = lparam as DWORD;
    let himc = ImmGetContext(hwnd);
    if himc.is_null() {
        return;
    }
    if flags & GCS_RESULTSTR != 0 {
        if let Some(text) = ime_string(himc, GCS_RESULTSTR) {
            if !text.is_empty() {
                crate::platform::ime::deliver_commit(widget_id, &text);
            }
        }
    }
    if flags & GCS_COMPSTR != 0 {
        let text = ime_string(himc, GCS_COMPSTR).unwrap_or_default();
        let cursor = if flags & GCS_CURSORPOS != 0 {
            let value = ImmGetCompositionStringW(himc, GCS_CURSORPOS, core::ptr::null_mut(), 0);
            value.max(0) as usize
        } else {
            text.len()
        };
        let composition = crate::platform::ime::ImeComposition {
            text,
            cursor_position: Some(cursor),
            selection_length: 0,
        };
        crate::platform::ime::deliver_composition_owned(widget_id, composition);
    }
    ImmReleaseContext(hwnd, himc);
}

/// `hwnd` must be a live window handle this backend created.
unsafe fn forward_char(hwnd: HWND, wparam: WPARAM) {
    let Some(widget_id) = widget_id_of(hwnd) else {
        return;
    };
    let value = wparam as u32;
    if value < 0x20 || value == 0x7F {
        return;
    }
    let Some(character) = char::from_u32(value) else {
        log::debug!("[windows] canvas: WM_CHAR delivered U+{value:04X}, not a Unicode scalar");
        return;
    };
    // Keys follow focus, and a canvas that never took focus has none: without this the
    // wheel of `focused_widget` would reach a control in another tree.
    let target = crate::widget::runtime::focused_widget().unwrap_or(widget_id);
    // The pooled single-character entry keeps the payload out of the allocator: `WM_CHAR` is
    // one scalar value per message (G-606).
    if crate::widget::runtime::dispatch_text_char(target, character) {
        invalidate_canvas(hwnd);
    }
}

/// Translates a Win32 key message into a widget event and delivers it.
///
/// Tab is consumed here to move focus, matching the other backends: it is not a
/// printable character, so forwarding it to the widget would be a no-op and the user
/// could never leave the first control.
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn forward_key(hwnd: HWND, wparam: WPARAM) {
    let Some(widget_id) = widget_id_of(hwnd) else {
        return;
    };
    let key = super::framework_key(wparam as u32);
    const VK_TAB: u32 = 0x09;
    const WIDGET_SHIFT: u32 = 1;
    if key == VK_TAB {
        let forward = current_modifiers() & WIDGET_SHIFT == 0;
        crate::widget::window::focus_next_in_window(forward);
        invalidate_canvas(hwnd);
        return;
    }
    let modifiers = current_modifiers();
    let event = Event::KeyPress { key, modifiers };
    // Keys follow focus: with nothing focused, the surface owner keeps them.
    let target = key_target_for_id(widget_id);
    if crate::widget::runtime::dispatch_event(target, &event) {
        invalidate_canvas(hwnd);
    }
}

/// Forwards a `WM_KEYUP` to the control that received the matching press.
///
/// # Why the canvas needs a release arm too
///
/// The window procedure gained one for the same reason, and a canvas hosts the same kind of
/// widget: a mounted control that tracks a held key must learn the key came up. The target is
/// resolved through `key_target_for_id`, the helper `forward_key` also uses, so a release cannot
/// be delivered to a different control than its press.
///
/// Tab is deliberately not special-cased here: focus traversal happens on the press, and repeating
/// it on the release would move focus twice for one tab.
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn forward_key_release(hwnd: HWND, wparam: WPARAM) {
    let Some(widget_id) = widget_id_of(hwnd) else {
        return;
    };
    let event = Event::KeyRelease {
        key: super::framework_key(wparam as u32),
        modifiers: current_modifiers(),
    };
    let target = key_target_for_id(widget_id);
    if crate::widget::runtime::dispatch_event(target, &event) {
        invalidate_canvas(hwnd);
    }
}

/// The widget a key message should be delivered to for surface `widget_id`.
///
/// Shared by [`forward_key`] and [`forward_key_release`] so the two cannot disagree about which
/// control owns the keyboard — the defect two separate copies of
/// `focused_widget().unwrap_or(..)` would eventually produce.
fn key_target_for_id(widget_id: ObjectId) -> ObjectId {
    crate::widget::runtime::focused_widget().unwrap_or(widget_id)
}

/// Reads the keyboard modifier state into the widget-layer bitfield.
/// Returns the modifier bitfield for the key currently being processed.
///
/// The widget-layer convention is shift = 1, control = 2, alt = 4,
/// meta/command = 8 (see `Modifiers::from_event_bits`). Windows has no Command
/// key, so bit 3 stays clear; Control is reported as physical Control, and any
/// `Shortcut::primary` binding is resolved against CTRL by the shortcut layer on
/// this platform.
///
/// # Safety
/// No caller invariants: the call only reads process-wide key state.
pub(crate) unsafe fn current_modifiers() -> u32 {
    use winapi::um::winuser::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    // Widget-layer bits (see `Modifiers::from_event_bits`).
    const WIDGET_SHIFT: u32 = 1;
    const WIDGET_CONTROL: u32 = 2;
    const WIDGET_ALT: u32 = 4;
    let mut modifiers = 0u32;
    // A negative result means the key is currently down.
    if GetKeyState(VK_SHIFT) < 0 {
        modifiers |= WIDGET_SHIFT;
    }
    if GetKeyState(VK_CONTROL) < 0 {
        modifiers |= WIDGET_CONTROL;
    }
    if GetKeyState(VK_MENU) < 0 {
        modifiers |= WIDGET_ALT;
    }
    modifiers
}

/// Creates and shows a canvas child window for `id`.
pub(crate) fn mount_canvas(parent: HWND, id: ObjectId, rect: Rect) -> Option<HWND> {
    ensure_canvas_class_registered();
    if !crate::widget::runtime::is_mounted(id) {
        log::error!(
            "[windows] mount_surface: id={id} is not in widget::runtime; \
             call runtime::register before mounting"
        );
        return None;
    }
    // One canvas per widget. A second mount would create a second child `HWND` recorded
    // against the same id, and every reverse lookup (`hwnd_for_widget`) would then answer
    // with an **arbitrary** one of the two — `HashMap` iteration order — so `resize_surface`
    // and `unmount_surface` could operate on the wrong window and leak the other. Both would
    // also paint the same widget into the shared frame cache at different sizes.
    //
    // Refused rather than silently accepted: the caller asked for something that cannot be
    // honoured unambiguously, and `mount_surface` returning `false` is how this trait reports
    // that (see `windows::canvas`'s note on the honest `false`).
    if hwnd_for_widget(id).is_some() {
        log::error!(
            "[windows] mount_surface: id={id} already has a canvas; a widget can be mounted \
             once, so this request was refused"
        );
        return None;
    }
    // SAFETY: all Win32 calls run on the UI thread; the class was registered just
    // above and `parent` is a live window handle supplied by the caller.
    unsafe {
        let class_name = to_wide(CANVAS_CLASS);
        let hinstance = GetModuleHandleW(std::ptr::null());
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            parent,
            std::ptr::null_mut(),
            hinstance as _,
            std::ptr::null_mut(),
        );
        if hwnd.is_null() {
            log::error!(
                "[windows] mount_surface: CreateWindowExW failed (GetLastError={})",
                winapi::um::errhandlingapi::GetLastError()
            );
            return None;
        }
        canvases().lock_guard().insert(hwnd as usize, id);
        // Opt in to `WM_TOUCH`. Win32 delivers finger contacts only to windows that
        // asked, and the call is what makes the touch path above reachable. A failure
        // is not fatal: a machine with no digitiser simply keeps using mouse input, so
        // it is logged rather than treated as a mount error.
        // `TWF_WANTPALM` suppresses the default press-and-hold "palm check" delay,
        // which would otherwise make a tap take ~1s to be delivered.
        //
        // Gated on `touch` together with `forward_touch`: without the capability there
        // is no touch event to deliver, so asking Win32 for the messages would only
        // produce a `WM_TOUCH` the window procedure has nothing to do with.
        #[cfg(feature = "touch")]
        {
            if RegisterTouchWindow(hwnd, TWF_WANTPALM) == 0 {
                log::debug!(
                    "[windows] mount_surface: RegisterTouchWindow declined for hwnd {hwnd:p}; \
                     touch input will not be delivered to this canvas"
                );
            }
        }
        invalidate_canvas(hwnd);
        UpdateWindow(hwnd);
        Some(hwnd)
    }
}

/// Moves and resizes a canvas child window.
pub(crate) fn resize_canvas(hwnd: HWND, rect: Rect) -> bool {
    // SAFETY: `hwnd` comes from `mount_canvas` and is a live child window.
    unsafe {
        let moved = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            rect.x,
            rect.y,
            rect.width as i32,
            rect.height as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        if moved == 0 {
            log::error!("[windows] resize_surface: SetWindowPos failed");
            return false;
        }
        invalidate_canvas(hwnd);
        true
    }
}

/// Destroys a canvas child window and forgets its state.
///
/// # Why the registry entry is released even when the destroy fails
///
/// `DestroyWindow` failing means the window is still alive, so the entry is *not* stale —
/// but leaving it in place while reporting `false` makes the caller (`unmount_surface`)
/// believe the surface is gone while a later `hwnd_for_widget` still hands out a live
/// `HWND` for a widget the library no longer considers mounted. Those two facts cannot both
/// be true. The entry is therefore always released, and the failure is reported through the
/// return value so the caller can say so.
///
/// The widget registry is the authority on whether a surface exists, and this function only
/// maintains this module's own table, so removing the entry can never hide a mount from the
/// library — only from this backend's lookup, which is exactly what "unmounted" means here.
pub(crate) fn unmount_canvas(hwnd: HWND) -> bool {
    // Release the registry entry *before* `DestroyWindow`: the `WM_NCDESTROY` that
    // `DestroyWindow` delivers also removes it (for canvases destroyed by a parent or by thread
    // teardown), so releasing it first lets that arm stay silent instead of reporting a
    // duplicate removal.
    let removed = canvases().lock_guard().remove(hwnd as usize);
    // SAFETY: `hwnd` came from `mount_canvas`; DestroyWindow is valid on a child
    // window and synchronously delivers WM_DESTROY.
    let destroyed = unsafe {
        use winapi::um::winuser::DestroyWindow;
        DestroyWindow(hwnd) != 0
    };
    if !destroyed {
        log::error!(
            "[windows] unmount_surface: DestroyWindow failed for hwnd {hwnd:?}; the window is \
             still alive, but its registry entry was released so this backend can no longer \
             route input or invalidation to it"
        );
    }
    if !removed {
        // Reached when `unmount_canvas` is called for a handle this module does not track —
        // a double unmount, or a canvas destroyed behind its back. Reported rather than
        // silently answering the caller's question with "yes, removed".
        log::error!("[windows] unmount_surface: hwnd {hwnd:?} was not a mounted canvas");
    }
    destroyed
}

/// Looks up the canvas window for a mounted widget id.
///
/// O(1): the reverse half of [`CanvasRegistry`] is written by exactly the mount/unmount pair, so
/// this answers from an index instead of scanning every mounted canvas. An id with no surface —
/// including the unknown-id case the surface methods report as `false` — answers `None`.
pub(crate) fn hwnd_for_widget(id: ObjectId) -> Option<HWND> {
    let registry = canvases().lock().ok()?;
    registry.hwnd_of(id).map(|hwnd| hwnd as HWND)
}

/// Every mounted canvas whose parent window is `parent`, as `(widget_id, canvas_hwnd)`.
///
/// Called when a toplevel window is destroyed: Win32 destroys its child windows implicitly,
/// which would leave both the canvas registry and the backend's handle table naming handles
/// that no longer exist. Returning the children lets the caller unmount each through the normal
/// unbind-then-destroy path, so the registry is emptied while the handles are still valid.
pub(crate) fn mounted_under(parent: HWND) -> crate::compat::Vec<(ObjectId, HWND)> {
    let mut found = crate::compat::Vec::new();
    let Ok(registry) = canvases().lock() else {
        return found;
    };
    for (&hwnd, &id) in registry.by_hwnd.iter() {
        let child = hwnd as HWND;
        // SAFETY: every handle in the registry came from `mount_canvas`; `GetParent` only reads
        // the parent link and is safe to call on a live window.
        let actual_parent = unsafe { GetParent(child) };
        if actual_parent == parent {
            found.push((id, child));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_name_is_stable() {
        // The name is part of the registered Win32 class; changing it would
        // orphan windows created by an older build in the same process.
        assert_eq!(CANVAS_CLASS, "RustWidgetsCanvasClass");
    }

    #[test]
    fn to_wide_is_nul_terminated() {
        assert_eq!(to_wide("ab"), vec![0x61, 0x62, 0x00]);
        assert_eq!(to_wide(""), vec![0x00]);
    }

    #[test]
    fn unknown_hwnd_has_no_widget() {
        assert!(widget_id_of(0 as HWND).is_none());
    }

    #[test]
    fn hwnd_for_unknown_widget_is_none() {
        assert!(hwnd_for_widget(0xDEAD_BEEF).is_none());
    }

    #[test]
    fn registry_indexes_both_directions() {
        let mut registry = CanvasRegistry::default();
        registry.insert(0x1000, 7);
        // Forward and reverse agree after one write, which is what makes the reverse lookup O(1)
        // without a second bookkeeping path to keep in sync.
        assert_eq!(registry.widget_of(0x1000), Some(7));
        assert_eq!(registry.hwnd_of(7), Some(0x1000));
        assert_eq!(registry.widget_of(0x2000), None, "an unknown handle has no widget");
        assert_eq!(registry.hwnd_of(8), None, "an unknown widget has no canvas");
    }

    #[test]
    fn removing_a_canvas_clears_both_directions() {
        let mut registry = CanvasRegistry::default();
        registry.insert(0x1000, 7);
        assert!(registry.remove(0x1000));
        assert_eq!(registry.widget_of(0x1000), None);
        assert_eq!(
            registry.hwnd_of(7),
            None,
            "a widget whose canvas was unmounted must not keep resolving to the dead handle"
        );
        // A second removal answers "this was not a mounted canvas", which is what
        // `unmount_canvas` reports instead of pretending the entry existed.
        assert!(!registry.remove(0x1000));
    }

    #[test]
    fn removing_a_stale_handle_keeps_the_live_mapping() {
        // A widget re-mounted onto a second handle must keep resolving to that live handle even
        // when the old one is removed afterwards.
        let mut registry = CanvasRegistry::default();
        registry.insert(0x1000, 7);
        registry.insert(0x2000, 7);
        assert_eq!(registry.hwnd_of(7), Some(0x2000));
        assert!(registry.remove(0x1000));
        assert_eq!(registry.hwnd_of(7), Some(0x2000));
        assert_eq!(registry.widget_of(0x1000), None);
        assert_eq!(registry.widget_of(0x2000), Some(7));
    }

    #[test]
    fn a_zero_displacement_is_not_a_map_failure() {
        // A canvas at the parent's client origin maps its point by (0, 0), which
        // MapWindowPoints reports as a zero return with no error set. That is the
        // success case, not a declined call.
        assert!(!map_failed(0, 0), "zero with no error is a successful no-move");
        assert!(map_failed(0, 5), "zero with an error is a real failure");
        assert!(!map_failed(1, 5), "a non-zero return succeeds regardless of a stale error");
    }
}
