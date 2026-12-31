# Migration Guide

> **Current release: 4.6.1** — a patch release with no API migration required from 4.6.0.
> **Latest migration: 4.5.0 → 4.6.0** — see [the 4.6.0 section](#450--460-chart-stack-moved-to-rust-widgets-plots) below.
> Earlier migration notes (4.2.0 → 4.3.0, 4.1.x → 4.2.0, and 1.x/0.9.x) are kept for projects still on those lines.

# Unreleased: IME preedit cursor and surrounding deletion

`Event::ImePreedit { cursor }`, `ImeComposition::cursor_position` and the `WidgetHandle::on_ime_preedit`
cursor argument are now `Option<usize>`. Use `Some(offset)` for the previous value; `None` means the
input method hid its composition cursor. `Event::ime_preedit(text, offset)` keeps its `usize`
signature, so constructed events keep compiling; callers that pattern-match the field must update.

A new `Event::ImeDeleteSurrounding { before, after }` (builder
`Event::ime_delete_surrounding(before, after)`) delivers Wayland text-input-v3
`delete_surrounding_text`. It is applied before the transaction's commit in the protocol's `done`
order. `LineEdit`, `TextArea` and `TextEdit` handle it through their edit paths; a masked `LineEdit`
refuses the request. Hosts that implement custom text controls should handle the new variant to
keep surrounding deletion and commit ordering consistent.

---


---

# 4.5.0 → 4.6.0: chart stack moved to `rust-widgets-plots`

4.6.0 follows BLUE33: the chart controls, the 2D drawing engine, the new plot-item framework,
interaction, polar, meter, figure and spatial3d families now live in the nested package
`crates/rust-widgets-plots`. The dependency stays one-way: `rust_widgets_plots` depends on
`rust_widgets`, and the core crate never depends on plots.

## 1. Add the package and register the extension

```toml
[dependencies]
rust_widgets = { version = "4.6.1", default-features = false, features = ["desktop"] }
rust-widgets-plots = { version = "4.6.1", default-features = false, features = ["desktop", "charts", "interact"] }
```

Register the extension **before** the shared `WidgetFactory` is first used (JSON loader, designer
manifest and `WidgetFactory::shared()` all read the same table):

```rust
rust_widgets::widget::register_shared_extension(rust_widgets_plots::install)
    .expect("register plots before the shared factory is first used");
```

A build that only needs core controls does not add the package. Features are independent:
`charts` (default), `interact` (default), `polar`, `meter`, `figure`, `spatial3d`, `export-png`,
`export-pdf`; pick exactly one device profile (`desktop`/`tablet`/`mobile`).

## 2. Replaced API paths

| 4.5.0 path (removed) | 4.6.0 path |
|---|---|
| `rust_widgets::widget::chart_widgets::LineChart` (and `BarChart`, `PieChart`, `RadarChart`, `Sparkline`, `Heatmap`) | `rust_widgets_plots::items::{LineChart, BarChart, Sparkline, Heatmap}` / `rust_widgets_plots::polar::{PieChart, RadarChart}` |
| `rust_widgets::widget::chart_widgets::{Chart, ChartSeries, DataPoint, ChartType, ChartContext, Axis}` | `rust_widgets_plots::engine::{Chart, ChartSeries, DataPoint, ChartType, ChartContext, Axis}` |
| `rust_widgets::widget::chart_widgets::layout::ChartLayout` | `rust_widgets_plots::engine::layout::ChartLayout` |
| `rust_widgets::widget::chart_widgets::svg::{SvgChartContext, MemoryChartContext, render_chart_to_svg_file}` | `rust_widgets_plots::engine::svg::{...}` |
| `rust_widgets::widget::chart_widgets::charts::*` | `rust_widgets_plots::engine::charts::*` |
| `rust_widgets::widget::chart_widgets::adapter::ChartContextAdapter` | `rust_widgets_plots::engine::adapter::ChartContextAdapter` |
| `rust_widgets::widget::chart_widgets::ChartWidget`, `ChartCrosshair`, `ChartReferenceLine` | `rust_widgets_plots::engine::chart_surface::{ChartWidget, ChartCrosshair, ChartReferenceLine}` (also re-exported at `engine::`) |
| `rust_widgets::widget::MiniChart` | `rust_widgets_plots::items::MiniChart` |
| `rust_widgets::widget::Dial`, `rust_widgets::widget::Gauge` | `rust_widgets_plots::meter::{Dial, Gauge}` |
| `rust_widgets::widget::AxisPicker` / `AxisEdge` | `rust_widgets_plots::companions::{AxisPicker, AxisEdge}` |
| `rust_widgets::data_binding::chart::*` | `rust_widgets_plots::binding::*` |
| chart capability/constructors (`line_chart`, `bar_chart`, `pie_chart`, `sparkline`, `radar_chart`, `heatmap`, `mini_chart`, `chart`, `chart_crosshair`, `chart_reference_line`, `axis_picker`, `gauge`, `dial`) | registered by `rust_widgets_plots::install` |

The kind metadata (`WidgetKind` variants `Chart`, `LineChart`, `BarChart`, `PieChart`,
`RadarChart`, `Sparkline`, `Heatmap`, `MiniChart`, `Gauge`, `Dial` and the new `Plot2D`,
`PolarChart`, `Chart3D`, `PlotFigure`, `ParasitePlot`, `ScaleSlider`, `RotaryWheel`, `Knob`,
`Counter`, `Thermometer`) remains in `rust_widgets` as the single enum definition; JSON
`infer_kind`, accessibility roles and routing names stay there too. The new kinds carry
`// kind-role: external` markers because their constructors live in the plots package.

## 3. Capability schemas and FFI

- `cargo run --example export_capability_schema` (core) still writes `docs/capability_schema.json`
  for the 230 core controls. The plots package's
  `cargo run --manifest-path crates/rust-widgets-plots/Cargo.toml --example export_capability_schema -- <path>`
  explicitly installs the extension and writes the combined manifest including every plot control.
- The parent C ABI trait keeps its `create_*` chart defaults (B33-M9-06); in a core-only build
  those methods answer `0` until an explicit FFI extension path is verified. Rust hosts use the
  factory extension above; the C ABI migration is recorded as deferred rather than claimed.
- `RangeGauge` is deferred pending a consumer (BLUE33 §8); `DirectPainter` is implemented on the
  runtime's dirty-rect repaint API; `Chart3D` reports `RasterizerUnavailable` when no GPU
  rasterizer is available (decision D3).

---

# 4.2.0 → 4.3.0: input delivery and key-code discipline

4.3.0 has **no breaking API changes**. The fixes affect behaviour and code health:

- **Typed characters take one path.** Every backend delivers a typed character as
  `Event::TextInput` (or `Event::ImeCommit`); a printable `Event::KeyPress` is no longer a second
  content path. A custom control that matched printable key codes must handle `TextInput`
  instead. On macOS and Linux this restores first-letter type-ahead (list boxes, drop-downs,
  combo boxes, grids, cascaders, font pickers), which previously could never run there.
- **Function keys use the framework range everywhere.** Windows now normalises `VK_F1`..`VK_F12`
  (`112..=123`) to `key_codes::F1..=F12` (`1120..=1131`), matching Linux and macOS. `F1`..`F12`
  shortcuts previously parsed as lowercase `p`..`z` on Windows.
- **Key codes are named.** Widget branches compare against `crate::event::key_codes` constants
  rather than literals; `key_codes::INSERT` is part of that vocabulary now.

---

# 4.1.x → 4.2.0: icons and suites out of the core crate

## Icon resources

`IconName`, `IconData` and the SVG/fallback tables moved to
`crates/rust-widgets-icons` in 4.2.0. The main crate still re-exports `IconName`/`IconData`, and
its `icons` feature enables that package's `data` feature, so **no import path changes**:
`use rust_widgets::widget::Icon;` and `IconName::*` keep working. A build without `icons` (the
sized `mini`/`embedded` profiles) no longer links the catalogue geometry; a catalogue token
reports that it has no fallback rather than painting nothing.

## Suite controls

`rust-widgets-suites` owns the finance, webview, maps, project, devtools and media-playback
groups (the form group is always compiled). Each group is a feature:

```toml
[dependencies]
rust-widgets-suites = { version = "4.2", features = ["finance"] }
```

The public paths are `rust_widgets_suites::finance`, `::webview`, `::maps`, `::project`,
`::devtools`, `::media_playback` — **not** `rust_widgets::…`. The cookbook chapters for those
groups use the suites paths.

## Deprecated shims still present in 4.2

Every item below still compiles and emits a `#[deprecated]` warning naming its replacement.

| Deprecated | Replacement |
|---|---|
| `mount_custom_widget` / `resize_custom_widget` / `unmount_custom_widget` / `request_custom_repaint` / `supports_custom_widgets` | `mount_surface` / `resize_surface` / `unmount_surface` / `invalidate_surface` / `supports_surfaces` |
| `notify_native_redraw` | `notify_platform_surface_repaint` |
| `native_handle` | `backend_handle` |
| `NativeCapabilityContract` / `native_capability_contract` | `HostedCapabilityContract` / `hosted_capability_contract` |
| `Widget::rect` / `Widget::set_rect` | `Widget::geometry` / `Widget::set_geometry` |
| `FontComboBox::current_index` (and the same getter on tab/stack/carousel/toolbox/pie-menu/image-gallery) | `selected_index` (`Option<usize>`) |
| `LineEdit` `insert_text` | `insert_str` |
| `TextArea` `insert` | `insert_char` |

### `ThemeManager::resolve_style_for` lost its `state` argument (W4-16)

The third argument had no production caller that supplied a state, and the
`"<class>:<state>"` override it could select is already served by
`ThemeManager::resolve_style_for_state`. A caller that passed `Some(state)` calls
`resolve_style_for_state(class_name, Some(state))`; a caller that passed `None` drops the
argument.

### `MouseRelease` / `MouseDoubleClick` carry modifiers (W4-29)

Both variants gained `modifiers: u32`, matching `MousePress`. `Event::mouse_release` and
`Event::mouse_double_click` take the value as their last argument; a struct literal must supply
it. Because the payload now carries the fact, `DoubleClickTracker::observe_press` lost its
`modifiers` argument and `last_press_modifiers` was removed — the tracker's own callers read the
value from the event instead.

### Event spellings renamed in 4.2 (DX-10)

`on_` is a listener-method prefix in other toolkits, not an event name. Twelve published names lost it.
The **event** is unchanged and the old spelling still binds — it is recorded in `EVENT_ALIASES` and
`event_signal_dyn` keeps answering it — so only Rust code that names the signal **field** has to
change:

| Control | Rust field before | Rust field now | Published event name |
|---|---|---|---|
| `ChartReferenceLine` | `on_line_crossed` | `line_crossed` | `line_crossed` |
| `PropertyGrid` | `on_category_toggled` | `category_toggled` | `category_toggled` |
| `TreeView` | `on_header_clicked` | `header_clicked` | `header_clicked` |
| `WebHistoryPanel` (suites) | `on_entry_activated` | `entry_activated` | `entry_activated` |
| `TerminalFindBar` (suites) | `on_matches_changed` | `matches_changed` | `matches_changed` |
| `MapOverviewPanel` (suites) | `on_overview_drag` | `overview_drag` | `overview_drag` |
| `MapAttributionOverlay` (suites) | `on_entry_activated` | `entry_activated` | `entry_activated` |
| `VideoPlayer` (suites) | `on_chapter_entered` | `chapter_entered` | `chapter_entered` |
| `ChapterListPanel` (suites) | `on_chapter_selected` | `chapter_selected` | `chapter_selected` |
| `GanttTaskGrid` (suites) | `on_task_selected` / `on_header_clicked` | `task_selected` / `header_clicked` | the same, unprefixed |
| `WebEngineView` (suites) | `on_window_requested` | `window_requested` | `window_requested` |

A document, a designer manifest or a language binding that still subscribes to `on_line_crossed`
(and so on) keeps working: `connect_event` resolves the alias to the published row before the
signal is looked up.

# 4.0.x → 4.1.0: the runtime tree is the only composition mechanism

## What changed

`widget::SimpleRegistry`, the `widget::registry` module, and every container's `set_registry` were
removed. A container's content is now a **mounted child**: the container writes its geometry and the
runtime tree painter draws it. There is no second forwarding/painting table.

## Before and after

```rust
// Before: a closure table did the drawing and event forwarding.
let registry = Rc::new(RefCell::new(SimpleRegistry::new()));
registry.borrow_mut().register(id, move |context| label.draw(context), |_| {});
scroll_area.set_registry(Some(registry));
```

```rust
// After: mount the control and let the container place it.
let id = rust_widgets::widget::runtime::register(Box::new(label))
    .expect("the UI thread has a widget runtime");
scroll_area.set_widget(Some(id));
```

The same rule applies to `Splitter::add_pane`, `StackedWidget::add_widget`,
`TabWidget`/`TabView` pages, `MdiArea::add_sub_window` and the rest of the container family: the
container owns the *placement*, the runtime tree owns the *painting and hit testing*.

## Why this was a breaking change

Two mechanisms did the same job (principle #101), and the registry half had **no production
caller**: every defect it hid was found only when a real application mounted a child (C2-M1/C2-M2
in `docs/issues/issue-20261105.md`). Keeping a deprecated shim for one release would have preserved
the second path and the ambiguity that caused those defects. Repo-internal callers were audited to
zero before removal, and the removal is allowed by principle #21's named exception (deleting the
second implementation of one concept).

If a downstream project still calls `set_registry`, pin `4.0.x`; there is no supported way to mix
the two models in 4.1.0.

---

# 1.x → 2.0.0: Self-Drawn Controls

2.0.0 is a **major** release: the library no longer creates native OS controls on any
platform. There are three breaking changes, and they all stem from that one decision.

## TL;DR

| You used to call | Now call |
|---|---|
| `Platform::create_button(parent, text, …)` | `WidgetFactory::create("button", rect, text)` |
| `platform.get_widget_text(id)` / `set_widget_text` | `WidgetFactory::read_property` / `write_property` |
| `platform.set_slider_value(id, v)` (or any `set_*` control method) | `write_property(widget, "value", CapabilityValue::Int(v))` |
| `NativeCapabilityContract::from_platform_caps(c)` | nothing — they are the same type now |
| `rust_widgets::widget::image::Image` | `rust_widgets::image::Image` |
| `rust_widgets::util::asset_watcher::AssetWatcher` | `rust_widgets::asset::AssetWatcher` |

If your code only ever used widgets through the `widget::runtime` API, **you very
likely need no changes at all** — that API was already the self-drawn path.

---

## 1. Native control creation is gone

### What changed

Every backend's `create_*` methods were deleted — **606 functions → 0**. That covers
Windows `CreateWindowExW`, macOS `NSButton`/`NSTextView`, GTK `gtk_button_new`,
Wayland control surfaces, iOS `UIButton`, Android `android.widget.*`, and the
Harmony/WASM state-backed equivalents.

### Why

A native control and a self-drawn control cannot be made to look the same, and
keeping both meant every feature had to be implemented twice with two sets of bugs.
The self-drawn path was already the one the widget library used; this release removed
the second path rather than maintaining both.

### What a backend still owns

Exactly four things, and nothing else:

1. **A drawing surface** — window creation, the paint callback, resize.
2. **The event loop.**
3. **Input translation** — keyboard/mouse/touch into a unified `Event`.
4. **Platform services** — IME, clipboard, accessibility bridge, native menus, file
   dialogs, DPI, wallpaper.

### How to migrate

```rust
// BEFORE (1.x) — a native control, built by the platform backend
let button = platform.create_button(window, "OK", 10, 10, 100, 30);
platform.set_widget_text(button, "Save");
let text = platform.get_widget_text(button);

// AFTER (2.0) — a self-drawn control, built by the factory
use rust_widgets::widget::WidgetFactory;
use rust_widgets::core::Rect;

let factory = WidgetFactory::new_with_defaults();
let mut button = factory
    .create("button", Rect::new(10, 10, 100, 30), "OK")
    .expect("button is registered");

factory.write_property(button.as_mut(), "text", CapabilityValue::String("Save".into()))?;
let text = factory.read_property(button.as_ref(), "text")?;
```

Controls are still addressed by id, so code that stores a handle keeps working. Only
*construction* moved.

### If you need a capability the host has

The four items above are queried, not assumed:

```rust
use rust_widgets::platform;

let caps = platform::capabilities();
if caps.ime { /* the host has an IME integration to talk to */ }
if caps.native_menu { /* the host exposes a menu-bar protocol */ }
```

`caps` reflects the **host**, not the target triple — a backend running on an OS it
was not compiled for answers `false` rather than claiming a feature it cannot deliver.

---

## 2. The property layer is per-control

### What changed

The centralised property dispatch was deleted: `read_widget_property_legacy`,
`write_widget_property_legacy`, their 18 `access_{read,write}_*.in.rs` include files,
**535 match arms**, and the 98 imports only they used.

Each control now implements `WidgetProperties` (`get` / `set` / `property_names`)
in its own file. All **156** controls do; a test asserts every factory-constructible
control has one.

### Why

The centralised table restated the contract for 39 controls, and the two copies had
already drifted. It also meant a control could not be added without editing a
central file — the opposite of the extensibility the capability layer exists for.

### How to migrate

`Platform::get_*` / `set_*` control-property methods are gone. Use either level:

```rust
// By widget reference (what most applications want)
let value = factory.read_property(list.as_ref(), "selected_row")?;
factory.write_property(list.as_mut(), "selected_row", CapabilityValue::UInt(4))?;

// By id (for a backend or a scripting host that holds ids).
//
// Note: these resolve the id through the widget runtime, so the control must be
// registered first — and `runtime::register` assigns the id it will answer for,
// so use its return value rather than the id the factory handed out.
use rust_widgets::widget::{read_widget_property_by_id, write_widget_property_by_id};
use rust_widgets::widget::runtime;

let id = runtime::register(widget).expect("must run on the UI thread");
write_widget_property_by_id(id, "selected_row", CapabilityValue::UInt(4))?;
let value = read_widget_property_by_id(id, "selected_row")?;
```

### Enumerate a control's properties at runtime

```rust
use rust_widgets::{widget_property_get, widget_property_names, widget_property_set};

// The published contract, including the four every control shares
// (enabled, visible, tooltip, geometry).
for name in widget_property_names(widget.as_ref()).unwrap_or(&[]) {
    println!("  {name} = {:?}", widget_property_get(widget.as_ref(), name)?);
}
```

This is the API for building a property editor or a serialiser; it cannot go stale
because it reads the same contract the control answers through.

### Error semantics to be aware of

The two "this did not work" errors mean different things, and 2.0.0 enforces the
distinction (42 call sites were corrected):

| Error | Meaning |
|---|---|
| `UnknownProperty` | This control has **no property by that name**. |
| `ReadOnlyProperty` | The property **exists**, but is not writable (e.g. `geometry`, `row_count`). |
| `UnsupportedOnWidget` | The **control itself** has no contract — it was not migrated. Should not occur in 2.0.0. |
| `TypeMismatch` | Wrong value type, or an out-of-range value. |

A property editor should render `ReadOnlyProperty` as a disabled field and
`UnknownProperty` as a bug in its own name list.

---

## 3. `Platform` lost its control methods

Required `Platform` methods went **75 → 6** (surface, event loop, lifecycle). The
rest became honest defaults that report `UnsupportedOnWidget` / `None` rather than
silently doing nothing.

If you implemented the `Platform` trait yourself, you can now delete the control
methods from that impl — they are no longer part of the contract.

---

## 4. Smaller breaks

| Removed | Replacement |
|---|---|
| `NativeCapabilityContract::from_platform_caps(c)` | None needed — `NativeCapabilityContract` is now `pub type NativeCapabilityContract = PlatformCapabilities;` |
| `rust_widgets::widget::image::{Image, ImageFormat}` | `rust_widgets::image::{Image, ImageFormat}` |
| `rust_widgets::util::asset_watcher::{AssetWatcher, AssetEvent}` | `rust_widgets::asset::{AssetWatcher, AssetEvent}` |
| `platform::detector::DeviceEnvironment` | Deleted (no in-tree consumer) |
| `platform::virtual_keyboard::VirtualKeyboard` | Deleted (no in-tree consumer) |
| `render::text_cache::TextCache` | Deleted (no in-tree consumer) |
| `style::css_watcher::CssWatcher` | **Still present** — `rust_widgets::style::css_watcher::CssWatcher` (`src/style/css_watcher.rs`). This row previously claimed deletion while the type was live and used by `src/asset/mod.rs`; corrected. |
| `widget::overlay_widgets::pull_to_refresh` | `rust_widgets::widget::PullToRefresh` (unchanged) |

**ABI is unchanged**: `rw_bindings_api_version` remains `8`, and no exported `rw_*`
symbol was added, removed or changed. C, Python and Node bindings need no update.

---

## 5. Behaviour changes worth knowing

These are fixes, not migrations, but they change what you observe:

- **`TagInput::placeholder` is now real.** The renderer used to draw a hardcoded
  `"Type and press Enter..."` regardless of state. The placeholder is now a settable
  property (default `"Type and press Enter\u{2026}"`), and the draw path honours it.
- **`TabBar.current_index` can now be cleared.** `set` accepts `Null` to select no tab,
  matching what `get` publishes for that state. Previously `get` could return `Null`
  but `set` rejected it, so a read → write → read round trip did not close.
- **`Arc` publishes five more properties** (`minimum`, `maximum`, `sweep_angle`,
  `thickness`, `indeterminate`). They were writable before but absent from
  `property_names()`, i.e. invisible to anything that enumerates the contract.
- **`DataGrid` is not paginated.** It never was; it is a virtualised scroller with a
  window cache. If you are looking for paging properties, there are none to find.

---

## 6. Typed icon sources (`icon_source`) — additive, lands in the next release

This section is written for a **host** that reads and writes control content — the
Rustage designer above all — because that is who depends on which collections publish a
persistable icon row. Nothing here removes or changes an existing signature.

### 6.1 The document form

A typed icon is one of exactly two document values, on a property or a row field the
control declares as `IconSpec`:

```json
{ "kind": "builtin", "name": "save" }
```

```json
{ "kind": "resource", "id": "project/icons/save", "color_mode": "monochrome" }
```

Rules the library enforces, so a host can rely on them instead of re-deriving them:

- An explicit clear is `null`. A **missing** field means "this document version's default",
  which is *not* the same as "unknown built-in" or "resource missing".
- A `resource` descriptor is resolved by an **explicit apply context** (`IconResourceResolver`),
  never by turning the id into a file path. Written through a plain property setter, which has
  no resolver, it is refused with `ResourceResolutionRequired`.
- A source that exists only at runtime (borrowed geometry) has **no** document form. Reading
  it back is refused with `IconSourceNotPersistable` rather than reported as "no icon" — an
  omitted field cannot be told apart from an empty one, and a designer that could not tell
  them apart would drop the icon on the next save.
- A document that declares the **legacy** text channel (`icon_text`, or an item's text `icon`)
  *and* `icon_source` for the same thing is **diagnosed and refused**. It is never resolved by
  JSON key order.

### 6.2 Reading rows back, and writing them out

`json::records_to_json` is the inverse of the loader's record reader, and the two live in one
module so they cannot disagree about a row's shape. The round trip a designer needs is:

```rust
let rows = widget_property_get(widget, "items")?;      // CapabilityValue::Records
let json = rust_widgets::json::records_to_json(&rows)?; // serde_json::Value
```

Reloading what that produced reproduces the same rows byte for byte — see
`tests/icon_record_roundtrip_test.rs`, which asserts that for all three channels below and
that identity does not drift while it happens.

### 6.3 Which collections publish a row — and which deliberately do not

Four collections have an item-level `icon_source` row, and three of them are **read-only**: a row
cannot express `children`/`submenu`, so accepting a write would silently discard a subtree. Writes go
through the control's own API (`add_item` / `set_item_icon_source`; `Chip` is the exception — its row
*is* the whole item, so the row is writable).

| Collection | Row key | Identity the row is keyed by |
|---|---|---|
| `Chip` | `items` (also writable — a chip row is the whole item) | host-supplied text id |
| `DropdownMenu` | `items` (read-only) | `DropdownItem::value` |
| `MenuButton` | `items` (read-only) | `MenuItem::id` |
| `PieMenu` | `items` (read-only) | `PieMenuItem::id` — `u64`, assigned by the menu or pinned by the host |

### 6.3.1 `PieMenu` item identity (breaking, 2026-10-13)

`PieMenu` is the one collection that **both** keeps its typed icons in a position-keyed side table
**and** offers `insert_item` / `remove_item`. Its own documentation said `current_index` "can end up
naming a different item than before", and a side table keyed by position is exactly the shape blue27
§19.6 forbids ("do not build a permanent index -> icon side map"). Typed icons are therefore addressed
by a **stable id** as well as owned by the item:

> The tab/toolbox family (`TabWidget`, `TabBar`, `ToolBox`) also offers insert/remove, but it already
> stores the icon **on the item**, so an edit carries it along; what those collections still lack is a
> document identity, which §6.3's exemption table records.

| Before | Now |
|---|---|
| `set_item_icon_source(index, source)` | `set_item_icon_source(id, source)` |
| `add_item(text) -> usize` (the index) | `add_item(text) -> u64` (the assigned id) |
| `add_item_with_icon(text, icon) -> usize` | `add_item_with_icon(text, icon) -> u64` |
| — | `add_item_with_id(id, text) -> Result<u64, IconItemError>` — a document's identity |
| — | `item_icon_source(id)`, `item_id(index)`, `PieMenuItem::id()`, `PieMenuItem::icon_source()` |

Errors changed with the addressing: an unknown id is `IconItemError::ItemNotFound { id }` and a
duplicate pinned id is `IconItemError::AmbiguousItemId { id }` (the numeric counterparts of the
`UnknownItemId`/`DuplicateItemId` variants a chip's text ids use). Assigned ids start at **1** and
skip past any pinned id, so the two sources cannot collide.

The typed icon is now **owned by the item**, so an insertion or removal carries it along instead of
shifting it.

The other four collections with a typed item icon — `BottomNavigationBar`, `NavigationDrawer`,
`Cupertino` rail and `AdaptiveScaffold` — were deliberately **left index-addressed**: each offers
only append and clear, so their side table cannot shift under an edit, and
`BottomNavigationBar::set_item_icon_source` documents that "the index is stable for the item's
lifetime". An id there would add API surface without changing any behaviour — a separate decision from
PieMenu's, and one that can be revisited when a document actually needs their rows.

These collections have `set_item_icon_source` but **no** record row. This is a named
decision, not an oversight — do not read a missing row as something to be added later:

| Collection | Its identity | Why there is no row |
|---|---|---|
| `MdiArea` | child-window `ObjectId` | an `ObjectId` is a runtime handle, not a document value |
| `TabWidget` | position | the collection has position identity only |
| `ToolBox` | none | item fields are private and there is no id; inventing a row would be inventing an identity |
| `BottomNavigationBar` / `NavigationDrawer` / Cupertino rail | its own model | no item id is published |
| `TabView` | position | `TabPage`'s fields are public; replacing that model is deferred to a breaking version |

If one of these genuinely needs a stable identity, that is a **separate, breaking** version
change (a content model with a builder and a migration example), not a per-collection patch.

### 6.4 What "no icon support" looks like

An unsupported presentation is not the same as a failed load, and the library keeps them
apart: a native menu that cannot draw a decoration icon reports that outcome and keeps its
text (`native_menu_item_icons_supported()` answers whether the running host can).

---

# Migration Guide: 0.9.x → 1.0.0

> **Note (2026-09-02)**: this guide was originally drafted for the planned
> "0.10.0" milestone. The project now releases that milestone as the stable
> **1.0.0** line — every "0.10.x" version mentioned below should be read as
> "1.0.0".

## Overview

This guide covers breaking changes, new features, and migration steps when upgrading
from rust_widgets v0.9.x to v1.0.0. This release adds 55+ new controls, 6 new layout
managers, native FFI for macOS/iOS/Wayland/WASM/Android, a style sheet engine, i18n/l10n
infrastructure, undo/redo framework, data binding, print framework, and PDF export.

**Version:** 1.0.0
**Target Rust version:** 1.87+
**Edition:** 2021

---

## Breaking Changes

### WidgetKind Enum

Several `WidgetKind` variants have been renamed for consistency:

| 0.9.x (Old) | 1.0.0 (New) | Reason |
|---|---|---|
| `ToolBox` | `Toolbox` | Lowercase 'b' for naming consistency |
| `DataView` | Type alias `DataView` | Now an explicit type alias in widget::data_view |
| `ColumnView` | Type alias `ColumnView` | Now an explicit type alias in widget::column_view |
| `UndoView` | Type alias `UndoView` | Now an explicit type alias in widget::undo_view |
| `CommandLink` | Type alias `CommandLink` | Now an explicit type alias |
| `LCDNumber` | Type alias `LcdNumber` | Now an explicit type alias |
| `FontComboBox` | Type alias `FontComboBox` | Now an explicit type alias |

**Action required:** Replace `WidgetKind::ToolBox` with `WidgetKind::Toolbox` in match arms.
Orphan variants now use widget-specific type aliases — import from their respective modules.

### Platform Backend Changes

#### macOS (objc2 native backend)
- The `objc2-macos` feature is required for native NSWindow/NSButton creation.
- The legacy `cocoa 0.24` backend remains available but is **deprecated** and will be removed in 0.11.
- New module: `src/platform/macos_objc2/` with full AppKit FFI wrappers.
- **Migration:** Enable `objc2-macos` feature in Cargo.toml:
  ```toml
  [features]
  my-profile = ["objc2-macos"]
  ```

#### iOS (UIKit FFI)
- The `ios-uikit-ffi` feature enables real UIKit view creation via `objc2-ui-kit`.
- Previously state-only on iOS; now creates actual UIView/UIButton/UILabel etc.
- **Migration:** Enable `ios-uikit-ffi` in Cargo.toml:
  ```toml
  [features]
  my-profile = ["ios-uikit-ffi"]
  ```

#### Android (JNI Bridge)
- New module: `src/platform/android/` — requires `android-jni` feature.
- Native `android.widget.Button`, `CheckBox`, `RadioButton`, `ProgressBar`, `SeekBar`, etc. are created via JNI.
- The `with_jni_env()` function provides safe JNI environment access.
- **Migration:** Enable `android-jni` and add the `jni` dependency:
  ```toml
  [features]
  my-profile = ["android-jni"]
  ```

#### WASM (WebAssembly)
- New module: `src/platform/wasm/` — requires `wasm` feature.
- Uses `wasm-bindgen`, `web-sys`, and `js-sys` for browser DOM access.
- Canvas rendering via HTML canvas element.
- **Migration:** Enable `wasm` feature:
  ```toml
  [features]
  my-profile = ["wasm"]
  ```

#### Wayland (Native Protocol)
- The `wayland-native` feature wires `wayland-client` / `wayland-protocols` for real compositor interaction.
- xdg_toplevel surface creation, wl_output DPI detection, and event dispatch.
- **Migration:** Enable `wayland-native` on Linux:
  ```toml
  [features]
  my-profile = ["wayland-native"]
  ```

### IME API Changes

There is **no `*Real` suffix** in the IME bridge names; an earlier draft of this guide described a
rename that was never applied. The real types are:

| Type | Platform |
|---|---|
| `MacOsImeBridge` | macOS (NSTextInputContext) |
| `WindowsImeBridge` | Windows (TSF) |
| `LinuxImeBridge` | Linux (IBus via zbus) |

**Action required:** none for these three names. They have been stable since 0.10.
```rust
use crate::platform::ime_macos::MacOsImeBridge;
```

### Feature Profile Renames

| 0.9.x Feature | 0.10.x Feature | Notes |
|---|---|---|
| *(not available)* | `desktop` | Default profile — full desktop PC |
| *(not available)* | `tablet` | Touch-enabled, GPU-accelerated |
| *(not available)* | `mobile` | Mobile with touch + mobile API |
| *(not available)* | `embedded` | Software-rendered core profile; use with `--no-default-features` |
| *(not available)* | `full` | Meta-feature enabling all compatible features |

The `full` meta-feature is **not** a runtime device profile — it enables everything that can coexist
for documentation builds and testing. Use a device-class profile (`desktop`/`tablet`/`mobile`/`embedded`)
as the base for production builds.

---

## New Features

### Infrastructure

- **i18n/l10n system** — `tr!("key")` macro, `I18nManager`, JSON translation files, hot reload.
  Translations are loaded from `language/<lang>.json` at runtime.

- **StyleSheet engine** — CSS-like selectors with property matching. Supports widget type selectors,
  class selectors, and ID selectors with property-value pairs.

- **App Lifecycle management** — `AppLifecycle` with foreground/background state tracking.
  Handles platform `applicationWillResignActive` / `applicationDidBecomeActive` events
  and suspends/resumes rendering accordingly.

- **Undo/Redo framework** — `UndoStack`, `UndoCommand` trait with merge support.
  Supports nested undo groups and command compression.

- **Data binding** — `Binding<T>`, `ObservableList<T>`, `Computed<T>` for reactive
  Model → View automatic synchronization.

- **Print framework** — `PrintManager`, `PrintJob`, `PrintDocument` trait for system print dialogs.

- **PDF export** — `PdfExporter`, `export_to_pdf()` for page-based PDF generation.
  Supports text, images, and vector graphics.

### Layout System (6 new layouts)

| Layout | Description |
|---|---|
| `FlexLayout` | CSS Flexbox-style elastic layout with grow/shrink/basis properties |
| `WrapLayout` | Auto-wrap flow layout that wraps items to next line on overflow |
| `KeyboardAwareLayout` | Mobile keyboard avoidance — adjusts content when virtual keyboard appears |
| `ConstraintLayout` | Anchor-based constraint layout (similar to iOS Auto Layout) |
| `CenterLayout` | Single child centering — both horizontal and vertical centering |
| `AspectRatioLayout` | Aspect ratio preservation — maintains a fixed width/height ratio |

### New Controls (55+)

| Control | Module | Description |
|---|---|---|
| `ToggleButton` | `widget::toggle_button` | Push-button with checked state and auto-exclusive support |
| `CheckListBox` | `widget::check_list_box` | List with checkboxes per item |
| `DoubleSpinBox` | `widget::double_spin_box` | Double-precision numeric input with up/down arrows |
| `Dial` | `widget::dial` | Rotary dial control with angle-based value |
| `Wizard` | `widget::wizard` | Multi-step dialog with back/next/finish buttons |
| `DatePicker` | `widget::date_picker` | Calendar-based date selection |
| `TimePicker` | `widget::time_picker` | Spin-based time selection (hours/minutes/seconds) |
| `DateTimePicker` | `widget::date_time_picker` | Combined date + time selection |
| `DirectoryPicker` | `widget::directory_picker` | Directory selection dialog |
| `DataView` | `widget::data_view` | Tabular data visualization with sorting |
| `PropertyGrid` | `widget::property_grid` | Property editing interface |
| `Toolbox` | `widget::toolbox` | Tool palette with categorized items |
| `StackedWidget` | `widget::stacked_widget` | Notebook/stacked container |
| `CollapsiblePane` | `widget::collapsible_pane` | Collapsible container with header |
| `DockWidget` | `widget::dock_widget` | Dockable panel with drag-to-detach |
| `WebView` | `widget::web_view` | Web browser content display |
| `ActivityIndicator` | `widget::activity_indicator` | Progress/activity spinner |
| `Calendar` | `widget::calendar` | Calendar display and date selection |
| `ColumnView` | `widget::column_view` | Column-based data view (tree table) |
| `UndoView` | `widget::undo_view` | Undo/redo stack visualization |
| `CommandLink` | `widget::command_link` | Command link button with description |
| `LcdNumber` | `widget::lcd_number` | Digital number display (7-segment) |
| `FontComboBox` | `widget::font_combo_box` | Font selection combo box |

**Web Engine Controls** (feature: `advanced-widgets`):

| Control | Description |
|---|---|
| `WebEngineView` | Web content display with navigation |
| `WebEnginePage` | Web content page management |
| `WebEngineSettings` | Web engine configuration |
| `WebEngineDownloadItem` | Download management |
| `WebEngineCookieStore` | Cookie management |
| `WebEngineWebChannel` | JavaScript ↔ Rust communication |
| `WebEngineFindTextResult` | Text search results |
| `WebEngineNotification` | Web notifications |
| `WebEngineScriptDialog` | JavaScript dialogs |
| `WebEngineContextMenuRequest` | Context menu handling |

### Platform-Specific Improvements

- **macOS:** objc2 native NSWindow/NSButton/NSSlider/NSTextField with `MainThreadMarker` safety.
- **iOS:** UIKit UIView/UIButton/UILabel/UISwitch/UISlider/etc. via objc2-ui-kit.
- **Windows:** Win32 native controls (Button, Label, CheckBox, RadioButton, LineEdit, ComboBox,
  ListBox, ProgressBar, Slider, Trackbar, etc.) with window procedure event dispatch.
- **Wayland:** xdg_toplevel surface creation with compositor registry, wl_output DPI detection.
- **Android:** JNI bridge for native android.widget views.
- **WASM:** Browser DOM integration via web-sys, canvas rendering.

---

## Deprecations

| Deprecated | Replacement | Removal Version |
|---|---|---|
| `cocoa 0.24` backend (macOS) | `objc2-macos` backend (`objc2-app-kit`) | 0.11 |
| State-only macOS backend | Native objc2 AppKit FFI | 0.11 |
| State-only iOS backend | Native UIKit FFI via `ios-uikit-ffi` | 0.11 |
| State-only Wayland backend | Native wayland-client protocol via `wayland-native` | 0.12 |
| `MacOsImeBridge` / `WindowsImeBridge` | No rename: these are the current names | — |
| `ToolBox` WidgetKind variant | `Toolbox` (lowercase 'b') | 0.11 |

---

## Migration Steps

### Step 1: Update Cargo.toml

Update the version requirement:
```toml
[dependencies]
rust_widgets = "1.0"
```

Choose a device profile and enable desired features:
```toml
[features]
# Production: desktop
my-app = ["rust_widgets/desktop", "rust_widgets/objc2-macos"]

# Or for mobile:
# my-app = ["rust_widgets/mobile", "rust_widgets/android-jni"]
```

### Step 2: Replace Deprecated API Calls

Search your codebase for `#[deprecated]` warnings and apply the table in
[4.1.x → 4.2.0](#41x--420-icons-and-suites-out-of-the-core-crate). There is no
`Real`-suffixed macOS IME bridge: the only one is `MacOsImeBridge`.
```rust
// The real (and only) macOS IME bridge:
use rust_widgets::platform::ime_macos::MacOsImeBridge;
```

### Step 3: Update WidgetKind References

```rust
// Before
WidgetKind::ToolBox => { /* ... */ }

// After
WidgetKind::Toolbox => { /* ... */ }

// Orphan variants now use type aliases:
// Before
let kind = WidgetKind::DataView;
// After  
let kind = widget::data_view::DataView::widget_kind();
```

### Step 4: Enable Native FFI Features

For improved performance, enable the appropriate native FFI features per platform:

- **macOS:** `objc2-macos`
- **iOS:** `ios-uikit-ffi`
- **Linux (Wayland):** `wayland-native`
- **Android:** `android-jni`
- **WASM:** `wasm`

```rust
// Check if native FFI is active:
if cfg!(feature = "objc2-macos") {
    // macOS native NSWindow is available
}
```

### Step 5: Review Feature Profiles

If you were previously using custom feature sets, review the new device profiles:
- `desktop` — replaces most custom desktop configurations
- `mobile` — replaces mobile configurations
- `embedded` — replaces embedded/stripped configurations
- `tablet` — new profile for touch-enabled tablets

### Step 6: Test Platform-Specific Code

Run tests on each target platform:
```bash
# Linux
cargo test --no-default-features --features desktop,wayland-native

# macOS
cargo test --no-default-features --features desktop,objc2-macos

# Windows
cargo test --no-default-features --features desktop  # Win32 is automatically enabled

# WASM
cargo check --target wasm32-unknown-unknown --no-default-features --features wasm
```

---

## New Cargo Features Reference

```toml
[features]
# Device-class profiles
default = ["desktop", "code-editor", "markdown-editor", "builtin-languages"]
desktop = ["desktop-runtime", "wgpu", "quality-management", "controls-native", "controls-custom", "advanced-widgets", "print", "pdf", "chart"]
tablet  = ["touch", "wgpu", "quality-management", "controls-native", "controls-custom"]
mobile  = ["touch", "wgpu", "quality-management", "mobile-api", "controls-native", "controls-custom"]
embedded = ["software", "controls-custom"]

# Interaction features
touch       = []   # Touch events + 11 gesture recognizers
holographic = []   # Z-axis depth events (laser holographic)
projection  = []   # Remote-control / air gestures

# Platform backends
desktop-runtime = []
wgpu            = ["gpu"]
wayland-native  = ["wayland-client", "wayland-protocols", "wayland-cursor"]
gtk-native      = ["gtk"]
objc2-macos     = ["objc2", "objc2-foundation", "objc2-app-kit", "objc2-core-graphics"]
ios-uikit-ffi   = ["objc2", "objc2-foundation", "objc2-ui-kit"]
android-jni     = ["jni"]
wasm            = ["wasm-bindgen", "web-sys", "js-sys"]

# Content modules
print  = []
pdf    = []
chart  = []
advanced-widgets = []

# Editor controls and the lexer they share — independent features (BLUE31).
# All three are in the default set; a profile-only build compiles none of them.
code-editor       = []
markdown-editor   = []
builtin-languages = []
```

---

## Editor controls are features now (BLUE31)

`CodeEditor`, `MarkdownEditor` and the built-in lexer used to be compiled whenever a device
profile was on. They are now three independent features:

| Feature | What it gates |
|---|---|
| `code-editor` | the `CodeEditor` control, its capability entries, constructor and events |
| `markdown-editor` | the `MarkdownEditor` control, its toolbar and outline panel |
| `builtin-languages` | the real lexer behind `BuiltinHighlighter` (21 language families) |

**Who is affected:** only callers that build with `default-features = false`. The crate's
`default` set is `["desktop", "code-editor", "markdown-editor", "builtin-languages"]`, so a
plain `rust_widgets = "4.3.0"` dependency behaves as before.

**Migration:** name the features you use.

```toml
# No editor, smallest build (what `--features desktop` used to mean):
rust_widgets = { version = "4.3.0", default-features = false, features = ["desktop"] }

# Code editor, with syntax highlighting:
rust_widgets = { version = "4.3.0", default-features = false, features = ["desktop", "code-editor", "builtin-languages"] }

# Markdown only, with fenced-code highlighting:
rust_widgets = { version = "4.3.0", default-features = false, features = ["desktop", "markdown-editor", "builtin-languages"] }
```

No source change is needed: every historical import path still resolves
(`code_editor::LanguageId`, `code_editor::syntax::TokenSpan`, `markdown_editor::FindBar`, …).
The new shared layer is `widget::special_widgets::editor` (`syntax`, `caret`, `companions`); it is
not a third editor control. With `builtin-languages` off, `BuiltinHighlighter` still reports its
language but returns no token spans — the honest "no highlighting compiled in" answer — and
Markdown fenced code renders as plain text.

**Designer tooling:** `crates/rust-widgets-cli` builds `rwui`, which validates a project bundle
and regenerates the committed sources through the library's own generator:
`cargo run --manifest-path crates/rust-widgets-cli/Cargo.toml -- check <bundle>`.

---

## Need Help?

- **Issues:** https://github.com/mikewolfli/rust-widgets/issues
- **Documentation:** `cargo doc --features full --open`
- **Examples:** See the `examples/` directory for working code samples
