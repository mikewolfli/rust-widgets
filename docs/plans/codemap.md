# rust-widgets Code Map

> **Generated**: 2026-11-12 (refreshed from `ls src/`, `Cargo.toml` and the test tree; the
> 2026-06-15 map is historical)
> **Version**: 4.3.0
> **Branch**: main
> **Total Tests**: approximately 11.5k `#[test]` attributes (see §7; run `cargo test` for the
> current pass count)

---

## 1. Architecture Overview

```
┌──────────────────────────────────────────────────────────┐
│                   Public API (lib.rs)                    │
│  create_*(), WidgetHandle, App, EventLoop, Platform fn   │
└──────┬──────────────────────┬──────────────────────┬─────┘
       │                      │                      │
       ▼                      ▼                      ▼
┌──────────┐    ┌─────────────────────┐    ┌──────────────────┐
│  Widget  │    │  Platform (trait)   │    │  Render Engine   │
│  System  │    │  + Backend impls    │    │  (Platform wrap) │
├──────────┤    ├─────────────────────┤    ├──────────────────┤
│ • Widget │    │ • macos (cocoa/     │    │ • NativeRender   │
│ • Draw   │    │        objc2)       │    │   Engine         │
│ • kind   │    │ • windows (win32)   │    │ • EmbeddedRender │
│ • Base   │    │ • linux (gtk/       │    │   Engine         │
│ • Image  │    │        wayland)     │    │                  │
│ • Window │    │ • ios (uikit)       │    │                  │
│ • SVG    │    │ • android (jni)     │    │                  │
│ • reg.   │    │ • wasm              │    │                  │
└──────────┘    │ • harmony           │    └──────────────────┘
                │ • stub              │
                └─────────────────────┘
```

---

## 2. Module Tree (src/)

### 2.1 Core Layer (`src/core/`)
| File | Purpose |
|------|---------|
| `alignment.rs` | Alignment enums (Horizontal, Vertical, Combined) |
| `color.rs` | RGBA Color struct with blend/lerp/invert |
| `coords.rs` | Coordinate conversion helpers (screen↔cartesian↔PDF) |
| `font.rs` | Font descriptor (family, size, weight, style) |
| `geometry.rs` | Point, Size, Rect, Orientation, deg_to_rad |
| `mod.rs` | Re-exports all core types |
| `mutex_ext.rs` | Mutex extension trait for poisons |
| `rect_merge.rs` | Rect merging/union optimization |
| `types.rs` | ObjectId, Version, CoreConfig, PlatformCapabilities, CoreError |

### 2.2 Event System (`src/event/`)
| File | Purpose |
|------|---------|
| `types.rs` | Event enum (100+ variants), EventHandler trait, EventPriority, AsyncTask |
| `event_queue.rs` | EventQueue + EventSender (mpsc-based) |
| `focus.rs` | FocusManager (tab order, focus tracking) |
| `capture.rs` | PointerCaptureManager (mouse capture) |
| `loop.rs` | EventLoop, AnimationFrameRequest |
| `queue.rs` | FixedSizeQueue (lock-free SPSC for mini) |
| `timer.rs` | TimerManager (one-shot, interval, debounce) |
| `translator.rs` | Touch→Gesture event translator |

### 2.3 Widget System (`src/widget/`)
| Path | Contents |
|------|----------|
| `base.rs` | BaseWidget — shared state + signals for all widgets |
| `capability.rs` | WidgetCapability, WidgetFactory, generic property read/write |
| `draw.rs` | Draw trait (custom rendering) |
| `kind.rs` | WidgetKind enum (241 variants) |
| `mod.rs` | Re-exports + type aliases |
| `runtime/` | Mounted-widget registry, tree painter, dispatch, focus, hit test |
| `widget_trait.rs` | Widget trait (geometry, style, signals, CSS, a11y) |
| `window.rs` | Window widget with title bar rendering |
| `svg.rs` | SVG rendering backend for widgets |

#### Widget Subfolders

