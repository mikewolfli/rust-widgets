# Platform Support

rust-widgets provides a unified API across nine supported platforms. This chapter
covers the platform abstraction layer, backend selection, device detection,
clipboard, drag & drop, IME, accessibility, menus, capability negotiation, and
virtual keyboard support.

> **Read this first — every control is self-drawn.**
>
> A backend does **not** create native OS controls. It owns four things and
> nothing else: a **drawing surface**, the **event loop**, **input translation**,
> and **platform services** (IME, clipboard, accessibility, native menus, file
> dialogs, DPI, wallpaper).
>
> So "platform support" below means *how a platform provides those four things* —
> **not** which controls exist. Control availability is a **profile** question, not
> an OS question; see [§1.2](#12-widget-availability-is-per-profile-not-per-os).

---

## 1. Nine Supported Platforms

### 1.1 Backends

| # | Platform | Backend supplies | Feature Flag | Status |
|---|----------|------------------|:---:|:---:|
| 1 | **Windows** | Win32 window + message loop | `windows` | ✅ Verified |
| 2 | **macOS** | Cocoa/objc2 `NSView` surface | `macos` | ✅ Verified |
| 3 | **macOS** (preview) | objc2, state-backed | `macos` | ✅ Preview |
| 4 | **Linux (GTK)** | GTK3 window + event loop | `linux-gtk` | ✅ Verified |
| 5 | **Linux (Wayland)** | Wayland `wl_surface` + input | `linux-wayland` | ✅ Verified |
| 6 | **iOS** | UIKit surface, state-backed | `ios` | ✅ Verified |
| 7 | **Android** | JNI surface, state-backed | `android` / `android-jni` | ✅ Verified |
| 8 | **HarmonyOS** | NAPI bridge | `harmony` | ✅ Preview |
| 9 | **WASM** | DOM canvas + browser events | `wasm` | ✅ Verified |
| 10 | **Portable** | In-memory framebuffer, no OS | — (default when nothing matches) | ✅ Verified |

On Linux, the runtime auto-detects between Wayland and X11/GTK via the
`$WAYLAND_DISPLAY` and `$XDG_SESSION_TYPE` environment variables.

If no backend matches the target, `portable` is selected: an in-memory drawing
surface with no operating system behind it. That is a supported configuration,
not a degraded one — it is how `mini` and host-less `embedded` builds work, and it
is as testable as any other backend because nothing in the paint path is
OS-dependent.

### 1.2 Widget availability is per profile, not per OS

Because every control is self-drawn, **the same 241 widget kinds work on every
OS**. What varies is how much of the widget set is compiled in, which is chosen by
*profile*:

| Profile | Widget kinds | Registry | Custom-painted controls | Renderer |
|---------|:-----------:|:--------:|:-----------------------:|----------|
| `desktop` | 241 (full) | ✅ | ✅ | wgpu (GPU) |
| `tablet` | 241 (full) | ✅ | ✅ | wgpu (GPU) |
| `mobile` | 241 (full) | ✅ | ✅ | wgpu (GPU) |
| `embedded` | reduced core set | — | — | software |
| `mini` | reduced core set | — | — | software |

An em-dash means **absent, not degraded**: the module is compiled out, so
`supports_custom_widgets()` reports `false` and you should refuse the operation
rather than mount into a blank surface.

**The practical consequence:** a control you write and test on macOS renders
identically on Windows, Linux, iOS and the web, pixel for pixel, without a single
`cfg(target_os)` in your code. You only touch OS-specific APIs when you need one of
the four things a backend owns.

### 1.3 Platform services do vary by OS

Use `PlatformCapabilities` to query what the *host* offers. Never assume — a
backend running on an OS it was not compiled for reports `false`.

| OS | DPI scaling | IME | Accessibility | Native menu |
|----|:-----------:|:---:|:-------------:|:-----------:|
| Windows | ✅ | ✅ | ✅ | ❌ |
| macOS | ❌ | ✅ | ✅ | ❌ |
| Linux / BSD (GTK) | ✅ ¹ | Runtime ⁷ | ✅ | ❌ |
| Linux / BSD (Wayland) | ✅ | Runtime ⁶ | ❌ | ❌ |
| iOS / tvOS / visionOS | ✅ ³ | Runtime ⁵ | ❌ | ❌ |
| Android | ✅ ³ | ✅ ⁴ | ❌ | ❌ |
| HarmonyOS | ✅ ³ | Runtime ⁵ | Runtime ² | ❌ |
| WASM | ❌ | ❌ | ❌ | ❌ |
| Portable | ❌ | ❌ | ❌ | ❌ |

¹ Linux/GTK derives `dpi_scaling` from `dpi_scale_factor() != 1.0`, so its value is a
**runtime** answer about the display the process is on rather than a constant. On an
unscaled host it reports `false` and is still a backend that can answer.

³ iOS, tvOS, visionOS, Android and HarmonyOS derive `dpi_scaling` from their display service
when the host binding is present (`UIScreen.scale`, `DisplayMetrics.densityDpi / 160`, and
`OH_NativeDisplayManager`). A preview build without that binding reports `false`. The three
UIKit platforms share one backend (`cfg(apple_uikit)`).

⁴ Android's IME column covers **soft-keyboard show/hide** through the `InputMethodManager`
(the operation winit's Android backend performs). Composition text still comes from the host
Activity; this backend does not claim the `GameTextInput` protocol.

² HarmonyOS reports `accessibility` when a bound XComponent has an ArkUI provider. The bridge
posts notifications but does not yet answer accessibility tree queries.

⁵ iOS and Harmony start with IME unavailable. The host declares it ready only after its input
component forwards marked text and commits, and clears readiness before detaching it. This
declaration does not prove that native input has been exercised.

⁶ Wayland reports IME available when a text-input-v3 object has been bound; a retained focus
bridge alone does not establish protocol availability.

⁷ GTK IME requires the unstripped GTK backend, its main thread, a display and a seat.
An IBus connection alone does not establish native event delivery. This does not prove a user
composition.

Two further platform facts are **methods**, not capability flags, so they are not columns above:
`Platform::system_theme()` (`Some(true)` = dark, `None` = the OS did not say) is implemented on
Windows, macOS, iOS/tvOS/visionOS and Android; `Platform::safe_area_insets(window)` is implemented
on iOS/tvOS/visionOS, macOS and Android, answers `Some(zero)` on Windows/GTK/Wayland/Orbital (a
desktop client area has no system-UI overlay) and `None` on HarmonyOS/Web. `text_scale()` reads
Windows' `TextScaleFactor` and Android's `Configuration.fontScale`; the other backends keep the
honest `1.0`.

This table is only as good as the last time someone checked it against `Platform::
capabilities`. The values above were read from each backend's `platform_impl.rs`; when
in doubt, call `capabilities()` rather than trusting a table.

Wayland, Linux/GTK, macOS and Windows have no menu-bar protocol wired up in their
backend, so they keep the menu tree in-process and the host renders it —
advertising a native menu there would be false.

The `native_menu` column is easy to misread, so it is worth knowing where the
values come from: `Platform::capabilities` defaults to an honest all-`false`, and a
backend overrides it with what it actually wires up. **The flag records an
implementation, not an OS feature**: Windows and macOS both *have* an OS menu
API (Win32 menus, `NSMenu`), and the flag is nevertheless `❌` on both because
neither backend calls it — `grep` finds no `create_menu_bar` / `menu_add_item` in
`src/platform/windows/` or `src/platform/macos/`. The same is true of the macOS
`dpi_scaling` column: AppKit supplies the screen scale, but the backend does not
query it, so it reports the honest `false` rather than a promise it cannot keep.
Linux (GTK), Wayland, iOS, Android and HarmonyOS keep the menu in-process.
`default_capabilities_for(family)` exposes the default so you can compare it
against a backend's own report, and the table above is pinned by a test so it
cannot drift from the source.

### 1.4 Host services are a separate question

Three flags answer "can this backend use a *service of the host*" rather than "what does the
toolkit integrate with". They exist so a host can decide **before** acting, instead of
discovering the absence from a call that returns nothing.

| OS | Host clipboard | External open | File picker |
|----|:--------------:|:-------------:|:-----------:|
| Windows | ✅ | ✅ | ✅ ⁴ |
| macOS | ✅ | ✅ | ✅ ⁴ |
| Linux / GTK | ✅ ¹ | ✅ | ✅ ¹ |
| Linux / Wayland | Runtime ⁵ | ✅ ⁵ | ❌ |
| iOS | ✅ ² | ❌ | ❌ |
| Android | ✅ ² | ❌ | Runtime ⁶ |
| HarmonyOS | ✅ ³ | ❌ | ❌ |
| WASM | ❌ | Browser ⁷ | ❌ |
| Portable | ❌ | ❌ | ❌ |

¹ Linux/GTK's clipboard answer has a *session* half: `gtk-native` links the interface
(`GtkClipboard`) and a display with a seat must be there behind it, so the flag is `gtk-native`
**and** a display clipboard being reachable on the GTK main thread. Without `gtk-native` — and on every state-only
backend — `set_clipboard_text` writes an **in-process** record, which is useful inside the library
but invisible to other applications, so the flag is `false` rather than a promise the host would
act on wrongly.

² Mobile answers at *runtime*: the flag is `true` only once the host has run its handshake (iOS:
the UIKit FFI is compiled in; Android: the `JavaVM` is stored **and** the `Activity` `Context` is
attached). Before that, the in-process record is the only clipboard this process can reach, and
the flag says so.

³ HarmonyOS links the SDK's `libpasteboard`/`libudmf` on an OpenHarmony target; a host build
compiles the inert stand-in and reports `false`.

⁵ Wayland reports clipboard support once a `wl_data_device` is bound. External opening hands the
target to `xdg-open`; its flag does not guarantee an installed handler.

⁶ Android's asynchronous picker depends on its JNI host readiness.

⁷ Browser builds can request `window.open`; non-browser previews cannot.

⁴ Windows and macOS report the picker as a **build** fact: `GetOpenFileNameW` / `SHBrowseForFolderW`
and `NSOpenPanel` / `NSSavePanel` are called from the backend, and every failure to *present* them
is reported per call as `Err(Unavailable)` rather than pre-emptively by the flag.

- **Host clipboard** (`clipboard`): whether a copy leaves the process. Use
  [`clipboard_text()`](../api-reference/functions.md) for a read that tells "no text" apart from
  an empty string.
- **External open** (`open_external`): `true` where the backend can hand a URL or path to the
  host's default handler. Call [`Platform::open_external`] rather than spawning `open` /
  `xdg-open` / `cmd` yourself — it refuses an option-shaped target once, in one place, and
  reports "no handler installed" separately from "the request was refused".
- **File picker** (`file_dialog`): `true` where the backend can present the **operating system's**
  chooser and answer with a path. Call [`choose_path`](../api-reference/functions.md) (or its
  three named forms `open_path` / `save_path` / `select_directory`) rather than drawing a list
  yourself. `Ok(Some(path))` is a choice, `Ok(None)` is a cancellation — a complete interaction,
  not an error — and `Err(Unavailable)` means this *session* cannot show it (no display, or the
  wrong thread). `Err(Unsupported)` means this backend has none, which is the flag you are reading.

  **This is a service, not the [`FileDialog`](../api-reference/widgets.md) control.** Both exist
  and they answer different questions. `FileDialog` is a control this crate paints and the
  **host** fills: it has no directory listing of its own, so it is the right choice when the host
  already has a file list (a project tree, a recent-files pane). `choose_path` asks the platform,
  which browses the filesystem itself, so it is the right choice when the host has no list.
  An earlier revision of this chapter said there was no such capability, because it read "is there
  a chooser widget" as the same question as "can the OS browse for me"; the two are different, and
  the flag is what makes the second one answerable before the call.

---

## 2. The `Platform` Trait — Universal Contract

The `Platform` trait defines the **six required methods** a backend must supply —
surface, event loop and lifecycle. Everything else has an honest default that
reports `UnsupportedOnWidget` / `None` for a capability the host lacks, rather than
a write that reports success without taking effect.

```rust
use rust_widgets::platform::{Platform, PlatformCapabilities};

fn inspect_backend(platform: &dyn Platform) {
    println!("Backend: {}", platform.backend_name());
    println!("Family:  {:?}", platform.family());

    let caps: PlatformCapabilities = platform.capabilities();
    println!("DPI scaling:    {}", caps.dpi_scaling);
    println!("IME:            {}", caps.ime);
    println!("Accessibility:  {}", caps.accessibility);
    println!("Native menus:   {}", caps.native_menu);
}
```

### Widget Creation Methods (subset)

| Method | Widget | Signature |
|--------|--------|-----------|
| `create_window` | Window | `(title, x, y, w, h) -> ObjectId` |
| `create_button` | Button | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_checkbox` | CheckBox | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_line_edit` | LineEdit | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_label` | Label | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_radio_button` | RadioButton | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_slider` | Slider | `(parent, x, y, w, h) -> ObjectId` |
| `create_progress_bar` | ProgressBar | `(parent, x, y, w, h) -> ObjectId` |
| `create_combo_box` | ComboBox | `(parent, x, y, w, h) -> ObjectId` |
| `create_list_box` | ListBox | `(parent, x, y, w, h) -> ObjectId` |
| `create_panel` | Panel | `(parent, x, y, w, h) -> ObjectId` |
| `create_menu_bar` | MenuBar | `(parent, x, y, w, h) -> ObjectId` |
| `create_menu` | Menu | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_tool_bar` | ToolBar | `(parent, x, y, w, h) -> ObjectId` |
| `create_status_bar` | StatusBar | `(parent, text, x, y, w, h) -> ObjectId` |
| `create_message_box` | MessageBox | `(parent, title, text, x, y, w, h) -> ObjectId` |
| `create_file_dialog` | FileDialog | `(parent, x, y, w, h) -> ObjectId` |
| `create_color_dialog` | ColorDialog | `(parent, x, y, w, h) -> ObjectId` |
| `create_font_dialog` | FontDialog | `(parent, x, y, w, h) -> ObjectId` |
| `create_spin_box` | SpinBox | `(parent, x, y, w, h) -> ObjectId` |
| `create_list_view` | ListView | `(parent, x, y, w, h) -> ObjectId` |
| `create_scroll_area` | ScrollArea | `(parent, x, y, w, h) -> ObjectId` |

Common widget mutation methods: `show_widget`, `hide_widget`, `set_widget_geometry`,
`set_widget_text`, `get_widget_text`, `set_widget_enabled`, `is_widget_enabled`,
`set_widget_visible`, `is_widget_visible`, `set_widget_ime_enabled`,
`is_widget_ime_enabled`, `set_widget_accessibility_name`, `get_widget_accessibility_name`.

---

## 3. `BackendState<K>` — Thread-Safe HashMap State Store

`BackendState<K>` is a thread-safe, serde-serializable state store used by
state-driven backends (Android, iOS, WASM, Harmony, Embedded). It stores
widget records, menu events, widget trigger events, clipboard text, and
drag-and-drop events behind `Mutex` guards.

```rust
use rust_widgets::platform::state::BackendState;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum MyKind { Button, Label }

let state = BackendState::<MyKind>::new();

// Create a widget; returns an auto-incrementing ObjectId
let id = state.create_widget(MyKind::Button, "Click Me", 0, 0, 120, 32);

// Query widget state
assert!(state.contains_widget(id));
assert_eq!(state.kind_of(id), Some(MyKind::Button));
assert!(state.is_kind(id, MyKind::Button));
assert_eq!(state.text(id), "Click Me");

// Mutate widget state
state.set_visible(id, false);
state.set_geometry(id, 10, 20, 200, 40);
state.set_text(id, "Updated");
state.set_enabled(id, false);
state.set_ime_enabled(id, true);
state.set_accessibility_name(id, "Submit button");
```

### Event Queues

`BackendState` maintains internal queues for menu, widget trigger, clipboard, and
drag-drop events:

```rust
// Menu events
state.push_menu_event(item_id);
while let Some(id) = state.pop_menu_event() {
    println!("Menu item {} triggered", id);
}

// Typed widget trigger events
state.inject_widget_trigger_event(widget_id, WidgetTriggerKind::Clicked);
while let Some(event) = state.pop_widget_trigger_event() {
    match event.kind {
        WidgetTriggerKind::Clicked => { /* handle click */ }
        WidgetTriggerKind::ValueChanged => { /* handle change */ }
        _ => {}
    }
}

// Clipboard
state.set_clipboard_text("Hello clipboard");
let text = state.clipboard_text();
```

---

## 4. Runtime Backend Selection

Backend selection happens at compile time and auto-detection at runtime:

### Compile-Time Selection

```rust
// src/platform/runtime.rs — conditional compilation per target.
//
// Note what a backend is chosen *for*: its surface and event loop. It is never
// chosen for "which controls it can build", because every backend paints the same
// Rust-drawn controls.

#[cfg(all(target_os = "windows", not(feature = "embedded")))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(WindowsPlatform::new())
}

#[cfg(all(target_os = "macos", not(feature = "embedded")))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(SelectedMacOSPlatform::new())  // Dispatches to objc2 or cocoa
}

#[cfg(all(target_os = "linux", not(feature = "embedded"), feature = "linux-wayland"))]
fn create_native_platform() -> Box<dyn Platform> {
    if is_wayland_session() {
        Box::new(WaylandPlatform::new())
    } else {
        Box::new(LinuxPlatform::new())
    }
}

// No OS matched: an in-memory surface with no host behind it. This is a
// supported backend, not an error — it is what makes `mini` testable.
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn create_native_platform() -> Box<dyn Platform> {
    Box::new(PortablePlatform::new())
}
```

### Where controls come from

Since a backend no longer builds controls, asking for one goes through the
control backend / factory, never through `Platform`:

```rust
use rust_widgets::widget::WidgetFactory;
use rust_widgets::core::Rect;

let factory = WidgetFactory::new_with_defaults();
let mut button = factory
    .create("button", Rect::new(10, 10, 100, 30), "OK")
    .expect("button is a registered widget kind");

// Properties are read and written through the same contract, whatever the OS.
let label = factory.read_property(button.as_ref(), "text")?;
factory.write_property(button.as_mut(), "text", "Save".into())?;
# Ok::<(), rust_widgets::CapabilityAccessError>(())
```

The generic property API is the one to reach for. Each control implements
`WidgetProperties` itself, so a property that exists is readable and writable the
same way on every platform — there is no per-OS `if`/`else` at the call site.

### Global Singleton

The platform backend is stored in a `OnceLock` singleton, initialized on first access:

```rust
use rust_widgets::platform;

// Initialize, run, quit
platform::init();
platform::run();
platform::quit();

// Query capabilities
let caps = platform::capabilities();

// Get DPI scale factor
let dpi = platform::dpi_scale_factor();

// Check runtime GUI mode
match platform::runtime_gui_mode() {
    RuntimeGuiMode::NativeInteractive => println!("Running with native windows"),
    RuntimeGuiMode::PreviewOrStub => println!("Running in preview/stub mode"),
}
```

---

## 5. Device Class and Touch Targets

The supported device classes live in `TouchTargetSize`, and the running build
extends one of them through a platform fact (never through an OS check in the
caller).

```rust
use rust_widgets::core::Size;
use rust_widgets::platform::profile::recommended_touch_target;

// Which class this build is: Phone (mobile), Tablet, Desktop or Embedded.
let class = recommended_touch_target();

// Recommended minimum target and spacing in logical pixels.
let target = class.dimensions();
let spacing = class.spacing();
println!("target {}x{}, spacing {}", target.width, target.height, spacing);

// Expand only the hit-test region; visual geometry is unchanged.
let hit = rect.expand_to_touch_target(target);

// A layout can grow a child instead (the caller clamps it to the parent).
let child = rust_widgets::layout::grow_to_min_touch_size(child_rect, target);

// Same fact, asked where a theme or control needs it.
let minimum_hit = rust_widgets::widget::metrics::minimum_hit_size();
```

### Touch Target Sizes

| Class | Target | Spacing | Typical Device |
|-------|:---:|:---:|-------------|
| `TouchTargetSize::Desktop` | 32×32 | 8px | Mouse + keyboard, optional touch |
| `TouchTargetSize::Tablet` | 44×44 | 12px | Touch-first large screen |
| `TouchTargetSize::Phone` | 48×48 | 16px | One-handed touch |
| `TouchTargetSize::Embedded` | 40×40 | 10px | Dedicated hardware |
| `TouchTargetSize::Projection` | 24×24 | 6px | Remote control (`projection` feature) |

`LayoutContext::min_touch_size` defaults to the same value, so a layout and a
control's own hit region cannot disagree.

### Environment Preferences

Scale and motion preferences come from the installed environment snapshot:

```rust
use rust_widgets::style::environment::environment;

let env = environment();
let text_scale = env.effective_text_scale();    // clamped to 0.25..=8.0
let layout_scale = env.effective_layout_scale();
let reduced_motion = env.prefers_reduced_motion();
```

High contrast is a theme setting rather than an environment field:

```rust
use rust_widgets::style::HighContrastMode;
use rust_widgets::theme::global_theme_manager;

global_theme_manager().set_high_contrast(HighContrastMode::WhiteOnBlack);
```

---

## 6. Clipboard System

### `RichClipboardBackend` Trait

Each platform can implement rich clipboard support for text, HTML, RTF, images,
and file lists:

```rust
use rust_widgets::platform::clipboard::{
    RichClipboardBackend, ClipboardContent, MockClipboard,
};

// Use MockClipboard for testing
let clip = MockClipboard::new();

// Set plain text
clip.set_contents(ClipboardContent::Text("Hello".into()));

// Set HTML with plain-text fallback
clip.set_contents(ClipboardContent::Html {
    html: "<b>bold</b>".into(),
    plain: "bold".into(),
});

// Check format support
assert!(clip.has_format("text/plain"));
assert!(!clip.has_format("text/html"));

// Retrieve content
if let Some(content) = clip.get_contents() {
    match content {
        ClipboardContent::Text(t) => println!("Text: {}", t),
        ClipboardContent::Html { html, plain } => println!("HTML: {}, Plain: {}", html, plain),
        ClipboardContent::Rtf(data) => println!("RTF: {} bytes", data.len()),
        ClipboardContent::Image { width, height, .. } => println!("Image: {}×{}", width, height),
        ClipboardContent::Files(paths) => println!("Files: {:?}", paths),
    }
}
```

### Platform Clipboard Integration

The `Platform` trait exposes `clipboard_backend()` which returns
`Option<&dyn RichClipboardBackend>`. It answers `Some` where the backend reaches the *host*
clipboard — macOS (`NSPasteboard`), Windows (`CF_UNICODETEXT`/`CF_HTML`), Linux/GTK (GDK),
iOS (`UIPasteboard`), Android (`ClipboardManager`), HarmonyOS (`OH_Pasteboard` over UDMF) — and
`None` on WASM, portable, and builds without the platform's own path. Wayland also returns a
rich clipboard object before a host channel exists; consult `capabilities().clipboard` for the
host-service state. Supported formats depend on the backend, so check the requested format rather
than assuming all backends carry the same set.

Two host facts worth knowing before you branch on it: on Linux/GTK a *display* must be reachable
as well as the feature being on, and on the mobile backends the host handshake (iOS: UIKit FFI
compiled in; Android: `JavaVM` + `Activity` `Context`) must have run.

```rust
let platform = rust_widgets::platform::get_platform();

// Plain text via Platform trait
platform.set_clipboard_text("Copied text");
let text = platform.get_clipboard_text();

// Rich content via backend
if let Some(backend) = platform.clipboard_backend() {
    backend.set_clipboard_html("<h1>Title</h1>", "Title");
    backend.set_clipboard_image(&rgba_data, 64, 64);
}
```

---

## 7. Drag & Drop

```rust
use rust_widgets::platform::types::DropEvent;

// Begin a drag operation from a source widget
platform.begin_drag(source_id, "text/plain", b"Dragged text");

// Poll for drop events
while let Some(event) = platform.poll_drop_event() {
    println!("Source:  {}", event.source_widget_id);
    println!("Target:  {}", event.target_widget_id);
    println!("MIME:    {}", event.mime);
    println!("Payload: {} bytes", event.payload.len());
}

// Programmatic injection (for testing)
platform.inject_drop_event(DropEvent {
    source_widget_id: 1,
    target_widget_id: 2,
    mime: "text/plain".into(),
    payload: b"test".to_vec(),
});
```

`BackendState` provides the same operations:

```rust
state.begin_drag(src_id, "text/plain", payload);
if let Some(event) = state.pop_drop_event() {
    // Handle drop
}
state.inject_drop_event(event);
```

> **Scope.** Drag and drop here is **application-internal**. The backends record the drag in
> `BackendState`, and none of them creates the native drag objects an operating-system drag
> requires (Windows `IDropSource`/`IDropTarget` through `DoDragDrop`/`RegisterDragDrop`, and the
> equivalent pasteboard/XDND objects on other desktops). A file dragged in from the desktop
> therefore does not arrive as a `DropEvent`. A host that owns OS-level dragging can still
> deliver the result through `inject_drop_event`; that is the supported extension point.

---

## 8. IME System

The IME bridge provides input method editor integration for East Asian
language input.

### `ImeBridge` Trait

```rust
use rust_widgets::platform::ime::{
    ImeBridge, ImeComposition, ImeCandidatePosition, MockImeBridge,
};

let bridge = MockImeBridge::new();

// Widget gains input focus
bridge.focus_in(text_edit_id);

// Update composition preview (pre-edit text)
bridge.set_composition(&ImeComposition {
    text: "nihao".into(),
    cursor_position: 5,
    selection_length: 0,
});

// Commit finalized text
bridge.commit_text("你好");

// Position the candidate window
bridge.set_candidate_window_position(ImeCandidatePosition { x: 100, y: 200 });

// Widget loses focus
bridge.focus_out(text_edit_id);

assert_eq!(bridge.focused_widget(), None);
```

### Platform IME Backends

| Platform | Implementation | Module |
|----------|---------------|--------|
| Linux | IBus integration | `platform::ime_linux` |
| macOS | `NSTextInputContext` | `platform::ime_macos` |
| Windows | TSF (Text Services Framework) | `platform::ime_windows` |

The `Platform` trait exposes `ime_bridge() -> Option<&dyn ImeBridge>`:

```rust
let platform = rust_widgets::platform::get_platform();
if let Some(bridge) = platform.ime_bridge() {
    if bridge.is_active() {
        bridge.focus_in(widget_id);
    }
}
```

---

## 9. Accessibility

### `A11yTree` — Cross-Platform Accessibility Node Tree

The accessibility system tracks 28 semantic roles and supports screen reader
navigation.

```rust
use rust_widgets::platform::accessibility::{
    A11yTree, A11yNode, A11yState, A11yRole, A11yProvider,
};

let mut tree = A11yTree::new();

// Register a widget node
let node = A11yNode::new(
    42,
    A11yState {
        role: A11yRole::Button,
        label: "Submit".into(),
        enabled: true,
        ..Default::default()
    },
);
tree.register_node(node);

// Query by role
let buttons = tree.find_by_role(A11yRole::Button);
for id in &buttons {
    if let Some(node) = tree.get(*id) {
        println!("Found button: {}", node.state.label);
    }
}

// Focus navigation
tree.focus_next();
tree.focus_previous();

// Dynamic queries
let query_results = tree.query(|node| {
    node.state.role == A11yRole::Button && node.state.enabled
});
```

### A11yRole Enum (28 roles)

`Unknown` • `Button` • `Label` • `TextField` • `CheckBox` • `RadioButton` •
`Slider` • `ProgressBar` • `List` • `Table` • `Image` • `Link` • `Heading` •
`Paragraph` • `Group` • `Window` • `Dialog` • `Menu` • `MenuItem` • `Tab` •
`Switch` • `Alert` • `ComboBox` • `SpinButton` • `StatusBar` • `ToolTip` • `Tree`

Roles automatically map to platform-specific roles: `NSAccessibilityRole` (macOS),
UIA control types (Windows), and AT-SPI roles (Linux).

### `A11yProvider` Trait

```rust
pub trait A11yProvider {
    fn register_widget(&mut self, id: ObjectId, role: A11yRole, label: &str);
    fn unregister_widget(&mut self, id: ObjectId);
    fn update_widget_state(&mut self, id: ObjectId, state: A11yState);
    fn announce(&self, message: &str);
    fn focus_next(&mut self) -> Option<ObjectId>;
    fn focus_previous(&mut self) -> Option<ObjectId>;
    fn tree(&self) -> &A11yTree;
    fn tree_mut(&mut self) -> &mut A11yTree;
}
```

### `AccessibilityBridge` Trait (Platform-Level)

```rust
pub trait AccessibilityBridge {
    fn set_accessibility_name(&self, id: ObjectId, name: &str);
    fn accessibility_name(&self, id: ObjectId) -> String;
    fn notify_name_changed(&self, id: ObjectId);
    fn notify_value_changed(&self, id: ObjectId);
    fn notify_state_changed(&self, id: ObjectId);
    fn notify_focus_changed(&self, id: ObjectId);
    fn set_aria_properties(&self, id: ObjectId, properties: AriaProperties);
}
```

Wiring focus management to accessibility:

```rust
use rust_widgets::platform::wire_focus_manager_to_a11y;
use rust_widgets::event::focus::FocusManager;

let mut fm = FocusManager::new();
wire_focus_manager_to_a11y(&mut fm);
// Focus changes are now forwarded to the platform accessibility bridge
```

### Platform Accessibility Modules

| Platform | Module | Bridge |
|----------|--------|--------|
| macOS | `platform::accessibility::macos` | NSAccessibility |
| Windows | `platform::accessibility::windows` | UIAutomation |
| Linux | `platform::accessibility::linux` | AT-SPI (via zbus) |

---

## 10. Menu System

```rust
use rust_widgets::platform::get_platform;

let platform = get_platform();

// Create a menu bar attached to a window
let menu_bar = platform.create_menu_bar(window_id, 0, 0, 800, 24);
platform.attach_menu_bar_to_window(window_id, menu_bar);

// Create sub-menus
let file_menu = platform.create_menu(menu_bar, "File", 0, 0, 60, 24);

// Add menu items
let new_id = platform.menu_add_item(file_menu, "New", Some("Ctrl+N"));
let open_id = platform.menu_add_item(file_menu, "Open...", Some("Ctrl+O"));
platform.menu_add_item(file_menu, "Save", Some("Ctrl+S"));

// Poll for menu triggers
while let Some(triggered_id) = platform.poll_menu_triggered() {
    if triggered_id == new_id {
        println!("New file");
    } else if triggered_id == open_id {
        println!("Open file");
    }
}

// Programmatic injection (for testing)
platform.inject_menu_trigger(new_id);

// Poll typed widget triggers
while let Some(trigger) = platform.poll_widget_trigger_event() {
    match trigger.kind {
        WidgetTriggerKind::Clicked => { /* handle click */ }
        WidgetTriggerKind::ValueChanged => { /* handle value change */ }
        WidgetTriggerKind::SelectionChanged => { /* handle selection */ }
        WidgetTriggerKind::Closed => { /* handle close */ }
        WidgetTriggerKind::Unknown => { /* fallback */ }
    }
}
```

### `WidgetTriggerKind` Enum

| Variant | Value | Description |
|---------|:---:|-------------|
| `Unknown` | 0 | No concrete trigger semantic |
| `Clicked` | 1 | Primary activation (button click, checkbox toggle) |
| `ValueChanged` | 2 | Stateful value changed (line edit, slider) |
| `SelectionChanged` | 3 | Current selection updated (combo/list/tree/table) |
| `Closed` | 4 | Widget/window closed lifecycle trigger |

---

## 11. Capability Negotiation

The `CapabilityContract` system negotiates runtime capabilities between native
desktop profiles and constrained embedded profiles.

### `PlatformCapabilities` Flags

```rust
pub struct PlatformCapabilities {
    pub dpi_scaling: bool,           // High-DPI support
    pub ime: bool,                   // IME integration
    pub accessibility: bool,         // Accessibility bridge
    pub native_menu: bool,           // Native menu support
    pub typed_widget_trigger: bool,  // Typed widget events
    pub clipboard: bool,             // Host clipboard
    pub open_external: bool,         // Hand a URL/path to the host handler
}
```

### `NativeCapabilityContract`

Used by desktop-capable runtimes (Windows, macOS, Linux).

This is a **type alias** for `PlatformCapabilities`, not a separate struct. It
carries the same flags, and it must: the negotiation result and the backend's
own report would otherwise be able to disagree, and a new capability would be
added to one and silently dropped by the other. The name is kept because it is the
vocabulary of the negotiation API (`CapabilityContract::Native(..)`,
`Platform::native_capability_contract`); because it is an alias, the two are
interchangeable and no conversion exists to get wrong.

| Field | Description |
|-------|-------------|
| `dpi_scaling` | DPI-aware geometry and text |
| `ime` | Input method editor support |
| `accessibility` | Screen reader bridge |
| `native_menu` | Platform-native menu bar |
| `typed_widget_trigger` | Typed trigger events |
| `clipboard` | Host clipboard for text (not just an in-process buffer) |
| `open_external` | Can hand a URL/path to the host's default handler |

### `EmbeddedCapabilityContract`

Used by embedded/constrained runtimes:

| Field | Description |
|-------|-------------|
| `fixed_dpi` | Fixed DPI scale factor (1.0) |
| `low_memory_mode` | Low-memory behavior expected |
| `typed_widget_trigger` | Typed trigger events |

### Negotiation

```rust
use rust_widgets::platform::{negotiate_capability_contract, CapabilityContract};
use rust_widgets::core::RuntimeProfile;

let contract = negotiate_capability_contract(RuntimeProfile::Full);
match contract {
    CapabilityContract::Native(native) => {
        println!("DPI scaling:   {}", native.dpi_scaling);
        println!("IME:           {}", native.ime);
        println!("Accessibility: {}", native.accessibility);
        println!("Native menus:  {}", native.native_menu);
    }
    CapabilityContract::Embedded(embedded) => {
        println!("Fixed DPI:       {}", embedded.fixed_dpi);
        println!("Low memory mode: {}", embedded.low_memory_mode);
    }
}
```

Fallback contracts are provided when the platform backend does not publish a
contract — ensuring deterministic behavior in all environments.

---

## 12. On-Screen Keyboard (Mobile)

> **This section previously documented `rust_widgets::platform::virtual_keyboard::{VirtualKeyboard, KeyboardNotch, KeyboardState}`.**
> No such module exists in the crate — it was removed before 2.0.0 (see
> [`docs/MIGRATION_GUIDE.md`](../../../docs/MIGRATION_GUIDE.md), which lists
> `platform::virtual_keyboard::VirtualKeyboard` as deleted). The example it showed
> could never compile. It is replaced below with the APIs that do exist.

The library does **not** own the on-screen keyboard. A soft keyboard is a host
concern: iOS and Android show and hide it through the system, and the platform
layer reports the resulting facts so layout code can react. The observable
surface is the input-method (IME) contract plus the reported capabilities:

```rust
use rust_widgets::platform::{backend_name, capabilities, get_platform};

// Ask the backend what it is. There is no `cfg(target_os)` in caller code:
// the answer is a runtime fact.
println!("backend: {}", backend_name());

// Text entry on touch devices goes through the input-method surface. Each
// backend implements the `ImeBridge` trait (see `src/platform/ime.rs`); a host
// drives composition through the platform's IME entry points rather than
// through a keyboard-lifecycle object the library would have to invent.
let _ = get_platform();

// Capabilities are facts the backend reports, so the same caller code runs on
// every platform and adapts at runtime.
let caps = capabilities();
println!("ime: {}", caps.ime);
```

Note the capability you check for text entry is `ime`; there is no separate
"soft keyboard" flag, because whether the keyboard is hardware or on-screen is
the host's business, while *IME composition* is the part the library supports.

---

## 13. Platform-Specific Backends Overview

### Linux

```rust
// Auto-detection of Wayland vs X11/GTK
#[cfg(all(target_os = "linux", feature = "linux-wayland"))]
fn is_wayland_session() -> bool {
    std::env::var("WAYLAND_DISPLAY").is_ok()
        || std::env::var("XDG_SESSION_TYPE")
            .map(|t| t.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false)
}
```

### macOS (objc2 Bridge)

The `macos_objc2` module provides a modern Objective-C bridge. The
`SelectedMacOSPlatform` dispatches to the appropriate backend based on
feature flags.

### Windows

`WindowsPlatform` provides full Win32 API integration with native windowing,
clipboard, drag-and-drop, and accessibility via UIAutomation.

### Mobile (iOS / Android)

State-driven backends (`IosMobilePlatform`, Android JNI bridge) use
`BackendState<K>` for widget management. The Android JNI bridge exposes
native methods for view creation.

```rust
#[cfg(feature = "mobile-api")]
rust_widgets::platform::mobile_attach_to_native_view(native_handle);
let name = rust_widgets::platform::mobile_backend_name();
```

### WASM / Embedded

Both use `BackendState`-based state management. Embedded targets support
`no_std` via the `mini` feature flag with arena-allocated collections.

---

## 14. Cross-Platform Patterns

### Feature-Gated Platform Code

```rust
#[cfg(target_os = "linux")]
fn platform_specific_setup() { /* GTK init */ }

#[cfg(target_os = "macos")]
fn platform_specific_setup() { /* NSApplication init */ }

#[cfg(target_os = "windows")]
fn platform_specific_setup() { /* CoInitialize */ }
```

### Query Backend Identity at Runtime

Prefer `runtime_gui_mode()` over matching on the name: the name is a string a backend chooses
for itself and nothing fails to compile when it changes, so a hand-written `match` on it goes
stale silently. `runtime_gui_mode()` answers the question you actually have.

```rust
use rust_widgets::{runtime_gui_mode, RuntimeGuiMode};

if runtime_gui_mode() == RuntimeGuiMode::PreviewOrStub {
    // This build creates no window: the host owns presentation, or the native
    // toolkit is not compiled in. Tell the user rather than leaving them with a
    // log full of progress and no window.
}
```

When you do need the identity itself (a diagnostic line, a support report), read it and print it —
but do not branch on it for a capability decision, because `capabilities()` is the query that
authoritatively answers those:

```rust
let platform = rust_widgets::platform::get_platform();
let caps = platform.capabilities();
println!("backend={} family={:?}", platform.backend_name(), platform.family());
println!(
    "dpi={} ime={} a11y={} native_menu={}",
    caps.dpi_scaling, caps.ime, caps.accessibility, caps.native_menu
);
```

The names to expect, as of this revision:

| Backend | `backend_name()` |
|---|---|
| Windows | `WindowsPlatform` |
| macOS (cocoa-legacy) | `cocoa` |
| macOS (objc2 preview) | `macos-objc2-preview` |
| Linux/GTK | `gtk` (or `linux-state-backend` without the `gtk-native` feature) |
| Linux/Wayland | `wayland` |
| iOS | `ios-state-backend` |
| Android | `android-state-backend` (the JNI mobile preview is `android-mobile`) |
| HarmonyOS | `harmony-state-backend` |
| WASM | `wasm-state-backend` |
| Portable / `mini` | `portable` |

> An earlier revision of this section matched on `"harmony-desktop"`, which no longer exists — the
> backend renamed itself to `harmony-state-backend` because the old name advertised a *desktop*
> classification the backend does not act on (HarmonyOS is the mobile OS it exists for). Nothing
> failed to compile. That is the whole argument for asking `runtime_gui_mode()` instead.

### Wire Accessibility to Focus Manager

```rust
use rust_widgets::platform::wire_focus_manager_to_a11y;
use rust_widgets::event::focus::FocusManager;

let mut fm = FocusManager::new();
wire_focus_manager_to_a11y(&mut fm);
// All focus changes are now relayed to the platform accessibility bridge
```

### Complete Cross-Platform Initialization

```rust
use rust_widgets::platform;
use rust_widgets::platform::profile::recommended_touch_target;
use rust_widgets::core::RuntimeProfile;

fn main() {
    let class = recommended_touch_target();
    println!("Running on {:?} device class", class);

    platform::init();

    let caps = platform::capabilities();
    if caps.ime {
        println!("IME support: enabled");
    }

    if let Some(bridge) = platform::get_platform().accessibility_bridge() {
        println!("Accessibility bridge: available");
    }

    let contract = negotiate_capability_contract(RuntimeProfile::Full);
    println!("Capability contract: {:?}", contract);

    // ... create windows, widgets ...

    platform::run();
}
```
