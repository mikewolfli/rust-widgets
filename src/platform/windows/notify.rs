// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Win32 event notification helpers.
//!
//! This module provides Win32 event-handling helpers for the Windows platform
//! backend. All functions are `#[cfg(target_os = "windows")]`-gated to prevent
//! unused warnings on non-Windows build targets.

use crate::compat::{OnceLock, Vec};
use crate::core::ObjectId;
use crate::platform::windows::types::{WindowsHandleKind, WindowsPlatform};
use crate::platform::WidgetTriggerEvent;
use crate::platform::WidgetTriggerKind;

/// Registers the `RustWidgetsWindowClass` window class via `RegisterClassW`.
/// Safe to call multiple times — registration happens exactly once.
#[cfg(target_os = "windows")]
pub(crate) fn ensure_window_class_registered() {
    unsafe extern "system" {
        fn GetModuleHandleW(lpModuleName: *const u16) -> *mut std::ffi::c_void;
    }
    static REGISTERED: OnceLock<()> = OnceLock::new();
    // SAFETY: process-wide one-time registration; the closure runs once and only registers a window class.
    REGISTERED.get_or_init(|| unsafe {
        use std::ptr::null_mut;
        use winapi::um::winuser::{
            LoadCursorW, RegisterClassW, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, WNDCLASSW,
        };
        let class_name = WindowsPlatform::to_wide("RustWidgetsWindowClass");
        let hinstance = GetModuleHandleW(std::ptr::null());
        let mut wnd_class: WNDCLASSW = std::mem::zeroed();
        wnd_class.style = CS_HREDRAW | CS_VREDRAW;
        wnd_class.lpfnWndProc = Some(super::types::wnd_proc);
        wnd_class.hInstance = hinstance as _;
        wnd_class.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wnd_class.lpszClassName = class_name.as_ptr();
        // RegisterClassW returns an ATOM (nonzero on success, 0 on failure).
        // If registration fails, the OnceLock prevents retry. The subsequent
        // CreateWindowExW call in create_window will return null, which is
        // already handled by the caller.
        if RegisterClassW(&wnd_class) == 0 {
            log::error!("[windows] RegisterClassW failed — window class not registered");
        }
    });
}

/// Per-window dispatch table from an `HWND` to the `WindowsPlatform` that owns it.
///
/// # Why per-window rather than one process-wide pointer
///
/// The window procedure needs the owning backend for `WM_COMMAND`, `WM_NOTIFY`,
/// `WM_GETMINMAXINFO` and the icon cleanup in `WM_DESTROY`. It used to obtain it from a single
/// `OnceLock` filled by `Platform::init`, which stored `&self` transmuted to `'static` and
/// never replaced it. Two consequences followed:
///
/// * a backend that did not live for the whole process (every unit test constructs one on the
///   stack) left a dangling pointer behind, and the next message for any window dereferenced
///   freed memory — measured on Windows as `STATUS_ACCESS_VIOLATION`;
/// * a second instance could never register, so two live backends shared the first one's
///   state.
///
/// Recording the owner per bound `HWND` ties the association to the handle's own lifetime: it
/// is written by `bind_native_handle`, removed by `unbind_native_handle` / `WM_NCDESTROY`, and
/// swept by `WindowsPlatform::drop`. A message for a handle this backend did not bind (or whose
/// backend has gone away) resolves to `None` instead of reaching unrelated or freed state.
#[cfg(target_os = "windows")]
static WINDOW_PLATFORMS: OnceLock<std::sync::Mutex<std::collections::HashMap<usize, usize>>> =
    OnceLock::new();

/// The registry, initialised on first use.
#[cfg(target_os = "windows")]
fn window_platform_map() -> &'static std::sync::Mutex<std::collections::HashMap<usize, usize>> {
    WINDOW_PLATFORMS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Windows created on each thread, closed by a thread-local destructor when that thread exits.
///
/// # Why the backend, not the OS, must close them at thread exit
///
/// A Win32 window is owned by the thread whose message queue drives it. Left alive when that
/// thread exits, Windows destroys it during thread shutdown — after `msctf` and the active text
/// input processor DLL have begun detaching/unloading. With a third-party TIP installed
/// (measured with `wetype_tip.dll`), the TSF teardown then calls into the already-unloaded TIP
/// DLL and the process dies with `STATUS_ACCESS_VIOLATION` right after the thread's last test
/// body returns.
///
/// Closing the windows from a Rust thread-local destructor runs **before** the OS's DLL detach
/// pass, so every window goes through the ordinary `WM_DESTROY`/`WM_NCDESTROY` path while the
/// backend and every loaded DLL are still intact. It is also the only honest lifetime rule: a
/// window cannot outlive the thread that owns it.
#[cfg(target_os = "windows")]
static THREAD_OWNED_WINDOWS: OnceLock<
    std::sync::Mutex<std::collections::HashMap<std::thread::ThreadId, Vec<usize>>>,
