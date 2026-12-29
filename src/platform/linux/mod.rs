// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Linux backend platform (sub-module split).
//!
//! This backend owns exactly what a host must supply: the GTK toplevel and its
//! event loop, the `gtk::DrawingArea` self-drawn surface (`canvas.rs`), the
//! `/proc` and `lpr`/`lp` fact probes, and clipboard/IME/accessibility
//! forwarding. It creates **no** native controls and **no** native menu: every
//! `WidgetKind` is painted by the library itself, and the menu is an in-process
//! model the host materialises through its own GTK widgets. The control
//! construction, menu construction and control-state methods therefore keep the
//! `Platform` trait defaults (BLUE15 #55/#56).
pub mod platform_impl;
#[cfg(test)]
pub mod tests;
pub mod types;

#[cfg(all(unix_desktop, feature = "gtk-native"))]
mod native;
#[cfg(all(unix_desktop, feature = "gtk-native"))]
mod repaint;

/// The Linux/GTK system clipboard, over GDK.
///
/// Gated with the rest of this backend's GTK code: the module binds `gtk::Clipboard`, which only
/// exists when `linux-gtk` pulled the crate in. Which host it was verified on, and the one arm of
/// it that could not be verified there, are recorded in the module docs.
#[cfg(all(unix_desktop, feature = "gtk-native"))]
pub(crate) mod gdk_clipboard;

/// Display (monitor) enumeration for the Linux/GTK backend, over GDK.
///
/// Gated with the rest of this backend's GTK code. See the module docs for what GDK3 can and
/// cannot answer (it exposes monitors by index, not by a stable per-monitor id).
#[cfg(all(unix_desktop, feature = "gtk-native"))]
pub(crate) mod gdk_displays;

#[cfg(all(unix_desktop, feature = "gtk-native", not(alloc_frugal)))]
pub(crate) mod blit;
#[cfg(all(unix_desktop, feature = "gtk-native"))]
pub(crate) mod key_input;

#[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
mod mini;
#[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
mod mini_blit;
#[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
mod mini_ime;
#[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
pub use mini::LinuxWindowEvent;
#[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
pub use mini_ime::MiniGtkImeHandler;

/// Absolute child placement for the Linux/GTK backend, on a `gtk::Overlay`.
///
/// Split out because the placement rule (position, size, no size-request propagation) is
/// shared by window creation, mounting and resizing, and having one implementation is what
/// keeps those three from disagreeing.
#[cfg(all(unix_desktop, feature = "gtk-native", widgets_unstripped))]
pub(crate) mod overlay_place;

/// Native surface for self-drawn widgets (Linux/GTK).
///
/// Compiled out for `mini`, which has no `widget::runtime`.
#[cfg(all(unix_desktop, feature = "gtk-native", not(alloc_frugal)))]
pub(crate) mod canvas;

// The `webkit_engine` module lived here: 76 lines wrapping `webkit2gtk::WebView` behind
// a private trait, never added to a GTK container. Deleted by BLUE20 layer 5 (ruling W1,
// 2026-09-21) because it never displayed a page. See `src/platform/types/traits.rs` where
// `NativeWebEngine` was, and `tools/check_web_engine_honest.sh`, which fails if it returns.

pub use types::*;
