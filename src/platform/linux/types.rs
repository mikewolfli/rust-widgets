// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Linux backend shell.
use crate::compat::atomic::AtomicBool;
#[cfg(all(unix_desktop, feature = "gtk-native"))]
use crate::compat::HashMap;
#[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
use crate::compat::Mutex;
use crate::platform::state::BackendState;
/// Logical handle kinds that survive the self-drawn widget strategy.
///
/// # BLUE15: the host no longer builds controls
///
/// This used to enumerate every logical control (`Button`, `Label`, `ListBox`,
/// `MenuBar`, ...). Under the self-drawn strategy the host owes the widget layer a
/// window and a drawing surface, and the library paints every `WidgetKind`, so a
/// per-kind `create_*` has no host object to map onto (BLUE15 #56). The window is
/// the one primitive GTK still supplies; the menu is an in-process model the host
/// materialises through its own widgets.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum LinuxHandleKind {
    /// Top-level GTK window handed to the library as a drawing surface.
    Window,
    /// A logical file-chooser control.
    ///
    /// The native chooser is `Platform::choose_path` (`GtkFileChooserDialog`); the library paints
    /// the chooser itself, so this kind records only the handle. Gated like the creator that
    /// produces it: a build without GTK has no chooser and no handle to name.
    #[cfg(all(unix_desktop, feature = "gtk-native"))]
    FileDialog,
}
/// Runtime lifecycle state for Linux backend main loop fallback.
pub(crate) struct LinuxRuntimeState {
    pub(crate) initialized: AtomicBool,
    pub(crate) running: AtomicBool,
    #[cfg(all(unix_desktop, feature = "gtk-native", not(alloc_frugal)))]
    pub(crate) started: AtomicBool,
}
impl LinuxRuntimeState {
    pub(crate) fn new() -> Self {
        Self {
            initialized: AtomicBool::new(false),
            running: AtomicBool::new(false),
            #[cfg(all(unix_desktop, feature = "gtk-native", not(alloc_frugal)))]
            started: AtomicBool::new(false),
        }
    }
}
/// Linux desktop platform adapter.
pub struct LinuxPlatform {
    #[cfg(not(all(unix_desktop, feature = "gtk-native", alloc_frugal)))]
    pub(crate) state: BackendState<LinuxHandleKind>,
    #[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
    pub(crate) state: std::sync::Arc<BackendState<LinuxHandleKind>>,
    pub(crate) runtime: LinuxRuntimeState,
    #[cfg(all(unix_desktop, feature = "gtk-native"))]
    pub(crate) native: super::native::NativeSlot,
    /// Platform IME bridge for text input method integration (Linux only).
    #[cfg(all(unix_desktop, not(all(feature = "gtk-native", alloc_frugal))))]
    pub(crate) ime_bridge: crate::platform::ime_linux::LinuxImeBridge,
    #[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
    pub(crate) mini_ime: std::sync::Arc<super::mini_ime::MiniGtkIme>,
    #[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
    pub(crate) mini_events: std::sync::Arc<Mutex<super::mini::MiniEventQueue>>,
    #[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
    pub(crate) mini_loop: Mutex<Option<gtk::glib::MainLoop>>,
}
#[cfg(all(unix_desktop, feature = "gtk-native"))]
#[derive(Default)]
pub(crate) struct LinuxNativeState {
    /// Native GTK windows indexed by logical widget id.
    pub(crate) windows: HashMap<u64, gtk::Window>,
    /// The GTK input-method context owned by each window.
    ///
    /// Kept here, with a `Weak` in the key-press signal closure, so teardown can drop the
    /// `IMMulticontext` **before** `gtk_widget_destroy` tears the signal handlers down.
    /// Measured: unref'ing the context from inside signal-handler destruction (fcitx5's module)
    /// produced `GObject-CRITICAL: g_signal_handler_disconnect: invalid (NULL) pointer instance`
    /// on every window destroy.
    #[cfg(not(alloc_frugal))]
    pub(crate) ime_contexts:
        HashMap<u64, std::rc::Rc<core::cell::RefCell<Option<super::canvas::ImeContext>>>>,
    #[cfg(alloc_frugal)]
    pub(crate) ime_contexts:
        HashMap<u64, std::rc::Rc<core::cell::RefCell<Option<super::mini_ime::MiniGtkImeContext>>>>,
    /// Root vertical containers hosting menu bar and content area.
    pub(crate) root_boxes: HashMap<u64, gtk::Box>,
    /// Absolute-position container for child controls.
    ///
    /// # Why an `Overlay` rather than a `gtk::Fixed`
    ///
    /// Children are still placed at absolute coordinates from the window layout, but a
    /// `Fixed` reports its children's bounding box as its own **minimum size**, and the
    /// `Box` above passes that to the toplevel. A window whose right-most control sits at
    /// x=956 with a width of 472 therefore refused to shrink below 1428px: measured, a
    /// request for 800x600 settled at 1428x858 while 1600x1000 was honoured. An `Overlay`
    /// positions children by start margins and does not aggregate their bounds, so the
    /// same controls leave the window free to shrink — measured to 400px at those exact
    /// coordinates, with each child still allocated its full size and
    /// `translate_coordinates` reporting (12, 42) and (956, 42), matching the `Fixed`
    /// placement.
    ///
    /// The two options that keep a `Fixed` were measured and rejected: sizing children by
    /// `size_allocate` lowers the floor to 957 (the right child's `put` origin, not its
    /// right edge) and so still refuses a smaller window, while leaving the child size
    /// requests in place pins it at 1428. See
    /// `tools/fixed_alloc/src/main.rs` for the measurement.
    pub(crate) content_overlay: HashMap<u64, gtk::Overlay>,
    /// The `DrawingArea` that paints a window's whole widget tree.
    ///
    /// The backend creates no native controls, so a window's ordinary children have no GTK
    /// widget and need painting; this is what paints them. It sits *below*
    /// [`Self::content_overlay`] in the stacking order, so a mounted surface draws over the
    /// tree. Held here to keep the widget alive and reachable for invalidation.
    pub(crate) window_painters: HashMap<u64, gtk::DrawingArea>,
    #[cfg(alloc_frugal)]
    pub(crate) mini_frames:
        HashMap<u64, std::rc::Rc<core::cell::RefCell<crate::platform::portable::FrameBuffer>>>,
    #[cfg(alloc_frugal)]
    pub(crate) mini_display_watch: Option<super::mini::MiniDisplayWatch>,
    /// Generic widget registry for visibility/text/enabled operations.
    pub(crate) widgets: HashMap<u64, gtk::Widget>,
    /// Native `DrawingArea`s hosting self-drawn widgets, indexed by the widget
    /// registry id they paint (see `linux/canvas.rs`).
    ///
    /// Only unstripped profiles expose mounted surfaces.
    #[cfg(widgets_unstripped)]
    pub(crate) canvases: HashMap<u64, gtk::DrawingArea>,
    /// Input contexts for mounted surfaces, keyed separately from platform window IDs.
    #[cfg(widgets_unstripped)]
    pub(crate) canvas_ime_contexts:
        HashMap<u64, std::rc::Rc<core::cell::RefCell<Option<super::canvas::ImeContext>>>>,
}