> = OnceLock::new();

/// The per-thread registry, initialised on first use.
#[cfg(target_os = "windows")]
fn thread_owned_windows(
) -> &'static std::sync::Mutex<std::collections::HashMap<std::thread::ThreadId, Vec<usize>>> {
    THREAD_OWNED_WINDOWS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// The thread-local guard whose `Drop` closes every window still alive at thread exit.
#[cfg(target_os = "windows")]
struct ThreadOwnedWindowGuard {
    /// The thread this guard is registered for, captured at initialisation so teardown never has
    /// to query the thread subsystem while thread-local destructors are running.
    thread_id: std::thread::ThreadId,
}

#[cfg(target_os = "windows")]
impl ThreadOwnedWindowGuard {
    /// Creates the guard for the current thread.
    fn new() -> Self {
        Self { thread_id: std::thread::current().id() }
    }
}

#[cfg(target_os = "windows")]
impl Drop for ThreadOwnedWindowGuard {
    fn drop(&mut self) {
        // Take the list out *before* destroying anything: `DestroyWindow` synchronously runs
        // `WM_DESTROY`/`WM_NCDESTROY`, whose cleanup calls `unregister_window_platform` ->
        // `untrack_thread_owned_window`, and that must never see the list locked.
        let hwnds = match thread_owned_windows().lock() {
            Ok(mut windows) => windows.remove(&self.thread_id).unwrap_or_default(),
            Err(_) => {
                log::error!(
                    "[windows] thread-owned window registry is poisoned; windows created by the \
                     exiting thread could not be closed"
                );
                return;
            }
        };
        // Reverse creation order: a canvas child was created after its parent, so children are
        // closed while the parent that owns them is still alive.
        for raw in hwnds.into_iter().rev() {
            let hwnd = raw as winapi::shared::windef::HWND;
            // SAFETY: the handle was recorded when this backend bound it and never untracked, so
            // it names a window this process created; `IsWindow` filters one already destroyed
            // through another path (a parent taking its children down, for instance).
            unsafe {
                if winapi::um::winuser::IsWindow(hwnd) != 0
                    && winapi::um::winuser::DestroyWindow(hwnd) == 0
                {
                    log::error!(
                        "[windows] thread exit: DestroyWindow failed for hwnd {hwnd:?} \
                         (GetLastError={})",
                        winapi::um::errhandlingapi::GetLastError()
                    );
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
thread_local! {
    /// Initialised on the first window this thread binds, so its destructor runs at thread exit.
    static THREAD_OWNED_WINDOW_GUARD: ThreadOwnedWindowGuard = ThreadOwnedWindowGuard::new();
}

/// Records `hwnd` as owned by the current thread so it is closed before thread exit.
#[cfg(target_os = "windows")]
fn track_thread_owned_window(hwnd: winapi::shared::windef::HWND) {
    // Initialise the thread-local guard first: a thread that never touches it has no destructor
    // registered with the OS.
    let _ = THREAD_OWNED_WINDOW_GUARD.try_with(|_| ());
    match thread_owned_windows().lock() {
        Ok(mut windows) => {
            windows.entry(std::thread::current().id()).or_default().push(hwnd as usize);
        }
        Err(_) => log::error!(
            "[windows] thread-owned window registry is poisoned; hwnd {hwnd:?} will not be \
             closed at thread exit"
        ),
    }
}

/// Forgets `hwnd` after its owner destroyed or unbound it.
///
/// Sweeps every thread's list because `DestroyWindow`/`unbind_native_handle` can run on a thread
/// other than the one that created the window; the entry is keyed by handle, which is unique
/// across the process while the window is alive.
#[cfg(target_os = "windows")]
fn untrack_thread_owned_window(hwnd: winapi::shared::windef::HWND) {
    let raw = hwnd as usize;
    match thread_owned_windows().lock() {
        Ok(mut windows) => {
            windows.retain(|_, list| {
                list.retain(|&recorded| recorded != raw);
                !list.is_empty()
            });
        }
        Err(_) => log::error!(
            "[windows] thread-owned window registry is poisoned; hwnd {hwnd:?} could not be \
             untracked"
        ),
    }
}

/// Records `platform` as the backend that dispatches messages for `hwnd`.
#[cfg(target_os = "windows")]
pub(crate) fn register_window_platform(
    hwnd: winapi::shared::windef::HWND,
    platform: &WindowsPlatform,
) {
    if hwnd.is_null() {
        return;
    }
    track_thread_owned_window(hwnd);
    match window_platform_map().lock() {
        Ok(mut owners) => {
            owners.insert(hwnd as usize, platform as *const WindowsPlatform as usize);
        }
        Err(_) => log::error!(
            "[windows] window-platform registry is poisoned; hwnd {hwnd:?} cannot be associated \
             with its backend"
        ),
    }
}

/// Forgets the backend associated with `hwnd`.
#[cfg(target_os = "windows")]
pub(crate) fn unregister_window_platform(hwnd: winapi::shared::windef::HWND) {
    if hwnd.is_null() {
        return;
    }
    untrack_thread_owned_window(hwnd);
    match window_platform_map().lock() {
        Ok(mut owners) => {
            owners.remove(&(hwnd as usize));
        }
        Err(_) => log::error!(
            "[windows] window-platform registry is poisoned; hwnd {hwnd:?} could not be released"
        ),
    }
}

/// Removes every entry owned by `platform`.
///
/// Called from [`WindowsPlatform`]'s `Drop`, before its fields are dropped, so a window that
/// outlives its backend can no longer resolve to freed state.
#[cfg(target_os = "windows")]
pub(crate) fn forget_platform_windows(platform: &WindowsPlatform) {
    let owner = platform as *const WindowsPlatform as usize;
    match window_platform_map().lock() {
        Ok(mut owners) => {
            owners.retain(|_, recorded| *recorded != owner);
        }
        Err(_) => log::error!(
            "[windows] window-platform registry is poisoned; the windows owned by the dropped \
             backend could not be released"
        ),
    }
}

/// Returns the backend that owns `hwnd`, or `None` when no live backend is recorded for it.
///
/// # Safety
///
/// The returned reference is valid for as long as the owning backend lives. Callers are Win32
/// message procedures, which Win32 runs on the backend's UI thread; `Drop` sweeps the entry
/// before the backend's fields are released, so a live handle cannot resolve to a dropped
/// backend.
#[cfg(target_os = "windows")]
pub(crate) fn platform_for_window(
    hwnd: winapi::shared::windef::HWND,
) -> Option<&'static WindowsPlatform> {
    if hwnd.is_null() {
        return None;
    }
    let owner = match window_platform_map().lock() {
        Ok(owners) => owners.get(&(hwnd as usize)).copied(),
        Err(_) => {
            log::error!(
                "[windows] window-platform registry is poisoned; hwnd {hwnd:?} cannot be mapped \
                 to its backend"
            );
            None
        }
    }?;
    if owner == 0 {
        return None;
    }
    // SAFETY: the entry exists only while the owning platform is alive (it is removed by
    // `unbind_native_handle`, `WM_NCDESTROY` and `WindowsPlatform::drop`) and is only read by
    // the message procedure on the thread that owns the window.
    Some(unsafe { &*(owner as *const WindowsPlatform) })
}

/// Map a Win32 notification code to a `WidgetTriggerKind` for the given widget kind.
///
/// The mapping itself lives in [`crate::platform::windows_notify`] so that it is
/// type-checked and unit-tested on every host, not only on Windows.
#[cfg(target_os = "windows")]
pub(crate) fn control_notify_kind_for_widget(
    kind: WindowsHandleKind,
    notify_code: u32,
) -> Option<WidgetTriggerKind> {
    crate::platform::windows_notify::control_notify_kind_for_widget(kind, notify_code)
}

/// Enqueue a typed trigger event derived from a Win32 notification code.
/// Returns `true` if the event was successfully enqueued.
#[cfg(target_os = "windows")]
pub(crate) fn enqueue_control_notify_event(
    platform: &WindowsPlatform,
    widget_id: ObjectId,
    notify_code: u32,
) -> bool {
    let widget_kind = match platform.state.kind_of(widget_id) {
        Some(kind) => kind,
        None => return false,
    };
    let kind = match control_notify_kind_for_widget(widget_kind, notify_code) {
        Some(kind) => kind,
        None => return false,
    };
    if let Ok(mut events) = platform.menu_state.pending_widget_events.lock() {
        events.push_back(WidgetTriggerEvent { widget_id, kind });
        // Dual-emit: a ComboBox selection change also counts as a value change
        // for cross-platform event parity.
        if crate::platform::windows_notify::combo_selchange_is_dual_emitted(widget_kind, kind) {
            events
                .push_back(WidgetTriggerEvent { widget_id, kind: WidgetTriggerKind::ValueChanged });
        }
        return true;
    }
    false
}

/// Resolve a `WidgetTriggerKind` from a widget kind and raw notification code.
/// Used by the `WM_NOTIFY` handler in the window procedure.
///
/// Delegates to the host-compilable `windows_notify` module.
#[cfg(target_os = "windows")]
pub(crate) fn notify_kind_for_widget(
    kind: WindowsHandleKind,
    notify_code: u32,
) -> Option<WidgetTriggerKind> {
    crate::platform::windows_notify::notify_kind_for_widget(kind, notify_code)
}
