# API Reference

This chapter provides a comprehensive, module-by-module reference for the
entire `rust_widgets` public API. Use this as a quick lookup when you need to
find the right type, function, or trait for your task.

The library version documented here is **4.6.1**. Code examples assume
`use rust_widgets::*;` or explicit paths as shown.

---

## Table of Contents

1. [Top-Level Functions](#top-level-functions)
2. [Application Lifecycle (`app`)](#application-lifecycle-app)
3. [Core Primitives (`core`)](#core-primitives-core)
4. [Widget System (`widget`)](#widget-system-widget)
5. [Widget Properties (`WidgetProperties`)](#widget-properties)
6. [Layout System (`layout`)](#layout-system-layout)
7. [Event System (`event`)](#event-system-event)
8. [Rendering System (`render`)](#rendering-system-render)
9. [Render Engine (`render_engine`)](#render-engine-render_engine)
10. [Style & Theming (`style`, `theme`)](#style--theming-style-theme)
11. [Platform Abstraction (`platform`)](#platform-abstraction-platform)
12. [Error System (`error`)](#error-system-error)
13. [Action Framework (`action`)](#action-framework-action)
14. [Shortcut System (`shortcut`)](#shortcut-system-shortcut)
15. [Data Binding (`data_binding`)](#data-binding-data_binding)
16. [Signal/Slot (`signal`)](#signalslot-signal)
17. [Internationalization (`i18n`)](#internationalization-i18n)
18. [Gesture Recognition (`gesture`)](#gesture-recognition-gesture)
19. [Charts & Data Visualization (`chart`)](#charts--data-visualization-chart)
20. [PDF Generation (`pdf`)](#pdf-generation-pdf)
21. [Printing (`print`)](#printing-print)
22. [Memory Management (`memory`)](#memory-management-memory)
23. [Performance (`performance`)](#performance-performance)
24. [Adaptive Quality (`quality`)](#adaptive-quality-quality)
25. [Control Backend (`control_backend`)](#control-backend-control_backend)
26. [Object System (`object`)](#object-system-object)
27. [Web Capabilities (`web`)](#web-capabilities-web)
28. [Undo/Redo (`undo`)](#undoredo-undo)
29. [Clipboard (`clipboard`)](#clipboard-clipboard)
30. [GPU Acceleration (`gpu`, `wgpu_backend`)](#gpu-acceleration-gpu_backend)
31. [Embedded Support (`embedded`)](#embedded-support-embedded)
32. [Language Bindings (`bindings`)](#language-bindings-bindings)
33. [Media Modules (`audio`, `video`, `image`)](#media-modules-audio-video-image)
34. [Feature Flags Reference](#feature-flags-reference)
35. [Error Codes Reference](#error-codes-reference)
36. [FFI / C ABI Reference](#ffi--c-abi-reference)

---

## Top-Level Functions

The crate root (`rust_widgets`) exposes a set of convenience functions for rapid
application development without the `App` wrapper. These are ideal for simple
scripts or FFI entry points.

### Lifecycle Functions

| Function | Signature | Description |
|---|---|---|
| `init` | `fn()` | Initialize the runtime (picks platform backend automatically) |
| `run` | `fn()` | Enter the main event loop (blocks until `quit`) |
| `quit` | `fn()` | Signal the event loop to exit |

### Window Creation

```rust
pub fn create_window(title: &str, x: i32, y: i32, width: u32, height: u32) -> ObjectId;
```

### Widget Creation

Each function creates a widget, returns its `ObjectId`, and adds it as a child
of `parent`.

| Function | Return `ObjectId` | Notes |
|---|---|---|
| `create_button(parent, text, x, y, w, h)` | Button | Standard push button |
| `create_checkbox(parent, text, x, y, w, h)` | CheckBox | Toggle checkbox |
| `create_line_edit(parent, text, x, y, w, h)` | LineEdit | Single-line text input |
| `create_label(parent, text, x, y, w, h)` | Label | Static text display |
| `create_radio_button(parent, text, x, y, w, h)` | RadioButton | Exclusive selection |
| `create_slider(parent, x, y, w, h)` | Slider | Value slider |
| `create_progress_bar(parent, x, y, w, h)` | ProgressBar | Progress indicator |
| `create_combo_box(parent, x, y, w, h)` | ComboBox | Dropdown selector |
| `create_list_box(parent, x, y, w, h)` | ListBox | List selection |
| `create_panel(parent, x, y, w, h)` | Panel (GroupBox) | Container panel |
| `create_frame(parent, x, y, w, h)` | Frame | Draws a border/frame around its child |
| `create_dialog(parent, title, x, y, w, h)` | Dialog | Generic titled dialog hosting one content widget |
| `create_message_box(parent, title, text, x, y, w, h)` | MessageBox | Modal message dialog |
| `create_file_dialog(parent, title, x, y, w, h)` | FileDialog | File picker |
| `create_color_dialog(parent, title, x, y, w, h)` | ColorDialog | Color picker |
| `create_font_dialog(parent, title, x, y, w, h)` | FontDialog | Font picker |
| `create_spin_box(parent, x, y, w, h)` | SpinBox | Numeric spin control |
| `create_list_view(parent, x, y, w, h)` | ListView | Table-style list |
| `create_tree_table(parent, x, y, w, h)` | TreeTable | Tree rows plus table columns |
| `create_breadcrumb(parent, x, y, w, h)` | Breadcrumb | Navigation trail of segments |
| `create_signature_pad(parent, x, y, w, h)` | SignaturePad | Freehand signature capture surface |
| `create_drop_zone(parent, x, y, w, h)` | DropZone | Named drag-and-drop target |
| `create_scroll_area(parent, x, y, w, h)` | ScrollArea | Scrollable container |

### Widget Manipulation

```rust
pub fn show_widget(id: ObjectId);
pub fn hide_widget(id: ObjectId);
pub fn set_widget_geometry(id: ObjectId, x: i32, y: i32, w: u32, h: u32);
pub fn set_widget_text(id: ObjectId, text: &str);
pub fn get_widget_text(id: ObjectId) -> String;
pub fn set_widget_enabled(id: ObjectId, enabled: bool);
pub fn is_widget_enabled(id: ObjectId) -> bool;
pub fn set_widget_visible(id: ObjectId, visible: bool);
pub fn is_widget_visible(id: ObjectId) -> bool;
```

### Combo Box Operations

```rust
pub fn combo_box_add_item(id: ObjectId, text: &str);
pub fn combo_box_clear_items(id: ObjectId);
pub fn combo_box_set_current_index(id: ObjectId, index: u32);
pub fn combo_box_current_index(id: ObjectId) -> i32;
pub fn combo_box_item_count(id: ObjectId) -> u32;
pub fn combo_box_item_text(id: ObjectId, index: u32) -> String;
```

### List Box Operations

```rust
pub fn list_box_add_item(id: ObjectId, text: &str);
pub fn list_box_remove_item(id: ObjectId, index: u32);
pub fn list_box_clear_items(id: ObjectId);
pub fn list_box_set_current_index(id: ObjectId, index: u32);
pub fn list_box_current_index(id: ObjectId) -> i32;
pub fn list_box_item_count(id: ObjectId) -> u32;
pub fn list_box_item_text(id: ObjectId, index: u32) -> String;
```

### Event Polling (Polling API)

```rust
pub fn poll_widget_triggered() -> Option<ObjectId>;
pub fn poll_widget_trigger_event() -> Option<(ObjectId, u32)>;
pub fn inject_widget_trigger_event(id: ObjectId, kind: u32) -> bool;
```

### Clipboard

```rust
pub fn set_clipboard_text(text: &str);
pub fn get_clipboard_text() -> String;
pub fn platform_clipboard() -> Option<&'static dyn crate::platform::clipboard::RichClipboardBackend>;
```

### Menu/ToolBar

```rust
pub fn create_menu_bar(parent: ObjectId, x: i32, y: i32, w: u32, h: u32) -> ObjectId;
pub fn create_menu(parent: ObjectId, text: &str, x: i32, y: i32, w: u32, h: u32) -> ObjectId;
pub fn attach_menu_bar_to_window(window: ObjectId, menu_bar: ObjectId) -> bool;
pub fn menu_add_item(parent_menu: ObjectId, text: &str, shortcut: &str) -> ObjectId;
pub fn poll_menu_triggered() -> Option<ObjectId>;
pub fn inject_menu_trigger(menu_item_id: ObjectId) -> bool;
pub fn create_tool_bar(parent: ObjectId, x: i32, y: i32, w: u32, h: u32) -> ObjectId;
pub fn create_status_bar(parent: ObjectId, text: &str, x: i32, y: i32, w: u32, h: u32) -> ObjectId;
```

### Drag & Drop

```rust
pub fn begin_drag(source: ObjectId, mime_type: &str, payload: &[u8]) -> bool;
pub fn poll_drop_event() -> Option<DropEvent>;
pub fn inject_drop_event(source: ObjectId, target: ObjectId, mime: &str, payload: &[u8]) -> bool;
```

### IME & Accessibility

```rust
pub fn set_widget_ime_enabled(id: ObjectId, enabled: bool);
pub fn is_widget_ime_enabled(id: ObjectId) -> bool;
pub fn platform_ime_bridge() -> Option<ImeBridge>;
pub fn set_widget_accessibility_name(id: ObjectId, name: &str);
pub fn get_widget_accessibility_name(id: ObjectId) -> String;
```

---

## Application Lifecycle (`app`)

The `app` module is the **preferred entry point** for production applications.

### Core Types

```rust
pub struct App { /* ... */ }
pub struct AppConfig {
    pub app_name: String,
    pub organization: String,
    pub version: String,
    pub enable_i18n: bool,
    pub enable_accessibility: bool,
}
```

### App Methods

| Method | Signature | Description |
|---|---|---|
| `new` | `fn() -> Self` | Create application with the default config |
| `with_config` | `fn(config: AppConfig) -> Self` | Create application with the given config |
| `config` / `config_mut` | `fn(&self) -> &AppConfig` / `fn(&mut self) -> &mut AppConfig` | Read or adjust the active config |
| `lifecycle` / `lifecycle_mut` | `fn(&self) -> &AppLifecycle` | Read startup/exit hooks and the lifecycle state |
| `on_startup` | `fn(self, f: impl FnOnce() + Send + 'static) -> Self` | Run `f` when the loop starts |
| `new_window` | `fn(&self, title: &str, x: i32, y: i32, w: u32, h: u32) -> WindowHandle` | Create a top-level window |
| `windows` | `fn(&self) -> Vec<WindowHandle>` | Every open top-level window |
| `run` | `fn(&self)` | Run the event loop |
| `quit` | `fn(&mut self)` | Ask the loop to exit |

### Widget Handle Types

Each handle wraps an `ObjectId` and exposes type-safe operations.

| Handle | Widget Type | Key Operations (besides WidgetHandle) |
|---|---|---|
| `WidgetHandle` | (base trait) | `raw_id()`, `from_raw()`, `show()`, `hide()`, `set_geometry()`, `set_text()`, `text()`, `enable()`, `disable()`, `is_enabled()`, `set_visible()`, `is_visible()`, `on_click()`, `on_value_changed()` |
| `WindowHandle` | Window | `set_title()`, `title()`, `set_icon()`, `set_min_size()`, `min_size()`, `set_frame_presentation()`, `close()` |
| `ButtonHandle` | Button | `set_text()`, `text()` — inherits `WidgetHandle` |
| `LabelHandle` | Label | `set_text()`, `text()` |
| `LineEditHandle` | LineEdit | `set_text()`, `text()`, `set_echo_mode()`, `echo_mode()` |
| `CheckBoxHandle` | CheckBox | `set_checked()`, `is_checked()`, `check_state()`, `set_check_state()` |
| `RadioButtonHandle` | RadioButton | `set_checked()`, `is_checked()` |
| `SliderHandle` | Slider | `set_value()`, `value()`, `set_range()`, `range()` |
| `ProgressBarHandle` | ProgressBar | `set_value()`, `value()`, `set_range()`, `range()` |
| `ComboBoxHandle` | ComboBox | `add_item()`, `clear_items()`, `set_current_index()`, `current_index()`, `item_count()`, `item_text()` |
| `ListBoxHandle` | ListBox | `add_item()`, `remove_item()`, `clear_items()`, `set_current_index()`, `current_index()`, `item_count()` |
| `SpinBoxHandle` | SpinBox | `set_value()`, `value()`, `set_range()`, `set_step()` |
| `ScrollAreaHandle` | ScrollArea | `set_content_widget()`, `content_widget()`, `set_scroll_position()`, `scroll_position()`, `set_content_size()`, `content_size()`, `scroll_to_top()`, `scroll_to_bottom()` |
| `ScrollBarHandle` | ScrollBar | `set_value()`, `value()`, `set_range()` |
| `PanelHandle` | Panel | `set_layout()` |
| `ListViewHandle` | ListView | `set_model()`, `model()` |
| `TabWidgetHandle` | TabWidget | `add_tab()`, `remove_tab()`, `set_current_index()`, `current_index()` |
| `TextEditHandle` | TextEdit | Generic `WidgetHandle` operations only |
| `WebViewHandle` | WebView | Generic `WidgetHandle` operations only |
| `MessageBoxHandle` | MessageBox | `set_title()`, `set_text()`, `add_button()` |
| `DialogHandle` | Dialog | `open()`, `close()`, `result()` |
| `FrameHandle` | Frame | Generic frame container |
| `GridWidgetHandle` | GridWidget | Grid-specialized operations |

### Supporting Types

```rust
pub enum CheckState { Unchecked, Checked, PartiallyChecked }
pub enum EchoMode { Normal, Password, NoEcho }
pub enum SelectionMode { Single, Multi, Extended, None }

pub trait ListModel {
    fn row_count(&self) -> usize;
    fn text(&self, row: usize, col: usize) -> String;
    fn set_text(&mut self, row: usize, col: usize, text: &str);
}
```

### Event-loop assembly

An `EventLoop` needs three hooks before it can deliver anything: a widget
dispatch function, a parent lookup, and a shortcut dispatcher. Installing only
some of them produces a loop that looks wired and silently drops one role, so
`app` supplies one call that installs the complete set.

```rust
pub fn assemble_event_loop(event_loop: &mut EventLoop, runtime: &ActionRuntime);

pub fn assemble_event_loop_with(
    event_loop: &mut EventLoop,
    runtime: &ActionRuntime,
    parent_lookup: Option<Box<dyn Fn(ObjectId) -> Option<ObjectId> + Send + Sync>>,
    dispatch_fn: Option<EventDispatchFn>,
);
```

Call it once after constructing the loop and before starting it: the threaded
loop captures the closures when it spawns. `assemble_event_loop_with` keeps the
default parent lookup and dispatch function when their arguments are `None`, and
always takes the shortcut hook from `runtime`. A host that wants a different
shortcut policy installs it after this call returns.

---

## Core Primitives (`core`)

### Geometry Types

```rust
pub type ObjectId = u64;

pub struct Point {
    pub x: i32,
    pub y: i32,
}
```

`Point` constructors: `new(x, y)`, `origin()`, plus `from_f32()`, `from_u32()`,
`from_i64()`, `from_f64()`, `from_usize()`, `from_isize()` and their `_tuple`
variants. Arithmetic: `Add<(i32, i32)>`.

```rust
pub struct Size {
    pub width: u32,
    pub height: u32,
}
```

`Size` constructors: `new(w, h)`, plus `from_f32()`, `from_i32()`, `from_i64()`,
`from_f64()`, `from_usize()`, `from_isize()` and `_tuple` variants.
Methods: `is_empty()`, `area()`, `aspect_ratio()`.

```rust
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
```

| Method | Signature | Description |
|---|---|---|
| `new` | `(x, y, w, h)` | Create rect |
| `from_position_size` | `(Point, Size)` | Create from position + size |
| `position()` / `size()` | — | Decompose |
| `contains_point(p)` | `-> bool` | Point hit test |
| `intersects(r)` | `-> bool` | Overlap test |
| `contains_rect(r)` | `-> bool` | Full containment |
| `union(r)` | `-> Rect` | Bounding union |
| `intersection(r)` | `-> Rect` | Overlap intersection |
| `expand_to_touch_target(min)` | `-> Rect` | Expand to minimum touch size |
| `center()` | `-> Point` | Rectangle center |
| `right()` / `bottom()` | `-> i32` | Edge coordinates |
| `with_padding(p)` / `with_margin(m)` | `-> Rect` | Inset/outset |
| `shrink(amount)` / `grow(amount)` | `-> Rect` | Uniform inset/outset |
| `clamp_point(p)` | `-> Point` | Clamp point inside |
| `extend_to_include(p)` | `-> Rect` | Expand to include point |
| `area()` | `-> u32` | Width × height |

```rust
pub enum Orientation { Horizontal, Vertical }
```

### Color

```rust
pub struct Color {
    pub r: u8,  // 0-255
    pub g: u8,  // 0-255
    pub b: u8,  // 0-255
    pub a: u8,  // 0-255
}
```

| Method | Description |
|---|---|
| `rgba(r, g, b, a)` | Create from 0-255 values |
| `rgb(r, g, b)` | Opaque color (alpha = 255) |
| `from_rgba_u32(v)` | Packed 0xRRGGBBAA |
| `from_f32(r, g, b, a)` | From 0.0-1.0 floats |
| `parse_hex(s)` | `"#RGB"`, `"#RGBA"`, `"#RRGGBB"`, or `"#RRGGBBAA"` |
| `to_hex_rgb()` / `to_hex_rgba()` | Serialize |
| `with_alpha(a)` | New color with different alpha |
| `blend(other)` | Alpha compositing |
| `luminance()` | Perceived brightness |
| `is_dark()` / `is_light()` | Brightness classification |
| `contrast_color()` | Black or white for readability |
| `invert()` | RGB inversion |

Predefined constants (55+): `BLACK`, `WHITE`, `RED`, `GREEN`, `BLUE`, `YELLOW`,
`CYAN`, `MAGENTA`, `GRAY`, `LIGHT_GRAY`, `DARK_GRAY`, `TRANSPARENT`,
semantic colors (`PRIMARY`, `SECONDARY`, `SUCCESS`, `WARNING`, `ERROR`,
`BACKGROUND`, `FOREGROUND`, `LINK`, `BORDER`, `DIVIDER`, `SELECTION`,
`TOOLTIP`, `INFO`, `NOTIFICATION`, `DISABLED_BACKGROUND`,
`DISABLED_FOREGROUND`), and extended web colors (`ALICE_BLUE`, `BEIGE`,
`CORAL`, `GOLD`, `INDIGO`, `MAROON`, `NAVY`, `OLIVE`, `ORANGE`, `PINK`,
`PURPLE`, `TEAL`, `SKY_BLUE`, `STEEL_BLUE`, etc.).

### Alignment

```rust
pub enum Alignment { Left, Center, Right, Top, Bottom }
pub enum HorizontalAlignment { Left, Center, Right }
pub enum VerticalAlignment { Top, Center, Bottom }
```

Each supports `parse_str()`, `as_str()`, `is_*()` query methods, and conversion
between horizontal/vertical via `from_alignment()`.

### Font

```rust
pub struct Font {
    pub family: String,
    pub size: f32,
    pub weight: u32,    // 100-900 (CSS weight scale)
    pub bold: bool,
    pub italic: bool,
}
```

### Core Enums & Structs

```rust
pub enum RuntimeProfile { Full, Embedded }
pub enum DeviceClass { Desktop, Tablet, Mobile, Embedded, Projector }
pub enum PlatformFamily { Desktop, Embedded, Mobile, Tablet, Projector }

pub struct Version {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}
```

`Version` methods: `new()`, `from_u32()`, `to_u32()`, `parse_str()`,
`is_compatible_with()`, `is_newer_than()`, `is_older_than()`.

```rust
pub struct PlatformCapabilities {
    pub has_gpu: bool,
    pub has_touch: bool,
    pub has_keyboard: bool,
    pub has_mouse: bool,
    pub screen_width: u32,
    pub screen_height: u32,
    pub dpi_scale: f32,
}
```

Factory methods: `desktop()`, `embedded()`, `mobile()`.

```rust
pub struct CoreConfig {
    pub profile: RuntimeProfile,
    pub platform: PlatformFamily,
    pub capabilities: PlatformCapabilities,
    pub version: Version,
}
```

### Core Traits

```rust
pub trait CoreObject: Debug + Send + Sync {
    fn id(&self) -> ObjectId;
    fn set_id(&mut self, id: ObjectId);
    fn type_name(&self) -> &'static str;
}
```

### Coordinate Utilities

The `coords` module provides coordinate system conversions:

```rust
pub fn to_screen_y(cartesian_y: f32, height: f32) -> f32;
pub fn to_cartesian_y(screen_y: f32, height: f32) -> f32;
pub fn to_pdf_y(screen_y: f32, page_height: f32) -> f32;
```

The `rect_merge` module provides:

```rust
pub fn merge_intersecting_rects(rects: &[Rect]) -> Vec<Rect>;
pub fn bounding_rect(rects: &[Rect]) -> Option<Rect>;
```

The `MutexExt` extension trait adds poison recovery:

```rust
pub trait MutexExt<T> {
    fn with_lock<R>(&self, f: impl FnOnce(&mut T) -> R) -> R;
}
```

---

## Widget System (`widget`)

### Core Traits

```rust
pub trait Widget: EventHandler + Any {
    // Required
    fn base(&self) -> &BaseWidget;
    fn base_mut(&mut self) -> &mut BaseWidget;

    // Identity
    fn id(&self) -> ObjectId;
    fn kind(&self) -> WidgetKind;

    // Geometry (10+ methods)
    fn geometry(&self) -> Rect;
    fn set_geometry(&mut self, geometry: Rect);
    fn position(&self) -> Point;
    fn size(&self) -> Size;
    fn min_size(&self) -> Option<Size>;
    fn max_size(&self) -> Option<Size>;
    fn set_min_size(&mut self, ...);
    fn set_max_size(&mut self, ...);

    // State (10+ methods)
    fn is_visible(&self) -> bool;
    fn set_visible(&mut self, visible: bool);
    fn is_enabled(&self) -> bool;
    fn set_enabled(&mut self, enabled: bool);
    fn has_focus(&self) -> bool;

    // Hierarchy
    fn parent(&self) -> Option<ObjectId>;
    fn set_parent(&mut self, parent: Option<ObjectId>);
    fn children(&self) -> Vec<ObjectId>;
    fn add_child(&mut self, child: ObjectId);
    fn remove_child(&mut self, child: ObjectId);

    // Signals
    fn triggered(&self) -> &Signal<ObjectId>;
    fn value_changed(&self) -> &Signal<String>;

    // Styling
    fn style(&self) -> &WidgetStyle;
    fn style_mut(&mut self) -> &mut WidgetStyle;
    fn set_style(&mut self, style: WidgetStyle);
    fn css_class(&self) -> &[String];

    // DPI / Layout
    fn dpi_scale(&self) -> f32;
    fn set_dpi_scale(&mut self, scale: f32);
    fn layout_scale(&self) -> f32;

    // Tooltip
    fn set_tooltip(&mut self, text: String);
    fn tooltip(&self) -> Option<&str>;
}

pub trait Draw {
    fn draw(&self, ctx: &mut RenderContext);
}
```

`BaseWidget` implements all the shared state and 60+ default methods.

### Widget Kind Enum

`WidgetKind` enumerates every widget type in the system (241 in a device profile). Selected variants:

- `Button`, `CheckBox`, `RadioButton`, `Label`
- `LineEdit`, `TextArea`, `ComboBox`, `ListBox`, `SpinBox`, `Dropdown`
- `Slider`, `ProgressBar`, `ScrollBar`, `Spinner`, `Meter`, `Arc`, `Roller`
- `ImageView`, `MiniCanvas`, `MiniChart`, `Line`, `LCDNumber`
- `GroupBox`, `Frame`, `ScrollArea`, `Splitter`, `TabWidget`, `StackedWidget`
- `CollapsiblePane`, `DockWidget`, `MdiArea`, `ToolBox`
- `Window`
- `ToggleButton`, `Switch`
- `Calendar`, `DateEdit`, `TimeEdit`, `DateTimeEdit`, `Dial`
- `KeySequenceEdit`, `PieMenu`, `RibbonBar`, `TabBar`
- `Menu`, `MenuBar`, `StatusBar`, `ToolBar`, `ToolButton`
- `Dialog`, `MessageBox`, `FileDialog`, `ColorDialog`, `FontDialog`, `InputDialog`
- `ProgressDialog`, `PopupWindow`
- `ListView`, `TreeView`, `TreeTable`, `Table`, `DataGrid`, `VirtualList`, `VirtualTable`
- `Breadcrumb`, `SignaturePad`, `DropZone`
- `WebEngineView`, `WebEnginePage`
- (see the widget-system chapter for the complete list)

### Widget Categories

**Base Widgets** (always available):

| Widget | Type Alias | Module |
|---|---|---|
| `Button` | — | `base_widgets::button` |
| `CheckBox` | — | `base_widgets::checkbox` |
| `Label` | — | `base_widgets::label` |
| `RadioButton` | — | `base_widgets::radiobutton` |
| `ToggleButton` | — | `base_widgets::toggle_button` *(non-mini)* |

Input types:

| Widget | Type Alias | Features |
|---|---|---|
| `LineEdit` | — | EchoMode support |
| `TextArea` | — | Multi-line |
| `ComboBox` | — | Dropdown selection |
| `Dropdown` | — | — |
| `ListBox` | — | SelectionMode |
| `SpinBox` | — | Numeric spin |
| `Keyboard` | — | Virtual keyboard |
| `TextEdit` | — | *(non-mini)* |
| `RichEdit` | — | *(non-mini)* |
| `CommandLink` | — | *(non-mini)* |
| `FontComboBox` | — | *(non-mini)* |

Display types:

| Widget | Description |
|---|---|
| `Arc` | Arc/ring display |
| `ImageView` | Image viewer |
| `Line` | Horizontal/vertical separator |
| `Meter` | Gauge meter |
| `MiniCanvas` | Custom drawing surface |
| `MiniChart` | Inline mini chart |
| `ProgressBar` | Progress bar |
| `Roller` | Roller display |
| `ScrollBar` | Scroll bar |
| `Slider` | Value slider |
| `Spinner` | Activity spinner |
| `LcdNumber` | LCD-style display *(non-mini)* |

Container types:

| Widget | Description | Features |
|---|---|---|
| `GroupBox` (a.k.a. `Panel`) | Grouped container | Always available |
| `ScrollArea` | Scrollable viewport | Always available |
| `CollapsiblePane` | Collapsible section | *(non-mini)* |
| `DockWidget` (a.k.a. `DockPanel`) | Dockable panel | *(non-mini)* |
| `MdiArea` | MDI container | *(non-mini)* |
| `Splitter` | Resizable split | *(non-mini)* |
| `StackedWidget` | Stack/pages | *(non-mini)* |
| `TabWidget` | Tab container | *(non-mini)* |
| `ToolBox` | Toolbox container | *(non-mini)* |

Dialog types *(all non-mini)*:

| Widget | Description |
|---|---|
| `Dialog` | Generic titled dialog that hosts one content widget; modal by default |
| `MessageBox` | Modal message dialog |
| `FileDialog` (a.k.a. `DirectoryDialog`) | File/directory picker |
| `ColorDialog` | Color picker |
| `FontDialog` | Font picker |
| `InputDialog` | Input prompt dialog |
| `ProgressDialog` | Progress modal |
| `PopupWindow` | Chrome-only popup (title bar + content rect) |

Menu/Toolbar types *(all non-mini)*:

| Widget | Description |
|---|---|
| `MenuBar` | Top-level menu bar |
| `Menu` (a.k.a. `ContextMenu`) | Dropdown menu |
| `ToolBar` | Toolbar |
| `StatusBar` | Status bar |
| `ToolButton` | Toolbar button |
| `Action` | Action/command |

View types *(all non-mini)*:

| Widget | Description |
|---|---|
| `ListView` | List with model |
| `TableWidget` | Table view |
| `DataGrid` | Filterable data grid |
| `TreeView` (a.k.a. `ColumnView`) | Tree view |
| `VirtualList` (a.k.a. `DataView`) | Virtualized list |
| `VirtualTable` | Virtualized table |
| `TreeTable` | Tree-table hybrid |

### Widget Categories — Reclassified Organization

Widgets from the former `new_widgets` module have been reclassified into dedicated sub-directories:

| Directory | Widgets |
|---|---|
| `nav_widgets/` | `AdaptiveScaffold`, `AppBar`, `BottomNavigationBar`, `NavigationDrawer`, `NavigationStack`, `TabView` |
| `crates/rust-widgets-plots/` | `BarChart`, `LineChart`, `PieChart`, `Sparkline` + the shared chart drawing engine (`engine/charts`, `engine/layout`, `engine/svg`, `engine/types`, `engine/adapter`) |
| `media_widgets/` | `AnimatedImage`, `AudioVisualizer`, `CameraPreview`, `HeroAnimation`, `LottieWidget`, `RiveWidget`, `VideoPlayer` |
| `overlay_widgets/` | `FAB`, `PullToRefresh`, `RefreshControl`, `SwipeToDismiss` |
| `cupertino/` | `CupertinoAlertDialog`, `CupertinoDatePicker`, `CupertinoNavigationBar`, `CupertinoSegmentedControl`, `CupertinoSlider`, `CupertinoSwitch`, `MaterialNavigationRail`, `MaterialSnackbar` |
| `misc_widgets/` | `Avatar`, `BarcodeScanner`, `BezierCurveEditor`, `DateRangePicker`, `DropZone`, `MobileDatePicker`, `QRCode`, `SegmentedButton` |
| `input_widgets/` (extended) | `AutoCompleteEdit`, `EditableComboBox`, `ImePreedit`, `InplaceEditor`, `MaskedEdit`, `MultiSelectComboBox`, `RangeSlider`, `SearchBar`, `SearchBox`, `ShortcutEditor`, `TagInput` |
| `display_widgets/` (extended) | `Badge`, `ColorHistory`, `ColorWell`, `Divider`, `EmptyState`, `FloatingLabel`, `FontPreview`, `Icon`, `ProgressCircle`, `Rating`, `SkeletonLoader`, `Switch` |
| `container_widgets/` (extended) | `Carousel`, `MasonryLayout`, `SafeArea`, `Stepper` |
| `dialog/` (extended) | `BottomSheet`, `Dialog`, `FindReplaceDialog`, `ModalBottomSheet`, `Popover`, `Tooltip`, `WizardDialog` |
| `menu_toolbar/` (extended) | `DropdownMenu`, `MenuButton` |
| `special_widgets/` (extended) | `Breadcrumb`, `SignaturePad`, `TimelineWidget` |
| `view_widgets/` (extended) | `ImageGallery`, `PropertiesPanel`, `PropertyGrid`, `TreeTable` |

### Companion Controls *(non-mini)*

Companions are partner controls: each owns one piece of chrome beside a primary
control — a menu panel for a button, a queue list beside a media player — and
reports every user intent as a signal. They are not part of the capability
property table, so they are reached through the module named below rather than
through `WidgetFactory`.

| Companion | Module | Purpose |
|---|---|---|
| `MenuPanel` | `companions` | Anchored drop-down row list; emits `item_clicked`, `highlighted_changed`, `cancelled` |
| `SpeedDial` | `companions` | Expandable stack of secondary actions beside a `FAB` |
| `SwipeActions` | `companions` | Multi-action background for a swiped row, split into `leading` and `trailing` sides |
| `DrawerSectionHeader` | `companions` | Non-selectable heading row that groups a drawer's items |
| `LayerPanel` | `companions` | Read-only mirror of a `Canvas`'s layers, addressed by layer id |
| `PlaylistPanel` | `companions` | Queue list for `MediaPlayer`; signal indices are positions in the full list |
| `StickyHeader` | `container_widgets::sticky_header` | Content a `ScrollArea` sticky band carries; attached with `ScrollArea::set_sticky_header` |
| `TagGroup` | `display_widgets::tag_group` | Container that lays out and selects real `Tag` children |
| `Chip` | `input_widgets::input_companions` | One removable chip with drag state; the row container is `TagGroup`, and the multi-item pill control is the separate `Chip` in `special_widgets` |
| `StepButtons` | `input_widgets::input_companions` | Increment/decrement buttons partnered with a numeric field |
| `Scrollbar` | `input_widgets::input_companions` | Scroll indicator for the editors; distinct from the `ScrollBar` control |
| `FormatToolbar` | `input_widgets::input_companions` | Bold/italic/… action set for a rich editor |
| `SuggestionPopup` | `input_widgets::suggestion_popup` | Candidate list for combo and completion fields, with two-stage navigation |
| `ValidationBubble` | `input_widgets::validation_bubble` | Field-anchored validation message carrying a severity |
| `RecentValuesPopup` | `input_widgets::recent_values_popup` | De-duplicated, capacity-bounded history of committed values |
| `ChartCrosshair` | `companions` | Reference lines and axis chips under a chart pointer |
| `StepStrip` | `companions` | Numbered step indicator for a multi-step flow; also exposed as the capability widget `step_strip` |
| `GridFindBar` | `view_widgets::grid_find_bar` | Incremental find across a table's columns |
| `ColumnChooser` | `view_widgets::column_chooser` | Show/hide and reorder a table's columns |
| `ThumbnailCache` | `view_widgets::thumbnail_cache` | Bounded LRU cache of down-sampled bitmaps; owns no ink |
| `ModalHost` | `dialog::modal_host` | Modal stack that decides which modal is on top and where a dismissal is routed |
| `MediaTransportBar` | `media_widgets::media_transport` | Play/pause, progress, volume and fullscreen bar for a media control |
| `MediaScrubber` | `media_widgets::media_scrubber` | Buffered progress track with chapter marks |
| `WebFindBar` | `web_widgets::find_bar` | Find bar for a web view |
| `SubtitleBar` | `media_widgets::subtitle_bar` | Wrapping, multi-line caption band |
| `ValueSpinBox` | `macos::value_spinbox` | Editable number field with stepper arrows in one control |
| `PopupItemList` | `macos::popup_item_list` | Small bordered item list opened at a point |
| `CupertinoNavigationStack` | `cupertino::navigation_stack` | Title stack paired with `CupertinoNavigationBar`; emits `popped` and `stack_changed` |

### Web Widgets *(non-mini)*

| Widget | Description |
|---|---|
| `WebView` | Embedded web browser view |
| `WebEngine` | Web engine for rendering |

Associated types: `WebEngineContextMenuRequest`, `WebEngineCookieStore`,
`WebEngineDownloadItem`, `WebEngineFindTextResult`, `WebEngineNotification`,
`WebEnginePage`, `WebEngineScriptDialog`, `WebEngineSettings`,
`WebEngineWebChannel`.

### Advanced Widgets *(non-mini)*

| Widget | Description |
|---|---|
| `Calendar` | Date calendar picker |
| `DateEdit` (a.k.a. `DatePicker`) | Date editor |
| `TimeEdit` (a.k.a. `TimePicker`) | Time editor |
| `DateTimeEdit` (a.k.a. `DateTimePicker`) | DateTime editor |
| `Dial` | Rotary dial |
| `KeySequenceEdit` | Keyboard shortcut recorder |
| `PieMenu` | Radial/pie menu |
| `RibbonBar` | Ribbon-style toolbar |

### Special Widgets *(non-mini)*

| Widget | Description |
|---|---|
| `Canvas` | Free-form drawing surface |
| `ChartWidget` | Chart display widget |
| `CodeEditor` | Source code editor |
| `ColorPicker` | Color selection widget |
| `CommandEntry` | Command input |
| `CommandPalette` | Command palette overlay |
| `DiffViewer` | Side-by-side diff viewer |
| `GanttWidget` | Gantt chart |
| `GridWidget` | Grid display |
| `MapView` | Map display |
| `MarkdownEditor` | Markdown editing |
| `MediaPlayer` | Media player controls |
| `NotificationCenter` | Notification center |
| `SegmentedControl` | Segmented button group |
| `SplitButton` | Split action button |
| `TerminalView` | Terminal emulator |
| `TimelineWidget` | Timeline display |

> `CodeEditor`, `MarkdownEditor`, `FindBar` and `MarkdownOutlinePanel` are compiled only with the
> `code-editor` / `markdown-editor` features. Syntax highlighting additionally needs
> `builtin-languages`. All three features are in the crate's `default` set; see
> [Getting Started § Axis 4](getting-started.md#axis-4-editor-controls-independent-on-by-default).

### Widget Capability System

```rust
impl WidgetFactory {
    pub fn create(&self, kind_or_name: &str, geometry: Rect, text: &str) -> Option<Box<dyn Widget>>;
    pub fn capability(&self, kind_or_name: &str) -> Option<&WidgetCapability>;
    pub fn read_property(&self, widget: &dyn Widget, name: &str) -> Result<CapabilityValue, CapabilityAccessError>;
    pub fn write_property(&self, widget: &mut dyn Widget, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError>;
    /// The declared default for a property (registered defaults → named table → per-kind table).
    pub fn default_property_value(&self, kind_or_name: &str, property_name: &str) -> Result<CapabilityValue, CapabilityAccessError>;
    /// Lets an external package declare its own kinds' defaults; false for an unknown name.
    pub fn register_property_defaults(&mut self, canonical_name: &'static str, defaults: fn(&str) -> Option<CapabilityValue>) -> bool;
}

pub struct WidgetCapability {
    pub kind: WidgetKind,
    pub properties: &'static [PropertySchema],
    pub events: &'static [EventSchema],
    pub commands: &'static [&'static str],
}

pub enum CapabilityValue {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    String(String),
    Color(Color),
    Rect(Rect),
    /// A composite payload: a tuple, a list, or a mixed group. Components keep their own kinds.
    Tuple(Vec<CapabilityValue>),
    /// An ordered, id-keyed list of records — a collection property. See the Widget System
    /// chapter, "Collection properties".
    Records(RecordList),
}

pub struct PropertySchema {
    pub name: &'static str,
    pub value_kind: PropertyValueKind,
    pub readable: bool,
    pub writable: bool,
    pub accepted_tokens: &'static [&'static str],
    pub constraints: &'static [Constraint],
    pub record_schema: Option<&'static RecordSchema>,
}

pub enum PropertyValueKind {
    Bool, Int, UInt, Float,
    Number,          // integer or decimal, chosen by another property
    String, Enum, Color, Rect,
    Records,         // shape declared by `PropertySchema::record_schema`
}

pub enum CapabilityAccessError {
    UnknownWidget,
    UnknownProperty,
    ReadOnlyProperty,
    TypeMismatch,
    UnsupportedOnWidget,
    OutOfRange,
    UnknownCommand,
}
```

Optional packages register their own kinds into the same factory. `rust-widgets-suites` carries seven
groups behind their own features: `form_widgets` (always compiled), `webview`, `finance`, `maps`,
`project`, `devtools` and `media_playback` (`crates/rust-widgets-suites/src/lib.rs:66-84`). Their
`install` calls `try_register` (which refuses a name the factory already answers) and
`register_property_defaults` (which is where `default_property_value` finds their declared
defaults).

### Widget state persistence *(2.9.1)*

`SaveState` is the opt-in half of session restore: a control declares which of its fields are
user state, a format version, and the framework only moves bytes. Nothing serialises
automatically, and the key is the host's decision — an `ObjectId` is allocated at run time and
cannot survive a restart.

```rust
use rust_widgets::{collect_save_state, restore_save_state, SavedState};

// The host names the instances it cares about.
let key_of = |id| {
    if id == splitter_id { Some("workspace.split".to_string()) }
    else if id == tabs_id { Some("workspace.tabs".to_string()) }
    else { None }
};

let saved: Vec<SavedState> = collect_save_state(window_id, key_of);
// ...persist `saved` in your own settings store...
let applied = restore_save_state(window_id, &saved, key_of);
```

The walk follows widget-tree children **and** mounted surfaces, so a control hosted with
`mount_surface` is not skipped. Entries are sorted by key and carry the control's format
version; a version mismatch is refused rather than misread, and a malformed blob leaves the
control untouched.

Adopted by `Splitter` (pane layout), `TabWidget` (selection), `DockWidget` and
`CollapsiblePane` (their existing blobs), and `Pagination` (page size and page). A control
opts in by implementing `SaveState` and returning `Some(self)` from
`Widget::save_state_dyn` / `save_state_dyn_mut`.

`Pagination` also gained two optional cells: `set_show_jump_input(true)` adds a "Go" cell
(digits, then Enter), and `set_show_page_size_selector(true)` plus `set_page_size_options`
adds a page-size menu. Both are off by default.

`BarChart::set_animate_value_changes(true)` eases a data update from the values currently on
screen to the new ones instead of jumping; `false` keeps the immediate behaviour.

### Offscreen rendering (`widget::runtime`)

A window's picture is two things: the widget tree **and** every surface mounted under it. `Platform::mount_surface` gives a surfaced control a native view of its own instead of making it a tree child, and the platform paints that view separately — so a tree-only render leaves a hole exactly where that control is. These entry points exist so a test, a docs build or an `examples/` binary can produce the real picture without opening a window:

```rust
use rust_widgets::core::{Color, Size};
use rust_widgets::widget::runtime;

// The whole window as the platform presents it: the tree, then mounted surfaces.
let frame = runtime::render_window_frame(window_id, Size::new(1180, 760), Color::WHITE);

// Just the tree, with no surfaces composited in.
let tree = runtime::render_frame_tree(window_id, Size::new(1180, 760), Color::WHITE);

// One control, reused while its epoch is unchanged — what a surface view paints.
let control = runtime::render_frame_cached(control_id, Size::new(320, 200), Color::TRANSPARENT);

// Which controls are mounted as surfaces of this window.
let surfaces = runtime::surfaces_of(window_id);
```

All three render calls answer `Option<Vec<u8>>`: `None` when the id is not mounted or either dimension is `0`, otherwise straight (un-premultiplied) RGBA8, row-major, `width * 4` bytes per row. `render_window_frame` composites each surface's own frame at that widget's `geometry()` over the tree, so where no surface covers the picture it is byte-identical to the tree frame. Because a surface may leave its rectangle transparent, surfaces are **composited** rather than copied.

`render_window_frame` is the entry to use for a screenshot-like picture; `render_frame_tree` is only correct when the window mounts nothing. Both must run on the UI thread, and `render_frame_cached` keeps its frame in the frame cache until the next epoch.

### Widget Sub-types

| Type | As |
|---|---|
| `ToggleButtonState` | `struct { checked: bool }` |
| `ButtonState` | `struct { pressed: bool, hovered: bool }` |
| `CheckState` | `enum { Unchecked, Checked, PartiallyChecked }` |
| `EchoMode` | `enum { Normal, Password, NoEcho }` |
| `SelectionMode` | `enum { Single, Multi, Extended, None }` |
| `LineOrientation` | `enum { Horizontal, Vertical }` |
| `RangeSliderOrientation` | `enum { Horizontal, Vertical }` |

---

## Widget Properties

Since 2.0.0 every control publishes its own property contract. Read, write and
**enumerate** a control's state without knowing its concrete type — the same code
works for any control, on every platform.

### The trait

```rust
pub trait WidgetProperties {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError>;
    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError>;

    /// Names this control exposes, including the four it inherits.
    /// A `&'static [&'static str]`, so enumeration allocates nothing.
    fn property_names(&self) -> &'static [&'static str];
}
```

### The five shared properties

Every control answers these, via `base_property_get` / `base_property_set`:

```rust
pub const BASE_PROPERTY_NAMES: &[&str] =
    &["enabled", "visible", "tooltip", "geometry", "a11y_role"];
```

`geometry` is deliberately **read-only** through this contract: a control's rectangle
is owned by the layout that placed it, so writing it here would silently fight the
layout on the next pass. Use `widget::runtime::set_geometry` to move a control.

### Value type

```rust
pub enum CapabilityValue {
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    String(String),
    Null,
}
```

There are **no** `From` conversions into `CapabilityValue` — construct the variant
explicitly (`CapabilityValue::Int(7)`). That is deliberate: an implicit conversion
would make a type mismatch invisible at the call site.

### Reading by reference

```rust
use rust_widgets::core::Rect;
use rust_widgets::widget::WidgetFactory;
use rust_widgets::CapabilityValue;

let factory = WidgetFactory::new_with_defaults();
let mut slider = factory.create("slider", Rect::new(0, 0, 200, 24), "").unwrap();

factory.write_property(slider.as_mut(), "value", CapabilityValue::Int(42))?;
let value = factory.read_property(slider.as_ref(), "value")?;
assert_eq!(value, CapabilityValue::Int(42));
# Ok::<(), rust_widgets::CapabilityAccessError>(())
```

### Enumerating the contract

This is the API for building a property editor, a serialiser or a docs table:

```rust
use rust_widgets::widget::{widget_property_get, widget_property_names};

for name in widget_property_names(slider.as_ref()).unwrap_or(&[]) {
    println!("{name} = {:?}", widget_property_get(slider.as_ref(), name)?);
}
# Ok::<(), rust_widgets::CapabilityAccessError>(())
```

Because the list comes from the control itself, it cannot go stale, and a test
(`no_published_property_answers_unknown_when_written`) fails by name if a control
advertises a property it will not answer.

### Reading by id

Backends and scripting hosts often hold ids rather than references. These resolve
the id through the widget runtime, so **the control must be registered first**, and
`runtime::register` **assigns** the id it will answer for — use its return value,
not the one the factory handed out:

```rust
use rust_widgets::widget::{read_widget_property_by_id, write_widget_property_by_id};
use rust_widgets::widget::runtime;

let id = runtime::register(widget).expect("must run on the UI thread");
write_widget_property_by_id(id, "value", CapabilityValue::Int(7))?;
let value = read_widget_property_by_id(id, "value")?;

runtime::unregister(id);
# Ok::<(), rust_widgets::CapabilityAccessError>(())
```

### Error semantics

| Error | Meaning |
|---|---|
| `UnknownProperty` | This control has **no property by that name** — a caller bug. |
| `ReadOnlyProperty` | The property **exists** but is not writable (e.g. `geometry`, `row_count`). Render a disabled field. |
| `TypeMismatch` | Wrong value type, or a value out of range. |
| `UnsupportedOnWidget` | The control has no contract at all. Should not occur in 2.0.0. |
| `UnknownWidget` | The id addresses nothing (by-id accessors only). |

### Adding a contract to your own control

```rust
impl WidgetProperties for MyControl {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "progress" => Ok(CapabilityValue::Float(self.progress())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "progress" => {
                self.set_progress(expect_f64(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["progress", BASE_PROPERTY_NAMES]
    }
}
```

and inside its `impl Widget` block, next to `impl_draw_bridge!();`:

```rust
impl_widget_property_hooks!();
```

Rules the contract must satisfy (each is enforced by a test):

1. **Every name in `property_names()` must be readable by `get`.**
2. `property_names()` must end with `BASE_PROPERTY_NAMES`.
3. **A name with no setter must return `ReadOnlyProperty`, never `UnknownProperty`.**
   `UnknownProperty` means "this name does not exist".
4. Read real state via the control's own accessors, never a hardcoded constant.

---

## Layout System (`layout`)

### Core Trait

```rust
pub trait Layout {
    fn add_widget(&mut self, widget_id: ObjectId, stretch: u32);
    fn remove_widget(&mut self, widget_id: ObjectId);
    fn update(&self, rect: Rect, widgets: &mut dyn FnMut(ObjectId, Rect));
    fn update_from_position_size(&self, position: Point, size: Size, widgets: &mut dyn FnMut(ObjectId, Rect));
    fn child_ids(&self) -> Vec<ObjectId>;
    fn has_child(&self, id: ObjectId) -> bool;
    fn clear(&mut self);
    fn update_with_context(&self, rect: Rect, context: &LayoutContext, widgets: &mut dyn FnMut(ObjectId, Rect));
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}
```

### Layout Types

| Layout | Module | Description |
|---|---|---|
| `BoxLayout` | `box_layout` | Horizontal or vertical box — distributes space proportionally by stretch factor |
| `HBoxLayout` | `box_layout` | `BoxLayout` with `Orientation::Horizontal` (named convenience) |
| `VBoxLayout` | `box_layout` | `BoxLayout` with `Orientation::Vertical` (named convenience) |
| `GridLayout` | `grid` | Row/column grid with `set_widget(row, col, id)` |
| `BorderLayout` | `border` | Fixed edge tracks (`north`/`south`/`west`/`east`) around an elastic center |
| `StackLayout` | `stack` | Only shows one child at a time (card stack) with `set_current_index()` |
| `FlowLayout` | `flow` | Wrapping flow (like CSS flex-wrap) |
| `FlexLayout` | `flex` | CSS flexbox-style layout |
| `FormLayout` | `form` | Label-field pair layout |
| `SplitterLayout` | `splitter` | Resizable split panes |
| `AbsoluteLayout` | `absolute` | Free-form positioning |
| `CenterLayout` | `center` | Centers a single child |
| `AspectRatioLayout` | `aspect_ratio` | Maintains aspect ratio |
| `WrapLayout` | `wrap` | Wrapping horizontal/vertical |
| `UniformGridLayout` | `uniform_grid` | Fixed cells |
| `KeyboardAwareLayout` | `keyboard_aware` | Adjusts for virtual keyboard |

### Support Types

```rust
pub enum SizePolicy { Fixed, Preferred, Expanding }

pub struct LayoutConstraints {
    pub min: u32,
    pub max: Option<u32>,
}

pub struct LayoutContext {
    pub layout_scale: f32,
    pub font_scale: f32,
    pub min_touch_size: Size,
}
```

---

## Event System (`event`)

### Event Types

```rust
pub enum Event {
    // Mouse
    MouseDown((Point, u32)),
    MouseUp((Point, u32)),
    MouseMove { pos: Point },
    MousePress { pos: Point, button: u32 },
    MouseRelease { pos: Point, button: u32 },
    MouseDoubleClick { pos: Point, button: u32 },
    MouseEnter { pos: Point },
    MouseLeave { pos: Point },
    MouseMoveLegacy((Point, u32)),
    Wheel { delta: Point, modifiers: u32 },

    // Keyboard
    KeyDown((u32, u32)),
    KeyUp((u32, u32)),
    KeyPress { key: u32, modifiers: u32 },
    KeyRelease { key: u32, modifiers: u32 },

    // Focus
    FocusGained,
    FocusLost,

    // Window
    Paint,
    Resize { size: Size },
    OrientationChanged { orientation: ScreenOrientation },
    Quit,

    // Timer
    Timer { id: u32 },

    // Custom
    Custom { name: String, payload: Vec<u8> },

    // Touch (feature = "touch")
    TouchBegin { pos: Point, touch_id: TouchId },
    TouchEnd { pos: Point, touch_id: TouchId },
    TouchMove { pos: Point, touch_id: TouchId },
    Tap { pos: Point },
    DoubleTap { pos: Point },
    LongPress { pos: Point },
    Swipe { start: Point, end: Point, velocity: f32 },
    Pinch { scale: f32, center: Point },
    Rotate { angle: f32, center: Point },
}
```

### Core Types

```rust
pub type TouchId = u64;

pub enum EventPriority { High, Normal, Idle }
pub enum GestureClass { Single, Multi, Holographic }
pub enum ScreenOrientation { Portrait, Landscape, ReversePortrait, ReverseLandscape }

pub trait EventHandler {
    fn handle_event(&mut self, event: &Event);
}
```

### Event Loop

```rust
pub struct EventLoop {
    // ...
}

impl EventLoop {
    pub fn new() -> Self;
    pub fn run(&mut self) -> !;
    pub fn quit(&self);
    pub fn post_event(&self, event: Event);
    // Timers are not an `EventLoop` method: `TimerManager` owns them and posts
    // ticks into the loop's queue. See the Timer section below.
}
```

### Event Queue

```rust
pub struct EventQueue { /* ... */ }
pub struct EventSender { /* ... */ }

impl EventQueue {
    pub fn new(capacity: usize) -> Self;
    pub fn push(&mut self, event: Event);
    pub fn pop(&mut self) -> Option<Event>;
    pub fn sender(&self) -> EventSender;
    pub fn clear(&mut self);
}

impl EventSender {
    pub fn send(&self, event: Event) -> Result<(), Event>;
}
```

### Focus Manager

```rust
pub struct FocusManager { /* ... */ }

impl FocusManager {
    pub fn new() -> Self;
    pub fn focused_widget(&self) -> Option<ObjectId>;
    pub fn set_focus(&mut self, id: ObjectId) -> bool;
    pub fn clear_focus(&mut self);
    pub fn focus_next(&mut self) -> Option<ObjectId>;
    pub fn focus_previous(&mut self) -> Option<ObjectId>;
    /// Replaces the focus traversal order wholesale.
    pub fn set_focus_order(&mut self, ids: Vec<ObjectId>);
    pub fn register_focusable(&mut self, id: ObjectId);
    pub fn unregister_focusable(&mut self, id: ObjectId);
    pub fn focusable_widgets(&self) -> &[ObjectId];
    pub fn set_traversal_strategy(&mut self, strategy: FocusTraversalStrategy);
    pub fn set_a11y_callback(&mut self, callback: Box<dyn FnMut(ObjectId)>);
}
```

### Pointer Capture

```rust
pub struct PointerCaptureManager { /* ... */ }

impl PointerCaptureManager {
    pub fn new() -> Self;
    /// Captures the pointer for `widget_id`. `false` when another widget already
    /// holds the capture -- capture is exclusive.
    pub fn set_capture(&mut self, widget_id: ObjectId) -> bool;
    /// Releases the capture. `false` if nothing was captured.
    pub fn release_capture(&mut self) -> bool;
    /// The widget holding the capture, if any.
    pub fn capturing_widget(&self) -> Option<ObjectId>;
    /// Whether `widget_id` is the current captor.
    pub fn has_capture(&self, widget_id: ObjectId) -> bool;
}
```

### Timer

```rust
pub struct TimerManager { /* ... */ }

impl TimerManager {
    /// Takes the sender the timer callbacks are delivered through: the manager
    /// does not own a loop, it posts into one.
    pub fn new(sender: EventSender) -> Self;
    /// Starts a timer on `target`; the tick is delivered as an event.
    pub fn start_timer(&self, target: ObjectId, interval: Duration, id: u32, repeat: bool) -> bool;
    /// Stops one timer on `target`. `false` if no such timer was running.
    pub fn stop_timer(&self, target: ObjectId, id: u32) -> bool;
    /// Stops every timer belonging to `target`; returns how many were stopped.
    pub fn stop_timers_for_target(&self, target: ObjectId) -> usize;
    /// Stops every timer on every target.
    pub fn clear(&self);
    /// Delivers ticks for all timers whose deadline has passed. Call once per
    /// loop iteration.
    pub fn pump(&self);
}
```

### Queue Utilities

```rust
pub struct EventQueue { /* ... */ }
impl EventQueue {
    pub fn new() -> Self;
    pub fn sender(&self) -> EventSender;
    pub fn pop(&self) -> Option<Event>;
}

impl EventSender {
    pub fn send(&self, event: Event);
}

pub enum QueueError { Full, Empty, Closed }
```

> `FixedSizeQueue` / `PriorityQueue` / `BoundedQueue` and `DEFAULT_QUEUE_CAPACITY` were removed
> (zero consumers, duplicates of `EventQueue`).

### Animation Frame Request

```rust
pub struct AnimationFrameRequest { /* ... */ }
impl AnimationFrameRequest {
    pub fn new(callback: Box<dyn FnMut()>) -> Self;
    pub fn request(&mut self);
    pub fn cancel(&mut self);
}
```

---

## Rendering System (`render`)

### Core Rendering Types

```rust
/// Compositing mode for every pixel write until the mode changes.
pub enum BlendMode {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}
```

`RenderCommand` has roughly 45 variants (the `3d`-gated quad and mesh variants
among them). These are the core 2D ones; `src/render/core/command.rs` is the
source of truth for the full list and every field:

```rust
pub enum RenderCommand {
    FillRect { rect: Rect, color: Color },
    DrawRect { rect: Rect, color: Color },
    DrawRectStroke { rect: Rect, color: Color, width: u32 },
    FillRoundedRect { rect: Rect, radii: [u32; 4], color: Color },
    DrawRoundedRectStroke { rect: Rect, radii: [u32; 4], color: Color, width: u32 },
    DrawLine { from: Point, to: Point, color: Color },
    FillCircle { center: Point, radius: u32, color: Color },
    DrawCircleStroke { center: Point, radius: u32, color: Color, width: u32 },
    DrawText {
        origin: Point,
        text: Arc<str>,
        font: Font,
        color: Color,
        alignment: HorizontalAlignment,
    },
    DrawImage { x: i32, y: i32, width: u32, height: u32, data: Arc<[u8]> },
    DrawImageScaled {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        source_width: u32,
        source_height: u32,
        data: Arc<[u8]>,
    },
    PushClip { x: i32, y: i32, width: u32, height: u32 },
    PopClip,
    PushLayer { bounds: Rect, effect: Option<LayerEffect> },
    PopLayer,
    PushLayerGroup {
        bounds: Rect,
        effect: Option<LayerEffect>,
        opacity: f32,
        cache_key: Option<u64>,
    },
    SetBlendMode { mode: BlendMode },
}
```

### Paint Backend Trait

```rust
pub trait PaintBackend {
    fn begin_frame(&mut self, clear: Color);
    fn end_frame(&mut self);
    fn execute_command(&mut self, command: &RenderCommand);
    fn draw_image(&mut self, x: i32, y: i32, width: u32, height: u32, data: &[u8]);
    fn size(&self) -> Size;
    fn set_size(&mut self, size: Size);
    fn dpi_scale(&self) -> f32;
    fn set_dpi_scale(&mut self, dpi_scale: f32);
    fn measure_text(&self, text: &str, font: &Font) -> TextMetrics;
    fn shape_text(&self, text: &str, font: &Font) -> Rc<ShapedText>;
    fn frame_rgba(&self) -> &[u8];

    // Damage tracking, layer caching and the by-reference variants have
    // default implementations; see `src/render/backend/paint.rs`.
    fn mark_damage(&mut self, rect: Rect) {}
    fn damage_regions(&self) -> &[(i32, i32, u32, u32)] { &[] }
    fn present_damage(&mut self) -> bool { false }
}
```

### Render Context

```rust
pub struct RenderContext<'a> {
    // Wraps a &mut dyn PaintBackend and tracks the current translation.
}

impl<'a> RenderContext<'a> {
    pub fn new(backend: &'a mut dyn PaintBackend) -> Self;
    pub fn size(&self) -> Size;
    pub fn dpi_scale(&self) -> f32;
    pub fn fill_rect(&mut self, rect: Rect, color: Color);
    pub fn draw_rect_stroke(&mut self, rect: Rect, color: Color, width: u32);
    pub fn fill_rounded_rect(&mut self, rect: Rect, radius: u32, color: Color);
    pub fn draw_line(&mut self, from: Point, to: Point, color: Color);
    pub fn fill_circle(&mut self, center: Point, radius: u32, color: Color);
    pub fn draw_text(
        &mut self,
        origin: Point,
        text: &str,
        font: &Font,
        color: Color,
        alignment: HorizontalAlignment,
    );
    pub fn draw_image(&mut self, x: i32, y: i32, width: u32, height: u32, data: &[u8]);
    pub fn push_clip(&mut self, x: i32, y: i32, width: u32, height: u32);
    pub fn pop_clip(&mut self);
    pub fn execute_command(&mut self, command: RenderCommand);
    pub fn execute_command_ref(&mut self, command: &RenderCommand);
}
```

### Back Buffer

```rust
pub struct BackBuffer { /* ... */ }
impl BackBuffer {
    pub fn new(size: Size, dpi_scale: f32) -> Self;
    pub fn resize(&mut self, size: Size);
    pub fn size(&self) -> Size;
    pub fn dpi_scale(&self) -> f32;
    pub fn set_dpi_scale(&mut self, dpi_scale: f32);
    pub fn back_mut(&mut self) -> &mut [u8];
    pub fn front(&self) -> &[u8];
    pub fn present(&mut self);
    pub fn mark_damage(&mut self, rect: Rect);
    pub fn damage_regions(&self) -> &[(i32, i32, u32, u32)];
    pub fn clear_damage(&mut self);
    pub fn present_damage(&mut self) -> bool;
}
```

### Software Surface

```rust
pub struct SoftwareSurface { /* ... */ }
impl SoftwareSurface {
    pub fn new(size: Size, dpi_scale: f32) -> Self;
    pub fn begin_frame(&mut self, clear: Color);
    pub fn end_frame(&mut self);
    pub fn resize(&mut self, size: Size);
    pub fn size(&self) -> Size;
    pub fn set_dpi_scale(&mut self, dpi_scale: f32);
    pub fn frame_rgba(&self) -> &[u8];
    pub fn frame_number(&self) -> u64;
    pub fn set_blend_mode(&mut self, mode: BlendMode);
    pub fn mark_damage(&mut self, rect: Rect);
    pub fn present_damage(&mut self) -> bool;
}
```

### Scene & Batch

```rust
pub struct SceneLayer { /* ... */ }
impl SceneLayer {
    pub fn new(z_index: i32) -> Self;
    pub fn z_index(&self) -> i32;
    pub fn push(&mut self, command: RenderCommand);
    pub fn commands(&self) -> &[RenderCommand];
}

pub struct RenderScene { /* ... */ }
impl RenderScene {
    pub fn new() -> Self;
    pub fn clear(&mut self);
    pub fn add_layer(&mut self, layer: SceneLayer);
    pub fn layers(&self) -> &[SceneLayer];
    pub fn compose_with_backend<B: PaintBackend>(&self, backend: &mut B, clear: Color);
    pub fn compose_to(&self, surface: &mut SoftwareSurface, clear: Color);
}
```

### Auto Render Backend

```rust
pub enum AutoRenderBackend { GpuWgpu, CpuSoftware }

pub fn last_auto_render_backend() -> AutoRenderBackend;
pub fn default_software_render_config() -> SoftwareRenderConfig;
pub fn set_default_software_render_config(config: SoftwareRenderConfig);
```

### Text Shaping

```rust
pub trait TextShaper: Send + Sync {
    fn shape(&self, text: &str, font_size: f32) -> Vec<ShapedGlyphRun>;
    fn measure_width(&self, text: &str, font_size: f32) -> f32;
    fn measure_height(&self, text: &str, font_size: f32) -> f32;
    fn char_advance(&self, c: char, font_size: f32) -> f32;
    fn cache_identity(&self) -> u64 { 0 }
}

pub struct SimpleTextShaper;
impl TextShaper for SimpleTextShaper { /* ... */ }

pub struct ShapedText { /* ... */ }
pub struct ShapedGlyphRun { /* ... */ }
pub struct TextMetrics { /* ... */ }
pub struct TextCluster { /* ... */ }
```

### Rich Text

```rust
pub struct RichText { /* ... */ }
pub struct TextSpan {
    pub text: String,
    pub style: TextStyle,
}
pub struct TextStyle {
    pub font: Font,
    pub color: Color,
    pub background: Option<Color>,
}
```

### Text Overflow

Truncation is a render-backend capability (`RenderContext::draw_text_fitted`), not a free
function. `TextOverflow` / `TextClamp` / `apply_text_overflow` / `apply_text_clamp` were removed
(zero consumers, duplicates of `fit_text_to_width`).

### Grapheme Clustering

```rust
/// Visit the clusters (user-perceived characters) of `text`, with their byte ranges.
pub fn for_each_cluster(text: &str, visit: impl FnMut(&str, (usize, usize)));
```

`GraphemeCluster` / `GraphemeProcessor` were removed (duplicates of `for_each_cluster`).
`is_combining_mark` / `is_variation_selector` stay in `render::grapheme`.

### Path Geometry

```rust
/// Parse SVG path data (`d`) into curve segments. Supports `M/L/H/V/C/Q/A/Z` and every
/// relative form. Malformed input returns `Err`, never panics. Flattening is done by
/// `render::text::raster`, not here.
pub fn parse(input: &str) -> Result<Vec<Subpath>, PathError>;

pub struct Point { pub x: f32, pub y: f32 }
pub enum Segment {
    Line(Point),
    Quad { ctrl: Point, to: Point },
    Cubic { ctrl1: Point, ctrl2: Point, to: Point },
    Arc { rx: f32, ry: f32, x_rotation: f32, large_arc: bool, sweep: bool, to: Point },
}
pub struct Subpath { pub start: Point, pub segments: Vec<Segment>, pub closed: bool }
pub enum PathError { UnknownCommand(char), ExpectedNumber, SegmentsBeforeMove, TooManyPoints }
pub const MAX_PATH_POINTS: usize = 1024;
```

### SVG Rendering

```rust
pub struct SvgPaintBackend { /* ... */ }
impl SvgPaintBackend {
    pub fn new(size: Size) -> Self;
}
```

### Quality

```rust
pub fn current_fps() -> f64;
pub fn average_frame_time() -> f64;
pub fn current_quality_level() -> QualityLevel;
pub fn set_quality_level(level: QualityLevel);
```

### GPU Rendering (feature = `gpu`)

```rust
pub struct GpuRenderer { /* ... */ }
impl GpuRenderer {
    pub fn new() -> Result<Self, ()>;
    pub fn begin_frame(&mut self, clear_color: Color);
    pub fn end_frame(&mut self) -> Result<(), ()>;
    pub fn submit(&mut self, commands: &[RenderCommand]);
    pub fn resize(&mut self, size: Size);
}

pub enum GpuCapability { Software, Basic, Medium, High }
```

### Projection (feature = `projection`)

```rust
pub struct PresentationController { /* ... */ }
pub struct ProjectionRenderConfig { /* ... */ }
pub struct ProjectionLayoutHelper { /* ... */ }
```

---

## Render Engine (`render_engine`)

```rust
// The trait is `RenderEngine` (src/render_engine/engine_trait.rs). It borrows
// `&self`, not `&mut self`, and takes no `Result`: engine lifecycle is
// infallible by design, so there is nothing for a caller to handle.
pub trait RenderEngine: Send + Sync {
    fn name(&self) -> &'static str;
    fn profile(&self) -> RuntimeProfile;
    fn init(&self);
    fn run(&self);
    fn quit(&self);
    fn create_window(&self, title: &str, x: i32, y: i32, width: u32, height: u32) -> u64;
    fn create_button(
        &self, parent: u64, text: &str, x: i32, y: i32, width: u32, height: u32,
    ) -> u64;
}
```

### Native Engine

```rust
pub struct NativeRenderEngine;

impl NativeRenderEngine {
    pub const fn new() -> Self;
}
impl RenderEngine for NativeRenderEngine { /* ... */ }
```

### Embedded Engine

```rust
pub struct EmbeddedRenderEngine;

impl EmbeddedRenderEngine {
    pub const fn new() -> Self;
}
impl RenderEngine for EmbeddedRenderEngine { /* ... */ }

// The engine itself is a thin façade: the counters and the frame loop live in the
// process-wide embedded runtime (`render_engine::embedded`), which is what the
// engine methods delegate to. Task submission is a free function, not a method:
// `submit_embedded_task(label, callback)`.

/// Builds the engine for the compile-time profile.
///
/// `NativeRenderEngine` when an OS host exists, `EmbeddedRenderEngine` otherwise
/// (and always under the alloc-frugal `mini` profile).
pub fn default_render_engine() -> Box<dyn RenderEngine>;
```

---

## Style & Theming (`style`, `theme`)

### Style Types

```rust
pub struct WidgetStyle {
    pub background_color: Option<Color>,
    pub background_gradient: Option<Gradient>,
    pub text_color: Option<Color>,
    pub font: Option<Font>,
    pub border_color: Option<Color>,
    pub border_width: Option<u32>,
    pub border_radius: Option<u32>,
    pub corner_radii: Option<CornerRadii>,
    pub border_style: Option<BorderStyle>,
    pub padding: Padding,
    pub margin: Margin,
    pub spacing: Option<u32>,
    pub shadow: Option<Shadow>,
    pub surface: Option<SurfaceStyle>,
    pub touch_target: Option<Size>,
    pub opacity: Option<f32>,
    pub theme_derived: bool,
}
```

Builder methods: `with_background(c)`, `with_text_color(c)`, `with_font(f)`,
`with_border(c, w, r)`, `with_corner_radii(r)`, `with_padding(p)`, `with_margin(m)`,
`with_shadow(s)`, `with_touch_target(s)`, `with_gradient(g)`, `with_opacity(o)`.

Instance methods: `inherit_from(parent)`, `merge(other)`, `resolved_corner_radii()`.

### Padding & Margin

```rust
pub struct Padding { pub top: u32, pub right: u32, pub bottom: u32, pub left: u32 }
pub struct Margin  { pub top: u32, pub right: u32, pub bottom: u32, pub left: u32 }
```

Both support: `new(top, right, bottom, left)`, `all(value)`, `symmetric(v, h)`,
`normalized(top, right, bottom, left)` — negative values clamped to 0.

### Corner Radii

```rust
pub struct CornerRadii {
    pub top_left: u32,
    pub top_right: u32,
    pub bottom_right: u32,
    pub bottom_left: u32,
}

impl CornerRadii {
    pub const fn new(top_left: u32, top_right: u32, bottom_right: u32, bottom_left: u32) -> Self;
    pub const fn all(radius: u32) -> Self;
    pub const fn is_uniform(&self) -> bool;
}
```

`WidgetStyle::border_radius` is the scalar spelling and keeps meaning "all four
corners". When `WidgetStyle::corner_radii` is also set the per-corner value wins;
read the resolved shape through `WidgetStyle::resolved_corner_radii` rather than
either field directly. `CornerRadii::new` takes its arguments in CSS
`border-radius` order: top-left, top-right, bottom-right, bottom-left.

### Shadow

```rust
pub struct Shadow {
    pub x: i32,
    pub y: i32,
    pub blur: u32,
    pub color: Color,
}
```

Builder: `new()`, `with_offset(x, y)`, `with_blur(b)`, `with_color(c)`.

### Touch Target

```rust
pub enum TouchTargetSize { Desktop, Tablet, Phone, Embedded, Projection }
impl TouchTargetSize {
    pub fn dimensions(self) -> Size;
    pub fn spacing(self) -> u32;
}
```

### Reduced Motion

```rust
pub enum ReducedMotionPreference { NoPreference, ReduceMotion }
```

### CSS & Selector System

```rust
// CSS property resolution
pub struct CssParser { /* ... */ }
pub struct Selector { /* ... */ }

// Hot-reload CSS watcher
pub struct AssetWatcher (crate::asset::watcher) { /* ... */ }
impl AssetWatcher (crate::asset::watcher) {
    pub fn watch(path: &str) -> Result<Self, ()>;
}
```

### Gradients

```rust
pub enum Gradient {
    Linear { start: Point, end: Point, colors: Vec<(f32, Color)> },
    Radial { center: Point, radius: f32, colors: Vec<(f32, Color)> },
}
```

### Theme

```rust
pub struct Theme {
    pub name: String,
    pub colors: Colors,
    pub fonts: Fonts,
    pub spacing: Spacing,
    pub borders: Borders,
    pub icons: IconTokens,
    // ...
}

impl Theme {
    pub fn new(name: &str) -> Self;
    pub fn dark() -> Self;                   // Built-in dark theme
    pub fn light() -> Self;                  // Built-in light theme
    pub fn icon_size(&self, slot: IconSlot) -> u32;   // Nominal side of a slot, in px
}
```

### Theme Manager

```rust
pub struct ThemeManager { /* ... */ }

impl ThemeManager {
    pub fn new() -> Self;
    pub fn set_theme(&mut self, theme: Theme);
    pub fn current_theme(&self) -> Option<&Theme>;
    pub fn register_theme(&mut self, name: &str, theme: Theme) -> bool;
    pub fn icon_size(&self, slot: IconSlot) -> Option<u32>;
}
```

### Theme Sub-types

```rust
pub struct Colors {
    pub background: Color,
    pub foreground: Color,
    pub primary: Color,
    pub secondary: Color,
    pub accent: Color,
    pub border: Color,
    pub highlight: Color,
    pub error: Color,
    pub success: Color,
    pub warning: Color,
    pub surface: Color,
    pub on_surface: Color,
    pub disabled: Color,
    // ...
}

pub struct Fonts {
    pub default: Font,
    pub heading: Font,
    pub caption: Font,
    pub monospace: Font,
}

pub struct Spacing {
    pub small: u32,
    pub medium: u32,
    pub large: u32,
    pub extra_large: u32,
}

pub struct Borders {
    pub width: u32,
    pub radius: u32,
    pub shadow: bool,
}

pub struct IconTokens {
    pub small: u32,    // 16 px — inline and toolbar icons
    pub medium: u32,   // 18 px — a push button's icon
    pub large: u32,    // 32 px — ribbon or empty-state icon
}

pub enum IconSlot { Small, Medium, Large }

pub struct PaddingToken {
    pub all: Option<u32>,
    pub vertical: Option<u32>,
    pub horizontal: Option<u32>,
    pub top: Option<u32>,
    pub right: Option<u32>,
    pub bottom: Option<u32>,
    pub left: Option<u32>,
}
```

### Theme Style Token

```rust
pub struct ThemeStyleToken {
    pub background: Option<Color>,
    pub foreground: Option<Color>,
    pub border: Option<Color>,
    pub border_width: Option<u32>,
    pub radius: Option<u32>,
    pub padding: Option<PaddingToken>,
    pub font: Option<Font>,
    pub opacity: Option<f32>,
    pub shadow: ShadowOverride,
    // ...
}
```

Every field is an override: `None` keeps the value base resolution produced, so a
theme can adjust one property of one role without restating the rest.
`ThemeStyleToken::padding` resolves through `PaddingToken::resolve` with the same
`side → axis → all → 0` cascade the style builder uses, so
`"button": { "padding": { "all": 4 } }` moves only that role. `PaddingToken`
keeps the theme schema on serialisable primitives rather than borrowing the style
layer's padding type.

### Style Inheritance Chain

```
1. Global Theme defaults (ThemeManager → Theme)
2. ThemeOverrides per widget class (e.g. "Button", "Label")
3. Widget instance state (WidgetState → `resolve_style_for_state`)
4. Inline style overrides
```

---

## Platform Abstraction (`platform`)

### Runtime Functions

```rust
pub fn init();
pub fn run();
pub fn quit();
pub fn get_platform() -> &'static Box<dyn PlatformBackend>;
pub fn capabilities() -> PlatformCapabilities;
pub fn dpi_scale_factor() -> f32;
pub fn runtime_gui_mode() -> RuntimeGuiMode;
pub fn runtime_gui_mode_for(family: PlatformFamily) -> RuntimeGuiMode;
#[cfg(feature = "mobile-api")]
pub fn mobile_attach_to_native_view(native_handle: u64) -> bool;
#[cfg(feature = "mobile-api")]
pub fn mobile_backend_name() -> String;
```

### Platform Types

```rust
pub enum RuntimeGuiMode { Native, Embedded, Headless }

pub struct CapabilityContract { /* ... */ }
pub fn negotiate_capability_contract(profile: u32) -> CapabilityContract;
```

### Accessibility

```rust
pub trait AccessibilityBridge: Send + Sync {
    fn notify_focus_changed(&self, widget_id: ObjectId);
    fn notify_text_changed(&self, widget_id: ObjectId, text: &str);
    fn notify_selection_changed(&self, widget_id: ObjectId);
    fn notify_value_changed(&self, widget_id: ObjectId, value: &str);
}

pub fn wire_focus_manager_to_a11y(fm: &mut FocusManager);
```

### IME (Input Method Editor)

```rust
pub trait ImeBridge {
    fn enabled(&self) -> bool;
    fn set_enabled(&mut self, enabled: bool);
    fn commit_text(&self, text: &str);
    fn composition_range(&self) -> Option<(u32, u32)>;
    fn composition_text(&self) -> Option<String>;
}
```

### Virtual Keyboard

```rust
pub struct Keyboard (widget::input_widgets::keyboard) { /* ... */ }
impl Keyboard (widget::input_widgets::keyboard) {
    pub fn show(&mut self);
    pub fn hide(&mut self);
    pub fn is_visible(&self) -> bool;
}
```

### Clipboard (Platform)

```rust
pub struct Option<&'static dyn crate::platform::clipboard::RichClipboardBackend> { /* ... */ }
impl Option<&'static dyn crate::platform::clipboard::RichClipboardBackend> {
    pub fn set(&mut self, content: ClipboardContent);
    pub fn get(&self) -> Option<ClipboardContent>;
    pub fn clear(&mut self);
}
```

### Drag & Drop

```rust
pub struct DropEvent {
    pub source: ObjectId,
    pub target: ObjectId,
    pub mime_type: String,
    pub payload: Vec<u8>,
}
pub fn begin_drag(source: ObjectId, mime: &str, payload: &[u8]) -> bool;
pub fn inject_drop_event(source: ObjectId, target: ObjectId, mime: &str, payload: &[u8]) -> bool;
```

---

## Error System (`error`)

### Core Types

```rust
pub struct RwError {
    pub id: ErrorId,
    pub message: String,
}

impl RwError {
    pub fn new(id: ErrorId, message: impl Into<String>) -> Self;
    pub fn not_implemented(feature: impl Into<String>) -> Self;
    pub fn msg(message: impl Into<String>) -> Self;
    pub fn from_panic(panic_info: &dyn Any) -> Self;
}

impl fmt::Display for RwError;
impl std::error::Error for RwError;

pub type RwResult<T> = Result<T, RwError>;
```

### Error ID (stable for FFI)

```rust
pub struct ErrorId(pub i32);

// General
pub const SUCCESS: ErrorId = ErrorId(0);
pub const NOT_IMPLEMENTED: ErrorId = ErrorId(1);
pub const UNSUPPORTED_OPERATION: ErrorId = ErrorId(2);
pub const INVALID_ARGUMENT: ErrorId = ErrorId(3);
pub const NULL_POINTER: ErrorId = ErrorId(4);      // Reserved
pub const OUT_OF_MEMORY: ErrorId = ErrorId(5);      // Reserved
pub const LOCK_POISONED: ErrorId = ErrorId(6);      // Reserved

// Widget (100-199)
pub const WIDGET_BASE_NOT_IMPL: ErrorId = ErrorId(100);   // Reserved
pub const WIDGET_NOT_FOUND: ErrorId = ErrorId(101);        // Reserved
pub const WIDGET_INVALID_STATE: ErrorId = ErrorId(102);    // Reserved
pub const WIDGET_DEPRECATED: ErrorId = ErrorId(103);       // Reserved

// Platform (200-299)
pub const PLATFORM_UNSUPPORTED: ErrorId = ErrorId(200);    // Reserved
pub const PLATFORM_INIT_FAILED: ErrorId = ErrorId(201);    // Reserved
pub const CLIPBOARD_FAILED: ErrorId = ErrorId(202);         // Reserved
pub const DRAG_DROP_FAILED: ErrorId = ErrorId(203);         // Reserved

// Render (300-399)
pub const RENDER_CONTEXT_INVALID: ErrorId = ErrorId(300);   // Reserved
pub const RENDER_PIPELINE_FAILED: ErrorId = ErrorId(301);   // Reserved

// I/O (400-499)
pub const I18N_LOAD_FAILED: ErrorId = ErrorId(400);         // Reserved
pub const FILE_NOT_FOUND: ErrorId = ErrorId(401);
```

### Panic Safety

```rust
pub fn catch_panic<F, T>(f: F) -> RwResult<T>
where F: FnOnce() -> T + std::panic::UnwindSafe;

pub fn to_error_id(result: RwResult<()>) -> i32;

pub trait CAbiSafe { /* ... */ }
pub fn c_try_fallback(/* ... */);
```

---

## Action Framework (`action`)

```rust
pub struct ActionManager { /* ... */ }

impl ActionManager {
    pub fn new() -> Self;
    pub fn register_action(&mut self, id: &str, text: &str) -> bool;
    pub fn unregister_action(&mut self, id: &str) -> bool;
    pub fn action(&self, id: &str) -> Option<&Action>;
    pub fn action_mut(&mut self, id: &str) -> Option<&mut Action>;
    pub fn trigger_action(&mut self, id: &str) -> bool;
    pub fn set_action_enabled(&mut self, id: &str, enabled: bool) -> bool;
    pub fn bind_shortcut(&mut self, shortcut: &str, action_id: &str) -> bool;
    pub fn trigger_shortcut(&mut self, shortcut: &str) -> bool;
    pub fn bind_action_to_button(&mut self, action_id: &str, host: ObjectId) -> bool;
    pub fn bind_action_to_menu(&mut self, action_id: &str, host: ObjectId) -> bool;
    pub fn bind_action_to_toolbar(&mut self, action_id: &str, host: ObjectId) -> bool;
    pub fn bindings_for_host(&self, host: ObjectId) -> Vec<ActionBinding>;
}
```

### Action

```rust
pub struct Action { /* ... */ }

impl Action {
    pub fn new(id: &str, text: &str) -> Self;
    pub fn id(&self) -> &str;
    pub fn text(&self) -> &str;
    pub fn set_text(&mut self, text: &str);
    pub fn set_checkable(&mut self, checkable: bool);
    pub fn is_checkable(&self) -> bool;
    pub fn is_checked(&self) -> bool;
    pub fn set_checked(&mut self, checked: bool);
    pub fn is_enabled(&self) -> bool;
    pub fn set_enabled(&mut self, enabled: bool);
    pub fn shortcut(&self) -> Option<&str>;
    pub fn set_shortcut(&mut self, shortcut: &str);
    pub fn connect_triggered(&self, f: impl FnMut() + 'static) -> ConnectionHandle;
    pub fn connect_toggled(&self, f: impl FnMut(bool) + 'static) -> ConnectionHandle;
    pub fn connect_enabled_changed(&self, f: impl FnMut(bool) + 'static) -> ConnectionHandle;
}
```

### Supporting Types

```rust
pub struct ActionBinding {
    pub action_id: String,
    pub host: ObjectId,
    pub kind: ActionHostKind,
}

pub enum ActionHostKind { Button, Menu, ToolBar, Shortcut }

pub struct ActionRouter { /* ... */ }
impl ActionRouter {
    pub fn new() -> Self;
    pub fn route(&self, action_id: &str, kind: ActionHostKind) -> Option<ObjectId>;
    pub fn connect_undo_redo<U, R>(&mut self, undo: U, redo: R) -> bool
        where U: FnMut() + Send + Sync + 'static,
              R: FnMut() + Send + Sync + 'static;
}
```

### Undo / Redo

Two layers, on purpose:

* `crate::undo` is the **history**: commands implement `UndoCommand`, and `UndoStack` stores
  them with merge policies and a clean/saved revision.
* `ActionRouter::connect_undo_redo` binds the platform accelerators (Ctrl/Cmd+Z and the redo
  chord) to two closures of yours. It does not own a stack, so the history stays the host's.

```rust
use rust_widgets::undo::{CommandDescription, CommandId, MergePolicy, UndoCommand, UndoStack};

pub const DEFAULT_UNDO_CAPACITY: usize = 1000;

pub trait UndoCommand {
    fn id(&self) -> CommandId;
    fn description(&self) -> CommandDescription;
    fn execute(&mut self) -> Result<(), String>;
    fn undo(&mut self) -> Result<(), String>;
    fn redo(&mut self) -> Result<(), String>;      // default: execute
    fn merge_policy(&self) -> MergePolicy;        // default: Never
    fn try_merge(&mut self, previous: &dyn UndoCommand) -> bool; // default: false
}

pub struct UndoStack { /* ... */ }
impl UndoStack {
    pub fn new() -> Self;                         // DEFAULT_UNDO_CAPACITY entries
    pub fn with_capacity(max: usize) -> Self;
    pub fn push(&mut self, command: Box<dyn UndoCommand>);
    pub fn undo(&mut self) -> Result<(), String>;
    pub fn redo(&mut self) -> Result<(), String>;
    pub fn can_undo(&self) -> bool;
    pub fn can_redo(&self) -> bool;
    pub fn undo_count(&self) -> usize;
    pub fn redo_count(&self) -> usize;
    pub fn undo_text(&self) -> Option<String>;    // label for a menu entry
    pub fn redo_text(&self) -> Option<String>;
    pub fn mark_clean(&mut self);
    pub fn is_clean(&self) -> bool;               // "no unsaved changes"
    pub fn clear(&mut self);
    pub fn truncate_undo(&mut self, len: usize);
    pub fn set_max_capacity(&mut self, max: usize);
    pub fn seal_merge_run(&mut self);             // one-shot merge barrier
}
```

A push clears the redo pile (the history has branched). A command whose `merge_policy` allows it
is merged into the entry on top, so a typing burst becomes one step; `seal_merge_run` stops that
merging at a deliberate boundary. Wire the accelerators once:

```rust
let mut router = ActionRouter::new();
router.connect_undo_redo(move || { let _ = stack.undo(); }, move || { let _ = stack.redo(); });
```

> **Changed 2026-11-11 (issue-20261111 R-24).** The older undo API in the `action` module
> (its `Command`, `UndoStack` and `UndoManager` types, plus the router's stack-binding method) was a
> second undo system with zero callers. It was removed; `crate::undo` is the only history
> implementation.

---

## Shortcut System (`shortcut`)

```rust
pub struct ShortcutManager { /* ... */ }

impl ShortcutManager {
    pub fn new() -> Self;
    pub fn register(&mut self, action_id: impl Into<String>, shortcut: Shortcut, description: impl Into<String>) -> bool;
    pub fn register_in(&mut self, scope: impl Into<String>, action_id: impl Into<String>, shortcut: Shortcut, description: impl Into<String>) -> bool;
    pub fn unregister(&mut self, action_id: &str) -> bool;
    pub fn dispatch_shortcut(&mut self, key: Key, modifiers: Modifiers) -> Option<String>;
    pub fn handle_key_event(&mut self, key: Key, modifiers: Modifiers) -> bool;
    pub fn action_for_key(&self, key: Key, modifiers: Modifiers) -> Option<String>;
    pub fn all_shortcuts(&self) -> &HashMap<Shortcut, String>;
    pub fn push_scope(&mut self, scope: impl Into<String>);
    pub fn push_modal_scope(&mut self, scope: impl Into<String>);
    pub fn pop_scope(&mut self) -> Option<String>;
    pub fn active_scope(&self) -> Option<&str>;
    pub fn is_scope_active(&self, scope: &str) -> bool;
    pub fn active_scopes(&self) -> Vec<String>;
    pub fn clear_scopes(&mut self);
    pub fn clear(&mut self);
}
```

`ShortcutEntry::scope` is `None` in the global scope and `Some(name)` when the
binding belongs to a context. A scoped binding fires only while its scope is on
the stack pushed by `push_scope`, and it shadows a global binding on the same
chord. `push_modal_scope` additionally stops the lookup from reaching the scopes
and global bindings beneath it, which is how a dialog rebinds Enter without
fighting the main window. Conflicts are judged **within** a scope, so the same
chord may be bound in two different scopes.

### Shortcut Types

```rust
pub struct Shortcut {
    pub key: Key,
    pub modifiers: Modifiers,
}

pub struct ShortcutEntry {
    pub action_id: String,
    pub description: String,
    pub shortcut: Shortcut,
    pub enabled: bool,
    pub scope: Option<String>,
}

pub enum Key {
    A, B, C, ... Z,       // Alphabet
    F1, F2, ... F24,       // Function keys
    Enter, Escape, Space,
    Tab, Backspace, Delete,
    Up, Down, Left, Right,
    Home, End, PageUp, PageDown,
    Insert, Menu, // ...
}

pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,    // Windows key / Cmd key
}
```

---

## Data Binding (`data_binding`)

### Binding (Single Value)

```rust
pub struct Binding<T: Clone + PartialEq + 'static> { /* ... */ }

impl<T: Clone + PartialEq + 'static> Binding<T> {
    pub fn new(value: T) -> Self;
    pub fn get(&self) -> T;
    pub fn set(&mut self, value: T);
    pub fn map<R: Clone + PartialEq + 'static>(&self, f: impl Fn(&T) -> R) -> Computed<R>;
    pub fn subscribe(&mut self, key: &str, listener: Box<dyn BoxedListener<T>>);
    pub fn unsubscribe(&mut self, key: &str);
    pub fn bind_to(&mut self, target: &mut dyn BindingListener<T>);
}
```

### ObservableList

```rust
pub struct ObservableList<T: Clone + 'static> { /* ... */ }

impl<T: Clone + 'static> ObservableList<T> {
    pub fn new() -> Self;
    pub fn push(&mut self, value: T);
    pub fn pop(&mut self) -> Option<T>;
    pub fn insert(&mut self, index: usize, value: T);
    pub fn remove(&mut self, index: usize) -> T;
    pub fn clear(&mut self);
    pub fn get(&self, index: usize) -> Option<&T>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn subscribe(&mut self, listener: Box<dyn FnMut(ListChange)>);
}
```

### Computed (Derived Value)

```rust
pub struct Computed<T: Clone + 'static> { /* ... */ }

impl<T: Clone + 'static> Computed<T> {
    pub fn new(compute: Box<dyn Fn() -> T>) -> Self;
    pub fn get(&self) -> T;
    pub fn invalidate(&mut self);
    pub fn subscribe(&mut self, listener: Box<dyn FnMut()>);
}
```

### Listener Traits

```rust
pub trait BindingListener<T> {
    fn on_value_changed(&mut self, value: &T);
}

pub trait BoxedListener<T>: 'static {
    fn call(&mut self, key: &str, value: &T);
}

pub struct FnListener<T: 'static> { /* ... */ }
impl<T: 'static> FnListener<T> {
    pub fn new(f: impl FnMut(&str) + 'static) -> Self;
}
impl<T: 'static> BoxedListener<T> for FnListener<T> { /* ... */ }
```

### Macros

```rust
// Create a Binding<T> with inferred type
binding!(value);

// Create a Computed<T> with a closure
computed!(|| expression);
```

---

## Signal/Slot (`signal`)

### Typed Signal

```rust
pub struct Signal<T: 'static> { /* ... */ }

impl<T: 'static> Signal<T> {
    pub fn new() -> Self;
    pub fn emit(&self, value: T);
    pub fn connect<F>(&self, f: F) -> ConnectionHandle
        where F: FnMut(T) + 'static;
    pub fn connect_once<F>(&self, f: F) -> ConnectionHandle
        where F: FnOnce(T) + 'static;
    pub fn disconnect(&self, handle: ConnectionHandle);
    pub fn slot_count(&self) -> usize;
}
```

### GenericSignal (no-argument)

```rust
pub struct GenericSignal { /* ... */ }

impl GenericSignal {
    pub fn new() -> Self;
    pub fn emit(&self);
    pub fn connect<F>(&self, f: F) -> ConnectionHandle
        where F: FnMut() + 'static;
    pub fn connect_once<F>(&self, f: F) -> ConnectionHandle
        where F: FnOnce() + 'static;
    pub fn connect_scoped<F>(&self, owner: &ConnectionScope, f: F) -> ConnectionHandle
        where F: FnMut() + 'static;
    pub fn disconnect(&self, handle: ConnectionHandle);
    pub fn slot_count(&self) -> usize;
}
```

### Signal1 (single-argument generic)

```rust
pub struct Signal1<A: 'static> { /* ... */ }
// Same API as GenericSignal but with one argument
```

### Connection Management

```rust
pub struct ConnectionHandle(usize);

pub struct ConnectionScope { /* ... */ }
impl ConnectionScope {
    pub fn new() -> Self;
    // Connections auto-disconnect when scope is dropped
}

pub struct CustomSignalHub { /* ... */ }
impl CustomSignalHub {
    pub fn new() -> Self;
    pub fn signal(&self, name: &str) -> &GenericSignal;
    pub fn emit(&self, name: &str);
    pub fn connect(&self, name: &str, f: impl FnMut() + 'static) -> ConnectionHandle;
}
```

### Wiring queries

`connect_event` returning `Ok` proves the event name is published; it does **not**
prove that a subscriber reaches the control. Two runtime queries answer the
difference.

```rust
pub fn is_wired(widget_id: ObjectId, event_name: &str) -> bool;
pub fn unwired_events(widget_id: ObjectId) -> Option<Vec<&'static str>>;
```

`signal::is_wired` is `true` when the control's own `EventSignalRef` reports at
least one live subscriber for `event_name`. `signal::unwired_events` returns every
published event of that control with no live subscriber, or `None` when the id is
not a mounted control — which is a different answer from `Some(vec![])`, meaning
everything is wired. In a stripped profile the capability table is compiled out,
so `is_wired` returns `false` and `unwired_events` returns `None`.

---

## Internationalization (`i18n`)

### Core API

```rust
pub struct I18nManager { /* ... */ }

impl I18nManager {
    pub fn new() -> Self;
    pub fn load_translations(&mut self, path: &str) -> Result<(), std::io::Error>;
    pub fn set_language(&mut self, language: &str);
    pub fn current_language(&self) -> &String;
    pub fn translate(&self, key: &str) -> String;
    pub fn reload_translation(&mut self, language: &str) -> Result<(), String>;
    pub fn check_and_reload(&mut self) -> Vec<ReloadEvent>;
}
```

### Global Functions

```rust
pub fn init();
pub fn init_with_options(options: InitOptions) -> InitReport;
pub fn set_language(language: &str) -> bool;
pub fn translate(key: &str) -> String;
pub fn translate_with_context(key: &str, context: Option<&str>, count: u32) -> String;
pub fn get_manager() -> MutexGuard<'static, Option<I18nManager>>;
pub fn check_and_reload_all() -> Vec<ReloadEvent>;

pub use crate::tr;  // Macro: tr!("hello") → translated string
```

`get_manager()` already hands back the locked guard, so code uses it directly
(`if let Some(ref mut mgr) = *get_manager() { … }`). Calling `.lock()` on the
result does not compile.

### Options & Types

```rust
pub struct InitOptions {
    pub language: String,
    pub preload_dir: Option<String>,
    pub diagnostics: bool,
}

pub struct InitReport {
    pub files_loaded: usize,
    pub translations_count: usize,
    pub errors: Vec<String>,
}

pub struct Translation { /* ... */ }
pub struct TranslationFile { /* ... */ }
pub enum ReloadEvent {
    TranslationReloaded { language: String, timestamp: std::time::SystemTime },
    // ...
}
```

### Hot Reload

```rust
pub fn init_with_hot_reload(
    options: InitOptions,
    watch_dir: Option<&Path>,
) -> (InitReport, I18nFileWatcher);
pub fn process_reload_events(receiver: &Receiver<ReloadEvent>) -> Vec<ReloadEvent>;

pub struct I18nFileWatcher { /* ... */ }
```

---

## Gesture Recognition (`gesture`)

### Core Trait

```rust
pub trait GestureRecognizer: Debug + Send {
    fn process(&mut self, event: &Event, now_ms: u64) -> Option<Event>;
    fn reset(&mut self);
}
```

### Gesture Engine

```rust
pub struct GestureEngine { /* ... */ }

impl GestureEngine {
    pub fn new() -> Self;       // Pre-populated with all standard recognizers
    pub fn process(&mut self, event: &Event, now_ms: u64) -> Option<Event>;
    pub fn reset_all(&mut self);
}
```

### Recognizers

| Recognizer | Event Produced | Description |
|---|---|---|
| `TapGesture` | `Event::Tap` | Quick touch-and-release (<300ms, <15px movement) |
| `DoubleTapGesture` | `Event::DoubleTap` | Two taps within 400ms |
| `LongPressGesture` | `Event::LongPress` | Hold ≥500ms |
| `SwipeGesture` | `Event::Swipe` | Rapid motion (≥0.5 px/ms, ≥30px) |
| `PanGesture` | `Event::MouseMove` | Continuous drag tracking |
| `LongPressDragGesture` | `Event::Swipe` | Long press then drag |
| `FlingGesture` | `Event::Swipe` | Velocity-based fling/flick |
| `TwoFingerTapGesture` | 'Custom' | Two-finger tap |
| `TwoFingerSwipeGesture` | 'Custom' | Two-finger swipe |
| `PinchGesture` | `Event::Pinch` | Two-finger distance change (scale) |
| `RotateGesture` | `Event::Rotate` | Two-finger angle change |

---

## Charts & Data Visualization (`chart`)

### Chart Types

Data visualization lives under `rust_widgets_plots`. The chart *engine* (layout, axes, ticks, SVG context) and the chart *widgets* are two layers of one feature, so they share a module:

```rust
// The engine and the chart widgets both live under `rust_widgets_plots`:
// they are two layers of one feature, and there is no top-level `chart` module.
pub struct ChartLayout { /* ... */ }          // rust_widgets_plots::engine::layout
pub struct SvgChartContext { /* ... */ }      // rust_widgets_plots::engine::svg
pub struct MemoryChartContext { /* ... */ }   // rust_widgets_plots::engine::svg
pub trait Chart { /* ... */ }                 // rust_widgets_plots::engine::types
pub trait ChartContext { /* ... */ }          // rust_widgets_plots::engine::types
// Sub-modules: charts, layout, svg, types
```

Chart data types include axis configuration, series definitions, legends,
and data point structures for line, bar, pie, and scatter charts.

---

## PDF Generation (`pdf`)

### Core Traits

```rust
pub trait PdfPage {
    fn size(&self) -> Size;
    fn set_size(&mut self, size: Size);
    fn draw_text(&mut self, text: &str, x: f32, y: f32, font_size: f32, color: Color);
    fn draw_line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: Color);
    fn draw_rect(&mut self, rect: Rect, width: f32, color: Color);
    fn fill_rect(&mut self, rect: Rect, color: Color);
    fn draw_image(&mut self, image: &[u8], rect: Rect);
    fn add_text_field(&mut self, name: &str, rect: Rect, default_text: &str);
    fn add_checkbox(&mut self, name: &str, rect: Rect, checked: bool);
    fn add_button(&mut self, name: &str, rect: Rect, text: &str);
    fn content(&self) -> Vec<u8>;
    fn form_fields(&self) -> Vec<PdfFormField>;
}

pub trait PdfDocument {
    fn page_count(&self) -> u32;
    fn get_page(&mut self, index: u32) -> Option<&mut dyn PdfPage>;
    fn add_page(&mut self, size: Size) -> u32;
    fn insert_page(&mut self, index: u32, size: Size) -> u32;
    fn remove_page(&mut self, index: u32) -> bool;
    fn reorder_pages(&mut self, new_order: &[u32]) -> bool;
    fn metadata(&self) -> &PdfMetadata;
    fn set_metadata(&mut self, metadata: PdfMetadata);
    fn security(&self) -> &PdfSecurity;
    fn set_security(&mut self, security: PdfSecurity);
    fn set_page_numbering_enabled(&mut self, enabled: bool);
    fn set_page_numbering_format(&mut self, prefix: &str, start_at: u32);
    fn set_page_numbering_layout(&mut self, right_margin: f32, bottom_margin: f32, font_size: f32);
    fn save(&self, path: &str) -> Result<(), std::io::Error>;
    fn to_bytes(&self) -> Result<Vec<u8>, std::io::Error>;
}
```

### Module Sub-types

```rust
pub mod annotation;      // PDF annotations
pub mod document;        // Document creation/manipulation
pub mod export;          // PDF export
pub mod form;            // Interactive form fields
pub mod hyperlink;       // Hyperlinks
pub mod metadata;        // PDF metadata (author, title, etc.)
pub mod page;            // Page management
pub mod reader;          // PDF reading/parsing
pub mod security;        // Encryption, passwords, permissions
pub mod types;           // Shared PDF types
pub mod writer;          // PDF writing/serialization
```

---

## Printing (`print`)

```rust
// Provides print dialog integration and document layout support
pub mod print_impl;
pub use print_impl::*;
```

---

## Memory Management (`memory`)

### Pool Allocator

```rust
pub struct ObjectPool<T> / SharedPool<T> / PoolManager { /* ... */ }
impl ObjectPool<T> / SharedPool<T> / PoolManager {
    pub fn new() -> Self;
    pub fn allocate(&mut self, size: usize) -> Option<*mut u8>;
    pub fn deallocate(&mut self, ptr: *mut u8, size: usize);
    pub fn clear(&mut self);
}
```

### Arena Allocator

```rust
pub struct ArenaAllocator { /* ... */ }
impl ArenaAllocator {
    pub fn new(capacity: usize) -> Self;
    pub fn allocate<T>(&mut self) -> Option<NonNull<T>>;
    pub fn reset(&mut self);
    pub fn capacity(&self) -> usize;
    pub fn used(&self) -> usize;
    pub fn available(&self) -> usize;
}
```

### Stack Allocator

```rust
pub struct StackAllocator { /* ... */ }
impl StackAllocator {
    pub fn new(capacity: usize) -> Self;
    pub fn allocate(&mut self, size: usize, align: usize) -> Option<*mut u8>;
    pub fn push_marker(&mut self);
    pub fn pop_to_marker(&mut self);
    pub fn clear(&mut self);
    pub fn capacity(&self) -> usize;
    pub fn used(&self) -> usize;
    pub fn available(&self) -> usize;
}
```

### Memory Monitoring

```rust
pub struct MemoryStats {
    pub total_allocated: usize,
    pub total_freed: usize,
    pub current_usage: usize,
    pub peak_usage: usize,
    pub pool_hits: usize,
    pub pool_misses: usize,
}

pub enum MemoryPressure { None, Low, Medium, High, Critical }

pub trait MemoryPressureHandler: Send + Sync {
    fn on_pressure(&mut self, pressure: MemoryPressure);
}

pub struct MemoryMonitor { /* ... */ }
impl MemoryMonitor {
    pub fn new(warning_threshold: usize, critical_threshold: usize) -> Self;
    pub fn stats(&self) -> &MemoryStats;
    pub fn pressure(&self) -> MemoryPressure;
    pub fn register_handler(&mut self, handler: Box<dyn MemoryPressureHandler>);
    pub fn update(&mut self, current_usage: usize);
    pub fn record_allocation(&mut self, size: usize);
    pub fn record_deallocation(&mut self, size: usize);
}
```

---

## Performance (`performance`)

### Dirty Region Tracking

```rust
pub struct DirtyRegionTracker { /* ... */ }
impl DirtyRegionTracker {
    pub fn new() -> Self;
    pub fn add(&mut self, rect: Rect);
    pub fn merge(&mut self);
    pub fn is_empty(&self) -> bool;
    pub fn len(&self) -> usize;
    pub fn clear(&mut self);
    pub fn regions(&self) -> &[DirtyRegion];
    pub fn get_bounding_rect(&self) -> Option<Rect>;
}

pub fn render_dirty_regions(
    tracker: &mut DirtyRegionTracker,
    ctx: &mut RenderContext,
    render_all: impl FnMut(&mut RenderContext),
);

pub fn render_dirty_regions_into(
    tracker: &mut DirtyRegionTracker,
    ctx: &mut RenderContext,
    regions: &mut Vec<Rect>,
    render_all: impl FnMut(&mut RenderContext),
);
```

`render_dirty_regions_into` is the buffer-reusing form: it clears `regions` and
refills it with the merged region rectangles before the bucketed traversal, so a
frame loop can hold one `Vec` for its whole lifetime and pay no per-frame region
allocation. When the over-capacity fallback is taken, the single clip is built
from the bounding rectangle and the buffer is left empty.

### Update Batching

```rust
pub struct UpdateBatcher { /* ... */ }
impl UpdateBatcher {
    pub fn new(coalesce_ms: u64) -> Self;
    pub fn add(&mut self, rect: Rect);
    pub fn flush(&mut self) -> Vec<Rect>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
```

### Profiling

```rust
pub struct Profiler { /* ... */ }
impl Profiler {
    pub fn new() -> Self;
    pub fn begin_frame(&mut self);
    pub fn end_frame(&mut self);
    pub fn record(&mut self, label: &str, duration_ns: u64);
    pub fn frame_count(&self) -> u64;
    pub fn timing(&self, label: &str) -> Option<&TimingSample>;
}
```

---

## Adaptive Quality (`quality`)

### Quality Manager

```rust
pub struct QualityManager { /* ... */ }

impl QualityManager {
    pub fn new() -> Self;
    pub fn with_config(config: QualityConfig) -> Self;
    pub fn with_config_and_capability(config: QualityConfig, gpu: GpuCapability) -> Self;
    pub fn quality_level(&self) -> QualityLevel;
    pub fn set_quality_level(&mut self, level: QualityLevel);
    pub fn finish_frame_secs(&mut self, frame_time_secs: f32);
    pub fn reset(&mut self);
}
```

### Quality Level

```rust
pub enum QualityLevel { Low, Medium, High }

impl QualityLevel {
    pub fn lower(&self) -> Option<Self>;
    pub fn higher(&self) -> Option<Self>;
    pub fn clamp(self, min: Self, max: Self) -> Self;
}
```

### Configuration

```rust
pub struct QualityConfig {
    pub target_frame_rate: f32,
    pub degrade_threshold: f32,       // frame time multiplier to trigger degrade
    pub upgrade_threshold: f32,       // frame time multiplier to trigger upgrade
    pub degrade_frame_count: u32,     // consecutive slow frames to degrade
    pub upgrade_frame_count: u32,     // consecutive fast frames to upgrade
    pub max_quality: QualityLevel,
    pub min_quality: QualityLevel,
}

impl QualityConfig {
    pub fn normalized(self) -> Self;
}
```

### Frame Time Monitor

```rust
pub struct FrameTimeMonitor { /* ... */ }
impl FrameTimeMonitor {
    pub fn new(target_fps: f32) -> Self;
    pub fn record_frame(&mut self, frame_time_secs: f32);
    pub fn average_frame_time(&self) -> f32;
    pub fn should_degrade(&self, threshold: f32, consecutive_count: u32) -> bool;
    pub fn should_upgrade(&self, threshold: f32, consecutive_count: u32) -> bool;
}
```

### GPU Capability

```rust
pub struct GpuCapability {
    pub supports_high_quality: bool,
    pub is_integrated: bool,
    pub performance_tier: u32,
}

impl GpuCapability {
    pub fn recommended_initial_quality(&self) -> QualityLevel;
}
```

---

## Control Backend (`control_backend`)

### Core Types

```rust
pub enum ControlBackendKind { Native, Custom }
pub enum ControlRoutePreference { NativePreferred, NativeRequired, CustomPreferred, CustomRequired }
```

### Backend Trait

```rust
pub trait ControlBackend {
    fn backend_name(&self) -> &'static str;
    fn draw_button(&self, ctx: &mut RenderContext, rect: Rect, state: &ButtonState);
    fn draw_checkbox(&self, ctx: &mut RenderContext, rect: Rect, state: &CheckState);
    fn draw_slider(&self, ctx: &mut RenderContext, rect: Rect, value: f32);
    // ... one draw method per control type
}
```

### Dispatch

```rust
pub fn get_control_backend() -> Box<dyn ControlBackend>;
pub fn get_control_backend_for_widget(kind: WidgetKind) -> Box<dyn ControlBackend>;
pub fn active_control_policy() -> &'static str;
pub fn route_preference_for_widget_kind(kind: WidgetKind) -> ControlRoutePreference;
```

### Backend Implementations

```rust
pub struct NativeControlBackend { /* ... */ }
impl NativeControlBackend {
    pub fn new() -> Self;
}
impl ControlBackend for NativeControlBackend { /* ... */ }

#[cfg(feature = "controls-custom")]
pub struct CustomPaintControlBackend { /* ... */ }
```

---

## Object System (`object`)

```rust
pub struct Object { /* ... */ }

impl Object {
    pub fn new(class_name: &str) -> Self;
    pub fn id(&self) -> ObjectId;
    pub fn class_name(&self) -> &str;
    pub fn set_property(&mut self, key: &str, value: PropertyValue);
    pub fn property(&self, key: &str) -> Option<&PropertyValue>;
    pub fn property_keys(&self) -> Vec<&str>;
}

pub enum PropertyValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Color(Color),
    Rect(Rect),
    Size(Size),
}
```

---

## Web Capabilities (`web`)

### Browser History

```rust
pub struct BrowserHistory { /* ... */ }
impl BrowserHistory {
    pub fn new() -> Self;
    pub fn add_entry(&mut self, url: String, title: String);
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn entries(&self) -> &[HistoryEntry];
    pub fn clear(&mut self);
}

pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub visit_count: u32,
    pub last_visit: u64,
}
```

### Session History

```rust
pub struct SessionHistory { /* ... */ }
impl SessionHistory {
    pub fn new(max_entries: usize) -> Self;
    pub fn navigate(&mut self, url: String);
    pub fn back(&mut self) -> bool;
    pub fn forward(&mut self) -> bool;
    pub fn can_go_back(&self) -> bool;
    pub fn can_go_forward(&self) -> bool;
    pub fn current(&self) -> Option<&str>;
    pub fn clear(&mut self);
}
```

### JS Engine

```rust
pub enum JsValue { Null, Bool(bool), Number(f64), String(String), Object(HashMap<String, JsValue>), Array(Vec<JsValue>) }

pub struct JsContext { /* ... */ }
impl JsContext {
    pub fn new() -> Self;
    pub fn set(&mut self, name: &str, value: JsValue);
    pub fn get(&self, name: &str) -> Option<&JsValue>;
}

pub trait JsEngine {
    fn evaluate(&self, script: &str, context: &mut JsContext) -> Result<JsValue, String>;
}

pub struct SimpleJsEngine;
impl JsEngine for SimpleJsEngine { /* ... */ }
```

### Navigation

```rust
pub struct NavigationEntry {
    pub url: String,
    pub title: String,
}

pub struct NavigationHistory { /* ... */ }
impl NavigationHistory {
    pub fn new(max_size: usize) -> Self;
    pub fn push(&mut self, entry: NavigationEntry);
    pub fn back(&mut self) -> Option<&NavigationEntry>;
    pub fn forward(&mut self) -> Option<&NavigationEntry>;
    pub fn is_empty(&self) -> bool;
}

pub struct WebSettings {
    pub javascript_enabled: bool,
    pub cookies_enabled: bool,
    pub local_storage_enabled: bool,
    pub allow_geolocation: bool,
    pub allow_notifications: bool,
    pub allow_popups: bool,
    pub user_agent: String,
}

pub struct SecuritySettings {
    pub block_popups: bool,
    pub block_mixed_content: bool,
    pub enable_web_security: bool,
    pub certificate_check: bool,
}
```

### Plugins

```rust
pub trait Plugin: Send + Sync {
    fn name(&self) -> &str;
    fn version(&self) -> &str;
    fn on_load(&mut self) -> Result<(), String>;
    fn on_unload(&mut self) -> Result<(), String>;
}

pub struct PluginManager { /* ... */ }
impl PluginManager {
    pub fn new() -> Self;
    pub fn register(&mut self, plugin: Box<dyn Plugin>) -> Result<u32, String>;
    pub fn unregister(&mut self, id: u32) -> bool;
    pub fn list(&self) -> Vec<&dyn Plugin>;
    pub fn clear(&mut self);
}

pub enum PluginError { /* ... */ }
pub struct ContentPlugin { /* ... */ }
```

### Privacy

```rust
pub struct PrivacySettings { /* ... */ }
impl PrivacySettings {
    pub fn new() -> Self;
    pub fn strict() -> Self;
}

pub struct CookieJar { /* ... */ }
impl CookieJar {
    pub fn new() -> Self;
    pub fn add(&mut self, cookie: Cookie);
    pub fn remove(&mut self, domain: &str, name: &str);
    pub fn len(&self) -> usize;
    pub fn clear(&mut self);
}

pub enum TrackingType { Advertising, Analytics, Social, Fingerprinting, Malware }
pub struct TrackingProtection { /* ... */ }
pub struct BrowsingData { /* ... */ }
pub enum LoadStatus { NotStarted, Loading, Loaded, Failed }
```

### Web Engine & Web View (non-mini)

```rust
pub struct WebEngineViewEnhanced { /* ... */ }
impl WebEngineViewEnhanced {
    pub fn new(rect: Rect) -> Self;
    pub fn url(&self) -> &str;
    pub fn set_url(&mut self, url: &str);
    pub fn reload(&mut self);
    pub fn stop(&mut self);
    pub fn go_back(&mut self);
    pub fn go_forward(&mut self);
    pub fn can_go_back(&self) -> bool;
    pub fn can_go_forward(&self) -> bool;
}

pub struct WebViewEnhanced { /* ... */ }
impl WebViewEnhanced {
    pub fn new(rect: Rect) -> Self;
    pub fn url(&self) -> &str;
    pub fn load_url(&mut self, url: &str);
    pub fn load_html(&mut self, html: &str, base_url: &str);
    pub fn reload(&mut self);
    pub fn stop(&mut self);
    pub fn go_back(&mut self);
    pub fn go_forward(&mut self);
}

pub struct WebViewCore { /* ... */ }
```

### Web Widget Types *(non-mini)*

```rust
pub struct WebEngine { /* ... */ }
pub struct WebView { /* ... */ }

// Associated types used by web widgets:
pub struct WebEngineContextMenuRequest { /* ... */ }
pub struct WebEngineCookieStore { /* ... */ }
pub struct WebEngineDownloadItem { /* ... */ }
pub struct WebEngineFindTextResult { /* ... */ }
pub struct WebEngineNotification { /* ... */ }
pub struct WebEnginePage { /* ... */ }
pub struct WebEngineScriptDialog { /* ... */ }
pub struct WebEngineSettings { /* ... */ }
pub struct WebEngineWebChannel { /* ... */ }
```

---

## Undo/Redo (`undo`)

```rust
use rust_widgets::undo::{CommandDescription, CommandId, MergePolicy, UndoCommand, UndoStack};

pub const DEFAULT_UNDO_CAPACITY: usize = 1000;

pub trait UndoCommand {
    fn id(&self) -> CommandId;
    fn description(&self) -> CommandDescription;
    fn execute(&mut self) -> Result<(), String>;
    fn undo(&mut self) -> Result<(), String>;
    fn redo(&mut self) -> Result<(), String> { self.execute() }
    fn merge_policy(&self) -> MergePolicy { MergePolicy::Never }
    fn try_merge(&mut self, previous: &dyn UndoCommand) -> bool { false }
    fn splice_record(&self) -> Option<TextSpliceRecord> { None }
}

pub struct UndoStack { /* ... */ }
impl UndoStack {
    pub fn new() -> Self;
    pub fn with_capacity(max: usize) -> Self;
    pub fn push(&mut self, command: Box<dyn UndoCommand>);
    pub fn undo(&mut self) -> Result<(), String>;
    pub fn redo(&mut self) -> Result<(), String>;
    pub fn can_undo(&self) -> bool;
    pub fn can_redo(&self) -> bool;
    pub fn undo_count(&self) -> usize;
    pub fn redo_count(&self) -> usize;
    pub fn undo_text(&self) -> Option<String>;
    pub fn redo_text(&self) -> Option<String>;
    pub fn mark_clean(&mut self);
    pub fn is_clean(&self) -> bool;
    pub fn clear(&mut self);
    pub fn truncate_undo(&mut self, len: usize);
    pub fn set_max_capacity(&mut self, max: usize);
    pub fn seal_merge_run(&mut self);
}
```

---

## Clipboard (`clipboard`)

```rust
pub fn set_clipboard_text(text: &str);
pub fn get_clipboard_text() -> String;
pub fn platform_clipboard() -> Option<&'static dyn crate::platform::clipboard::RichClipboardBackend>;
```

---

## GPU Acceleration (`gpu`, `wgpu_backend`)

The GPU module provides hardware-accelerated rendering via `wgpu`:

```rust
#[cfg(feature = "gpu")]
pub mod gpu;

#[cfg(feature = "gpu")]
pub use gpu::{GpuCapability, GpuRenderer};

// gpu module contents:
pub enum GpuCapability { Software, Basic, Medium, High }
pub struct GpuRenderer { /* ... */ }
impl GpuRenderer {
    pub fn new() -> Result<Self, ()>;
    pub fn begin_frame(&mut self, clear_color: Color);
    pub fn end_frame(&mut self) -> Result<(), ()>;
    pub fn submit(&mut self, commands: &[RenderCommand]);
    pub fn resize(&mut self, size: Size);
}
```

The `wgpu_backend` module provides the concrete wgpu implementation.

---

## Embedded Support (`embedded`)

```rust
pub mod embedded;

// Embedded engine types
pub use render_engine::{
    EmbeddedEngine,
    // see Render Engine section above for method details
};
```

---

## Language Bindings (`bindings`)

The `bindings` module provides FFI infrastructure for C/C++ interop.

```rust
mod binding_impl;
pub use binding_impl::*;

#[cfg(feature = "jni")]
pub mod java_jni;
```

See the [FFI / C ABI Reference](#ffi--c-abi-reference) section below for the
full C API.

---

## Media Modules (`audio`, `video`, `image`)

These modules are gated by the `audio`, `video` and `image` features. `desktop`, `tablet` and
`mobile` enable all three; `mini` and `embedded` do not.

Since 2.9.1, decoding runs on a worker thread in every entry point that takes a whole buffer, so
the frame loop is not blocked by a long track or a large image. Each entry point also keeps its
synchronous form, and every async one falls back to a synchronous decode when a thread cannot be
spawned — the failure mode is "slower", never "nothing loads".

### Audio (`audio`)

`AudioEngine` owns one decoded buffer and one optional device output.

```rust
use rust_widgets::audio::AudioEngine;

let mut engine = AudioEngine::new();
engine.load(&wav_bytes)?;      // synchronous: decodes on the calling thread
engine.play();
let played = engine.tick(1024); // advances the position, returns samples consumed

// Or decode in the background and install the result once:
engine.load_async(wav_bytes);   // returns immediately
// Once per frame:
if let Some(result) = engine.poll_load() {
    result?;                    // the buffer is installed on this call
}
// Or block once instead of polling:
engine.wait_for_load()?;
```

| Method | Signature | Notes |
|---|---|---|
| `new` | `fn() -> Self` | Empty engine |
| `load` | `fn(&mut self, data: &[u8]) -> Result<(), String>` | Synchronous decode |
| `load_async` | `fn(&mut self, data: Vec<u8>)` | Background decode; a new call supersedes an earlier one |
| `is_loading` | `fn(&self) -> bool` | A background load is still running |
| `poll_load` | `fn(&mut self) -> Option<Result<(), String>>` | Installs a finished load; `None` while still running |
| `wait_for_load` | `fn(&mut self) -> Result<(), String>` | Blocks until the load finishes |
| `play` / `pause` / `stop` | `fn(&mut self)` | Playback state |
| `set_volume` / `volume` | `fn(&mut self, f32)` / `fn(&self) -> f32` | Clamped to `0.0..=1.0` |
| `tick` | `fn(&mut self, samples: usize) -> usize` | Advances the position, saturating at the end |
| `current_samples` | `fn(&self, count: usize) -> Vec<f32>` | Samples under the current position |
| `duration_seconds` | `fn(&self) -> f64` | `0.0` when nothing is loaded |
| `play_to_device` | `fn(&mut self) -> Result<(), String>` | Requires `audio-output` (cpal) |

Format support is described by `AudioFormat`; `symphonia-codecs` adds FLAC, OGG Vorbis, AAC and
Opus decoding.

### Video (`video`)

`VideoEngine` drives a `VideoDecoder` and owns the master timeline. Frames are decoded on a
background thread, so `tick_frame` reads from a bounded read-ahead queue instead of decoding in
the frame loop. A seek starts a new generation: frames already decoded for the old position are
dropped rather than shown.

```rust
use rust_widgets::video::VideoEngine;

let mut engine = VideoEngine::open(mp4_bytes)?; // picks a decoder from the container
engine.play();
let frame = engine.tick_frame(16, 0.008)?;      // one display tick; Some(frame) when due
```

| Method | Signature | Notes |
|---|---|---|
| `open` | `fn(Vec<u8>) -> Result<Self, String>` | Detects the container; H.264 and friends need `video-codecs` |
| `with_decoder` | `fn(Box<dyn VideoDecoder + Send>) -> Self` | Bring your own decoder |
| `metadata` / `duration` | `fn(&self) -> &VideoMetadata` / `fn(&self) -> f64` | Container information |
| `play` / `pause` / `stop` | `fn(&mut self)` | `play` after the end restarts from the first frame |
| `seek` | `fn(&mut self, time: f64) -> Result<(), String>` | Frames for the old position are dropped |
| `tick_frame` | `fn(&mut self, delta_ms: u32, tolerance: f64) -> Result<Option<VideoFrame>, String>` | `None` means no frame is due this tick |
| `next_frame` / `step_frame` | `fn(&mut self) -> Result<Option<VideoFrame>, String>` | Read through the same one-frame slot |
| `take_dropped_frames` | `fn(&mut self) -> u64` | Frames discharged to catch up |
| `clock` / `clock_mut` | timeline accessors | The master `MediaClock` |

### Images (`image`)

```rust
use rust_widgets::image::{decode, decode_async};

let image = decode(&png_bytes)?;   // synchronous
let job = decode_async(png_bytes); // background; returns an ImageDecodeJob
let image = job.wait()?;           // or job.try_take() once per frame
```

`decode` returns a `DecodedImage` (`format`, `data`, `width`, `height`, `exif`, `color_space`).
`decode_to_rgba8` converts in the same step, and `decode_animation` returns every GIF/WebP frame
with its delay. `ImageDecodeJob::try_take` returns `None` while the decode is still running, and
`wait` blocks until it finishes.

---

## Feature Flags Reference

The library uses a **four-axis feature system** — pick one from axes 1 and 2, and compose axes 3
and 4 freely:

### Axis 1: Device Profile (mutually exclusive)

| Feature | Description | Includes |
|---|---|---|
| `desktop` (default) | Full desktop | GPU, touch, i18n, chart, a11y, quality, advanced widgets (print/PDF are opt-in) |
| `tablet` | Touch-first tablet | GPU, touch, i18n, quality |
| `mobile` | Mobile-optimized | GPU, touch, i18n, quality, mobile API |
| `embedded` | No GPU, software raster | Software, custom controls |
| `mini` | LVGL-style minimal (~28 widgets) | Software, custom controls, `heapless`, `hashbrown`, `spin` |

### Axis 2: OS Backend

| Feature | Platform | Key Dependencies |
|---|---|---|
| `os-auto` | Auto-detect | (none) |
| `macos` | macOS (modern) | `objc2`, `objc2-foundation`, `objc2-app-kit`, `objc2-core-graphics` |
| `macos-legacy` | macOS (legacy) | `cocoa`, `objc`, `objc-foundation` |
| `ios` | iOS | `objc2`, `objc2-foundation`, `objc2-ui-kit` |
| `windows` | Windows | `winapi` |
| `linux-gtk` | Linux (GTK) | `gtk` |
| `linux-wayland` | Linux (Wayland) | `wayland-client`, `wayland-protocols`, `wayland-cursor` |
| `linux-a11y` | Linux accessibility | `zbus`, `pollster` |
| `android` | Android | `jni` |
| `wasm` | WebAssembly | `wasm-bindgen`, `web-sys`, `js-sys` |
| `harmony` | HarmonyOS | (none) |

### Axis 3: Capabilities (arbitrary composition)

| Feature | Description |
|---|---|
| `touch` | Touch event support |
| `gpu` / `wgpu` | GPU-accelerated rendering |
| `software` | Software rasterizer |
| `i18n` | Internationalization |
| `chart` | Chart widgets |
| `print` | Printing |
| `pdf` | PDF generation |
| `a11y` | Accessibility |
| `holographic` | Holographic/3D gesture detection (experimental) |
| `projection` | Projection/presentation mode |
| `controls-native` | Native OS-style control rendering |
| `controls-custom` | Custom (themed) control rendering |
| `advanced-widgets` | Advanced widgets (calendar, date/time pickers, ribbon bar, etc.) |
| `image` | Image decoding/encoding module |
| `video` | Video engine module (container detection, frame decoding, playback) |
| `audio` | Audio engine module (format detection, decoding, buffers) |
| `audio-output` | Device playback via cpal |
| `symphonia-codecs` | FLAC / OGG Vorbis / AAC / Opus audio decoding |
| `video-codecs` | FFmpeg-backed video decoding |
| `pdf-encryption` | Encrypted PDF output |
| `js-engine` | Embedded JavaScript engine (boa) |
| `web-http` | HTTP client for web capabilities (ureq) |
| `unstable-pipeline-routing` | Experimental pipeline routing |
| `unstable-special-widgets` | Experimental special widgets |

### Axis 4: Editor controls (independent, on by default)

| Feature | Description |
|---|---|
| `code-editor` | `CodeEditor`: gutter, minimap, folds, completion, diagnostics |
| `markdown-editor` | `MarkdownEditor`, its toolbar and the outline panel |
| `builtin-languages` | the real lexer behind `BuiltinHighlighter` (21 language families); off → no tokens |

All three are in the `default` set. A profile-only build
(`--no-default-features --features desktop`) compiles neither editor; add the features a host uses.
`editor` is the shared lower layer, not a third editor control.

### Profile Convenience

| Feature | Description |
|---|---|
| `full` | Enables everything (not for production) |
| `desktop-runtime` | Internal: enables file watcher, channel deps |

### Compile-Time Profiles

```toml
[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1

[profile.release-embedded]
inherits = "release"
opt-level = "s"
lto = true
codegen-units = 1
strip = true
panic = "abort"

[profile.release-mini]
inherits = "release"
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
```

---

## Error Codes Reference

| Constant | Code | Description |
|---|---|---|
| `SUCCESS` | 0 | Operation completed successfully |
| `NOT_IMPLEMENTED` | 1 | Feature not yet implemented |
| `UNSUPPORTED_OPERATION` | 2 | Operation not supported on this platform |
| `INVALID_ARGUMENT` | 3 | Invalid parameter or argument |
| `NULL_POINTER` | 4 | Null pointer detected *(reserved)* |
| `OUT_OF_MEMORY` | 5 | Memory allocation failed *(reserved)* |
| `LOCK_POISONED` | 6 | Mutex/ lock poisoned *(reserved)* |
| `WIDGET_BASE_NOT_IMPL` | 100 | Widget base method not implemented *(reserved)* |
| `WIDGET_NOT_FOUND` | 101 | Widget not found *(reserved)* |
| `WIDGET_INVALID_STATE` | 102 | Widget in invalid state *(reserved)* |
| `WIDGET_DEPRECATED` | 103 | Widget deprecated *(reserved)* |
| `PLATFORM_UNSUPPORTED` | 200 | Platform not supported *(reserved)* |
| `PLATFORM_INIT_FAILED` | 201 | Platform initialization failed *(reserved)* |
| `CLIPBOARD_FAILED` | 202 | Clipboard operation failed *(reserved)* |
| `DRAG_DROP_FAILED` | 203 | Drag & drop operation failed *(reserved)* |
| `RENDER_CONTEXT_INVALID` | 300 | Render context invalid *(reserved)* |
| `RENDER_PIPELINE_FAILED` | 301 | Render pipeline failed *(reserved)* |
| `I18N_LOAD_FAILED` | 400 | i18n file load failed *(reserved)* |
| `FILE_NOT_FOUND` | 401 | File not found |

---

## FFI / C ABI Reference

The library exposes a stable C ABI for language interop. All C functions are
prefixed with `rw_`. The generated header is at `include/rw_generated.h`.

### Lifecycle

```c
void rw_init(void);
void rw_run(void);
void rw_quit(void);
```

### Widget Creation

```c
uint64_t rw_create_window(const char* title, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_button(uint64_t parent, const char* text, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_checkbox(uint64_t parent, const char* text, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_label(uint64_t parent, const char* text, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_line_edit(uint64_t parent, const char* text, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_radio_button(uint64_t parent, const char* text, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_slider(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_progress_bar(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_combo_box(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_list_box(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_panel(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_message_box(uint64_t parent, const char* title, const char* text, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_file_dialog(uint64_t parent, const char* title, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_color_dialog(uint64_t parent, const char* title, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_font_dialog(uint64_t parent, const char* title, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_spin_box(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_list_view(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_scroll_area(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_menu_bar(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_menu(uint64_t parent, const char* text, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_tool_bar(uint64_t parent, int x, int y, uint32_t width, uint32_t height);
uint64_t rw_create_status_bar(uint64_t parent, const char* text, int x, int y, uint32_t width, uint32_t height);
```

### Widget Manipulation

```c
void rw_show_widget(uint64_t widget_id);
void rw_hide_widget(uint64_t widget_id);
void rw_set_widget_geometry(uint64_t widget_id, int x, int y, uint32_t width, uint32_t height);
bool rw_get_widget_geometry(uint64_t widget_id, int* x_out, int* y_out, uint32_t* width_out, uint32_t* height_out);
void rw_set_widget_text(uint64_t widget_id, const char* text);
const char* rw_get_widget_text(uint64_t widget_id);
void rw_set_widget_enabled(uint64_t widget_id, bool enabled);
bool rw_is_widget_enabled(uint64_t widget_id);
void rw_set_widget_visible(uint64_t widget_id, bool visible);
bool rw_is_widget_visible(uint64_t widget_id);
```

### Combo Box

```c
// A combo box has no dedicated add function: adding an item goes through the
// property layer, which every control that holds items answers.
bool rw_set_widget_property(uint64_t widget_id, const char* name,
                            int kind, int64_t num, const char* str);

bool rw_combo_box_clear_items(uint64_t combo_box);
int rw_combo_box_current_index(uint64_t combo_box);
bool rw_combo_box_set_current_index(uint64_t combo_box, unsigned int index);
unsigned int rw_combo_box_item_count(uint64_t combo_box);
const char* rw_combo_box_item_text(uint64_t combo_box, unsigned int index);
```

### List Box

```c
bool rw_list_box_add_item(uint64_t list_box, const char* text);
bool rw_list_box_remove_item(uint64_t list_box, uint32_t index);
bool rw_list_box_clear_items(uint64_t list_box);
int rw_list_box_current_index(uint64_t list_box);
bool rw_list_box_set_current_index(uint64_t list_box, uint32_t index);
uint32_t rw_list_box_item_count(uint64_t list_box);
const char* rw_list_box_item_text(uint64_t list_box, uint32_t index);
```

### Layout

```c
#include "rw_generated.h"

// Create a layout for `parent` and store it. `kind_name` uses the same spelling a
// declarative document does ("hbox", "vbox", "grid", "stack", "form", "flow",
// "wrap", "flex", "splitter"), so one name works in both places. An unknown kind
// is refused rather than defaulted.
bool rw_widget_set_layout(uint64_t parent, const char* kind_name,
                          int spacing, int margin);

// Register a child with the layout. `stretch` is raised to at least 1.
bool rw_widget_layout_add(uint64_t parent, uint64_t child, unsigned int stretch);

// A stretchable gap, without needing a placeholder widget.
bool rw_widget_layout_add_spacer(uint64_t parent, unsigned int stretch);

bool rw_widget_layout_remove(uint64_t parent, uint64_t child);
bool rw_widget_layout_clear(uint64_t parent);

// Recompute inside the rectangle and move the children. Returns the number of
// children positioned; 0 when no layout is stored.
unsigned int rw_widget_layout_apply(uint64_t parent, int x, int y,
                                    unsigned int width, unsigned int height);

// How many children the layout holds, without applying it.
unsigned int rw_widget_layout_child_count(uint64_t parent);
```

### Style

```c
#include "rw_generated.h"

// Apply one style declaration written as "property: value", using the same
// property names and value syntax as a stylesheet: "background-color: #FF0000",
// "border-radius: 4", "font-size: 14".
//
// Unlike a stylesheet — which by the CSS spec ignores properties it does not
// know — a misspelled property here is refused, because this call names exactly
// one property and silence would let the typo pass as success.
bool rw_widget_set_style(uint64_t widget_id, const char* declaration);
```

### Menu

```c
bool rw_attach_menu_bar_to_window(uint64_t window, uint64_t menu_bar);
uint64_t rw_menu_add_item(uint64_t parent_menu, const char* text, const char* shortcut);
uint64_t rw_poll_menu_triggered(void);
bool rw_inject_menu_trigger(uint64_t menu_item_id);
```

### Clipboard

```c
bool rw_set_clipboard_text(const char* text);
const char* rw_get_clipboard_text(void);
```

### Event Polling

```c
uint64_t rw_poll_widget_triggered(void);
uint32_t rw_poll_widget_trigger_event(uint64_t* widget_id_out);
bool rw_inject_widget_trigger_event(uint64_t widget_id, uint32_t kind_code);
```

### Drag & Drop

```c
bool rw_begin_drag(uint64_t source, const char* mime_type, const uint8_t* payload, uint32_t payload_len);
bool rw_poll_drop_event(uint64_t* source_out, uint64_t* target_out, char** mime_out, uint8_t** payload_out, uint32_t* payload_len_out);
```

### IME & Accessibility

```c
bool rw_set_widget_ime_enabled(uint64_t widget_id, bool enabled);
bool rw_is_widget_ime_enabled(uint64_t widget_id);
bool rw_set_widget_accessibility_name(uint64_t widget_id, const char* name);
const char* rw_get_widget_accessibility_name(uint64_t widget_id);
```

### Platform Info

```c
const char* rw_backend_name(void);
uint32_t rw_platform_capabilities(void);
uint32_t rw_platform_capability_contract(uint32_t profile_code);
float rw_platform_dpi_scale_factor(void);
```

### Render

```c
uint32_t rw_set_render_aa_samples_per_axis(uint32_t samples);
uint32_t rw_get_render_aa_samples_per_axis(void);
```

### Embedded Engine

```c
bool rw_embedded_engine_is_initialized(void);
bool rw_embedded_engine_is_running(void);
uint64_t rw_embedded_engine_window_count(void);
uint64_t rw_embedded_engine_button_count(void);
uint64_t rw_embedded_engine_frame_count(void);
uint64_t rw_embedded_engine_pending_task_count(void);
uint64_t rw_submit_embedded_noop_task(const char* label);
uint32_t rw_set_embedded_target_fps(uint32_t fps);
uint32_t rw_get_embedded_target_fps(void);
```

### HarmonyOS Bridge (experimental)

```c
bool rw_harmony_bind_node(uint64_t node_handle, uint64_t widget_id);
void rw_harmony_clear_node_bindings(void);
uint64_t rw_harmony_lookup_widget_id(uint64_t node_handle);
bool rw_harmony_on_click(uint64_t widget_id);
bool rw_harmony_on_value_changed(uint64_t widget_id);
bool rw_harmony_on_widget_event(uint64_t widget_id, uint32_t kind_code);
bool rw_harmony_unbind_node(uint64_t node_handle);
```

### Error Handling (C)

```c
const char* rw_error_message(uint64_t handle);
int32_t rw_error_code(uint64_t handle);
```

### Memory Management (C)

```c
void rw_free_string(char* s);
void rw_free_rust_string(char* s);
```

### Binding Status

```c
uint32_t rw_bindings_api_version(void);
uint32_t rw_cpp_binding_status(void);
uint32_t rw_java_binding_status(void);
uint32_t rw_python_binding_status(void);
```

### Mobile

```c
bool rw_mobile_attach_native_view(uint64_t native_handle);
const char* rw_mobile_backend_name(void);
```

---

## Coordinate System Reference

All rendering and widget positioning uses a **screen coordinate system**:

```
(0, 0) -------------> X (increases right)
  |
  |    Screen Space (pixels)
  |    Origin: Top-Left Corner
  |
  v Y (increases down)
```

**Chart coordinates** use Cartesian (Y increases up), automatically converted.
**PDF coordinates** use bottom-left origin, converted automatically during rendering.
**SVG** uses the same top-left origin as screen coordinates — no conversion needed.

Helper functions in `core::coords`:

| Function | Purpose |
|---|---|
| `to_screen_y(cartesian_y, height)` | Cartesian → screen Y |
| `to_cartesian_y(screen_y, height)` | Screen → Cartesian Y |
| `to_pdf_y(screen_y, page_height)` | Screen → PDF Y |

---

## Style Inheritance Chain

```
1. Global Theme defaults      (ThemeManager → Theme)
2. Theme overrides            (per widget class, e.g. "Button", "Label")
3. Widget instance state      (WidgetStyle set on individual widget)
4. Inline style overrides     (future)
```

Each step falls through to the next if unset. Use `WidgetStyle::inherit_from()`
to manually compose styles.

---

## Thread Safety Notes

| Type Category | Safety |
|---|---|
| Widget handles | `Send + Sync` (backed by `ObjectId` u64) |
| Platform backend | `Send + Sync` |
| Signal/Slot | `Send + Sync` on signal, closure must be `Send + 'static` |
| Render backends | Single-threaded access per surface |
| Event loop | Single-threaded (the event loop thread) |
| I18nManager | `Send` (global singleton with RwLock) |
| ThemeManager | `Send` |
| ObjectId | `Copy + Send + Sync` |
| ArenaAllocator | `Send` |
| MemoryMonitor | `Send + Sync` |

---

## Minimum Supported Rust Version (MSRV)

**Rust 1.88** — required for `edition = "2021"` and current dependency versions.
