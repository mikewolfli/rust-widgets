// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Windows platform types, structs, enums, and traits.

use super::notify;
use crate::compat::Vec;
use crate::platform::state::BackendState;
use crate::platform::{Platform, WidgetTriggerEvent};
use winapi::um::winuser::{GetWindowLongPtrW, SetWindowLongPtrW, GWLP_ID, GWLP_USERDATA};

pub use crate::platform::windows_notify::WindowsHandleKind;

/// The timer id of the frame heartbeat Win32's own move/size loop receives.
///
/// # Why a timer, and why only during a drag
///
/// `WM_ENTERSIZEMOVE` … `WM_EXITSIZEMOVE` bracket a **modal** loop: while the user drags a window's
/// border or title bar, `DefWindowProcW` pumps messages itself and `Platform::run`'s loop body —
/// the one that calls [`crate::drive_frame`] — is not reached until the mouse is released. The
/// `Resized` trigger this file queues on `WM_SIZE` is therefore never drained for the whole drag:
/// the client area keeps the layout it had when the drag began, and no animation advances.
///
/// A `WM_TIMER` is dispatched *by that modal loop* (it is synthesized on demand by the
/// `PeekMessage` inside it), which is what makes it the way back in. The timer exists only between
/// the two messages, so an idle window gains no wake-up while a drag gets one frame per
/// [`crate::platform::types::FRAME_INTERVAL_MS`].
///
/// Only the production widget tree has a modal-loop heartbeat to install: the sized profiles
/// (`mini`/`embedded`) strip it, so the constant and its three uses are gated together. Leaving
/// the constant ungated made it dead code in `mini` on the Windows target, where the runner builds
/// every profile.
#[cfg(widgets_unstripped)]
const FRAME_HEARTBEAT_TIMER_ID: usize = 0x5257; // "RW"

/// Drives one frame from inside Win32's modal move/size loop.
///
/// [`crate::platform::frame_wait::drive_once`] is what makes this safe to reach from a *nested*
/// pump: a trigger dispatched by the frame may run a host's modal dialog, whose pump would deliver
/// the next `WM_TIMER` straight back here, and two frames for one wall-clock instant would advance
/// every animation at double speed.
#[cfg(widgets_unstripped)]
fn drive_frame_in_modal_loop() {
    let interval = crate::platform::types::FRAME_INTERVAL_MS as u32;
    let _ = crate::platform::frame_wait::drive_once(|| crate::drive_frame(interval));
}

