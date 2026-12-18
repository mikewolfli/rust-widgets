# Mounting library-painted widgets into windows

Status: implemented (macOS native / Windows native / GTK-native / mobile and wasm
host-painted backends; the default trait answer reports unsupported)

This document describes the current surface API. Earlier revisions called the operation
`mount_custom_widget`; that name is retained only as a deprecated alias in
`rust_widgets::deprecated` — the current vocabulary is **surface** (`mount_surface`,
`resize_surface`, `unmount_surface`, `invalidate_surface`, `supports_surfaces`).

## Problem

`render_to_svg()` renders a widget tree to a vector document, but a host window needs a
live surface. The platform layer maps a window to an OS drawing surface and lets the
library paint any `Draw` control into it; the caller does not choose between "native" and
"self-painted" — the platform backend owns that choice.

## Decision

One platform capability carries a mounted widget surface:

```rust
fn mount_surface(&self, parent: ObjectId, id: ObjectId, rect: Rect) -> bool;
fn resize_surface(&self, id: ObjectId, rect: Rect) -> bool;
fn unmount_surface(&self, id: ObjectId) -> bool;
fn invalidate_surface(&self, id: ObjectId) -> bool;
fn supports_surfaces(&self) -> bool;
```

The host-facing path is:

```
WindowHandle::mount_surface(widget, rect)          (app::WindowHandle)
        │  calls crate::mount_widget_object(parent, widget, rect)
        ▼
widget::runtime::register(widget)                   -> ObjectId
widget::runtime::set_geometry(id, rect)
widget::runtime::set_surface_window(id, parent)
        │
        ▼
Platform::mount_surface(host_parent, id, rect)      ── default: returns false
        │
        ├─ success: backend allocates a drawing surface and pulls frames from the registry
        ├─ refusal on a tree-painting backend: adopt as a clipped child of `parent`
        └─ refusal elsewhere: unregister the widget and return an error
```

`WindowHandle::mount_widget_by_name(name, rect, text)` creates the widget from
`WidgetFactory::shared()` and forwards to `mount_surface`; it is the name-addressed
convenience wrapper.

## Failure and ownership rules

1. **Register before mount.** The backend looks widgets up by `ObjectId` on every repaint, so
   `mount_widget_object` registers first and unregisters on refusal. No widget is left
   mounted when the backend refuses it.
2. **Never leak an orphaned widget.** If `mount_surface` returns `false` and the backend
   paints its window tree rather than standalone surfaces, the widget is adopted as a child
   of `parent` with a paint clip matching `rect`. If that adoption also fails, the widget is
   unregistered and an error is returned rather than silently dropped.
3. **Parent resolution.** `parent` may be a window widget id or a host window id. The
   runtime translates through `host_window_for(parent)` before calling the platform, because
   `Platform::mount_surface` only knows platform window ids.
4. **Theme before visibility.** `apply_active_theme` runs before registration so controls
   created through this funnel observe the active theme; an explicit widget style set by the
   caller or constructor is preserved.

## Backend mechanics

### macOS (cocoa / objc)

* `ClassDecl::new("RustWidgetsCanvasView", class!(NSView))` registers an `NSView` subclass.
* `drawRect:` renders one frame with `SoftwarePaintBackend` and blits through CoreGraphics.
* `isFlipped` stays `NO`; `blit_rgba` is orientation-preserving.
* The widget id is attached with `objc_setAssociatedObject`.
* Input callbacks forward `MousePress` / `MouseRelease` / `MouseMove` / `KeyPress` +
  `TextInput` into the widget.

### Windows (winapi)

* A dedicated child window class renders a frame into a `SoftwarePaintBackend` and pushes it
  with `StretchDIBits` using a top-down 32-bit DIB.
* Mouse, keyboard and paint messages are routed to the mounted widget.

### Linux (gtk-native)

* A `gtk::DrawingArea` is added to the window's content container; `connect_draw` renders
  and blits through cairo.

### Mobile / wasm / host-painted backends

* These backends may refuse a standalone surface and paint the mounted **window tree**
  instead. `mount_widget_object` detects that refusal and adopts the widget as a clipped
  child of the parent, so the widget is still visible at `rect`.
* They drain pending repaint notifications through
  `Platform::take_pending_surface_repaints`.

## Registry (`widget::runtime`)

`src/widget/runtime/` is a module directory; `widget::runtime` re-exports its public API:

* `access.rs` — `geometry_of`, `set_geometry`, `with_widget_mut`, `with_widget`, `read_widget`.
* `registry.rs` — `register`, `register_with_id`, `unregister`, `is_mounted`,
  `host_window_for`, `set_host_window`, `mounted_count`.
* `dispatch.rs` — `dispatch_event`, `dispatch_text_char`, `dispatch_resize`, context-menu
  helpers; `dispatch_event` honours `Widget::accepts_event` by bubbling declined events to
  the parent.
* `pointer.rs` — `dispatch_pointer_event`, hit testing (`widget_at`) and `DragCoordinator`.
* `render.rs` / `frame.rs` / `repaint.rs` — frame rendering, damage tracking and repaint
  routing.

Widgets are `!Send` (they hold `Rc`/`RefCell`), and the registry is thread-local;
`register` returns `None` on a thread without a registry.

## Verification

* `cargo check` / `clippy --all-targets` clean on host.
* `tests` in `src/widget/runtime/tests.rs` cover registration, drawing, pointer dispatch and
  drag coordination.
* Backends without surface support report `supports_surfaces() == false` and return an
  explicit mount error instead of claiming success.