| Subfolder | Count | Registered controls (canonical names, derived) |
|-----------|-------|--------------------------------------------------|
| `base_widgets/` | 6 | button, check_box, frame, label, radio_button, toggle_button |
| `input_widgets/` | 29 | auto_complete_edit, cascader, combo_box, command_link, dropdown, editable_combo_box, email_input, font_combo_box, ime_preedit, inplace_editor, keyboard, line_edit, list_box, masked_edit, mention, multi_select_combo_box, number_picker, otp_input, password_edit, phone_input, range_slider, rich_edit, search_bar, search_box, shortcut_editor, spin_box, tag_input, text_area, text_edit |
| `container_widgets/` | 28 | accordion, align, aspect_ratio, carousel, center, collapsible_pane, dock_area, dock_widget, expanded, flex, flexible, flow_layout, group_box, intrinsic_width, masonry_layout, mdi_area, padding, panel, safe_area, scroll_area, sized_box, spacer, split_layout, splitter, stacked_widget, stepper, tab_widget, wrap_layout |
| `display_widgets/` | 27 | arc, badge, clock, color_history, color_well, divider, emoji_picker, empty_state, floating_label, font_preview, icon, image_view, lcd_number, line, meter, mini_canvas, progress_bar, progress_circle, rating, roller, scroll_bar, skeleton_loader, slider, spinner, switch, tag, tag_group |
| `nav_widgets/` | 7 | adaptive_scaffold, app_bar, bottom_navigation_bar, navigation_drawer, navigation_stack, pagination, tab_view |
| `dialog/` | 17 | about_dialog, alert_dialog, bottom_sheet, color_dialog, confirm_dialog, dialog, file_dialog, find_replace_dialog, font_dialog, input_dialog, message_box, modal_bottom_sheet, popover, popup_window, progress_dialog, tooltip, wizard_dialog |
| `media_widgets/` | 2 | animated_image, hero_animation |
| `menu_toolbar/` | 9 | action, context_menu, dropdown_menu, menu, menu_bar, menu_button, status_bar, tool_bar, tool_button |
| `overlay_widgets/` | 5 | banner, fab, refresh_control, splash_screen, swipe_to_dismiss |
| `view_widgets/` | 17 | column_chooser, data_grid, data_view, grid_find_bar, grid_table, grid_view_header, image_gallery, list_view, properties_panel, property_grid, query_builder, table, table_widget, tree_table, tree_view, virtual_list, virtual_table |
| `special_widgets/` | 22 | breadcrumb, canvas, chip, chip_input, code_editor, color_picker, command_palette, find_bar, freeform_shape, grid, markdown_editor, markdown_outline_panel, markdown_toolbar, notification_center, segmented_control, shape_canvas, signature_pad, snackbar, split_button, timeline_widget, toast, toast_stack |
| `advanced_widgets/` | 9 | calendar, date_edit, date_time_edit, key_sequence_editor, pie_menu, ribbon_bar, tab_bar, time_edit, time_picker |
| `cupertino/` | 8 | cupertino_alert_dialog, cupertino_date_picker, cupertino_navigation_bar, cupertino_segmented_control, cupertino_slider, cupertino_switch, material_navigation_rail, material_snackbar |
| `macos/` | 5 | mac_segmented_control, mac_source_list, mac_stepper, mac_toolbar, mac_window_chrome |
| `misc_widgets/` | 12 | avatar, barcode_scanner, bezier_curve_editor, date_range_picker, drop_zone, drum_column, group_avatar, mobile_date_picker, preset_chip_bar, qr_code, range_preset_bar, segmented_button |
| `companions/` | 27 | calendar_mark_layer, chart_data_table, chart_tooltip, command_palette_host, drag_ghost_layer, drawer_section_header, drop_down_popup_host, filter_row, find_replace_bar, grid_status_bar, header_menu, layer_panel, legend, line_number_gutter, list_state_host, menu_panel, playlist_panel, speed_dial, step_strip, summary_row, swatch, swipe_actions, toast_host, tooltip_manager, tree_find_bar, zoom_pan_controller, zoom_strip |
| `root/` | 2 | tool_box, window |