/// The window procedure Win32 calls for the class this backend registers.
///
/// Named `wnd_proc`, not `rw_wnd_proc`: the `rw_` prefix belongs to the C ABI
/// boundary (`src/bindings/`), where a flat global namespace makes it necessary.
/// This function is an internal Win32 callback reached only through a class
/// registration and a `wnd_class.lpfnWndProc` assignment, so a prefix borrowed
/// from a different layer would suggest an ABI export that does not exist.
/// `tools/check_rw_prefix_is_abi_only.sh` enforces the boundary.
#[cfg(target_os = "windows")]
pub(crate) unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    use winapi::um::winuser::NMHDR;
    use winapi::um::winuser::{
        DefWindowProcW, GetDlgCtrlID, PostQuitMessage, WM_CLOSE, WM_COMMAND, WM_DESTROY,
        WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_NCDESTROY, WM_NOTIFY, WM_SETTINGCHANGE,
    };
    // Every message that is only *matched* by a `widgets_unstripped` arm is imported under the
    // same condition: an unconditional import would be unused on a stripped profile, and an
    // unused import is a build failure for a downstream `-D warnings` consumer. Both groups are
    // here because both are the same rule — focus and key-release first, then the input arms that
    // route into the tree (paint, mouse, wheel, key, character).
    #[cfg(widgets_unstripped)]
    use winapi::um::winuser::{
        GetClientRect, KillTimer, SetTimer, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_ENTERSIZEMOVE,
        WM_EXITSIZEMOVE, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION,
        WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEHWHEEL, WM_MOUSELEAVE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_PAINT,
        WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS, WM_SIZE, WM_TIMER, WM_UNICHAR,
    };
    match msg {
        // The window's own painting: every control the window owns, drawn as one frame.
        //
        // # Why the top-level window paints anything at all
        //
        // The library paints every `WidgetKind` itself (`control_backend`'s one mechanism),
        // so most controls have **no native control of their own** to draw them. A mounted
        // surface gets a child `HWND` of the canvas class, but the ordinary children —
        // buttons, check boxes, labels — get none, and nothing else painted them: the window
        // showed its chrome over an empty client area, i.e. a blank white board.
        //
        // This arm is the Windows half of the window-level painter the Linux backend already
        // has; both call `render_frame_tree`, which walks the window's child list.
        // Gated with `widgets_unstripped`, like `WM_KEYUP`/`WM_SETFOCUS` below and for the same
        // reason: the body routes the message into `widget::runtime`, which `mini`/`embedded`
        // do not compile. An ungated arm is a compile error there rather than a no-op, and the
        // `_` arm still answers the message — with no tree to route to, it is the honest answer.
        #[cfg(widgets_unstripped)]
        WM_PAINT => {
            paint_window_tree(hwnd);
            0
        }
        // Painting covers the whole client area, so let it erase too. Returning non-zero
        // skips the background fill and avoids the single white frame a fresh expose would
        // otherwise flash before the tree is drawn (the canvas procedure does the same).
        WM_ERASEBKGND => 1,
        // ── Input ───────────────────────────────────────────────────────────
        //
        // The window's tree painter is also its input surface.
        //
        // # Why the window procedure routes pointer events at all
        //
        // Painting a window's controls means the *window* is where the pointer lands:
        // an ordinary control has no native `HWND` of its own to receive a click, so
        // these messages arrive here and nowhere else. The canvas procedure already
        // does this for a mounted surface; without the same arms on the window, a demo
        // whose controls were created through `create_*` had controls that were visible
        // with correct geometry and callbacks that **never ran** — nothing looked wrong,
        // which is what made it worth its own comment.
        //
        // The coordinates Win32 reports are relative to this window's client area, and
        // controls are positioned in that same space (`frame_origin` is `(0, 0)` for a
        // window), so no origin offset is applied — unlike the canvas, which sits at an
        // offset inside its parent.
        // Gated with `widgets_unstripped`, like `WM_KEYUP`/`WM_SETFOCUS` below and for the same
        // reason: the body routes the message into `widget::runtime`, which `mini`/`embedded`
        // do not compile. An ungated arm is a compile error there rather than a no-op, and the
        // `_` arm still answers the message — with no tree to route to, it is the honest answer.
        #[cfg(widgets_unstripped)]
        WM_MOUSEMOVE => {
            forward_window_mouse(hwnd, lparam, crate::platform::windows::canvas::move_phase());
            0
        }
        #[cfg(widgets_unstripped)]
        WM_LBUTTONDOWN => {
            forward_window_mouse(hwnd, lparam, MousePhase::Press);
            0
        }
        #[cfg(widgets_unstripped)]
        WM_LBUTTONUP => {
            forward_window_mouse(hwnd, lparam, MousePhase::Release);
            0
        }
        // A second click is a press with a different multiplicity, and the library's router
        // keys double-click handling off `button`'s second bit (see `event::mouse_button`).
        // Without this arm Win32's own double-click synthesis would be swallowed by
        // `DefWindowProcW` and a `Button` would simply activate twice.
        #[cfg(widgets_unstripped)]
        WM_LBUTTONDBLCLK => {
            forward_window_mouse(hwnd, lparam, MousePhase::DoubleClick);
            0
        }
        // The secondary button is a press/release pair of its own: context menus, and any
        // control that distinguishes a right-click, are unreachable without them.
        #[cfg(widgets_unstripped)]
        WM_RBUTTONDOWN => {
            forward_window_mouse(hwnd, lparam, MousePhase::SecondaryPress);
            0
        }
        #[cfg(widgets_unstripped)]
        WM_RBUTTONUP => {
            forward_window_mouse(hwnd, lparam, MousePhase::SecondaryRelease);
            0
        }
        // The wheel is a *screen*-relative point plus a signed delta in `wParam`'s high word
        // (`GET_WHEEL_DELTA_WPARAM`), not a client point in `lParam`. Both halves are decoded
        // in `forward_window_wheel`, which is also where the `WHEEL_DELTA`-multiples rule is
        // applied — a scroll area needs the direction, not the raw tick count.
        #[cfg(widgets_unstripped)]
        WM_MOUSEWHEEL => {
            forward_window_wheel(hwnd, wparam, lparam, false);
            0
        }
        // A horizontal wheel is its own Win32 message. Before this arm the component was
        // handed to `DefWindowProcW` and lost, so no window-hosted control could pan
        // horizontally with a tilt wheel or a trackpad's sideways gesture.
        #[cfg(widgets_unstripped)]
        WM_MOUSEHWHEEL => {
            forward_window_wheel(hwnd, wparam, lparam, true);
            0
        }
        // A hover highlight has to be cleared when the pointer leaves, or it sticks.
        #[cfg(widgets_unstripped)]
        WM_MOUSELEAVE => {
            if let Some(window_id) = window_widget_for(hwnd) {
                // The point is only carried into the `MouseLeave` the router delivers, and
                // the pointer has already left the client area, so zero is the honest
                // coordinate rather than a stale one.
                //
                // The leave is **routed**, not applied to the tree globally. An
                // unconditional `clear_hover` would also drop the highlight of a control
                // the pointer is still inside on a *canvas* child — a mixed window has
                // both, and the window's leave fires when the pointer moves from the
                // window into the canvas. So the same event a move would produce is
                // dispatched here, and only the widget that actually loses the pointer
                // clears its hover.
                let leave = crate::event::Event::MouseLeave { pos: crate::core::Point::new(0, 0) };
                crate::widget::runtime::dispatch_pointer_event(
                    window_id,
                    &leave,
                    crate::core::Point::new(0, 0),
                );
                invalidate_window(hwnd);
            }
            0
        }
        // Keys go to whatever the pointer router focused, so typing reaches a field the
        // user clicked rather than always the window. Tab is forwarded too, which is how
        // focus moves between controls.
        //
        // Tab is handled here rather than by the shared dispatch for the reason
        // `windows::canvas::forward_key` records: it is not a printable character, so
        // sending it to a widget is a no-op and the user could never leave the first
        // control. The canvas learned this first and the window did not, so the very
        // keyboard the window gives focus to could not be used to leave it.
        #[cfg(widgets_unstripped)]
        WM_KEYDOWN => {
            if let Some(window_id) = window_widget_for(hwnd) {
                const VK_TAB: u32 = 0x09;
                const WIDGET_SHIFT: u32 = 1;
                if wparam as u32 == VK_TAB {
                    let forward = super::canvas::current_modifiers() & WIDGET_SHIFT == 0;
                    crate::widget::window::focus_next_in_window(forward);
                    invalidate_window(hwnd);
                    return 0;
                }
                let event = crate::event::Event::KeyPress {
                    key: super::framework_key(wparam as u32),
                    modifiers: super::canvas::current_modifiers(),
                };
                // Inline, matching this arm's existing dependencies exactly: `key_target_for_id`
                // would be a second `widget::runtime` reference here, and on a stripped profile
                // (where that module does not exist) it would add an error rather than share one.
                let target = crate::widget::runtime::focused_widget().unwrap_or(window_id);
                if crate::widget::runtime::dispatch_event(target, &event) {
                    invalidate_window(hwnd);
                }
            }
            0
        }
        // The key came back up.
        //
        // # Why the release half has to be forwarded
        //
        // `Event::KeyRelease` is part of the published event contract — it has a constructor, a
        // harness helper and a `shortcut::Modifiers` accessor — but **no backend produced it**: the
        // only construction site in the crate was `src/test/harness.rs`, which is a *production*
        // module, so the producer gate counted it and the variant looked reachable. A control that
        // tracks a held key (push-to-talk, hold-to-repeat, a game-style input) could therefore never
        // learn the key was let go. `WM_KEYUP` is Win32's release message; forwarding it is what
        // makes the variant reachable from a real keyboard.
        //
        // The target is resolved through `key_target_for`, the same helper the press arm uses, so a
        // release is delivered to the same control the press went to — the two cannot drift.
        //
        // Gated with `widgets_unstripped` for the same reason the press arm's body is: this arm
        // needs `widget::runtime` and the canvas's modifier reader, neither of which a stripped
        // profile compiles.
        #[cfg(widgets_unstripped)]
        WM_KEYUP => {
            if let Some(target) = key_target_for(hwnd) {
                let event = crate::event::Event::KeyRelease {
                    key: super::framework_key(wparam as u32),
                    modifiers: super::canvas::current_modifiers(),
                };
                if crate::widget::runtime::dispatch_event(target, &event) {
                    invalidate_window(hwnd);
                }
            }
            0
        }
        // The user changed a system setting: theme, an accessibility switch, the DPI.
        //
        // # Why this arm exists (P-208 / P-302)
        //
        // The style layer watches `environment_notify`'s revision, and the shared environment
        // cache drops a reading when that revision moves. Nothing on Win32 advanced it, so a
        // change was noticed only by the 250 ms derived poll and a cached fact could not be
        // invalidated early at all. Win32 broadcasts this message to every top-level window, so
        // this is the notification source the caches were waiting for.
        //
        // Every `WM_SETTINGCHANGE` bumps the revision rather than filtering on `wParam`: a
        // spurious bump costs one re-read of a few registry values on the next poll, while
        // guessing which setting names matter would silently miss a change. The arm is not gated
        // on `widgets_unstripped` because it touches no `widget::runtime` state.
        WM_SETTINGCHANGE => {
            crate::platform::profile::notify_environment_changed();
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // The window moved to a monitor with a different DPI (G-604).
        //
        // What this actually does: `notify_environment_changed` bumps the process-wide
        // environment revision, which drops every `EnvironmentFactCache` slot — including
        // `DPI_SCALE_CACHE` — so the next `dpi_scale_factor()` call re-queries `LOGPIXELSX`
        // instead of serving the stale reading for up to a second.
        //
        // What it does **not** do: the library has no per-monitor DPI propagation. `LayoutContext`
        // keeps its `layout_scale` at `1.0`, and `publish_dpi_change_if_needed` is a host-facing
        // helper rather than something this arm calls. A host that needs to re-layout at the new
        // scale must read `dpi_scale_factor()` and re-apply its layout. Per-monitor DPI is
        // therefore an explicit limitation, not a mechanism this comment can claim (T3-08).
        //
        // The suggested rectangle in `lParam` is deliberately not applied here: the window
        // manager already moved the window, and resizing from this arm would fight a host that
        // positions its own windows.
        WM_DPICHANGED => {
            crate::platform::profile::notify_environment_changed();
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // The **character** the key produced, which `WM_KEYDOWN` cannot supply.
        //
        // # Why forwarding `WM_KEYDOWN` was not enough
        //
        // `wParam` of `WM_KEYDOWN` is a *virtual-key code*: `0x41` for A, but `0x31` for the
        // digit `1`, `0xBE` for `.`, `0xBB` for `+`. A text control that receives those as
        // characters prints a row of unrelated Latin letters for a typed number, and IME,
        // dead keys and any non-Latin layout (`VK_PROCESSKEY` = 0xE5) produce nothing at all.
        //
        // Win32 translates the key into a character and reposts it as `WM_CHAR` (and
        // `WM_UNICHAR` for `WM_UNICHAR`-aware windows), which is the message a text control
        // must consume. `TranslateMessage` in the run loop is what performs the translation,
        // and the canvas procedure had the same gap — see `canvas::forward_char`.
        #[cfg(widgets_unstripped)]
        WM_IME_STARTCOMPOSITION => {
            // P-201: the same bridge the canvas uses. A window's own tree painter hosts editable
            // controls too, and an IME message delivered to the toplevel must reach the focused
            // control rather than dead-ending at `DefWindowProcW`.
            super::canvas::ime_composition_begin(hwnd);
            0
        }
        #[cfg(widgets_unstripped)]
        WM_IME_COMPOSITION => {
            super::canvas::ime_composition(hwnd, lparam);
            0
        }
        #[cfg(widgets_unstripped)]
        WM_IME_ENDCOMPOSITION => {
            super::canvas::ime_composition_begin(hwnd);
            0
        }
        #[cfg(widgets_unstripped)]
        WM_CHAR | WM_UNICHAR => {
            if let Some(window_id) = window_widget_for(hwnd) {
                forward_window_char(hwnd, window_id, wparam as u32);
            }
            0
        }
        // The window regained the OS keyboard (the user alt-tabbed back, or clicked it).
        //
        // # Why clearing on `WM_KILLFOCUS` needs this inverse
        //
        // `WM_KILLFOCUS` below reports `Focused(false)` for the window so a control stops drawing
        // its focus ring and blinking a caret while another application has the keyboard. Nothing
        // reported it **back**: after alt-tabbing away and returning, the library still believed no
        // control was focused, so the ring and caret stayed gone and — worse — `WM_KEYDOWN` fell
        // back to `focused_widget().unwrap_or(window_id)`, silently routing every keystroke to the
        // window instead of the field the user had been typing into. The fix is the exact inverse: a
        // `Focused(true)` for the window, which is what `WM_KILLFOCUS` took away.
        //
        // The control the user was editing is not re-derived here. `WM_KILLFOCUS` clears only the
        // *window's* fact; the per-control owner is cleared by the same runtime call the ring reads
        // (`StateFact::Focused(false)` is reported for the window, and `focus_widget` is re-entered
        // by the next press). Reporting the window's own fact back is what this arm owes its
        // counterpart — inventing a control to focus would be guessing at state the library owns.
        // Gated with `widgets_unstripped`, like every other arm that talks to `widget::runtime`:
        // that module does not exist in `mini`/`embedded`, so an ungated arm is a compile error
        // there rather than a no-op. `WM_KILLFOCUS` below had the same gap.
        #[cfg(widgets_unstripped)]
        WM_SETFOCUS => {
            if let Some(window_id) = window_widget_for(hwnd) {
                crate::widget::runtime::report_state(
                    window_id,
                    crate::widget::runtime::StateFact::Focused(true),
                );
                invalidate_window(hwnd);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // The window lost the OS keyboard (the user clicked another application).
        //
        // # Why the library must be told
        //
        // The library tracks focus in `widget::runtime` so a caret and a focus ring have one
        // owner. `SetFocus` on the window is what *gives* it that keyboard (see the click arm),
        // and nothing gave it back: after alt-tabbing away, the last control stayed focused and
        // kept drawing its focus ring and blinking its caret while the keystrokes went to
        // another process. Clearing here is the exact inverse of the `SetFocus` above.
        // Gated with `widgets_unstripped`: see the `WM_SETFOCUS` arm above for why an arm that
        // calls `widget::runtime` cannot exist in a stripped profile.
        #[cfg(widgets_unstripped)]
        WM_KILLFOCUS => {
            if let Some(window_id) = window_widget_for(hwnd) {
                crate::widget::runtime::report_state(
                    window_id,
                    crate::widget::runtime::StateFact::Focused(false),
                );
                invalidate_window(hwnd);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // The user resized the window (or the window manager did). Report the new client
        // size so the host can re-run its layout: without this a window resized by the
        // user kept every child at the geometry it had for the previous size, because
        // nothing else tells the library the window changed.
        //
        // # The id must be the *registry* id, and this arm was the one that forgot
        //
        // `widget_id_by_native_handle` answers with the id `bind_native_handle` stamped
        // into `GWLP_USERDATA`, and `create_window` stamps the **platform** id — the one
        // `WindowsPlatformState::create_widget` allocated, starting again at 1. The widget
        // tree the layout walks is keyed by **registry** id. Every other window message
        // performs the second hop through `window_widget_for` (`WM_KILLFOCUS`, the mouse
        // arms, `paint_target_for`); this arm did not, so it handed
        // `crate::queue_resize_trigger` a platform id.
        //
        // The two id spaces are both allocated from small integers, so for a plain
        // single-window application they happen to **coincide** and the mistake is
        // invisible — which is exactly why it survived. As soon as the first platform
        // window is not also the first registry widget, the platform id names either
        // nothing or, worse, an unrelated live widget. `queue_resize_trigger` refuses an
        // id that is not `is_mounted` and returns `false`; that `false` used to be
        // discarded here, so the resize disappeared with no error at any log level — the
        // identical silent no-op the GTK backend documents having fixed in
        // `linux/platform_impl.rs` ("reporting the platform id made every resize a silent
        // no-op").
        //
        // `window_widget_for` is that fix, and the failure is now reported rather than
        // swallowed: a resize that cannot be attributed to a widget is a defect in the
        // host's window set-up, not a routine no-op.
        // Gated with `widgets_unstripped` for the reason the mouse arms above are: the body's
        // first call is `window_widget_for`, which resolves through `widget::runtime`.
        #[cfg(widgets_unstripped)]
        WM_SIZE => {
            if let Some(widget_id) = unsafe { window_widget_for(hwnd) } {
                let mut rect =
                    winapi::shared::windef::RECT { left: 0, top: 0, right: 0, bottom: 0 };
                // SAFETY: `hwnd` is the window this procedure was called for, and
                // Win32 fills the RECT we hand it. A failure leaves the zeros, which
                // are rejected below rather than reported as a size.
                if unsafe { GetClientRect(hwnd, &mut rect) } != 0 {
                    let width = (rect.right - rect.left).max(0) as u32;
                    let height = (rect.bottom - rect.top).max(0) as u32;
                    if width > 0
                        && height > 0
                        && !crate::queue_resize_trigger(widget_id, width, height)
                    {
                        log::warn!(
                            "[windows] WM_SIZE for widget {widget_id} ({width}x{height}) was not \
                             accepted by the backend; the window layout did not re-run"
                        );
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // ── The OS modal move/size loop ───────────────────────────────────────
        //
        // See `FRAME_HEARTBEAT_TIMER_ID` for why the heartbeat exists and why it is a timer. The
        // pair brackets the modal loop, and the timer is created *for the window being dragged*, so
        // the loop's own pump delivers its `WM_TIMER` to this procedure.
        #[cfg(widgets_unstripped)]
        WM_ENTERSIZEMOVE => {
            let interval = crate::platform::types::FRAME_INTERVAL_MS as u32;
            // SAFETY: `hwnd` is the window this procedure was called for, and a null callback asks
            // Win32 for the message-based timer whose `WM_TIMER` arrives here.
            let started = unsafe { SetTimer(hwnd, FRAME_HEARTBEAT_TIMER_ID, interval, None) };
            if started == 0 {
                log::warn!(
                    "[windows] could not start the frame heartbeat for hwnd {hwnd:?}; a drag will \
                     not drain until the mouse is released"
                );
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        #[cfg(widgets_unstripped)]
        WM_EXITSIZEMOVE => {
            // SAFETY: `hwnd` is the window the timer was created for, so this kills the timer this
            // procedure started. Killing an id that is not running is a documented no-op.
            unsafe { KillTimer(hwnd, FRAME_HEARTBEAT_TIMER_ID) };
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // Any other timer id belongs to somebody else and falls through to `DefWindowProcW`.
        #[cfg(widgets_unstripped)]
        WM_TIMER if wparam == FRAME_HEARTBEAT_TIMER_ID => {
            drive_frame_in_modal_loop();
            0
        }
        WM_COMMAND => {
            let command_id = (wparam & 0xFFFF) as u32;
            let notify_code = ((wparam >> 16) & 0xFFFF) as u32;
            if let Some(platform) = notify::platform_for_window(hwnd) {
                if let Ok(map) = platform.menu_state.control_command_to_widget.lock() {
                    if let Some(widget_id) = map.get(&command_id).copied() {
                        if notify::enqueue_control_notify_event(platform, widget_id, notify_code) {
                            return 0;
                        }
                    }
                }
                // A native control whose id was not stamped by `SetWindowLongPtrW` still
                // identifies itself through the `HWND` in `lParam`, which is what
                // `GetDlgCtrlID` reads back. Kept as the fallback for a control the host
                // created itself and handed to this backend.
                if lparam != 0 {
                    let hwnd_from = lparam as HWND;
                    // SAFETY: `lparam` carries a control HWND for a command from a window this backend created.
                    let fallback_command_id = unsafe { GetDlgCtrlID(hwnd_from) } as u32;
                    if fallback_command_id != 0 {
                        if let Ok(map) = platform.menu_state.control_command_to_widget.lock() {
                            if let Some(widget_id) = map.get(&fallback_command_id).copied() {
                                if notify::enqueue_control_notify_event(
                                    platform,
                                    widget_id,
                                    notify_code,
                                ) {
                                    return 0;
                                }
                            }
                        }
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // `WM_NOTIFY` is the common-controls route: a ListView scrolls, a TreeView expands, a
        // Tab control is asked for its new page. Nothing in this backend posts it, because the
        // library paints every control and no native common control exists — but a host that
        // puts one of its *own* native controls in a window this backend owns still reaches
        // here, and this is the arm that turns it into a library trigger.
        WM_NOTIFY => {
            if let Some(platform) = notify::platform_for_window(hwnd) {
                let hdr = lparam as *const NMHDR;
                if !hdr.is_null() {
                    // SAFETY: `hdr` is the `NMHDR` at the start of a `WM_NOTIFY` payload, checked non-null above.
                    let hwnd_from = unsafe { (*hdr).hwndFrom };
                    // SAFETY: same checked non-null `NMHDR`.
                    let notify_code = unsafe { (*hdr).code };
                    if let Some(widget_id) =
                        // SAFETY: `hwnd_from` is live and `platform` was resolved for this thread.
                        unsafe { platform.widget_id_by_native_handle(hwnd_from) }
                    {
                        if let Some(kind) =
                            platform.state.kind_of(widget_id).and_then(|widget_kind| {
                                notify::notify_kind_for_widget(widget_kind, notify_code)
                            })
                        {
                            if let Ok(mut events) = platform.menu_state.pending_widget_events.lock()
                            {
                                events.push_back(WidgetTriggerEvent { widget_id, kind });
                            }
                            return 0;
                        }
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // Win32 has no `SetWindowMinSize` API: the minimum is enforced by writing
        // `ptMinTrackSize` into the MINMAXINFO the system passes before a resize or
        // maximise. The maximum uses the same message's `ptMaxTrackSize` (P-206).
        // Returning 0 here after filling it in tells the system the constraint was
        // applied.
        WM_GETMINMAXINFO => {
            if let Some(platform) = notify::platform_for_window(hwnd) {
                if let Some(widget_id) = unsafe { platform.widget_id_by_native_handle(hwnd) } {
                    let min = platform.state.window_min_size(widget_id);
                    let max = platform.state.window_max_size(widget_id);
                    if (min.is_some() || max.is_some()) && !lparam_is_null(lparam) {
                        let info = lparam as *mut winapi::um::winuser::MINMAXINFO;
                        // SAFETY: Win32 passes a valid MINMAXINFO pointer in
                        // lParam for WM_GETMINMAXINFO for the duration of the
                        // call; we only write into it.
                        unsafe {
                            if let Some((min_w, min_h)) = min {
                                (*info).ptMinTrackSize.x = min_w as i32;
                                (*info).ptMinTrackSize.y = min_h as i32;
                            }
                            if let Some((max_w, max_h)) = max {
                                (*info).ptMaxTrackSize.x = max_w as i32;
                                (*info).ptMaxTrackSize.y = max_h as i32;
                            }
                        }
                        return 0;
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        #[cfg(widgets_unstripped)]
        WM_MOVE => {
            // The low/high words of `lParam` are the new client origin in screen coordinates.
            // Both the typed `Moved` trigger (layout re-run) and the point-carrying
            // notification are produced, so a host that only polls triggers and one that
            // subscribes to the window signal both hear about the same move.
            #[cfg(widgets_unstripped)]
            if let Some(window_id) = window_widget_for(hwnd) {
                let x = (lparam & 0xFFFF) as u16 as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
                crate::platform::window_control::notify_window_moved(
                    window_id,
                    crate::core::Point::new(x, y),
                );
                crate::inject_widget_trigger_event(
                    window_id,
                    crate::platform::WidgetTriggerKind::Moved,
                );
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // The window became active or inactive with respect to the desktop. This is the
        // whole-window focus fact a host paints its chrome from; `WM_SETFOCUS` above is the
        // keyboard fact for the window's own controls and is not the same thing (moving to
        // another application sends `WM_ACTIVATE` with `WA_INACTIVE`, not `WM_KILLFOCUS` to
        // every window).
        #[cfg(widgets_unstripped)]
        WM_ACTIVATE => {
            if let Some(window_id) = window_widget_for(hwnd) {
                // Both sides must have the same type: `WA_INACTIVE` is a `u16` constant from
                // `windows-sys`, while `WPARAM` is pointer-sized. Narrowing the low word to
                // `u16` keeps the comparison well typed on every Windows target.
                let active = (wparam & 0xFFFF) as u16 != WA_INACTIVE;
                crate::platform::window_control::notify_window_focus(window_id, active);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        // The user asked to close the window, by the title bar's X or the system menu.
        //
        // # Why this is not left to `DefWindowProcW`
        //
        // The default handler calls `DestroyWindow`, which reaches the library only as a
        // `WM_DESTROY` — a message with no widget identity attached. The window therefore
        // closed without its `on_close` callbacks running, while a programmatic
        // `WindowHandle::close` did run them, so the two paths disagreed about what closing
        // a window means. `crate::close_widget` is that one path (`BaseWidget::closed`),
        // documented as "the signal is the one path a close is announced on, so there is no
        // second table to keep in step" — routing the OS close through it is what makes the
        // statement true for both.
        //
        // `DefWindowProcW` still runs afterwards, which destroys the window and reaches
        // `WM_DESTROY` below.
        WM_CLOSE => {
            // The window still closes on a stripped profile; only the callback path is gated,
            // because running it needs the widget tree `window_widget_for` resolves through.
            #[cfg(widgets_unstripped)]
            if let Some(window_id) = window_widget_for(hwnd) {
                if !crate::platform::window_control::request_window_close(window_id) {
                    // The close was refused: returning 0 without calling `DefWindowProcW`
                    // leaves the window alive, which is exactly the veto contract.
                    return 0;
                }
                if !crate::close_widget(window_id) {
                    // The id exists in the registry (the painter found it) but carries no
                    // widget to close. Reported rather than swallowed: a close that ran no
                    // callback is exactly the silent failure this arm exists to remove.
                    log::error!(
                        "[windows] WM_CLOSE for window widget {window_id}, which is not a \
                         live widget; no close callback was run"
                    );
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DESTROY => {
            // Release the HICON this backend loaded for the window, if any. `WM_SETICON`
            // does not take ownership, so the handle would otherwise live until process
            // exit; `destroy_window_icon` forgets the entry first, so a later `destroy_widget`
            // for the same id cannot double-free it.
            if let Some(platform) = notify::platform_for_window(hwnd) {
                // SAFETY: `hwnd` is the window this procedure is being called for and is
                // therefore live; `widget_id_by_native_handle` only reads its `GWLP_USERDATA`.
                if let Some(widget_id) = unsafe { platform.widget_id_by_native_handle(hwnd) } {
                    platform.menu_state.destroy_window_icon(widget_id);
                }
            }
            // A top-level window this backend created has closed. Posting `WM_QUIT` here
            // unconditionally means the **first** window closed ends the whole message loop, so
            // any other open window stops receiving input and paint messages even though it is
            // still on screen. The quit is therefore tied to the *last* window leaving: the count
            // is decremented here, and `WM_QUIT` is posted only when it reaches zero, which is the
            // convention Win32 itself uses for a multi-window application.
            //
            // A window created by the host's own class, or a canvas child, never increments the
            // count and so is not part of this decision — those are not windows whose lifetime
            // this backend owns.
            if super::types::release_library_window() == 0 {
                PostQuitMessage(0);
            }
            0
        }
        // The window is being torn down, whoever asked for it (the title-bar close, a host's
        // `DestroyWindow`, or the process exiting). Forget the backend association here so a
        // recycled `HWND` cannot be routed to this backend, and so a window that outlives a
        // dropped `WindowsPlatform` never resolves to freed state.
        WM_NCDESTROY => {
            // A window can be destroyed outside `destroy_widget` (a host's own `DestroyWindow`,
            // or a parent taking a child down). Release the id → HWND entry and the a11y handle
            // registration while the window still carries its id, so the backend cannot keep
            // handing out a handle Win32 has reclaimed — the stale-entry failure
            // `unbind_native_handle` documents.
            if let Some(platform) = notify::platform_for_window(hwnd) {
                // SAFETY: `hwnd` is the window this procedure is being called for and is still
                // readable during WM_NCDESTROY; the helper only reads `GWLP_USERDATA`.
                if let Some(widget_id) = unsafe { platform.widget_id_by_native_handle(hwnd) } {
                    if let Ok(mut handles) = platform.menu_state.handles.lock() {
                        if handles.get(&widget_id).copied() == Some(hwnd as usize) {
                            handles.remove(&widget_id);
                        }
                    }
                    platform.a11y_bridge.unregister_handle(widget_id);
                }
            }
            notify::unregister_window_platform(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Paints a window's whole widget tree into its client area.
///
/// # Why the top-level window paints at all
///
/// Since 2.0 the library paints **every** `WidgetKind` itself, so a control created with
/// `create_button` / `create_checkbox` / … has no native Win32 control behind it. The only
/// Windows painter used to be the canvas child window that `mount_surface` creates, so a
/// window whose children were created through the ordinary `create_*` path — every control
/// in `demo/control` and `demo/finance` — had nothing drawing them and showed a blank
/// client area.
///
/// This is the Windows counterpart of the window-content painter the Linux backend has: a
/// mounted surface (a child `HWND`) still paints itself, and the tree painter here covers
/// everything that has no surface of its own. A window may therefore mix both kinds.
///
/// # The id translation, and why both hops are needed
///
/// Win32 hands this procedure **its own** `HWND`. Resolving what to draw therefore takes
/// two steps, in this order:
///
/// 1. `HWND` → the id the platform knows it by (`widget_id_by_native_handle`);
/// 2. that id → the widget-registry id (`widget_id_for_host_window`), which is the id the
///    tree lives under.
///
/// Skipping a hop would look up an id that addresses no widget and draw nothing — a
/// silently blank window, which is the failure this function exists to remove.
#[cfg(all(target_os = "windows", widgets_unstripped))]
///
/// # Safety
/// Must run on the thread that owns `hwnd`; `hwnd` must be a live window this backend created.
unsafe fn paint_window_tree(hwnd: HWND) {
    use winapi::um::winuser::{BeginPaint, EndPaint, PAINTSTRUCT};

    let mut paint: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut paint);

    let Some((width, height)) = super::canvas::client_size(hwnd) else {
        EndPaint(hwnd, &paint);
        return;
    };
    if let Some(widget_id) = paint_target_for(hwnd) {
        // `render_frame_tree`, and **not** `render_frame_cached`.
        //
        // # Why this must walk the tree
        //
        // `render_frame_cached` bottoms out in `render_frame`, which draws **one** widget —
        // the root — and never touches `direct_children_of`. On this backend an ordinary
        // control (`create_button`, `create_label`, …) has no native control of its own and
        // is not a mounted surface either, so the window's own painter is the *only* thing
        // that can draw it. Asking for the root's single-widget frame therefore blitted the
        // window's background and chrome over an otherwise empty client area: exactly the
        // blank white board this arm exists to remove.
        //
        // This was a real defect, not a hypothetical one: the comment above this arm already
        // claimed "both call `render_frame_tree`, which walks the window's child list" while
        // the code called something that does not. The Linux backend
        // (`linux/platform_impl.rs`, the `connect_draw` window painter) is the working
        // reference and calls this same function.
        //
        // # Why the cached entry point is used
        //
        // `render_frame_tree_cached_shared` keys on the renderable epoch, so an expose that is
        // not a content change (an occlusion change, a live-resize notification) reuses the last
        // frame instead of re-rasterising the whole tree. The epoch is captured *before* painting,
        // so a repaint a control requests while drawing still belongs to the next frame — stale
        // bytes cannot survive a content change. The macOS window painters use this same entry
        // point; re-rasterising would only be slow, and correctness of what is on screen is
        // preserved by the epoch. The clear colour must cover the client area, which
        // `render_frame_tree`'s own `begin_frame(clear)` does — and it does so even when no child
        // paints.
        let Some(frame) = crate::widget::runtime::render_frame_tree_cached_shared(
            widget_id,
            crate::core::Size::new(width, height),
            crate::core::Color::WHITE,
        ) else {
            // Not an error: a window whose association was torn down between the expose and
            // this call has nothing to present, and the `WM_ERASEBKGND` arm already left the
            // background filled. Reported at debug so a blank window is still diagnosable.
            log::debug!("[windows] WM_PAINT: widget id={widget_id} produced no frame to present");
            EndPaint(hwnd, &paint);
            return;
        };
        super::canvas::blit_frame(hdc, width, height, &frame);
    }

    EndPaint(hwnd, &paint);
}

/// The widget-registry id of the window whose client area `hwnd` is.
///
/// Extracted from [`paint_target_for`] because the input arms need the same resolution:
/// a `WM_MOUSEMOVE` and a `WM_PAINT` for the same window must agree on which widget tree
/// they name, and two copies of a two-hop translation is how they would stop agreeing.
///
/// `hwnd` → platform id → widget-registry id, in that order. Win32 hands every callback
/// the `HWND`, the backend binds `HWND`s against **platform** ids, and the tree is keyed by
/// **registry** id, so both hops are required.
#[cfg(all(target_os = "windows", widgets_unstripped))]
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn window_widget_for(hwnd: HWND) -> Option<u64> {
    crate::widget::runtime::widget_id_for_host_window(widget_id_by_native_handle(hwnd)?)
}

/// Number of top-level windows this backend has created and that are still alive.
///
/// # Why a process-wide counter and not a field
///
/// `wnd_proc` is a bare `extern "system"` callback with no `self`; the only way it can learn how
/// many windows remain is process-wide state. It is incremented by
/// [`WindowsPlatform::create_window`](super::platform_impl::WindowsPlatform) exactly once per
/// library window, and decremented by the `WM_DESTROY` arm as each one closes.
///
/// The count is what turns "a window was destroyed" into "the *last* window was destroyed":
/// posting `WM_QUIT` on every `WM_DESTROY` ended the message loop while other windows were still
/// open, so the survivors stopped processing input and paint messages. Only the transition to zero
/// is a quit.
#[cfg(target_os = "windows")]
static LIVE_LIBRARY_WINDOWS: core::sync::atomic::AtomicUsize =
    core::sync::atomic::AtomicUsize::new(0);

/// Records that this backend created one more top-level window.
#[cfg(target_os = "windows")]
pub(crate) fn register_library_window() {
    LIVE_LIBRARY_WINDOWS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
}

/// Records that one top-level window closed, returning how many remain.
#[cfg(target_os = "windows")]
#[allow(deprecated)]
// `fetch_update` is deprecated as of Rust 1.99 in favour of `try_update`, but this crate's MSRV is
// 1.88 and `try_update` does not exist there. The deprecation is a rename with identical
// semantics, so allowing it is what keeps one source file compiling on both the MSRV and current
// toolchains.
pub(crate) fn release_library_window() -> usize {
    use core::sync::atomic::Ordering;
    // `fetch_update` with a floor at zero keeps a redundant `WM_DESTROY` (Win32 may deliver the
    // message more than once for one window in some teardown paths) from underflowing the counter,
    // which would otherwise wrap to `usize::MAX` and make the loop believe windows were still open.
    // On success the *previous* value is returned, so the remaining count is one less than that.
    match LIVE_LIBRARY_WINDOWS
        .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| Some(n.saturating_sub(1)))
    {
        Ok(previous) => previous.saturating_sub(1),
        Err(_) => 0,
    }
}

/// The widget a key message for `hwnd` should be delivered to.
///
/// # Why press and release must share this
///
/// A release that went to a different control than its press would be worse than no release: a
/// control that tracks a held key would never clear it. Spelling the resolution once — focused
/// control if there is one, otherwise the window — is what makes the two arms agree by
/// construction rather than by two copies that happen to match today.
///
/// Gated with `widgets_unstripped` because its only callers are, and `widget::runtime` does not
/// exist in a stripped profile.
#[cfg(all(target_os = "windows", widgets_unstripped))]
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn key_target_for(hwnd: HWND) -> Option<u64> {
    window_widget_for(hwnd).map(key_target_for_id)
}

/// [`key_target_for`] from an already-resolved window id.
#[cfg(all(target_os = "windows", widgets_unstripped))]
fn key_target_for_id(window_id: u64) -> u64 {
    crate::widget::runtime::focused_widget().unwrap_or(window_id)
}

/// The platform's own id for `hwnd`, or `None` when this backend did not create it.
#[cfg(all(target_os = "windows", widgets_unstripped))]
///
/// # Safety
/// `hwnd` must be a live window handle whose backend association is still recorded.
unsafe fn widget_id_by_native_handle(hwnd: HWND) -> Option<u64> {
    if hwnd.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees a live handle; `GetWindowLongPtrW` reads one
    // pointer-sized word and does not dereference it. The marker is written by
    // `bind_native_handle`, so this needs no backend registry at all — a message for a window
    // whose backend has already been dropped still answers safely instead of dereferencing
    // freed state.
    let marker = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    (marker != 0).then_some(marker as u64)
}

/// Marks `hwnd`'s whole client area as needing a repaint.
#[cfg(all(target_os = "windows", widgets_unstripped))]
///
/// # Safety
/// `hwnd` must be a live window handle.
unsafe fn invalidate_window(hwnd: HWND) {
    // Narrow the invalidation to the damage the dispatch just recorded when the runtime can
    // name it. A key press or a hover crossing one control used to invalidate the whole client
    // area, so `WM_PAINT` re-converted and re-blitted every pixel of a 4K window (PL-01).
    if let Some(window_id) = window_widget_for(hwnd) {
        if let Some(rect) = crate::widget::runtime::tree_dirty_union(window_id) {
            let clip = winapi::shared::windef::RECT {
                left: rect.x,
                top: rect.y,
                right: rect.x.saturating_add(rect.width as i32),
                bottom: rect.y.saturating_add(rect.height as i32),
            };
            // SAFETY: `clip` is a valid `RECT` for the duration of the call, and `hwnd` is a
            // live window handle per this function's contract.
            winapi::um::winuser::InvalidateRect(hwnd, &clip, 0);
            return;
        }
    }
    // SAFETY: a null `RECT` invalidates the entire client area, which is intended.
    winapi::um::winuser::InvalidateRect(hwnd, std::ptr::null(), 0);
}

#[cfg(all(target_os = "windows", widgets_unstripped))]
use crate::platform::MousePhase;

/// Translates a Win32 mouse message on a **window** into a widget event and delivers it.
///
/// # Coordinate space, and why the window is not offset
///
/// The low and high words of `lparam` hold client-area coordinates, and a child control's
/// geometry is in that same window-relative space, so the point is used as Win32 reports
/// it. The **window widget itself** carries its screen position (`demo/control`'s window is
/// at `x: 100, y: 100`), because that is the geometry it was created with and a window has
/// no parent to be relative to.
///
/// Those are two different spaces in one tree, which is why [`crate::widget::runtime::widget_at`]
/// treats a root as a container rather than testing it against its own bounds: the root's
/// rectangle describes where the OS put the window, and the point describes where the
/// pointer is inside it. Asking the root to contain a client point is the mismatch that
/// made every click miss.
///
/// # Routing
///
/// `dispatch_pointer_event` hit-tests the point against the window's child tree, so a click
/// on a button reaches that button. Child geometry is window-relative, which is the space
/// `position` is already in.
#[cfg(all(target_os = "windows", widgets_unstripped))]
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn forward_window_mouse(hwnd: HWND, lparam: isize, phase: MousePhase) {
    use crate::core::Point;
    let Some(window_id) = window_widget_for(hwnd) else {
        return;
    };
    let client_x = (lparam & 0xFFFF) as u16 as i16 as i32;
    let client_y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
    // Client coordinates, with **no** window offset.
    //
    // A window's own geometry holds the `x`/`y` the caller asked the operating system
    // for, while its children are placed in client coordinates — two different spaces, as
    // `widget::runtime::frame_origin` documents for the painter. A child therefore sits at
    // exactly the client point Win32 reports, and the root is the widget whose bounds do
    // not describe that space at all.
    let position = Point::new(client_x, client_y);
    let modifiers = crate::platform::windows::canvas::current_modifiers();
    let event = match phase {
        MousePhase::Press => {
            crate::event::Event::mouse_press_with(position.x, position.y, MOUSE_PRIMARY, modifiers)
        }
        MousePhase::Release => {
            crate::event::Event::MouseRelease { pos: position, button: MOUSE_PRIMARY, modifiers }
        }
        MousePhase::Drag | MousePhase::Move => crate::event::Event::MouseMove { pos: position },
        MousePhase::SecondaryPress => crate::event::Event::mouse_press_with(
            position.x,
            position.y,
            crate::event::mouse_button::SECONDARY,
            modifiers,
        ),
        MousePhase::SecondaryRelease => crate::event::Event::MouseRelease {
            pos: position,
            button: crate::event::mouse_button::SECONDARY,
            modifiers,
        },
        MousePhase::DoubleClick => crate::event::Event::mouse_double_click(
            position.x,
            position.y,
            MOUSE_PRIMARY,
            modifiers,
        ),
    };
    let hover_before = if matches!(phase, MousePhase::Move) {
        crate::widget::runtime::hovered_widget()
    } else {
        None
    };
    let delivered = crate::widget::runtime::dispatch_pointer_event(window_id, &event, position);
    if matches!(phase, MousePhase::Drag | MousePhase::Move) {
        // The request is consumed by the event it produces, so it must be re-issued on
        // every move — without it the leave message never arrives and hover sticks.
        let mut track: winapi::um::winuser::TRACKMOUSEEVENT = std::mem::zeroed();
        track.cbSize = std::mem::size_of::<winapi::um::winuser::TRACKMOUSEEVENT>() as u32;
        track.dwFlags = winapi::um::winuser::TME_LEAVE;
        track.hwndTrack = hwnd;
        winapi::um::winuser::TrackMouseEvent(&mut track);
    }
    if delivered {
        // Any button press can move focus to a nested control, so the window keeps the
        // keyboard and subsequent keys are delivered here. A right-click counts: the
        // library's router focuses whatever it hits regardless of button.
        if matches!(phase, MousePhase::Press | MousePhase::SecondaryPress | MousePhase::DoubleClick)
        {
            winapi::um::winuser::SetFocus(hwnd);
        }
        // See `windows::canvas::forward_mouse`: an unchanged hover target owes no repaint.
        let hover_changed = !matches!(phase, MousePhase::Move)
            || hover_before != crate::widget::runtime::hovered_widget();
        if hover_changed {
            invalidate_window(hwnd);
        }
    }
}

/// The library's button number for the primary (left) button.
///
/// Spelled once here rather than as a bare `1` at each construction site: the value is
/// [`crate::event::mouse_button::PRIMARY`], and a raw `1` next to a named `SECONDARY`
/// reads as if the two came from different conventions.
#[cfg(all(target_os = "windows", widgets_unstripped))]
const MOUSE_PRIMARY: u32 = crate::event::mouse_button::PRIMARY;

/// Translates a `WM_MOUSEWHEEL`/`WM_MOUSEHWHEEL` into a widget wheel event and delivers it.
///
/// # Why this is not `forward_window_mouse`
///
/// Win32 packs the wheel message differently from a pointer message in two ways, and both
/// matter:
///
/// 1. the delta is the **high word of `wParam`**, signed, in multiples of `WHEEL_DELTA`
///    (120) — `lParam` holds no wheel data at all; and
/// 2. the point in `lParam` is in **screen** coordinates, not client ones, because Win32
///    delivers the wheel to the focused window wherever the pointer happens to be.
///
/// Decoding the delta as pixels would make one notch scroll 120 lines, and skipping the
/// `ScreenToClient` conversion would scroll whatever control sits at the pointer's *screen*
/// position, which is normally a different control (or none) entirely.
///
/// `horizontal` selects the axis: `WM_MOUSEWHEEL` is vertical and its sign is inverted
/// because a positive Win32 value means "away from the user"; `WM_MOUSEHWHEEL` is horizontal
/// and already matches the widget convention (positive x = content moves right). Both axes
/// use the same [`crate::event::Event::Wheel`] payload, so neither is dropped.
///
/// # Why the wheel goes to the widget under the pointer
///
/// That is what every desktop toolkit does, and it is what makes scrolling the control the
/// user is pointing at work while a text field elsewhere keeps focus. The library's router
/// already hit-tests a point against the tree, so no extra routing logic is needed here.
///
/// The division by `WHEEL_DELTA` rounds the sub-notch deltas a high-resolution or
/// touchpad-driven wheel produces to the nearest whole notch. Rounding *away* from zero
/// when the quotient is `0` is deliberate: a delta of `-1..-119` is still a scroll in that
/// direction, and discarding it would make a slow touchpad scroll do nothing at all.
#[cfg(all(target_os = "windows", widgets_unstripped))]
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn forward_window_wheel(hwnd: HWND, wparam: usize, lparam: isize, horizontal: bool) {
    use crate::core::Point;
    use winapi::um::winuser::{ScreenToClient, GET_WHEEL_DELTA_WPARAM, WHEEL_DELTA};
    let Some(window_id) = window_widget_for(hwnd) else {
        return;
    };
    // `GET_WHEEL_DELTA_WPARAM` masks and sign-extends the high word for us.
    let raw_delta = GET_WHEEL_DELTA_WPARAM(wparam);
    if raw_delta == 0 {
        return;
    }
    // The point arrives in screen space; the tree is laid out in client space.
    let mut screen = winapi::shared::windef::POINT {
        x: (lparam & 0xFFFF) as u16 as i16 as i32,
        y: ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32,
    };
    if ScreenToClient(hwnd, &mut screen) == 0 {
        return;
    }
    let position = Point::new(screen.x, screen.y);
    // The widget layer speaks in whole notches with a downward-positive / right-positive
    // convention. A positive vertical Win32 delta means "away from the user", so the sign is
    // inverted; a positive horizontal delta already means a tilt to the right, which is the
    // widget layer's positive x.
    let notches = match raw_delta / WHEEL_DELTA {
        0 if raw_delta > 0 => 1,
        0 => -1,
        whole => whole as i32,
    };
    let delta = if horizontal { Point::new(notches, 0) } else { Point::new(0, -notches) };
    let event = crate::event::Event::Wheel {
        delta,
        modifiers: crate::platform::windows::canvas::current_modifiers(),
    };
    if crate::widget::runtime::dispatch_pointer_event(window_id, &event, position) {
        invalidate_window(hwnd);
    }
}

/// Delivers a produced character to the focused widget of `window_id`.
///
/// # Why this is separate from `forward_window_mouse`'s key handling
///
/// The character comes from `WM_CHAR`/`WM_UNICHAR`, not from `WM_KEYDOWN`, and the two
/// carry different things: `WM_KEYDOWN`'s `wParam` is a virtual-key code, while this is the
/// character the key produced (see the `WM_CHAR` arm for why forwarding the code was
/// wrong). `Event::TextInput` is the event the widget layer defines for it, so a text
/// control receives the character and a non-text control ignores it.
///
/// # Which controls can be typed into is decided by the library
///
/// Nothing is filtered here: `dispatch_event` reaches the focused widget and the widget
/// decides whether a character means anything to it. That is the same contract the Linux
/// backend's key handler follows, and it keeps this backend from carrying a list of "text
/// kinds" that would drift from the widget set.
#[cfg(all(target_os = "windows", widgets_unstripped))]
///
/// # Safety
/// `hwnd` must be a live window handle this backend created; `window_id` is its resolved registry id.
unsafe fn forward_window_char(hwnd: HWND, window_id: u64, character: u32) {
    // Control characters (backspace 0x08, tab 0x09, escape 0x1B, the C0 range generally)
    // are *commands*, not text, and `WM_KEYDOWN` already delivered them as key presses.
    // Forwarding them here as `TextInput` would ask a `LineEdit` to insert a paragraph
    // mark for Enter and a literal tab character for Tab, which is not what either means.
    //
    // `VK_PROCESSKEY` (0xE5) is the IME's "I am composing" placeholder: Win32 posts it as
    // a `WM_KEYDOWN` and the real characters arrive later as `WM_CHAR`, so dropping it here
    // is correct rather than lossy.
    if character < 0x20 || character == 0x7F {
        return;
    }
    let Some(character) = char::from_u32(character) else {
        // A surrogate half or an invalid scalar. `WM_CHAR` can deliver UTF-16 code units
        // for text outside the BMP, which are not valid `char`s on their own; reporting
        // rather than guessing keeps a mojibake string out of the document.
        log::debug!(
            "[windows] WM_CHAR delivered U+{character:04X}, which is not a Unicode scalar value"
        );
        return;
    };
    let target = crate::widget::runtime::focused_widget().unwrap_or(window_id);
    // The pooled single-character entry, so a keystroke does not allocate a payload: a
    // `WM_CHAR` is always exactly one scalar value (G-606). Multi-character text still goes
    // through `Event::text_input`.
    if crate::widget::runtime::dispatch_text_char(target, character) {
        invalidate_window(hwnd);
    }
}

/// Resolves the widget-registry id whose tree this window should paint.
///
/// Both hops are done here rather than inline so the resolution has one definition, and
/// so a failure can say *which* hop failed: an unknown handle and a known handle with no
/// widget behind it are different faults, and collapsing them into one `None` is how a
/// missing association goes unnoticed.
#[cfg(all(target_os = "windows", widgets_unstripped))]
///
/// # Safety
/// `hwnd` must be a live window handle this backend created.
unsafe fn paint_target_for(hwnd: HWND) -> Option<u64> {
    let Some(host) = widget_id_by_native_handle(hwnd) else {
        log::error!("[windows] WM_PAINT for hwnd {hwnd:?}, which has no platform id bound to it");
        return None;
    };
    // `host` is the **platform** id `create_window` returned, so the registry lookup is the
    // second hop and `host` is its input. Feeding it to `widget_id_for_host_window` is not
    // the same question: that function's argument is a widget-registry id.
    match crate::widget::runtime::widget_id_for_host_window(host) {
        Some(id) => Some(id),
        None => {
            log::error!(
                "[windows] window hwnd {hwnd:?} (platform id {host}) has no widget-registry \
                 association yet; nothing to paint"
            );
            None
        }
    }
}

/// Whether the message's `lParam` is a null pointer.
///
/// Kept as a tiny helper so the `WM_GETMINMAXINFO` arm reads clearly and the
/// cast-and-compare happens in exactly one place.
#[cfg(target_os = "windows")]
fn lparam_is_null(lparam: isize) -> bool {
    lparam == 0
}
#[cfg(target_os = "windows")]
impl WindowsPlatform {
    /// Encodes `s` as a NUL-terminated UTF-16 buffer.
    ///
    /// This is the form every Win32 `*W` entry point expects (`CreateWindowExW`,
    /// `SetWindowTextW`, `MessageBoxW`, …). `String`/`&str` cannot be passed
    /// directly because Win32 wide strings are neither length-prefixed nor
    /// guarantee-terminated by Rust.
    ///
    /// `Vec` comes from `crate::compat` so this compiles under the `mini`
    /// profile, which is `no_std` and has no `std` prelude to resolve `Vec` from.
    pub fn to_wide(s: &str) -> crate::compat::Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }
    /// Returns the native window handle recorded for `id`, if any.
    ///
    /// # Why this is a map and not `GWLP_USERDATA`
    ///
    /// The two directions have different information available. Given an `HWND`, Win32 can
    /// answer "which widget is this?" through `GWLP_USERDATA` — see
    /// [`Self::widget_id_by_native_handle`], which is the direction every window procedure
    /// needs and the hot path. Given an **id**, nothing in Win32 can name the window: the
    /// association exists only because this backend created it, so it has to be remembered.
    /// That is what this map is, and it is the only per-widget side table still kept here.
    ///
    /// Only ids that were bound via [`Self::bind_native_handle`] are present; a widget id the
    /// library created without a host window has no handle and yields `None`. A poisoned map
    /// is logged and treated as `None` rather than panicking inside a message-pump callback.
    pub fn get_native_handle(&self, id: u64) -> Option<HWND> {
        #[cfg(target_os = "windows")]
        {
            match self.menu_state.handles.lock() {
                Ok(handles) => handles.get(&id).map(|&h| h as HWND),
                Err(_) => {
                    log::error!(
                        "[rust_widgets][windows] get_native_handle: handles mutex poisoned; \
                         widget id={id} cannot be resolved to its window"
                    );
                    None
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = id;
            None
        }
    }
    /// Records `hwnd` as the native window for `id`.
    ///
    /// # Both directions are recorded, and why both are needed
    ///
    /// * `GWLP_USERDATA` on the window answers "which widget is this `HWND`?" — the question
    ///   every window procedure asks, in O(1) with no lock.
    /// * `menu_state.handles` answers "which `HWND` is this widget?" — the question the
    ///   platform API asks when it is handed an id, which Win32 cannot answer at all.
    ///   See [`Self::get_native_handle`] for why that direction needs a map.
    ///
    /// Binding an id twice replaces the previous handle. A null `hwnd` is rejected: it names
    /// no window, so recording it would destroy a previously valid association.
    ///
    /// # Safety
    ///
    /// `hwnd` must be a valid window handle that stays alive for as long as it is recorded
    /// here: it is written into `GWLP_USERDATA` and stored in the id → `HWND` map, and a
    /// later `WM_*` message for it would be dispatched against the widget it names.
    #[cfg(target_os = "windows")]
    pub unsafe fn bind_native_handle(&self, id: u64, hwnd: HWND) {
        #[cfg(target_os = "windows")]
        {
            if hwnd.is_null() {
                log::error!(
                    "[rust_widgets][windows] bind_native_handle called with a null HWND for \
                     widget id={id}; the association was not recorded"
                );
                return;
            }
            // SAFETY: `hwnd` is non-null and was created by this backend (or adopted from the
            // host through `create_window`), so it is a live window; `GWLP_USERDATA` is
            // reserved for the owning application by Win32's own contract and holds nothing
            // else. The value round-trips as `isize` and is read back by
            // `widget_id_by_native_handle`.
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, id as isize);
            }
            // Record this backend as the message owner for the handle. The window procedure
            // resolves the platform per `HWND` instead of through a process-global pointer, so
            // two live backends (and a backend that is later dropped) stay isolated.
            notify::register_window_platform(hwnd, self);
            match self.menu_state.handles.lock() {
                Ok(mut handles) => {
                    handles.insert(id, hwnd as usize);
                }
                Err(_) => log::error!(
                    "[rust_widgets][windows] bind_native_handle: handles mutex poisoned; \
                     widget id={id} cannot be resolved back to its window"
                ),
            }
            self.a11y_bridge.register_handle(id, hwnd as usize);
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (id, hwnd);
        }
    }
    /// Stamps `hwnd` with a fresh command id and maps that id to `widget_id`.
    ///
    /// # Why a control needs this at all
    ///
    /// Win32 reports a control activation as `WM_COMMAND`, whose `wParam` carries the
    /// control's **`GWLP_ID`** and not its `HWND`. The `WM_COMMAND` arm can therefore only
    /// resolve the originating widget if the id was stamped and recorded at creation time,
    /// which is what this does. `DlgCtrlID` is not a substitute: it reads back whatever is
    /// already in `GWLP_ID`, so a control that was never stamped answers `0`.
    ///
    /// # Who calls it
    ///
    /// A host that puts one of its *own* native controls in a window this backend owns —
    /// the library creates none, because it paints every `WidgetKind` itself. That is why a
    /// control made by this crate never reaches here, and why the `WM_COMMAND` arm is still
    /// correct: it resolves the host's controls rather than a library control's.
    ///
    /// # Safety
    ///
    /// Caller must ensure that `hwnd` is a valid native window handle and that it remains
    /// valid for the duration of this call. Modifying the window's identifier via
    /// `SetWindowLongPtrW` can affect window procedure behavior; callers should ensure this
    /// is done only for windows owned by this platform adapter.
    #[cfg(target_os = "windows")]
    pub unsafe fn bind_control_command(&self, widget_id: u64, hwnd: HWND) {
        if hwnd.is_null() {
            log::error!(
                "[rust_widgets][windows] bind_control_command called with a null HWND for \
                 widget id={widget_id}; WM_COMMAND will not resolve it"
            );
            return;
        }
        let command_id = self.menu_state.next_command_id.fetch_add(1, Ordering::SeqCst) as u32;
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_ID, command_id as isize);
        }
        match self.menu_state.control_command_to_widget.lock() {
            Ok(mut map) => {
                map.insert(command_id, widget_id);
            }
            Err(_) => log::error!(
                "[rust_widgets][windows] bind_control_command: the command map is poisoned, so \
                 command id {command_id} (widget {widget_id}) was not recorded and WM_COMMAND \
                 will not resolve it"
            ),
        }
    }
    /// Forgets both halves of the association [`Self::bind_native_handle`] recorded.
    ///
    /// # Why `bind` alone is not enough
    ///
    /// [`Self::unmount_surface`] destroys the canvas window. The id → `HWND` map would then
    /// keep pointing at a handle Win32 has destroyed and may already have recycled for an
    /// unrelated window, so a later [`Self::get_native_handle`] would hand out an `HWND`
    /// belonging to something else — and `invalidate_surface` would call `GetParent` on it.
    /// That is worse than a stale entry: it is a wrong entry that looks valid.
    ///
    /// # Safety
    ///
    /// `hwnd` must be a live window handle, so that clearing its `GWLP_USERDATA` cannot
    /// write through a recycled handle. Call it *before* destroying the window, which is
    /// what `unmount_surface` does.
    #[cfg(target_os = "windows")]
    pub unsafe fn unbind_native_handle(&self, id: u64, hwnd: HWND) {
        if !hwnd.is_null() {
            // SAFETY: the caller guarantees a live handle; this only clears the marker, so a
            // later `widget_id_by_native_handle` for the same handle answers `None` rather
            // than naming a widget that is no longer mounted.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            notify::unregister_window_platform(hwnd);
        }
        match self.menu_state.handles.lock() {
            Ok(mut handles) => {
                handles.remove(&id);
            }
            Err(_) => log::error!(
                "[rust_widgets][windows] unbind_native_handle: handles mutex poisoned; the \
                 entry for widget id={id} was not released"
            ),
        }
        self.a11y_bridge.unregister_handle(id);
    }
    /// Returns the widget id whose native handle is `hwnd`.
    ///
    /// # Why the identity is read from the window rather than looked up
    ///
    /// Win32 hands every callback an `HWND` and nothing else, while a widget is addressed by
    /// a library id. The association has to be stored somewhere, and `GWLP_USERDATA` on the
    /// window is where Win32 convention puts it — one write at bind time, one read at lookup
    /// time, no map and no lock. The first version of this used a `HashMap<u64, usize>` and
    /// answered with a **linear scan under a mutex**, which every `WM_MOUSEMOVE`, `WM_PAINT`
    /// and `WM_SIZE` paid, on the message thread that is also the only thread painting.
    ///
    /// `None` is the honest answer for a handle this backend did not bind — a window the
    /// host created and handed over without `bind_native_handle`, or a canvas that has since
    /// been unmounted. It is not an error and is not logged here; the callers that need one
    /// (`paint_target_for`) say so with the context that makes it diagnosable.
    ///
    /// # Safety
    ///
    /// `hwnd` must be a live window handle. Win32 callbacks are the only callers and they
    /// receive it from the message, which is what makes it live for the duration of the call.
    #[cfg(target_os = "windows")]
    pub unsafe fn widget_id_by_native_handle(&self, hwnd: HWND) -> Option<u64> {
        if hwnd.is_null() {
            return None;
        }
        // SAFETY: the caller guarantees a live handle; `GetWindowLongPtrW` reads one
        // pointer-sized word and does not dereference it.
        let marker = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        (marker != 0).then_some(marker as u64)
    }
}
/// Extension trait for downcasting `dyn Platform` to concrete platform types.
pub trait PlatformDowncast {
    /// Downcasts to `T`, returning `None` when the backend is a different type.
    fn downcast_ref<T: 'static>(&self) -> Option<&T>;
}
impl PlatformDowncast for dyn Platform {
    fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.as_any().downcast_ref::<T>()
    }
}
#[cfg(target_os = "windows")]
use winapi::shared::windef::HWND;
#[cfg(not(target_os = "windows"))]
type HWND = *mut std::ffi::c_void;
// Windows backend shell.
#[cfg(target_os = "windows")]
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(target_os = "windows")]
use std::sync::Mutex;
/// Windows platform backend struct definition
pub struct WindowsPlatform {
    /// Host-side widget/surface state shared with every backend.
    pub state: BackendState<WindowsHandleKind>,
    /// Whether [`Platform::init`] has already run.
    ///
    /// Read at the top of `init` to make repeat entry a no-op: `init` registers the
    /// platform and calls `InitCommonControls`, and doing either twice is wasteful at
    /// best.
    pub runtime_initialized: AtomicBool,
    /// Whether the run loop is currently active.
    pub runtime_running: AtomicBool,
    /// Menu and command-routing state (Win32 only).
    #[cfg(target_os = "windows")]
    pub menu_state: Win32MenuState,
    // Removed handle_state: Win32HandleState, as Win32HandleState is not defined in state.rs
    /// Platform IME bridge for text input method integration (Windows TSF).
    /// Uses `ime_windows::WindowsImeBridge`, which creates and activates a real
    /// `ITfThreadMgr` (see that module's `tsf` submodule) rather than only running the
    /// platform-independent state machine.
    pub ime_bridge: crate::platform::ime_windows::WindowsImeBridge,
    /// Platform rich clipboard backend.
    pub clipboard: crate::platform::clipboard_native::windows::WindowsClipboard,
    /// Platform accessibility bridge for UIAutomation notifications.
    #[cfg(target_os = "windows")]
    pub a11y_bridge: crate::platform::accessibility::windows::WindowsAccessibilityBridge,
    #[cfg(not(target_os = "windows"))]
    pub a11y_bridge: (),
}
/// Per-widget state this backend keeps outside the shared [`BackendState`].
///
/// # What is here, and what used to be
///
/// It began as the menu/command router and the name stuck. Two of its original maps were
/// genuinely dead and have been removed rather than left as scaffolding:
///
/// * `menu_command_to_item` / `pending_menu_events` had **no writer anywhere in the
///   crate**, so the `WM_COMMAND` branch that read them could never be taken. A router
///   whose inputs are never produced is a claim, not a capability (principle #4/#41).
/// * `pending_widget_events` is fed by `WM_NOTIFY` from the host's own adopted controls,
///   which is a real path and stays.
///
/// Every field below is written by a live producer and read by a live consumer.
#[cfg(target_os = "windows")]
pub struct Win32MenuState {
    /// Widget id → `HWND`, for every widget this backend bound a window to.
    ///
    /// Only the **reverse** direction needs a map: `HWND` → id is answered by Win32 through
    /// `GWLP_USERDATA` (see [`WindowsPlatform::widget_id_by_native_handle`]), which is the
    /// hot path taken by every message procedure. Nothing in Win32 can turn an id into a
    /// window, so that direction is remembered here.
    pub(crate) handles: Mutex<HashMap<u64, usize>>,
    /// Widget id → the `HICON` this backend loaded for it, if any.
    ///
    /// `LoadImageW` returns a handle owned by the caller and `WM_SETICON` only copies it
    /// into the window, so the backend must destroy it itself. One entry per window is
    /// enough: `set_window_icon` installs the same handle as both `ICON_SMALL` and
    /// `ICON_BIG`, and a handle is destroyed once, when it is replaced or the window dies.
    pub(crate) window_icons: Mutex<HashMap<u64, usize>>,
    /// Command id → widget id, for a native control the host put in one of this backend's
    /// windows. Stamped onto the control with `SetWindowLongPtrW(GWLP_ID)`.
    pub(crate) control_command_to_widget: Mutex<HashMap<u32, u64>>,
    /// Triggers produced by native notifications, waiting for the host to poll them.
    pub(crate) pending_widget_events: Mutex<VecDeque<WidgetTriggerEvent>>,
    /// Allocator for the command ids [`WindowsPlatform::bind_control_command`] stamps.
    /// Seeded past the range a dialog template uses for its own ids, so a template control
    /// and a stamped one cannot collide.
    pub(crate) next_command_id: AtomicU64,
}
#[cfg(target_os = "windows")]
impl Win32MenuState {
    fn new() -> Self {
        Self {
            handles: Mutex::new(HashMap::new()),
            window_icons: Mutex::new(HashMap::new()),
            control_command_to_widget: Mutex::new(HashMap::new()),
            pending_widget_events: Mutex::new(VecDeque::new()),
            next_command_id: AtomicU64::new(1000),
        }
    }

    /// Drops every native record that names `widget_id` (PLAT-08).
    ///
    /// Windows keeps a different table set from the Android/Mobile/Wayland menu model: the
    /// native-handle map and the command-id map are Win32-specific. Keeping the lock/error
    /// blocks here makes `destroy_widget` one call and gives a new side table a single place to
    /// be added.
    pub(crate) fn purge(&self, widget_id: u64) {
        match self.handles.lock() {
            Ok(mut handles) => {
                handles.remove(&widget_id);
            }
            Err(_) => log::error!(
                "[rust_widgets][windows] destroy_widget: handles mutex poisoned; the entry \
                 for widget {widget_id} was not released"
            ),
        }
        match self.control_command_to_widget.lock() {
            Ok(mut commands) => commands.retain(|_, owner| *owner != widget_id),
            Err(_) => log::error!(
                "[rust_widgets][windows] destroy_widget: command map poisoned; command ids \
                 for widget {widget_id} were not released"
            ),
        }
        // A trigger already queued for a widget that is going away would otherwise be drained
        // and delivered to whatever id is recycled next.
        match self.pending_widget_events.lock() {
            Ok(mut events) => events.retain(|event| event.widget_id != widget_id),
            Err(_) => log::error!(
                "[rust_widgets][windows] destroy_widget: trigger queue poisoned; queued \
                 events for widget {widget_id} were not released"
            ),
        }
        self.destroy_window_icon(widget_id);
    }

    /// Records `icon` as the current handle for `widget_id` and returns the handle it replaced.
    ///
    /// The caller destroys the returned handle only after the window has stopped using it:
    /// `WM_SETICON` copies the handle into the window rather than taking ownership.
    pub(crate) fn replace_window_icon(&self, widget_id: u64, icon: usize) -> Option<usize> {
        match self.window_icons.lock() {
            Ok(mut icons) => icons.insert(widget_id, icon),
            Err(_) => {
                log::error!(
                    "[rust_widgets][windows] set_window_icon: icon map poisoned; the HICON \
                     for widget {widget_id} was not recorded"
                );
                None
            }
        }
    }

    /// Forgets and destroys the icon recorded for `widget_id`, if there is one.
    ///
    /// Only handles this backend loaded itself are in the table, so an icon the host set
    /// through `WM_SETICON` is never destroyed here. Removing the entry before destroying
    /// the handle makes this the only owner and keeps a repeated call from double-freeing.
    pub(crate) fn destroy_window_icon(&self, widget_id: u64) {
        let icon = match self.window_icons.lock() {
            Ok(mut icons) => icons.remove(&widget_id),
            Err(_) => {
                log::error!(
                    "[rust_widgets][windows] destroy_widget: icon map poisoned; the HICON \
                     for widget {widget_id} was not released"
                );
                return;
            }
        };
        if let Some(icon) = icon {
            // SAFETY: `icon` is a non-null HICON this backend obtained from `LoadImageW` and
            // has just removed from the table, so nothing else in this backend refers to it;
            // `DestroyIcon` is the documented way to release such a handle.
            unsafe {
                winapi::um::winuser::DestroyIcon(icon as winapi::shared::windef::HICON);
            }
        }
    }
}
#[cfg(target_os = "windows")]
// Extension trait for native Win32 Slider (Trackbar) integration
impl WindowsPlatform {
    /// Creates a backend with no windows, no menus and no bound handles.
    pub fn new() -> Self {
        WindowsPlatform {
            state: BackendState::new(),
            runtime_initialized: AtomicBool::new(false),
            runtime_running: AtomicBool::new(false),
            #[cfg(target_os = "windows")]
            menu_state: Win32MenuState::new(),
            ime_bridge: crate::platform::ime_windows::WindowsImeBridge::new(),
            clipboard: crate::platform::clipboard_native::windows::WindowsClipboard,
            #[cfg(target_os = "windows")]
            a11y_bridge: crate::platform::accessibility::windows::WindowsAccessibilityBridge::new(),
            #[cfg(not(target_os = "windows"))]
            a11y_bridge: (),
        }
    }
}

/// Releases the per-window message ownership this backend recorded, and destroys the top-level
/// windows the backend itself created.
///
/// A window created through the backend can outlive it (tests construct the backend on the
/// stack; a host may still hold an `HWND`). Sweeping the registry before the fields drop is
/// what keeps a later `WM_*` message from resolving the handle to freed memory. Destroying the
/// windows `create_window` minted also stops a dropped backend from leaving an event-loop
/// window behind — on Windows a window that outlives its creating thread/backend is torn down
/// at thread exit, after the backend state it routes into is already gone.
///
/// Only top-level windows recorded as [`WindowsHandleKind::Window`] are destroyed: handles a
/// host bound for its own windows are unbound from the registry but not closed.
#[cfg(target_os = "windows")]
impl Drop for WindowsPlatform {
    fn drop(&mut self) {
        let owned: Vec<HWND> = match self.menu_state.handles.lock() {
            Ok(handles) => handles
                .iter()
                .filter_map(|(&id, &hwnd)| {
                    (self.state.kind_of(id) == Some(WindowsHandleKind::Window) && hwnd != 0)
                        .then_some(hwnd as HWND)
                })
                .collect(),
            Err(_) => {
                log::error!(
                    "[rust_widgets][windows] drop: handles mutex poisoned; the backend's windows \
                     could not be destroyed and are left to the system"
                );
                Vec::new()
            }
        };
        let had_live_windows = LIVE_LIBRARY_WINDOWS.load(Ordering::SeqCst) > 0;
        for hwnd in owned {
            // SAFETY: `hwnd` came from `create_window` and is checked live immediately before
            // the call; `DestroyWindow` synchronously delivers `WM_DESTROY`/`WM_NCDESTROY`,
            // while this backend's fields are still intact.
            unsafe {
                if winapi::um::winuser::IsWindow(hwnd) != 0 {
                    winapi::um::winuser::DestroyWindow(hwnd);
                }
            }
        }
        notify::forget_platform_windows(self);
        // Destroying the last library window posts `WM_QUIT`. Dropping an idle backend (a test
        // backend, a short-lived one) must not leave that quit message queued for whatever runs
        // a message loop on this thread next.
        if had_live_windows
            && !self.runtime_running.load(Ordering::SeqCst)
            && LIVE_LIBRARY_WINDOWS.load(Ordering::SeqCst) == 0
        {
            let mut msg: winapi::um::winuser::MSG = unsafe { std::mem::zeroed() };
            // SAFETY: `msg` is a valid out-parameter for `PeekMessageW`; only a `WM_QUIT`
            // (which this teardown itself posted) is removed.
            unsafe {
                while winapi::um::winuser::PeekMessageW(
                    &mut msg,
                    std::ptr::null_mut(),
                    winapi::um::winuser::WM_QUIT,
                    winapi::um::winuser::WM_QUIT,
                    winapi::um::winuser::PM_REMOVE,
                ) != 0
                {}
            }
        }
    }
}

crate::impl_default_via_new!(WindowsPlatform);