impl LinuxPlatform {
    /// Creates a new Linux platform adapter.
    pub fn new() -> Self {
        Self {
            #[cfg(not(all(unix_desktop, feature = "gtk-native", alloc_frugal)))]
            state: BackendState::new(),
            #[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
            state: std::sync::Arc::new(BackendState::new()),
            runtime: LinuxRuntimeState::new(),
            #[cfg(all(unix_desktop, feature = "gtk-native"))]
            native: super::native::NativeSlot::new(),
            #[cfg(all(unix_desktop, not(all(feature = "gtk-native", alloc_frugal))))]
            ime_bridge: crate::platform::ime_linux::LinuxImeBridge::new(),
            #[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
            mini_ime: std::sync::Arc::new(super::mini_ime::MiniGtkIme::new()),
            #[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
            mini_events: std::sync::Arc::new(Mutex::new(super::mini::MiniEventQueue::default())),
            #[cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]
            mini_loop: Mutex::new(None),
        }
    }
}
crate::impl_default_via_new!(LinuxPlatform);
impl LinuxPlatform {
    /// Insert and initialize one widget state record.
    pub(crate) fn insert_widget(
        &self,
        kind: LinuxHandleKind,
        text: &str,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    ) -> u64 {
        self.state.create_widget(kind, text, x, y, width, height)
    }
}