### 2.4 Platform Layer (`src/platform/`)
| File/Module | Purpose |
|-------------|---------|
| `contract.rs` | Platform trait (full widget lifecycle + capability contracts) |
| `types/` | PlatformCapabilities, WidgetTriggerKind, DropEvent, capability contracts |
| `state.rs` | BackendState<K> — thread-safe widget state model |
| `stub.rs` | StubPlatform — in-memory mock for testing |
| `runtime.rs` | Platform init/run/quit, auto-detect Linux/Wayland |
| `clipboard.rs` | RichClipboardBackend trait, MockClipboard |
| `clipboard_native.rs` | Native clipboard backends (macos-legacy, objc2, win32, linux, wasm) |
| `ime.rs` | ImeBridge trait, ImeComposition, MockImeBridge |
| `ime_macos.rs` | Real macOS IME (NSTextInputContext) |
| `ime_linux.rs` | Real Linux IME (IBus) |
| `ime_windows.rs` | Real Windows IME (TSF) |
| `mobile.rs` | Mobile platform extensions |
| `holographic.rs` | (Experimental) Holographic keyboard |
| `tests.rs` | Platform consistency tests |

#### Platform Backend Implementations

| Backend | Directory | Status |
|---------|-----------|--------|
| macOS (cocoa-legacy) | `macos/` | ✅ Native widgets (the reference window, the reference button, etc.) |
| macOS (objc2) | `macos_objc2/` | ✅ Native widgets (objc2 bindings) |
| Windows | `windows/` | ✅ Win32 API |
| Linux (GTK) | `linux/` | ✅ GTK3 |
| Linux (Wayland) | `wayland/` | ✅ Wayland protocols |
| iOS | `ios/` | ✅ UIKit |
| Android | `android/` + `android_jni.rs` | ✅ JNI |
| WASM | `wasm/` | ✅ web-sys |
| Harmony | `harmony/` | ✅ Stub |

### 2.5 Render System

#### `src/render/`
| Module | Purpose |
|--------|---------|
| `core/` | RenderCommand, BlendMode, ShapedText, TextMetrics |
| `backend/` | BackBuffer, SoftwareSurface, RenderContext, PaintBackend, BatchRenderer |
| `pipeline/` | Visual command pipeline for all widget types |
| `svg/` | SvgPaintBackend |
| `gpu/` | GPU accelerated rendering (wgpu) |
| `path/` | Path geometry shared by the software and SVG backends |
| `present/` | Frame presentation sinks |
| `text/` | Text shaping, glyph sources, rasterisation and coverage |
| `text_shaper.rs` | SimpleTextShaper, ShapedGlyphRun |
| `rich_text.rs` | RichText, TextSpan |
| `grapheme.rs` | GraphemeCluster, GraphemeProcessor |
| `projection.rs` | Projector mode rendering |

#### `src/render_engine/`
| File | Purpose |
|------|---------|
| `engine_trait.rs` | RenderEngine trait (Platform wrapper) |
| `native.rs` | NativeRenderEngine (delegates to Platform) |
| `embedded.rs` | Embedded runtime state + task queue |
| `embedded_engine.rs` | EmbeddedRenderEngine + default_render_engine() |

### 2.6 Layout System (`src/layout/`)
| File | Purpose |
|------|---------|
| `mod.rs` | Layout trait, LayoutContext, SizePolicy |
| `absolute.rs` | AbsoluteLayout |
| `aspect_ratio.rs` | AspectRatioLayout |
| `box_layout.rs` | BoxLayout, HBoxLayout, VBoxLayout |
| `center.rs` | CenterLayout |
| `flex.rs` | FlexLayout |
| `flow.rs` | FlowLayout (word-wrap) |
| `form.rs` | FormLayout (label+field) |
| `grid.rs` | GridLayout |
| `inspector.rs` | Layout inspector |
| `keyboard_aware.rs` | KeyboardAwareLayout (mobile) |
| `splitter.rs` | SplitterLayout |
| `stack.rs` | StackLayout (card stack) |
| `uniform_grid.rs` | UniformGridLayout |
| `wrap.rs` | WrapLayout (line-wrap) |

### 2.7 Style System (`src/style/`)
| File | Purpose |
|------|---------|
| `mod.rs` | WidgetStyle, EdgeOffsets (Padding/Margin), Shadow, TouchTargetSize |
| `css.rs` | CSS parser + applicator |
| `css_watcher.rs` | CSS file hot-reload |
| `selector.rs` | CSS selector matching |
| `stylesheet.rs` | Stylesheet + Rule collection |
| `animation.rs` | Animation (tween, keyframe) |
| `animation_group.rs` | AnimationGroup (parallel) |
| `gradient.rs` | Gradient (Linear, Radial, Conic) |
| `theme.rs` | Theme color definitions |
| `theme_state.rs` | StatefulTheme (hover/pressed/disabled) |

### 2.8 Signal System (`src/signal/`)
| File | Purpose |
|------|---------|
| `mod.rs` | Signal, GenericSignal, Signal1, ConnectionScope |
| `core_signal.rs` | Signal<T> — typed signal with priority, blocking, re-entrancy |
| `generic_signal.rs` | GenericSignal (void) + Signal1<A> (1-arg) |
| `hub.rs` | CustomSignalHub — string-keyed signal registry |

### 2.9 Supporting Modules

| Module | Purpose |
|--------|---------|
| `error/` | RwError, ErrorId, catch_panic, FFI safety |
| `api/` | Crate-root re-export groups (`widgets`, `platform`, `signals`, `compat`) and the procedural host/control API that `lib.rs` re-exports |
| `app/` | App lifecycle, AppConfig, WidgetHandle (typed handles) |
| `action/` | Action, ActionManager, typed action types |
| `asset/` | Asset management |
| `audio/` | Decoder, encoder, output, resample, normalize |
| `bindings/` | FFI binding implementation (C ABI), Java JNI |
| `clipboard/` | (re-export from platform/clipboard) |
| `compat.rs` | MiniVec, MiniString, Mutex, OnceLock, Arena — no_std bridge |
| `control_backend/` | Native vs Custom paint routing |
| `data_binding/` | Binding<T>, ObservableList<T>, Computed<T> |
| `designer/` | In-process designer: Rust generator, artifacts, history (`full_widgets`) |
| `gesture/` | Gesture recognizers (tap, swipe, pinch, rotate, fling) |
| `gpu/` | GPU capability types |
| `i18n/` | I18nManager, translation loading + hot-reload |
| `image/` | Image decoder, encoder, EXIF, SVG, format detection |
| `index/` | Index/search system |
| `json/` | Declarative JSON → widget tree loader |
| `menu_config/` | Menu configuration |
| `object/` | Object system (Object, ObjectId, PropertyValue) |
| `pdf/` | PDF generation (document, page, annotation, form, security) |
| `performance/` | DirtyRegionTracker, UpdateBatcher, FrameTimer, profiler |
| `print/` | Print utilities |
| `quality/` | QualityManager, QualityLevel, FrameTimeMonitor |
| `shortcut/` | ShortcutManager, ShortcutEntry |
| `theme/` | ThemeManager, Theme types |
| `undo/` | UndoStack, UndoCommand, grouped undo/redo |
| `video/` | VideoEngine, decoder, frame, playback |
| `view/` | Declarative-retained view layer: `Node`, `diff`, `Patch`, `apply`, `View`, `ViewEngine`. **Device profiles only** — absent on `mini`/`embedded` (BLUE18 rule #92) |
| `wgpu_backend/` | WGPU initialization + surface management |

---

## 3. Key Trait Hierarchy

```
EventHandler (handle_event)
    └── BaseWidget (event → typed signals)
    └── Widget = EventHandler + Any
            ├── geometry() / set_geometry()
            ├── style() / set_style()
            ├── signals (clicked, changed, hover, mouse*, key*, focus*)
            ├── show/hide, set_enabled, tooltip
            └── accessible_name / accessible_role

Draw (draw, uses_custom_drawing)
    └── All 241 widget kinds implement Draw

Platform (Send + Sync)
    ├── create_window/create_button/create_checkbox/...
    ├── init/run/quit
    ├── clipboard_backend() → RichClipboardBackend
    ├── ime_bridge() → ImeBridge
    └── accessibility_bridge() → AccessibilityBridge

Layout (add_widget, remove_widget, update)
    └── BoxLayout, FlexLayout, GridLayout, FlowLayout, etc.

RenderEngine (name, profile, init, run, quit, create_*)
    └── NativeRenderEngine (→ Platform)
    └── EmbeddedRenderEngine (→ embedded runtime)
```

---

## 4. Data Flow

```
User Input
    │
    ▼
Event Queue (mpsc)
    │
    ▼
Event Loop → FocusManager → PointerCapture
    │
    ▼
Widget.handle_event() → typed signal emission
    │
    ▼
Layout.update() → Rect recalculations
    │
    ▼
RenderContext → PaintBackend.dispatch()
    │
    ▼
SoftwareSurface / GPU / SVG / Native
```

---

## 5. Feature System (3-axis)

```
Axis 1: Device Profile (mutually exclusive)
    desktop | tablet | mobile | embedded | mini

Axis 2: OS Backend (composable, os-auto picks by target)
    macos | macos-legacy | ios | windows | linux-gtk | linux-wayland
    linux-a11y | android | wasm | harmony

Axis 3: Capabilities (arbitrary composition)
    touch | gpu | wgpu | software | i18n | chart | print | pdf
    a11y | image | video | audio | holographic | projection
```

---

## 6. WidgetKind→Module Mapping (241 variants)

| WidgetKind | Module Path | Type |
|-----------|-------------|------|
| Window | `widget::window::Window` | struct |
| Button | `widget::base_widgets::button::Button` | struct |
| CheckBox | `widget::base_widgets::checkbox::CheckBox` | struct |
| RadioButton | `widget::base_widgets::radiobutton::RadioButton` | struct |
| Label | `widget::base_widgets::label::Label` | struct |
| ToggleButton | `widget::base_widgets::toggle_button::ToggleButton` | struct |
| Form | `rust_widgets_suites::form_widgets::form::Form` | struct (external crate) |
| FormSet | `rust_widgets_suites::form_widgets::formset::FormSet` | struct (external crate) |
| Frame | `widget::base_widgets::frame::Frame` | struct |
| ComboBox | `widget::input_widgets::combobox::ComboBox` | struct |
| LineEdit | `widget::input_widgets::lineedit::LineEdit` | struct |
| SpinBox | `widget::input_widgets::spinbox::SpinBox` | struct |
| ListBox | `widget::input_widgets::listbox::ListBox` | struct |
| TextEdit | `widget::input_widgets::textedit::TextEdit` | struct |
| RichEdit | `widget::input_widgets::rich_edit::RichEdit` | struct |
| TextArea | `widget::input_widgets::textarea::TextArea` | struct |
| Dropdown | `widget::input_widgets::dropdown::Dropdown` | struct |
| Keyboard | `widget::input_widgets::keyboard::Keyboard` | struct |
| SearchBox | `widget::input_widgets::search_box::SearchBox` | struct |
| SearchBar | `widget::input_widgets::search_bar::SearchBar` | struct |
| AutoCompleteEdit | `widget::input_widgets::auto_complete_edit::AutoCompleteEdit` | struct |
| TagInput | `widget::input_widgets::tag_input::TagInput` | struct |
| MaskedEdit | `widget::input_widgets::masked_edit::MaskedEdit` | struct |
| ... (208 more) | `view_widgets/*`, `special_widgets/*`, `dialog/*`, etc. | struct/alias |

### 6.1 Plots suite (`crates/rust-widgets-plots`, 24 distinct kinds)

The plotting suite installs into the same factory through `rust_widgets_plots::install`. Its
capability table registers 29 canonical controls (chart, item, companion, meter, container and 3D
groups) using these 24 distinct `WidgetKind` variants; shared kinds list every control that borrows
them so an agent can follow a kind to its control without leaving the map.

| WidgetKind | Module Path | Controls | Type |
|-----------|-------------|----------|------|
| LineChart | `rust_widgets_plots::items::line_chart::LineChart` | line_chart, chart_reference_line | struct |
| BarChart | `rust_widgets_plots::items::bar_chart::BarChart` | bar_chart | struct |
| PieChart | `rust_widgets_plots::polar::pie_chart::PieChart` | pie_chart | struct |
| Sparkline | `rust_widgets_plots::items::sparkline::Sparkline` | sparkline | struct |
| RadarChart | `rust_widgets_plots::polar::radar_chart::RadarChart` | radar_chart | struct |
| Heatmap | `rust_widgets_plots::items::heatmap::Heatmap` | heatmap | struct |
| MiniChart | `rust_widgets_plots::items::mini_chart::MiniChart` | mini_chart | struct |
| Chart | `rust_widgets_plots::engine::chart_surface::chart::ChartWidget` | chart | struct |
| ChartTooltip | `rust_widgets_plots::engine::chart_surface::chart_crosshair::ChartCrosshair` | chart_crosshair (core `ChartTooltip` companion) | struct |
| Panel | `rust_widgets_plots::companions::axis_picker::AxisPicker` | axis_picker, scale_widget, scale_display (`figure/scale_widget.rs`), plot_legend (`capability/part_controls.rs`) | struct |
| Gauge | `rust_widgets_plots::meter::gauge::Gauge` | gauge, range_gauge (`meter/range_gauge.rs`) | struct |
| Compass | `rust_widgets_plots::meter::compass_rose::CompassRose` | compass_rose | struct |
| Dial | `rust_widgets_plots::meter::dial::Dial` | dial, dial_needle (`meter/dial_needle.rs`) | struct |
| Legend | `rust_widgets_plots::engine::legend` | plot_legend | struct |
| ScaleSlider | `rust_widgets_plots::meter::scale_slider::ScaleSlider` | scale_slider | struct |
| RotaryWheel | `rust_widgets_plots::meter::rotary_wheel::RotaryWheel` | rotary_wheel | struct |
| Knob | `rust_widgets_plots::meter::knob::Knob` | knob | struct |
| Counter | `rust_widgets_plots::meter::counter::Counter` | counter | struct |
| Thermometer | `rust_widgets_plots::meter::thermometer::Thermometer` | thermometer | struct |
| Plot2D | `rust_widgets_plots::engine::plot2d_widget::Plot2D` | plot2d | struct |
| PolarChart | `rust_widgets_plots::polar::polar_chart::PolarChart` | polar_chart | struct |
| PlotFigure | `rust_widgets_plots::figure::plot_figure_widget::PlotFigure` | plot_figure | struct |
| ParasitePlot | `rust_widgets_plots::figure::parasite_plot_widget::ParasitePlot` | parasite_plot | struct |
| Chart3D | `rust_widgets_plots::spatial3d::chart3d_widget::Chart3D` | chart3d | struct |

---

## 7. Test Map

Counts are `#[test]` attributes in the source tree, not test binaries: one function may
carry several assertions, and the inline suite grows most weeks. Treat them as
order-of-magnitude and run `cargo test` for the authoritative pass count.

| Test location | Count | Type |
|-----------|-------|------|
| `src/` (inline `#[cfg(test)]`) | ~11,000 | Unit |
| `tests/` (75 files) | 393 | Integration, snapshot, property, symmetry, platform |
| Doc tests | not counted here | Doc (run by `cargo test --doc`) |
| **Approximate total** | **~11.5k** | `#[test]` attributes |

---

## 8. FFI Boundary

```
Rust API → extern "C" (C ABI)
    ├── rw_init / rw_run / rw_quit
    ├── rw_create_window / rw_create_button / ...
    ├── rw_set_widget_* / rw_get_widget_*
    ├── rw_combo_box_* / rw_list_box_*
    ├── rw_embedded_engine_*
    └── catch_panic safety at every entry point
```

---

## 9. File Count Summary

| Category | Count |
|----------|-------|
| Rust source files | 1,006 |
| Widget kinds (`WidgetKind` variants) | 241 |
| Layout managers | 15 |
| Platform backends | 12 |
| IME implementations | 4 |
| Clipboard backends | 9 |
| Gesture recognizers | 11 |
| Integration test files | 102 |
| Benchmark files | 9 |

Counts are generated, not hand-maintained: `python3 tools/gen_codemap_counts.py` rewrites this
block and `--check` is the gate. Each row's derivation lives in that script (layout managers
exclude the internal `ScaleProbe` adapter and `Wrapper` specialisation; clipboard backends
exclude the test mock; integration tests are `tests/*.rs`). The earlier "14 layout / 5 benchmark"
and "10 gesture / 5 clipboard" rows were stale hand counts: two files matched the wrong pattern
and new entries were added without updating the table (W5-25 / issue §8 direction 5).