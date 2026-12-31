# Changelog

The canonical project changelog is maintained at [docs/reports/CHANGELOG.md](docs/reports/CHANGELOG.md).

This root-level file exists for tools and release automation that expect `CHANGELOG.md` at repository root.
When the two disagree, this file is the one that ships; `tools/check_changelog_sync.sh` keeps them identical.

## Unreleased — Wayland IME surrounding delete and hidden preedit cursor

### Breaking changes

- **`Event::ImePreedit::cursor` is now `Option<usize>`** — `None` means the input method hid the
  composition cursor (Wayland text-input-v3 `preedit_string` with `cursor_begin == cursor_end == -1`).
  `Event::ime_preedit(text, cursor)` still takes a visible `usize`; `Event::ime_preedit_hidden(text)`
  builds the hidden form.
- **`ImeComposition::cursor_position` is now `Option<usize>`** for the same reason.
- **`WidgetHandle::on_ime_preedit` closure now receives `Option<usize>`** as its cursor argument.
- **New `Event::ImeDeleteSurrounding { before, after }`** (constructor
  `Event::ime_delete_surrounding(before, after)`) carries Wayland text-input-v3
  `delete_surrounding_text`: UTF-8 byte counts outside the selection (or the collapsed caret).
  `before`/`after` are trimmed to whole characters, the selection stays selected over the same
  characters, and the edit is one undo step. `LineEdit`, `TextArea` and `TextEdit` apply it through
  their ordinary edit path (`delete_surrounding_text`); masked `LineEdit` refuses it.
- `platform::ime::deliver_delete_surrounding(widget_id, before, after)` joins the event to the
  widget runtime; Wayland applies it in `done` order (clear old preedit, delete, commit, new
  preedit). The mini/`alloc_frugal` host receives the event through its delivery handler.


## 4.6.1 (2026-12-19) — BLUE34 closure: control polish, complete capability surface, gate reliability

### Changed

- **Control quality** — form/formset button labels are vertically centred; `CompassRose` /
  `SceneDialsCompass` match the reference compass rendering; `Dial` gains a full dial face;
  `Grid` renders rich cells and edits each cell with a type-appropriate editor (numeric, text,
  date/time, combo box) driven by a per-cell content property.
- **3D charts** — `Chart3D` supports orbit rotate (middle mouse or Ctrl+left), wheel zoom and a
  built-in toolbar with commands.
- **Capability / designer surface** — every final control publishes its complete capability and
  designer property set, including configuration, enum, colour and string properties; the setter
  census is fully classified with no pending entries.
- **Documentation** — README (English / Chinese) aligned, Charts gallery screenshot added, and
  all published documents list version 4.6.1.

### Fixed

- Gates that failed on macOS/Harmony builds (`image` feature gating, clippy lints), plan index
  count, icon inventory, profile behaviour matrix and surface-style allowlist.
- Full `tools/run_all_gates.sh` run is green (153 PASS, 0 FAIL, 0 TIMEOUT; 2 host-limited SKIPs)
  and takes ~23 minutes instead of ~47, by caching cargo results across gates and removing
  foreground display-wake sleeps from the macOS present matrix.

## 4.6.0 (2026-12-15) — plotting suite (`rust-widgets-plots`) and BLUE33 closure

BLUE33 moves the chart stack out of the core crate into the nested package
`crates/rust-widgets-plots`. The dependency direction is one-way: the plots package depends on
`rust_widgets`, never the reverse.

### Breaking changes

- **Chart controls and engine moved to `rust-widgets-plots`** — `LineChart`, `BarChart`,
  `PieChart`, `RadarChart`, `Sparkline`, `Heatmap`, `MiniChart`, `ChartWidget`, `ChartCrosshair`,
  `ChartReferenceLine`, `Gauge`, `Dial`, `AxisPicker`/`AxisEdge`, the chart engine
  (`types`/`charts`/`layout`/`svg`/`adapter`) and the chart data-binding bridge are no longer
  exported by `rust_widgets`. Hosts add the package and register
  `rust_widgets_plots::install` before the shared factory is first used. See
  [`docs/MIGRATION_GUIDE.md`](docs/MIGRATION_GUIDE.md) and the cookbook charts chapter.
- Chart capabilities, constructors and property defaults moved with the controls; the parent
  C ABI trait keeps its chart defaults and the C ABI migration is explicitly deferred
  (B33-M9-06) until an FFI extension path is verified end to end.
- **Plot control module paths regrouped (B33-M17)** — the `rust_widgets_plots::widget` module is
  removed; type names are unchanged. Controls now live in their chart families:
  `items::{LineChart, BarChart, Heatmap, Sparkline, MiniChart}`,
  `polar::{PieChart, RadarChart, PolarChart}`, `figure::{PlotFigure, ParasitePlot}`,
  `spatial3d::Chart3D`, and `engine::{Plot2D, ChartWidget, ChartCrosshair, ChartReferenceLine}`
  (the chart surface is also reachable under `engine::chart_surface`). Same-named models stay
  reachable through their submodules: `engine::plot2d::Plot2D`, `polar::chart::PolarChart`,
  `figure::plot_figure::PlotFigure`, `figure::parasite_plot::ParasitePlot` and
  `spatial3d::chart3d::Chart3D`.

### Added

- **`rust-widgets-plots` package** — features `charts`, `interact`, `polar`, `meter`, `figure`,
  `spatial3d`, `export-png`, `export-pdf`, and `desktop`/`tablet`/`mobile` profile forwarding.
  Default set is `["desktop", "charts", "interact"]`.
- **`base/`** — intervals, samples/`BoxStats`, clipping, Bézier evaluation, colour maps with 22
  presets, scale engines and date ticks, series/rasters, splines and fitters.
- **`engine/`** — migrated engine plus `PlotItem`, `PointMapper`, `PlotLayout`, scale draws,
  legend model/item, overlay stack, SVG/PNG/PDF export and headless `Plot2D`.
- **`items/`** — 14 2D item families (`CurveItem`, `BarsItem`, `HistogramItem`, `IntervalCurveItem`,
  `SpectroCurveItem`, `SpectrogramItem`, `BoxPlotItem`, `TradingItem`, `VectorFieldItem`,
  `ShapeItem`, `ZoneItem`, `MarkerItem`/`ArrowMarkerItem`, `GridItem`/`AxisScaleItem`, symbol family).
- **`interact/`** — event patterns, selection machines, picker, zoomers, panners, rescaler,
  data-point picker and `DirectPainter` (on the runtime dirty-rect repaint API).
- **`polar/`, `meter/`, `figure/`, `spatial3d/`** — polar chart/curve/grid/spectrogram/fitter,
  `ScaleSlider`/`RotaryWheel`/`Knob`/`DialNeedle`/`CompassRose`/`Counter`/`Thermometer`,
  `PlotFigure`/`FigureGrid`/`FigureSplitter`/`ParasitePlot`/`FigureExport`, and 3D surfaces,
  functions, bars, coordinates, themes, enrichments, IO, viewports and the `Chart3D` container.
- **10 new `WidgetKind` variants** — `Plot2D`, `PolarChart`, `Chart3D`, `PlotFigure`,
  `ParasitePlot`, `ScaleSlider`, `RotaryWheel`, `Knob`, `Counter`, `Thermometer`, with JSON
  inference, accessibility roles and routing names in the parent crate.
- **Capability exports** — the plots example installs the extension and writes the combined
  manifest; the core schema exporter continues to describe the 230 core controls.
- **Follow-up batches (M11–M18)** — paint-record replay (`PaintRecord`/`PaintRecordItem`), SVG
  and bitmap image items, `TextLabelItem`, NaN line breaks, date tick formatting, curve smoothing
  and heuristic splines, `CurveSmoothingFitter`, LTTB/MinMax-LTTB/adaptive downsampling, `Bin2D` +
  2D histogram + 1D normalisation options, digital levels, axis tags, curve style variants,
  `ItemDataAccess`, `StylePalette`, `ItemPresetFactory`, `PlotTheme`, axis wheel/router, canvas
  event tap, drag annotation tools, `CyclicPointSeries`, `SamplingThread`, realtime/session demos,
  fractional layouts, `ScaleWidget`/`ScaleDisplay`, axis alignment, 3D navigation/codec/scatter/
  mesh/picker, and the `StyleSpec`/`PlotSession` high-level state API.

### Added (continued)

- **M19 extension batch (2026-12-16)** — positive-value capabilities beyond the reference
  libraries: `RangeGauge` (Gauge normal-range band + target marker), `BulletChartItem`,
  `WaterfallItem`, `PolarBarItem` (rose), `ColorBarItem`, `HexbinItem`, `ViolinItem`,
  `StackedAreaItem`, `AnnotationItem`, `WaveformGenerator`, `arg_min_max`/`arg_min_max_y`,
  `Plot2D` coordinate-transform helpers (`data_to_screen`, `screen_to_data`,
  `visible_data_range`, `one_pixel_offset`, `total_data_range`), 3D `ImageItem3D`/`Image3D`,
  3D line/label items in `Chart3DFrame` and widget drawing, and GPU 3D rasterization through the
  parent `WgpuRenderer::render_mesh_3d_gpu` (`spatial3d` forwards `rust_widgets/3d`; no CPU 3D
  rasterizer). All plot SVG snapshots regenerated and appended to `control.md` by
  `tools/generate_control_index.py`.

### Changed

- `nice_tick_step` moved to `src/core/math.rs` and is shared by `timeline_widget` and the plots
  engine (single definition, decision D5).
- Root capability schema, theme preset state kinds, platform capability matrix, kind counts and
  SVG snapshots regenerated after the migration (230 core controls, 241 `WidgetKind` variants).
- Cookbook charts chapter and API references point at `rust_widgets_plots` paths; README and
  `docs/WIDGET_GALLERY.md` document the new package.

### Fixed

- `create_chart` now resolves the chart name instead of mounting the shared-kind `timeline_widget`
  when no plots extension is installed.
- Plots crate clippy is warning-free across the full supported feature set.

### Validation

- Plots crate: `cargo check`/`test`/`clippy --all-targets` on `desktop` with all feature groups.
- Root crate: `cargo test --lib` and integration tests pass; capability schema and SVG snapshot
  gates regenerated and green.
- BLUE33 plan tracking table (§11) closed with evidence recorded in `docs/log/log-20261215-1.md`.

## 4.5.0 (2026-12-07) — verification spiral, one GPU capability, and the designer CLI round-trip

The BLUE32 spiral (S0–S8) is closed: every layer now has executable evidence, and the checks that
were previously reports or drafts are gates or CI jobs.

### Added

- **Headless UAT channel** — `HeadlessScene` (stub platform → window → tree → input → paint →
  RGBA → snapshot) plus five journeys: form, data table, editor, chart, dialog stack.
- **wasm runtime tests** — ten `#[wasm_bindgen_test]` logic suites run under Node, plus a CI job.
- **`rwui rust2json`** — reverses generated Rust back to a document (focused parser; both
  targets; documented boundaries).
- **CSS static cascade** — `rwui` now applies a bundle's `theme.css` / `--css` to the generated
  Rust for the supported selector/declaration subset; unsupported rules still report `RWCLI-006`.
- **Gates** — `check_error_messages_ratchet.sh` (monotone baseline) and
  `check_public_api_mechanism_words.sh` (shape-anchored, allowlist with reasons).
- **CI** — mini/embedded test jobs, `--all-targets` coverage, suites feature matrix, and the wasm
  node job.
- **Tests** — frame-budget baseline (`PerformanceSnapshot`), 10-family hover matrix, dual-language
  snapshot, a11y tree assertions, and image bad-blob rejection.

### Changed

- **One GPU capability**: `gpu` now means the wgpu backend and includes `pollster`; `gpu-wgpu`
  and `wgpu` remain compatibility aliases. Code gates on `gpu` only.
- **Error messages** — all 751 production messages now name the input and state the expected
  form (0 findings, down from 271 before the scanner itself was fixed to read wrapped literals
  and multi-word phrases).
- **Windows / OpenHarmony** — Windows `--all-targets` type-checks via xwin; the OpenHarmony
  cross gate compiles, links and lints three triples against the SDK.

### Fixed

- `CustomPaintControlBackend` implements `pop_widget_trigger_event_for` (the resize trigger drain
  was a silent no-op on the primary desktop backend).
- `pump_once` is available in every profile with a queue-ownership guard: a running loop thread
  keeps the queue, an unstarted or stopped loop can be pumped.
- `desktop,no-declarative-view` compiles (`WIRE_PROP_PREFIX` fallback).
- `jni` is pinned to 0.21: the 0.22 bump shipped without a migration and broke `android-jni`.
- `wayland/portal.rs` follows zbus 5.19 (`zvariant::OwnedValue`, fallible `Builder::session()`).

### Validation

`cargo test --features desktop --no-fail-fast` → 11,143 passed / 0 failed / 26 ignored
(`desktop` now includes the GPU tests through `wgpu → gpu`); CLI → 46 + 13 + 6 + 11 + 5 passed;
suites → 1,413 / 0; wasm → 43 / 0 / 16; clippy (desktop, all targets) → 0 warnings;
`check_profiles`, `check_profile_target_matrix` (15/15), `check_error_messages_ratchet` (0/751),
`check_public_api_mechanism_words` (47 allowlisted) and the rest of the gate set are green.

No public signatures were removed; `gpu-wgpu` still enables the GPU backend.

## 4.4.1 (2026-11-16) — lockfile drift sweep

A consistency round: every lockfile in the repository now resolves the `rust_widgets` path
dependency to the version this release actually ships, and the two doc references that had
fallen behind the train follow.

### Fixed

- **Lockfile drift swept** — `demo/wasm_gallery/Cargo.lock` had stayed at 4.3.0 (W6-02), and
  the same sweep found `crates/rust-widgets-cli/Cargo.lock` and `demo/preview_common/Cargo.lock`
  at 4.2.0 plus `tools/_audit_probe/Cargo.lock` at 4.3.0; all four now pin the shipped crate.
- **`FramePresenter`'s configure-panic comment names the right wgpu** — the contract note still
  cited wgpu 30.0.1 after the tree had moved to 30.0.2; the clause itself is unchanged upstream,
  so the fix is the citation.

## 4.4.0 (2026-11-16) — image display, declaration truth, sister-contract closure

The round is recorded in `docs/log/log-20261115-1.md` and closes the 50 items of
`docs/issues/issue-20261115.md` (W7-01…32, W8-01…18).

### Fixed

- **Snapshot cards no longer depend on the viewer's raster support** — the SVG backend embedded
  every `<image>` payload as BMP. `resvg`/`usvg`, which is what this crate's **own** SVG decoder
  and a Rust previewer use, supports PNG/JPEG/GIF/WebP there and silently **drops** a BMP, so
  `image_gallery`, `image_view` and the pair snapshots decoded to a complete canvas with the
  photograph missing while WebKit happened to draw it — "the file has a picture, the screen does
  not". The payload is now a PNG from the encoder the crate already ships, snapshots included
  (~3x smaller), and `check_svg_snapshots` gained a step that fails when a committed snapshot
  embeds anything else.
- **A comment-led SVG is recognised as an SVG** — `detect_format` required the payload to *start*
  with `<svg`/`<?xml`/`<!DOCTYPE`, so every snapshot the library exports (`<!-- GENERATED … -->`
  first) decoded as `Unsupported image format: Unknown`. Leading whitespace and comments are now
  skipped, and an unterminated comment still answers `Unknown`.
- **`SplashScreen` has a sample and keeps its subtitle off the progress bar** — the control had
  no sample arm at all (no brand mark, no progress), and once a sample supplied both, the centred
  text stack painted the subtitle *through* the bar because the stack did not reserve the bar's
  band.
- **Images decoded at runtime are painted** — `ImageView::draw` decided "has pixels" from the
  source *format name*, so every JPEG/PNG/BMP loaded through `from_bytes`/`from_file` drew the
  "?" placeholder while its RGBA bytes were in hand. The check is now by **data variant**, the
  same rule `ImageGallery` and `Avatar` already used; a regression test pins a JPEG-named image
  with RGBA data reaching the paint path.
- **Sample arms show what they mean** — `image_view` uses a real photograph from
  `sample_photos/` with `Fit` + centre alignment (checkerboard kept for builds without the
  `image` feature), `animated_image` paints 120×80 gradient frames with `Contain`, and `avatar`
  gains an initials sample.
- **Custom colour presets are visible** — the preset row reserved all eight slots for the
  built-ins, so `set_custom_colors` painted nothing. Custom colours now take the first slots,
  most recent first.
- **Pagination's page-size popup is the shared `MenuPanel`** (32 px rows, one hit-test
  derivation); the option list is rebuilt only when it changes.
- **Accessibility state follows the catalogue** — unlabelled controls announce the translated
  `widget.<canonical>.label`, and `checked`/`selected`/`expanded` contribute the localized
  `a11y.state.*` word.
- **Pie and ribbon samples show icons** — a pie slice is icon-led (the label reads out in the
  centre hub only while hovered) and a `RibbonItem` starts icon-less by design, so text-only
  samples photographed both controls in their documented "not a menu / not a ribbon" state. Both
  sample arms now supply typed `IconSource`s.

### Added

- **`StepStrip`** — a numbered step indicator companion for multi-step pages (`StepEntry`,
  `StepStripStyle::TopStrip`/`Sidebar`, `step_activated`), with clamping, hit testing and a
  disabled veil. Registered as the `step_strip` factory control (borrowing `WidgetKind::Stepper`
  behind a concrete-type tie-break) with a `steps` records property, so it has a capability row,
  a snapshot pair and a designer schema like every other companion.
- **Table companion bindings** — `TableWidget` and `VirtualTable` accept
  `attach_grid_status_bar` (row/selection counts) and `attach_header_menu`
  (`VirtualTable` applies the sort; `TableWidget` forwards it through `sort_requested`).
- **`MediaPlayer` playlist binding** — `attach_playlist_panel` / `playlist_panel` /
  `playlist_panel_mut` mirror the queue model, matching `VideoPlayer`.
- **Signals**: `BottomSheet`/`ModalBottomSheet` open/close, `ComboBox` `editing_finished`,
  `FontComboBox` `editing_finished`/`canceled`, `SearchBar`/`InplaceEditor`/`ShortcutEditor`
  undo/redo availability (and the same pair on `DateEdit`/`TimeEdit`/`DateTimeEdit`/
  `KeySequenceEdit`, which publish `editing_finished` beside an undo stack but had no way to say
  whether it was non-empty), `Dropdown`/`MultiSelectComboBox` popup visibility, `MdiArea`
  `subwindow_removed`, chart-family `*_unhovered` events, `TreeFindBar.closed`, and
  `Snackbar.queue_overflow`.
- **`RibbonBar::add_item_with_icon` / `add_large_item_with_icon`** — the icon-led forms of the two
  add methods. A `RibbonItem` starts icon-less by design and `insert_item` is private, so a host
  had no one-call way to give an item the typed icon a ribbon is made of.
- **`cookbook/*/src/chapters/widget-conventions.md`** — the sister-alignment checklist (hover,
  disabled veil, focus ring, enabled, undo availability, bidi caret, a11y state, published events,
  size hint, repaint) naming the sibling to copy and the gate that proves each, plus the undo
  decision table for programmatic writes. Three rows honestly say "no gate".
- **`tools/check_snapshot_rasters.sh`** — reads each embedded raster's header out of a snapshot and
  rejects a placeholder-sized one: the byte comparison cannot see a sample arm shrinking back to a
  1×1 swatch while the committed file still equals its producer.
- **`docs/plans/widget_classification.md`** — the issue §6 classification map (plan A): the family
  membership, the kind/control totals and every family's module gate are generated from the
  registry and `src/widget/mod.rs`, and `check_widget_classification.sh` fails when the page goes
  stale. Only the scenario advice is curated, and a family without an advice row fails the
  generator.
- **Cupertino getters**: `CupertinoAlertDialog::confirm_text` / `cancel_text`.

### Changed

- **Declaration layer is now checked** — module reachability validates `path:line` citations
  against a ±5-line window and prints the nearest real mention; the i18n catalogue is reconciled
  against the registered control names; `docs/plans/README.md` counts and the codemap family
  table are derived and gated.
- **The control classification page is reachable from the cookbook** — all three languages'
  widget-system chapter points at `docs/plans/widget_classification.md` instead of repeating its
  numbers.
- **61 stale language keys are gone** (34 spelling variants renamed to canonical names, 27 dead
  or suite-only names removed); three languages remain key-for-key identical.
- **Draw hot paths**: `CheckBox`/`RadioButton` cache wrapped lines with the shared
  `WrapCacheKey` (text revision + width + whole font + DPI); the chart hover/legend caches carry
  the full face and DPI; `Keyboard` caches its case-state label table instead of allocating a
  `String` per letter key per frame.
- **Bidi caret mapping** now covers `TagInput`, `InplaceEditor`, `Mention`,
  `AutoCompleteEdit`, `EditableComboBox` and `ComboBox` through the shared
  `text_utils::visual_caret_advance` / `visual_byte_at` helpers.
- **Gates**: blend-mode API tests run in `check_profiles.sh`; icon-entry pairs survive a
  file→directory split and report a missing control as a gate fault; local-gate coverage
  ignores comments and requires an `unsupported host` marker for SKIP; Python gates are
  checked for wrappers; plan tables cover every plan; five gate scripts whose first header line
  was missing its `#` (so bash tried to execute the line) now read as comments, five advice
  strings whose backticks were unescaped inside `echo "…"` no longer run the symbol names they
  teach, and the theme-fixture gate checks presence for all four presets instead of claiming it
  while looping over two.

## 4.3.0 (2026-11-12) — input delivery, key-code discipline, designer fixes and allocation closure

The round is recorded in `docs/log/log-20261111-1.md`, `log-20261111-2.md`, `log-20261112-1.md`
and `log-20261112-3.md`. It is behaviour-only: no public type or import path is removed.

### Added

- **Focus rings on every focusable control** — `BaseWidget::draw_focus_ring` /
  `draw_focus_ring_if_needed` are wired into the full focusable roster (34 controls, including the
  table family and the grid's empty state), so keyboard focus is visible instead of implicit.
- **Disabled rendering across the widget set** — 26 controls now resist interaction *and* recede
  visually through `disabled_ink_on` / `DISABLED_VEIL_ALPHA`; the six finance panes, the map
  companions and the devtools terminal gained the same suite-side veil.
- **`find_requested`** — the search intent is a published event with a typed payload, routed from
  the JSON/designer path as well as the handle API.
- **RTL column order (`rtl_columns`)** — the table family (DataGrid, GridTable, VirtualTable,
  TreeTable, GridViewHeader) mirrors column order, hit testing and resize drags; the virtual table's
  2 px cell gap now falls on the same side the hit test asserts.
- **Overscroll physics** — container families consume the shared damp/settle model instead of
  stopping at the edge.
- **Designer mode-2 completeness** — list-valued properties (String/Number/Color lists) are emitted
  with their declared kind, container content keys (`pages`/`sections`/`panes`) become child nodes,
  value loss has its own report bucket, and a readiness table counts typed / wireable /
  inexpressible entries per control (W4-07/08/23/24).
- **`key_codes::INSERT`** — the Insert key has a name in the shared key-code vocabulary.

### Fixed

- **IME allow-list** — text controls that previously dropped composition now accept pre-edit and
  commit through the platform IME bridge; the allow-list is derived from the control's properties.
- **Touch and gesture targets** — hit areas are widened to the measured touch target on tablet and
  mobile, and gesture thresholds no longer reject a short drag.
- **Number localisation** — decimal separators and digit shaping follow the active locale instead of
  hard-coded `.` formatting.
- **Popup Tab range** — Tab stays inside an open popup instead of escaping to the parent window.
- **RangeSlider geometry** — a zero-width track no longer underflows its thumb positions.
- **Declarative hot-reload teardown** — a removed node is unregistered from the runtime registry and
  its handle callbacks, so repeated patch/hot-reload cycles no longer accumulate controls.
- **MJPEG and video** — declared frame sizes are refused before allocation, and a stream ended by
  manual stepping reports `Ended` so it can be replayed.
- **Charts and tables** — hover/extent caches are keyed by the inputs they actually read (data
  revision and font), removing per-frame rescans and stale tooltip sizes.
- **Typed input takes one path** — every backend delivers a typed character as
  `TextInput`/`ImeCommit`; a printable `KeyPress` no longer inserts a second copy (Windows typed
  every character twice), and first-letter type-ahead works on macOS and Linux again. Covers text
  fields, OTP, combo/dropdown/cascader/list/grid/font pickers and the IME preedit overlay.
- **Key codes are named and normalised** — widget branches compare against
  `crate::event::key_codes` instead of literals, and Windows maps `VK_F1`..`VK_F12`
  (`112..=123`) into the framework's `1120..=1131` range, matching Linux and macOS. `F1`..`F12`
  shortcuts previously parsed as lowercase `p`..`z` on Windows.
- **Steady-state allocations** — a repainted `AreaChart` reuses pooled totals/polygon buffers and a
  rich tooltip no longer builds an empty placeholder `Rc<Vec<_>>`; `tests/chart_allocations.rs`
  pins zero allocations after warm-up for stacked and unstacked charts.
- **Focus-ring and hover tail** — 11 keyboard-reachable controls gained the focus ring, and
  stepper, app bar, collapsible pane and avatar gained hover feedback.
- **Bidi and theme-font misses** — textarea/search controls map carets through bidi visual order,
  and listbox/FAB honour the resolved theme face instead of a literal `sans-serif`.

## 4.3.0-pre (2026-11-10) — editor layering, editor features, and the `rwui` CLI (BLUE31)

The round is recorded in `docs/log/log-20261110-1.md`. It gives the two editor controls a shared
lower layer, makes them (and the lexer they share) independent Cargo features, and adds a host-side
designer CLI. No public type was removed and no historical import path changed.

### Added

- **`editor`, the shared editor layer** — `widget::special_widgets::editor` owns the tokenizer seam
  and language vocabulary (`syntax`), `CaretStyle` (`caret`) and the reusable `FindBar`
  (`companions`). `CodeEditor` and `MarkdownEditor` both build on it and no longer depend on each
  other; `markdown_editor` therefore compiles without `code_editor`.
- **`crates/rust-widgets-cli`, binary `rwui`** — `check` validates a project bundle or document and
  reports `RWCLI-*` diagnostics; `json2rust` generates the committed sources from the library's own
  generator (`--check` compares instead of writing, and refuses a hand-written file); `fmt`
  normalises key order and indentation; `create` scaffolds a runnable project for `desktop`,
  `tablet`, `mobile`, `embedded` or `mini` (a `ui/app.json` + same-named `ui/app.css` pair plus
  `src/main.rs`/`src/app.rs`, with a host skeleton for the two sized profiles). `--json` emits one
  diagnostic per line and `--strict` promotes style gaps to errors. Exit status is `0` clean, `1`
  error diagnostics, `2` the tool could not run. CSS cascade, `json2css`, `rust2json` and
  `roundtrip` are later BLUE31 stages and are not in this binary yet.
- **`examples/generated_project/rwui.json`** — the bundle manifest that names the existing
  `project.json`, so `rwui check examples/generated_project` works without renaming the example.

### Changed

- **`CodeEditor`, `MarkdownEditor` and the built-in lexer are independent features.**
  `code-editor` gates the code editor's module, capability entries, constructor and events;
  `markdown-editor` does the same for the Markdown control, its toolbar and outline panel;
  `builtin-languages` gates the real lexer behind `BuiltinHighlighter` (21 language families).
  The `default` set is now
  `["desktop", "code-editor", "markdown-editor", "builtin-languages"]`, so an ordinary dependency
  behaves as before. A **profile-only** build (`--no-default-features --features desktop`)
  compiles neither control; with `builtin-languages` off, `BuiltinHighlighter` is a stub that still
  reports its language and produces no tokens, and Markdown fenced code renders as plain text.
- **`crates/rust-widgets-suites` no longer names `code_editor`.** `diff_viewer` and `terminal_view`
  import the shared `editor::syntax` / `editor::CaretStyle`, and the web find bar's module comment
  points at `editor::companions::FindBar`.
- **Registry-driven tools ask for the editor features.** `export_control_svgs` and
  `control_rendering_census` carry `required-features = ["desktop", "code-editor",
  "markdown-editor", "builtin-languages"]`, so a build missing them is skipped rather than silently
  exporting 240 of the 242 cards. `demo/wasm_gallery` names the same features, and the documented
  regeneration command, `control.md` and `snapshots/svg/README.md` follow.
- **CI and the contributor commands name the editor features.** `cargo test`/`cargo clippy` with
  `--features desktop` alone would now skip the editor suites, so the workflow, README, CONTRIBUTING
  and cookbook commands list `code-editor,markdown-editor,builtin-languages` explicitly.

### Fixed

- `markdown_editor`'s binary search for the caret's column used `(low + high + 1) / 2`; it is now
  `div_ceil`, clearing a `clippy::manual_div_ceil` failure under `-D warnings`.
- `SignaturePad::set_strokes` is classified in `PROGRAMMATIC_ONLY_SETTERS` (B: host-supplied stroke
  geometry with no property carrier yet), clearing the RW-44 setter-census gate. The regenerated
  `docs/reports/setter_census.md` reports **242 controls scanned, 0 unclassified**.
- The documented control count is unified on the registry's own value: README (en/zh), the
  maintainer skill and the setter census now all say **242 core controls** (231 `WidgetKind`
  variants) instead of the stale 240.

## 4.2.0 (2026-11-09) — the completeness round

The `docs/issues/issue-20261108.md` round is recorded in `docs/log/log-20261109-1.md`: the hot paths
stop bumping the global structure epoch, box layout reuses one solve per frame, container mutators
request the frame they change, and every text surface implements IME preedit. This release also makes
every constructible control paint an allocation-free steady-state frame and moves the icon catalogue
into `crates/rust-widgets-icons`, recorded in `docs/log/log-20261106-2.md`. `docs/log/log-20261109-2.md`
ships the DSH skill plugin, which touches no crate code.

### Changed

- **Icon resources live in `crates/rust-widgets-icons`, and the set is the whole Material Symbols
  catalogue.** The generated `IconName` table, the SVG path table, the flattened fallback polygons,
  the vendored upstream sources and the generators now live in a nested package; the main crate
  re-exports `IconName`/`IconData` and its `icons` feature enables that package's `data` feature.
  The `Icon` control, its draw path and the runtime icon registry stay in the main crate.
  `IconName` grows from 75 tokens to **4,323**: the 75 hand-curated spellings plus the 4,248-name
  catalogue, generated from upstream's own codepoint list. The fallback table is now layered — still
  one entry per token, but only the curated tokens carry polygons, so a build without `data` (the
  sized `mini`/`embedded` profiles) does not link ~12 MB of geometry it never draws; a catalogue
  token in such a build reports that it has no fallback rather than painting nothing. 146 of the
  outlines come from the Material Symbols release tree instead of the pinned commit (73 names are
  absent from it, and 73 exist there only in upstream's legacy 24-unit encoding), and the generator
  now refuses an off-grid vendor file, which is what keeps an icon from collapsing into a sliver.
  The package ships at 735 KiB compressed.
- **The runtime tree is the only container composition mechanism.** `widget::registry`,
  `SimpleRegistry` and every container's `set_registry` are removed; content is a mounted child,
  painted and hit-tested by the tree painter. Repo-internal callers were audited to zero before
  removal; the migration is described in `docs/MIGRATION_GUIDE.md` and the compiled cookbook. A
  downstream project still on the old API should pin 4.0.x.
- **Removing the current page of a `StackedWidget` selects its successor** (or the new last page),
  matching `StackLayout`'s documented rule. It used to select the predecessor.

### Fixed

- **Date/time pickers: the clickable sections follow the painted pattern.** The section zones were
  equal fractions of the run in a fixed year/month/day order, while the painter drew the value in
  `display_format` order — a `dd/MM/yyyy` field selected the year from a press on the painted day,
  and a centred or right-aligned run put every zone beside its glyphs. One token table now drives
  both the formatter and a measuring pass that walks the pattern and boxes the components it paints.
- **`Dial` puts its layout gap at the bottom**, matching the documented geometry (the needle sweep
  starts lower-left and ends `+405°` later); a press inside the gap snaps to the nearer end instead
  of clamping to the start.
- **`crates/rust-widgets-suites` second full read, 33 defects closed.** Highlights: `RiveWidget`
  reported itself as animating while a `progress` pin or a `playing=false` input held the playhead
  still, and now derives that answer from the same two gates `tick` uses; `VideoPlayer::load`
  pauses playback silently; `SubtitleBar` binds and unbinds a caption without `text_changed`;
  `CameraPreview` hit-tests zoom buttons it does not paint; `LottieWidget`'s progress bar counted
  the frames *behind* the playhead and now counts the frame on screen; `MediaPlayer` kept a rate
  cache that a write through `clock_mut()` could not reach; `ChapterListPanel`'s `position_ms`
  property read its field instead of following the attached clock. In `finance`, `stochastic`
  over-allocated on an out-of-range period, `QuoteBoard` cached column ranges without the control's
  origin, drew an over-wide number into the previous column, and published an unclamped
  `scroll_offset`, while the three charts kept a hover that a new series or view range had removed.
  In `project`, `KanbanBoard` stopped tracking hover across scrolls, missed
  `selection_changed` on a reorder, and skipped layout after a lane edit; `GanttWidget`
  overwrote editor-only dependency edges from the task list. In `webview`, navigation did not
  publish `loading_progress(0)`, history trimming stopped at an empty head slot, clearing the find
  query did not repaint, the enhanced view drew a 30 px address band beside the shared 28 px one,
  and two docs (`go_back`/`can_go_back`, `SimpleJsEngine`'s feature list) described behaviour the
  code does not have.
- **`crates/rust-widgets-suites` third full read, 27 more defects closed.** `MapAttributionOverlay`'s
  220×18 size hint could not fit a single credit row — a control sized from its own hint painted no
  licence credit at all; cluster badges were painted outside the map's rectangle and `cluster_at`
  returned the badge hidden underneath; arrow keys panned the raw latitude (`20/cos(lat)` pixels
  under Mercator) where a drag went through the projection; the scale-bar legend was painted last
  but accepted no input, so a press on it selected an invisible marker; `deliver_tile` stored a
  truncated payload as a complete tile. `TerminalView` dropped an output selection that a
  scrollback trim had merely shifted (and the next Ctrl+C then asked to interrupt), divided the
  scrollbar inverse by the track instead of the thumb's travel, read a default ANSI palette that
  disagreed with the one it painted, and left the history cursor set after `set_input_line`. The
  diff viewer selected line 0 after a rebuild without reconciling folds, snapped a hidden line to
  the wrong side of its hunk, and kept a selection under `SelectionMode::None`. `AudioVisualizer`
  reported itself idle for the whole peak-hold window (freezing the marker above its bar), and its
  level setters left stale smoothed bars; `MediaTransportBar` still filled its strip while hidden.
  `Quote::is_up` classified a missing price as rising, `Bar::is_consistent` did not check the
  high/low bracket, `DepthChart::apply_*_level` answered for the book rather than the curve, and
  `PriceAxis::price_at` mirrored prices on an inverted screen range.
- **`crates/rust-widgets-suites` fourth full read, 20 defects closed.** A control that publishes its
  value as a `String` under `value` (an `OtpInput`) was readable through a form but never writable,
  because the write probe only tried `text`; hiding a cross-field rule's comparison target left the
  verdict it had produced in *other* rows; removing a rule blind-cleared a verdict a surviving
  closure rule still produces; `clear_errors` left an in-flight async ticket able to write its
  verdict back; `FormSet::refresh` re-anchored the active page without publishing
  `current_changed`, and its `dirty` / header mark / validity did not agree about disabled pages.
  Private browsing was inert: `WebSettings::private_browsing` was stored and read by nothing, so a
  private session still recorded its history and cookies — both are now gated by one predicate and
  dropped on entry. The web find bar kept the previous case rule's counts (and adopted a result
  published for the superseded query), painted a long query underneath the match counter, and the
  history panel anchored itself to a stale painted address bar. `NavigationHistory::new(usize::MAX)`
  panicked before storing a single entry. In `project`, `TimelineAxis` computed its span in `i64`
  before widening (a whole-axis range collapsed to half, and out-of-range values overflowed `i32`);
  a grouped drop inside a WIP-full column moved only its primary card, a collapsed column painted an
  insertion line it ignores, and a WIP-full column was tinted as a drop target the commit refuses.
- **Code editor: soft-wrapped text, and every row after scrolling, painted nothing.** The row
  painter counted from the viewport window's first entry instead of from its absolute visual row,
  so once the scroll passed the window's slack every row was skipped; and a wrapped row's token
  runs were discarded before drawing, so wrapped lines had selection chrome but no glyphs.
- **Code editor: a multi-line selection indented with Tab instead of being replaced by one unit.**
  The indent branch required the selection to start in the leading whitespace; a mid-line block
  selection fell through to `insert`, which replaced the whole block with four spaces. Sorting a
  selected range also hard-coded its post-sort selection to `(0,0)..last`, so the next keystroke
  replaced almost the document.
- **Code editor: Shift+Tab outdented only with Alt (unreachable on Windows), and AltGr ran Ctrl
  shortcuts.** AltGr is reported as Ctrl+Alt, so typing an AltGr character also cut, undid or
  selected all before the character arrived. Single-modifier shortcuts now ignore the pair.
- **Code editor: line commands could panic on a stale caret line**, because only the end of
  `start..=last` was clamped; duplicate/delete-line now clamp both ends.
- **Code editor: find/goto text is chrome.** A read-only buffer now accepts query text, Tab no
  longer focuses a hidden replace field, and the built-in regex quantifier `{n,}` is open-ended
  again (it parsed as “exactly n”, so `find_all`/`replace_all` saw the wrong spans).
- **Code editor: display setting changes now rebuild the row-prefix table and the measured
  geometry.** Turning wrapping/line numbers/minimap off, or changing the tab width, font or
  language through `set_config`, used to leave row mapping on the old ruler until the next edit.
- **Markdown editor: a host replace request on a non-character-boundary range replaces nothing**
  instead of panicking in `String::replace_range`; `find_next` advances past a multibyte match
  instead of re-finding it forever; an outline jump clears the old selection; and pasting
  multi-line text leaves the caret after the paste, not in the middle of it.
- **Calendar**: the day grid and weekday header now agree for every `first_day_of_week` (Mon/Sun
  were the only correct cases); keyboard selection respects the date bounds in Range mode; year
  navigation from February 29 clamps instead of doing nothing; bounding setters prune the
  multi-selection; multi-mode deselection announces the remaining primary; hiding the navigation
  bar closes its menus; the `selected_dates` property goes through the public setter.
- **Date/time editors**: year/month steps clamp the day (31st → February's last day) instead of
  being rejected; bounding setters normalise an inverted pair and announce a value they clamp;
  inverted ranges no longer make every write fail; `TimeEdit::step_up` at `23:59:59` is a no-op
  instead of producing the earlier `23:00:00`; a custom `display_format` survives a format switch;
  an unpainted clock face is not clickable; leaving the widget clears the ring highlight; the
  meridiem section is unreachable on a 24-hour field; the embedded calendar receives the keys the
  field forwards to it.
- **`TabBar`**: a non-primary release no longer commits a drag; revoking `movable` or disabling
  mid-drag cancels it; scrolling requires the scroll buttons and keeps the run at its painted
  pitch; removing/moving/clearing repairs hover, drag and scroll state and emits
  `current_changed`; toggling a tab's enabled state repaints.
- **`PieMenu`**: `clear` and the trait `hide` reset an open submenu path; `set_current_index`
  refuses a separator; `set_animation_progress` repaints.
- **`RibbonBar`**: an empty tab no longer leaks a clip; the overflow marker toggles closed;
  removing/clearing tabs remaps context tints, key tips and focus; a keyboard toggle repaints.
- **`Dial`**: the notch ring no longer panics at small radii, `ratio` handles the full `i32` range,
  a disable mid-drag clears the latch, and the painted hub is a real dead zone.
- **`KeySequenceEdit`**: Escape ends recording through `stop_recording`; multi-chord captures and
  `set_max_chords` announce the change and record history; undo restores the chord mirror; `Insert`
  maps to its own virtual-key code (45, not Delete's 46); recording entry/exit repaints.
- **`InplaceEditor`**: cancelling an edit now discards the undo entries the session pushed and
  restores the shared history mirror. `UndoStack` gained `seal_merge_run`/`truncate_undo` for it.
- - **`OtpInput::backspace` panicked on an empty code.** The focus can be moved onto a later box
  (a click, a Right arrow) while `value` is empty; the delete branch then computed
  `len().saturating_sub(1)` — zero — and called `remove(0)` on the empty vector. It is a no-op now.
- **A tool button reports its pointer click.** `ToggleButton` activated on press/release and on a
  tap but emitted `clicked` only for the keyboard arm, so a host listening on the generic channel
  saw every mouse-driven tool button as dead.
- **A label activates a link only from a press on that link, and only while enabled.** The release
  arm activated whatever link the pointer happened to be over, so a drag that ended on a link (or a
  release on a disabled label) fired it. The press/release pair is tracked now.
- **`ButtonGroup::set_checked_button` tells the selected member.** Only the displaced peer was
  notified, so the member the caller selected kept painting and reporting unchecked.
- **`CheckBox::is_partially_checked` answers from the effective state.** A box displaced by an
  exclusive peer reports `Unchecked` from `state()`; the accessor read the raw latch instead.
- **`Frame::set_mid_line_width` reaches the painter.** The width only gated the groove arm and the
  groove was then drawn 1 px wide, so `1.0` and `5.0` painted identical pixels.
- **Selecting an item in an `EditableComboBox` releases the popup grab.** `select_index` wrote
  `expanded = false` directly instead of calling `collapse`, leaving the grab held so the next press
  anywhere was routed to the combo.
- **`CommandLink` keyboard activation requires focus, and a disabled link reports no hover.** The
  Enter/Space arm fired for any key that reached the page; the hover arm emitted for a disabled link,
  contradicting its own setter docs.
- **`Ctrl+X` with no selection no longer deletes a character.** The cut fell through to
  `backspace`, which deletes before the caret, so an empty cut became an edit.
- **A disabled `Fab` drops its press latch**, and `RefreshControl`/`SafeArea`/`TabWidget` detach a
  replaced child with `remove_child_linked` + hide rather than a one-sided `remove_child`.
- **Escape dismisses an open modal `NavigationDrawer`** regardless of `auto_close_on_select`, which
  only governs item selection — the drawer was otherwise un-dismissable by keyboard while an outside
  press still closed it.

- **A short file dialog shows its listing.** `list_rect` reserved the selected-file strip's band
  unconditionally, but the draw drops that strip when it does not fit. At the census rectangle
  (240 × 120) the reservation left the list one pixel short of a single row, so a dialog with
  entries painted an empty field *and* no strip — both halves lost to the same band. The list now
  takes the whole band when the strip would not fit, which is the decision the draw already makes.
- **`SignaturePad` can be seeded with ink.** `set_strokes` replaces the committed strokes with the
  effects a gesture has (limit re-applied, ink cache dropped, `changed` emitted, repaint), so a host
  restoring a saved signature and a gallery that wants to show the stroke rendering can both reach
  the state the pointer is otherwise the only way to produce.
- **A container's sample content is one implementation.** The mounted-child composition for
  `scroll_area`, `stacked_widget`, `splitter` and `mdi_area` lived in the snapshot exporter, so the
  snapshots had content and every other consumer still showed an empty box. It is now
  `sample_fill::compose_container`, with the child geometry translated by the container's origin,
  and the exporter calls it.
- **A canvas mounted away from the window origin painted nothing.** `Canvas` replays its stored
  commands through `RenderContext::execute_command_ref`, which is the raw dispatch path and does not
  add the painter's translation, while the control's own layer clip *is* translated. Every mark of a
  canvas whose rectangle did not start at `(0, 0)` therefore landed outside the off-screen surface
  it was drawn into, leaving only its background. The replay transform now carries the context
  offset, culling still happens in the command's logical space, and `hit_test` maps the window-space
  pointer into that same space. A regression probe mounts the control at `(14, 428)` and asks for
  the pixel its first fill must occupy.
- **An adopted surface is clipped to the rectangle the host mounted it at.** A platform surface is
  rasterised into a buffer of its own rectangle, so nothing a control paints can escape it; a widget
  adopted into the window tree when the backend cannot host a surface had no such bound, and an open
  popup (a cascader's overlay, a drop-down list) painted over the card beside it. The runtime now
  records the mount rectangle as `Widget::paint_clip`, all three paint walks confine the node's own
  draw and its subtree to it, and the hit test refuses a point outside it — an invisible popup no
  longer swallows presses on its neighbours.
- **A `TabWidget` in document mode fills its current tab.** The accent rule alone left the selected
  page indistinguishable from its neighbours at small tab sizes. The current tab now carries the
  accent as a background (with an accent outline), and its label ink is resolved against that fill,
  so the selected state survives both appearances.

- **A browser build has a clock.** `crate::compat::Instant` re-exported `std::time::Instant`, whose
  `now()` aborts on `wasm32-unknown-unknown` with "time not implemented on this platform"; `App::init`
  (lifecycle `started_at`) and every `drive_frame` read it, so a browser application panicked before
  its first frame. The compat clock now reads the browser's monotonic `performance.now()` on that
  target, through the same wrapper `mini` already used, and `checked_add` is part of that surface.
- **A widget mounted on a surface is adopted by backends that keep their own widget table.** WASM,
  Android, iOS and Harmony paint the window tree and cannot host a library-owned widget on a platform
  surface; `mount_surface` treated that refusal as fatal, so `WindowHandle::mount_surface` and
  `create_widget_of_kind` dropped the control. The widget is now adopted as a child of the parent
  instead, which is the same path `new_*` takes, and the surface link is cleared so the frame does not
  composite it twice.
- **A window drag or a live resize no longer stops the frame.** Both macOS backends drove frames
  only from their own loop, and Win32 queued its `Resized` trigger only to drain it from
  `Platform::run` — but a drag runs an OS **modal** loop of its own (AppKit pumps in
  `NSEventTrackingRunLoopMode` and `sendEvent:` does not return; Win32 runs
  `WM_ENTERSIZEMOVE`…`WM_EXITSIZEMOVE` inside `DefWindowProc`), so for the whole drag nothing
  drained the trigger queue: the client area kept the layout it had when the drag began and no
  animation advanced. The cocoa backend's heartbeat was an `NSTimer` in `NSDefaultRunLoopMode` — a
  mode the tracking loop never runs — so even that did not fire. The heartbeat is now one shared
  CoreFoundation timer enrolled in `kCFRunLoopCommonModes` (`platform::macos_heartbeat`), scoped so
  the objc2 backend's own loop stays the only driver while it runs, and Win32 brackets its size/move
  loop with a `SetTimer`/`KillTimer` pair whose `WM_TIMER` drives a frame. Both paths go through
  `frame_wait::drive_once`, so a nested pump (a host's modal dialog opened from a trigger handler)
  cannot start a second frame and double every animation.
  `tools/check_modal_loop_frame_heartbeat.sh` is the gate.
- **The cocoa-only observer accessors in `platform::display_link` exist only where they are used.**
  `OBSERVERS_INSTALLED` / `observers_installed` / `mark_observers_installed` are asked for by the
  cocoa backend's wrapper alone, so they are now gated on that wrapper's own condition instead of
  being kept alive with a dead-code allowance. An objc2-only build (`--features macos`) no longer
  carries three dead items and compiles warning-free, and `render/text/bidi.rs`'s no-`text-bidi`
  branch allocates its level list with `vec!` rather than a `Vec::new` + `resize`. Both were found
  by a clippy run that no gate performed, so `tools/check_macos_backends_clippy.sh` now lints the
  objc2 backend, the cocoa backend and the combination of the two with `-D warnings`.
- **The per-control close reading closed its remaining families.** 56 semantic defects were fixed and
  pinned across `display_widgets`/`dialog`, `chart_widgets`/`view_widgets`, `special_widgets`,
  `companions`/`macos`/`cupertino`/`media_widgets` and the remaining `input_widgets`; the named
  items the previous round deferred were all closed as well:
  - `MiniChart` computed an unsigned range with `-`, so a minimum above the data panicked in debug.
  - `Heatmap::set_data` rebuilt the column order before the new labels and row padding were in
    place, so a wider matrix indexed past its mean vector.
  - `EmojiPicker` hit-tested the partial strip below its grid, shifted `active_tab` when the Recent
    pseudo-tab appeared or disappeared under it, and cleared `hovered` without telling a host.
  - `FontDialog` selected the last row from a press below the column, and its wheel measured the
    style column against the built-in list instead of the live one.
  - `WizardDialog::remove_page` left `current_step` naming the page that shifted into place when an
    earlier step was removed.
  - `AlertDialog`/`ConfirmDialog`/`AboutDialog` accepted a `default_button` no row had, so Enter
    activated an action that was never painted.
  - `Switch` and `ImageView` kept their gesture latches across a disable, so a release or a pointer
    move after re-enabling flipped the switch or resumed the pan.
  - `MultiSelectComboBox` hit-tested rows against `geometry()` while painting them from
    `field_band()`, and its `remove_item`/`clear_items` never raised `selection_changed`.
  - `SuggestionPopup` clamped the highlight on a list or filter change silently; it now raises
    `highlight_changed` for the row it moved to (once, with the final value).
  - `TextArea`'s scrollbar totalled logical lines while scrolling display rows, so a soft-wrapped
    document could not be scrolled to its end.
  - `Accordion` and `ToolBox` now announce every section/page their single-expand policy closes,
    not just the one the caller asked for, and `MdiArea` drops its drag latches when disabled.
  - `BarChart` re-validates its hover on `remove_bar`/`clear_bars`, and its horizontal value axis
    subtracts `y_min` (and honours the axis scale) instead of dividing by the span alone.
  - `ChartWidget` reports the index it un-hovers when the data shrinks, and resolves its point
    buckets inside the plot area rather than across the whole control.
  - `FilterExpr::And::is_noop` required only one no-op child, so `without_column` turned a
    multi-condition filter into “show everything”; an `And` is a no-op only when every child is.
  - `TableWidget` re-validated its rows one `select_row` at a time, which collapsed an `Extended`
    multi-selection to the last row on every model change; `ListView` re-clamps its line offset when
    the view mode changes, and both publish the selection a mode change trims.
  - `ImageGallery` forwards pointer events to its base state and clears its selection with its
    images; `VirtualTable`'s hover band now includes the header offset.
  - `CommandPalette` sliced the original title at an offset computed on its lowercased copy (a
    panic for width-changing characters) and accepted printable key codes on top of committed text
    (every character doubled on Windows-style hosts).
  - `Breadcrumb` emitted its context-menu request twice; `ColorPicker` painted its hue/alpha rails
    horizontally while resolving a pick by `y` (its snapshots changed accordingly).
  - `GridWidget` re-clamps its page when the row count shrinks and repaints hovered-cell changes;
    `SegmentedControl::set_item_enabled` publishes the value it moves to and drops the disabled
    segment from the selected set; `ChipInput` publishes `tags_changed` for an `items` write and for
    a chip its own band removes; `FreeformShapeWidget` and `CupertinoSegmentedControl` forward
    events to their base state; `SplitButton` repaints hover/menu-highlight changes.
  - `CupertinoDatePicker`'s countdown minute wheel used the minute value as a label-slot index;
    `CupertinoNavigationBar` bounds custom-item hits to the bar band and keeps its title slot clear
    of trailing items; `MaterialSnackbar` resolves a press against the sliding bar it paints.
  - `MacToolbar` reserves the overflow control's width when anything folds away (two-pass layout)
    and raises `overflow_changed` when `set_icon_size` changes the folded set; `MacStepper` stops
    auto-repeating when disabled or hidden; `AnimatedImage` clears `playing` with its provider;
    `SegmentedButton` publishes the selection its removals and mode changes leave behind.
  - `FontComboBox` navigates the visible rows instead of mixing them with unfiltered indices, and its
    popup ignores a press below the painted page; `Mention` and `SearchBar` add their scroll offsets
    back to the row a click resolves; `ShortcutEditor` resets its scroll when its filter changes and
    raises `shortcut_changed` for an undo/redo; `MaskedEdit` paints the caret on literal segments;
    `Keyboard` keeps a dead key's accent when there is no precomposed form and clears the old grid's
    gestures on a layout change; `AutoCompleteEdit`'s highlight stops at the painted window;
    `ListBox` honours the press event's modifiers, so `Extended` is reachable by pointer.
- **The time, date and advanced controls were re-read after the previous sweep.** 25 further semantic
  defects were fixed and pinned in `advanced_widgets/`:
  - `Dial` divided by a zero span when a wrapping dial's bounds inverted (`rem_euclid(0)` aborted the
    host) and treated a press in the control's corners as a press on the painted disc.
  - `TimeEdit::step_down` wrapped `00:00:00` forward to `00:59:59`; it is now the no-op its `step_up`
    counterpart is at `23:59:59`. Its format setters now request a layout, because the pattern decides
    `size_hint`.
  - `DateEdit`/`TimeEdit`/`DateTimeEdit` clamp a restored undo/redo value to the current range, so a
    bound change can no longer be undone into a value the control calls impossible.
  - `DateEdit` commits and closes its popup when a press names a day — including the day already
    selected, which is the common confirmation gesture — and repaints after forwarding events to its
    embedded calendar (a non-child, whose own redraw request goes nowhere).
  - `DateTimeEdit` emits `editing_finished` on Escape, as its contract says; the arm that looked like
    it did was unreachable.
  - `TimeEdit` and `DateTimeEdit` include their open clock face / calendar grid in `contains_point`
    and take the popup grab, so a popup painted below the field is reachable by pointer at all.
  - `Calendar` never stores an inverted range (the two bound setters raise the other end), resets the
    range anchor before the equality early-return, repaints `show_today` when the accent day moved,
    and closes an open month/year menu when disabled.
  - `PieMenu` no longer resolves Enter against the top-level selection while a child ring is open, and
    `set_item_enabled` drops the hover and repaints.
  - `TabBar` repaints the hover it drops on `MouseLeave`.
  - `RibbonBar` paints the quick-access overflow panel above the content panel (matching its press
    order), bounds the quick-access strip so labels cannot cover the minimize button, applies the
    documented "removing the visible tab selects the last one" rule with a signal, and repaints when
    an overflow choice closes the panel.
  - `KeySequenceEdit` invalidates its painted text when only the chord prefix changed, and ends a
    recording in progress when it is disabled.
  - `InplaceEditor`'s `undo` doc now states the implemented contract (a cancelled edit discards its
    own steps), pinned by two more tests.
- **The parent crate's `widget` tree got its fourth full read: 35 defects closed across the
  text-entry, display and container families**, with 25 regression tests (9804 → 9829). Highlights:
  `MaskedEdit` re-sanitises its value through a new mask and clears the selection on `set_text`; its
  pointer press restarts the caret blink. `AutoCompleteEdit` clamps the caret on undo, refilters on
  `add_suggestion`/`clear_suggestions`, derives the glyphs, caret, inline hint and `byte_index_at_x`
  from one alignment-aware origin, and implements the published `CompletionClosePolicy::OnCommit`
  (`Tab` keeps the list open, `Enter` closes it). `SearchBar` gives `byte_index_at_x` and the IME
  query the same 24 px clear-button reserve the paint always used. `LineEdit`'s masked `delete`
  addressed the wrong character: the reversal formatted each raw prefix, but `format` pads every
  empty cell, so the length comparison was always true and a caret at the second digit deleted the
  first; `MaskEngine` now answers `raw_index_at_or_after` from its own segment offsets, so
  `MaskedEdit` and `LineEdit` share one mask semantics, and undo revalidates.
  - `ScrollBar` repaints on `set_value` (a host write left the thumb at its old position), widens the
    value span to `i64` before subtracting (a legal `i32::MIN..=i32::MAX` range panicked in debug and
    reversed in release), saturates the action and wheel arithmetic, retargets the idle fade, sizes
    the painted thumb from the same length the travel mapping subtracts (it used to cover an arrow
    cell), and ends a drag on `MouseLeave`. `Slider` drops its press state and announces
    `slider_released` when disabled, stops announcing `slider_pressed` for a groove page-step, and
    guards its release; `Meter` clears `dragging` when disabled; `Switch`'s pressed thumb keeps its
    near edge; `Rating` clears the hover preview when the value or the ceiling moves; `draw_icon_at`
    draws the `?` placeholder when the fallback table has no geometry for the name.
  - `ScrollArea` re-clamps its offset on a resize, routes every extent and scroll-to-end through one
    `inset_viewport` (content margins used to make the true end unreachable), and leaves sticky
    headers untranslated and out of the content extent. `StackedWidget` syncs page visibility when a
    transition completes (the outgoing page stayed visible) and remaps the outgoing page when a page
    is inserted or removed mid-transition. `Carousel` ends a slide when the page list changes and
    hit-tests the sliding pages at the offsets it paints them at. `Splitter` ends a drag when the
    orientation changes; `Toolbox` tiles horizontal pages along `x`; `GroupBox::set_title` requests a
    layout.
- **The remaining parent-crate families got the same per-file read: 40 more defects closed in
  `chart_widgets/`, `nav_widgets/`, `media_widgets/` and `misc_widgets/`**, with 41 regression tests
  (9829 → 9870) and five controls re-snapshotted. Highlights:
  - **Charts.** A bar chart took its draw window from series 0 and sliced every other series with it,
    so a ragged `set_series` panicked during paint; `retain(is_finite)` deleted a category slot and
    shifted every later bar onto its neighbour's datum; the sparkline divided by a zero-span manual
    range; and the hover band, the y-tick column, the reference line, the radar legend, the heatmap
    hit test and the pie hit test each disagreed with the painter. `ChartContext` gained
    `measure_text` (default 0.6 em, adapter delegates to the real renderer) so a y label is
    right-anchored inside the column its width reserved, and `draw_arc`'s contract is now radians
    plus a 1 px stroke for both backends (the SVG one used to treat them as degrees and fill a fan).
  - **Navigation.** Writing `current_page = null` on a `NavigationStack` looped forever, because the
    pop loop could not remove the root — a UI-thread hang reachable from a property write. `AppBar`
    reserved an overflow slot unconditionally, so the 80 px trailing band could never hold its one
    48 px action and the bar painted only "…"; it also kept an armed press when disabled and did not
    request layout for a subtitle. The adaptive scaffold ignored a declared app-bar `bottom` slot, and
    a bottom bar narrower than its item count divided by zero in its press arm (two sites). Keyboard
    navigation skipped the per-item enabled gate the pointer path applies; a hiding bar hit-tested the
    band it had vacated; three pagination setters changed `size_hint` without `request_layout`;
    `TabView::set_movable(false)` left its insertion marker painted; `AdaptiveScaffold::set_nav_body`
    stored an ahead-of-its-destination page in the wrong slot; and `AnimatedImage`'s `stop`/`reset`
    disagreed with `frame_changed`'s contract.
  - **Misc.** `SegmentedButton`'s selected-end overdraw subtracted the corner radius in `u32` (a
    debug panic and a control-wide slab in release); `Avatar` painted a fixed 40 px disc while its
    property, size hint and hit test claimed any diameter; a disabled `DropTarget` still previewed
    and recorded drops; `MobileDatePicker` wrapped a huge `year_span` into a `clamp` panic, kept
    `2025-02-29` after a year-range move, and divided by zero at 2 px wide; the barcode scanner
    reported a whitelisted-out frame as decoded; `DrumColumn::set_items` clamped the selection
    silently; a successful drop also emitted `zone_exited`; three size-affecting setters skipped
    `request_layout`; and the QR logo hole covered the finder patterns.
- **The view, dialog, menu and special-widget families got the same per-file read: 150 defects
  closed**, with 155 regression tests (9870 → 10025) and one control re-snapshotted.
  - **Grids and tables.** `DataGrid` painted the overscan rows above the scroll position on top of
    the first visible row (selection ring and expanded detail included), painted scrolled-off
    columns outside the control (there is no clip in that `draw`), hit-tested against the source
    row count while painting the filtered projection, kept filter/sort/hidden state addressing the
    previous column space after `set_data_source`, and let its own header resize handle ignore
    `resizable`/`Interactive`; its `selection` cursor was remapped by nobody, so a removed column
    left the ring on the column that shifted in. `TreeView`/`TreeTable`/`ListView` rebuilt their
    projections without re-clamping the row scroll (a collapse or a shrinking model left a blank,
    unclickable body) and `VirtualList` could never deselect a Ctrl-clicked row. `GridTable` stored
    selection as projected rows, so sorting silently moved the selection to another record.
    `TableWidget` computed its row offset from the constant height while paint used the delegate's
    hint, and `VirtualTable` encoded selection as a linear index that a column-count change
    re-interpreted as a different cell.
  - **Dialogs and menus.** `FileDialog`'s file-name strip was unsatisfiable dead code (no label, no
    field, no caret); `ModalBottomSheet` wrapped a negative content height to ~4.29e9 pixels;
    `BottomSheet` hit-tested the resting handle while painting it mid-slide, so tapping the sheet as
    it opened dismissed it; `MenuBar::remove_menu` shifted indices without re-keying the menu table;
    its corner widget was painted but never received input; `ToolButton` and two menu kinds excluded
    their child panels from the hit area; `DropdownMenu` capped the panel at 200 px while its
    keyboard window was 240; `Popover` painted a `Box<dyn Widget>` it never forwarded events to.
    `ConfirmDialog`'s default button was index 0 — Enter executed **Cancel** and Cancel wore the
    default accent; the find/replace bar kept a private `visible` flag the base widget never saw;
    `InputDialog` painted one line of a multi-line field (and overflowed `u32` for a huge line
    count); `Wizard` indexed `steps[current_step]` unclamped; `ProgressDialog` kept a value outside
    a moved range (a "180%" bar).
  - **Special widgets.** `Snackbar` and `ToastStack` omitted their pending timers from
    `is_animating()`, which is the bus's tick gate — the toast never expired and the bar never
    retired under a real host. `ColorPicker` painted the recent-swatch band over OK/Cancel, so a
    press on the painted OK committed nothing. `SignaturePad` used the interpolation count as a
    `Vec` capacity (a tiny `min_point_distance` asked for ~6e10 points) and guarded `clear()` on
    the committed list, letting `redo()` restore a cleared pad. `Canvas` grid steps above `i32::MAX`
    became negative and the paint loop ran backwards forever; `ShapeCanvas` ignored a hosted shape's
    visibility on both paths; `SplitButton` could not be dismissed after being disabled while open;
    `CommandPalette` typed `C` for `Ctrl+C` before any `TextInput` arrived; `Breadcrumb` painted its
    overflow marker and popup rows outside their boxes; `TimelineWidget` overflowed `i64` spans.
- **The last five areas were read too, closing the sweep: 91 defects across the base controls, the
  top-level widget modules, the overlay/Cupertino/macOS families, the companions and runtime, and the
  capability contract** (10025 → 10116 tests; no snapshot moved).
  - **Base controls.** `Button` disabled before cancelling its gesture, so a press latch survived a
    disable (permanently `Pressed`, the next press silent, auto-repeat resuming); `command("click")`
    bypassed the enabled gate; a pointer release never claimed an auto-exclusive selection.
    `RadioButton`/`CheckBox` selected **before** notifying the peer, so the displaced (or chosen)
    member never emitted its state edge. `Frame` ignored its declared width without a corner radius;
    wrapped `CheckBox`/`RadioButton` labels were clickable only on their first line; `Label`'s wrapped
    lines ignored `alignment`; `ToggleButton`'s hint height ignored the font and its disclosure hit
    rect disagreed with the painted arrow; the default emphasis ring used the contrast colour instead
    of the theme accent.
  - **Substrate.** `SearchBox`, `TagInput` and `InplaceEditor` accepted IME input but were missing
    from `wants_keyboard_focus`, so they could never be focused at all. `hints()` let `size_hint`
    raise a declared `max_size`. A `RepaintMode::Full` frame repaint bumped the structure epoch, which
    invalidated the whole tree's metrics cache every frame while one control animated. Disabling left
    `pressed`/`grabbed`/`hovered` set. Controls that override `handle_event` never recorded interaction
    state, so their `:hover`/`:pressed` theme entries were unreachable — the runtime now records it for
    every delivery. `ordered_clamp` turned `NaN` into an upper bound; a zero-width border still painted
    1 px; `text_subpath_count` counted shape paths as text; save-state restore applied a duplicate key
    to every match; the census picked a hash-order-dependent dominant colour, leaked the global
    appearance, and overwrote a host's preset theme.
  - **Overlay/Cupertino/macOS.** `CupertinoSnackBar` omitted `closing` from `is_animating()`, so a
    dismiss before the entrance tick left it stuck off-screen forever. A zero-height alert dialog
    panicked in `clamp(1, height)`. The macOS popup list kept a private `visible` the runtime hit test
    could not see, so a dismissed list swallowed every press in its rectangle. A FAB left hidden by
    `hide_on_scroll` never came back when the mode was switched off, and still accepted clicks. A long
    window title was centred past its elision budget and painted over the traffic lights; a long back
    caption escaped its hit area; toolbar overflow was not announced on a resize; keyboard navigation
    could select a disabled segment; an out-of-range `Some(row)` cleared a source list's selection.
  - **Companions and runtime.** Five closed hosts kept `is_visible() == true` while painting nothing,
    swallowing every press in their rectangle; the overlay branch of the hit test broke before
    `contains_point`, so an open `Button` menu made presses outside it resolve to `None` for the whole
    window. A tooltip re-showed itself forever after its duration and kept the window from idling; an
    empty toast queue requested a redraw every frame. Six wheel handlers never claimed their notch, so
    one notch scrolled both the control and the page behind it; two of them had the sign inverted.
  - **Capability contract.** The designer manifest wrote a `+` prefix on non-negative integers to
    distinguish `Int` from `UInt`, which is **not legal JSON** — every manifest with such a default was
    rejected by `JSON.parse`, serde and `jq`. The protocol is now standard JSON (version 9) with the
    signedness recovered from the declared `kind`. `swatch.colors` was declared as a scalar `Color`
    although it carries a list (new `PropertyValueKind::ColorList`); `legend.entries` and
    `filter_row.conditions` claimed `string-list` but carried mixed tuples (now `records` with real
    schemas). Range controls reported `Ok` for a value they clamped — property writes now compare the
    read-back and return `OutOfRange`. `write_property` now enforces the declared `kind`.
- **The two editors got their second full read: 31 defects closed** in `code_editor` and
  `markdown_editor` (10116 → 10144 tests; no snapshot moved).
  - **`CodeEditor`.** `toggle_block_comment` computed the closer's offset after inserting the opener,
    so a single-line selection was commented *outside* itself; `fill_viewport_document_lines` treated
    the scroll offset as a line index whenever no fold was active, which blanked the whole viewport
    after about two screens with word-wrap on; `replace_current` advanced twice, skipping a hit;
    the wrapped diagnostic row table counted characters instead of grid columns (wrong rows on CJK)
    and its cache key ignored `text_columns` (wrong after a resize or zoom); the gutter and fold-marker
    hit tests did not use the painter's inverse row mapping; projected multi-carets were not merged
    (one keystroke inserted twice); a multi-caret batch bypassed the read-only-span, anchor and
    structural-selection bookkeeping (a lock kept naming the old lines after an Enter added lines);
    the minimap compressed its bars but mapped clicks over the full strip; bracket folding matched
    brackets inside strings and comments; a resize never re-clamped the scroll offset; undo left
    secondary carets past a shortened document; and `set_text` treated a line-ending-only change as
    an edit (undo entry, `text_changed`, lost bookmarks).
  - **`MarkdownEditor`.** The row budget counted one row that the paint clip rejects, so the last line
    was invisible at every scroll position on the default 500×300 editor; `select_byte_range` sliced
    a stale byte range without char-boundary checks (a panic reachable from the public API); the find
    bar was painted before the rows, so its Replace row was overprinted while staying clickable;
    edits did not reveal the caret; `line_at_viewport_y` divided before bounds-checking (the header
    strip mapped to line 0); `find_next`/`find_previous` hard-coded case-sensitive matching while the
    doc promised the bar's policy; the find origin preferred a never-cleared previous hit; line-prefix
    edits jumped the caret to the line end and reported no-ops as changes; the preview tinted a band
    measured from the *source* line; click columns and the caret used two different measurements; the
    preview cache key ignored the font family; outline entries could not round-trip a title containing
    `|`; Shift-click did not rebuild the selection; and scrolling a shrunk document reported a change
    that did not happen.

### Added

- `UPSTREAM_ALIASES`, re-exported from `widget`: the `(alias, canonical)` pairs of tokens Material
  Symbols draws with one picture (`star` / `grade` / `star_outline`, `close` / `clear`), plus this
  crate's own translations (`user` / `person`). `rust-widgets-icons` derives it from the shipped
  geometry, and the integrity tests require the data's duplicate outlines to be exactly this set —
  the `Close == Cross` rule, restated for a catalogue whose names are upstream's own.
- `IconName::CURATED_TOKENS`: how many leading variants are the hand-written tokens. The order puts
  the curated set first, so its discriminants never move when the catalogue is refreshed.
- **Declarative `absolute` and `constraint` layouts.** A document may now use `{"type":
  "absolute", ...}` with per-child `x`/`y`/`width`/`height`/`anchor`, and `{"type":
  "constraint", ...}` with per-child `constraints` naming a target node id and a relationship. Both
  solvers were reachable only from tests before; the loader now builds and fills them.
- `BarChart::export_svg` writes the chart through the engine's headless SVG renderer, giving the
  `charts` layer a production call path.
- `designer::DesignerSession` pairs a document with its undo history; `designer_generate` holds its
  project document in one.
- `WindowHandle::report_moved` lets a host report an OS-initiated move on a backend whose protocol
  cannot observe it.
- The frame loop advances the default `AnimationClock` each frame, so named `AnimationGroup`s move
  in step with controls.
- `RenderContext::draw_text_fitted_ellipsis` and `draw_text_line_ellipsis` draw a fitted label
  through a bounded content-keyed cache, so an elided caption no longer builds its `prefix…`
  string on every frame. The `Cow` forms are unchanged and draw byte-identical text.
- `TreeModel::node_ref` lends an already-materialised `NodeView`; the default returns `None`, so
  every existing implementor keeps working. `TreeView` uses it to paint and expand without
  cloning a label per visible row per frame.
- `i18n::language_generation()` reports a counter bumped by `set_language`/`retranslate`, so a
  control that caches a resolved label can key it completely.
- `Platform::reports_window_moves()` reports whether a backend delivers window-manager moves.
  It is `true` for the AppKit, GTK and Win32 backends and `false` for Wayland and Redox, whose
  protocols expose no absolute position. `WindowHandle::position` documents that its answer is
  the last known/requested position on those backends.
- `widget::sample_fill::SNAPSHOT_DAY` names the fixed day date-bearing snapshot fixtures use,
  so the exporter and the sample data cannot disagree about which date a picture shows.
- `widget::chart_widgets::charts::sector_polygon_into` is [`sector_polygon`] into a caller-owned
  buffer, for a pie chart that repaints its sectors every animation frame.

### Performance

- **Every constructible control now paints a steady-state frame with zero heap allocations.**
  `tests/key_normalization_allocations.rs` sweeps all 241 controls (create → sample data →
  settle → warm-up → four counted frames) and fails with the control's name if one regresses.
  The sweep replaced per-frame buffers in data-source windows (`tree_view`, `list_view`,
  `tree_table`, `grid_table`), dialogs (action-label and action-row caches keyed by labels, font,
  band and DPI), calendars/number pickers/query builder/image gallery/zoom strip/radar readouts,
  banner word-wrap output, the code editor's viewport/status/gutter buffers, and path vertices
  (arrows, chevrons, gauge sweeps) via a bounded translated-path cache in `RenderContext`.
- A steady-state paint of a `carousel`, `pagination`, `navigation_stack` or `navigation_drawer` no
  longer allocates: the carousel's indicator slot list is derived per index instead of built as a
  `Vec`, its counter face is interned, the pager reuses its label buffer, and the navigation
  stack's page-kind fallback borrows `WidgetKind::css_name` instead of formatting it.
- `RenderContext::push_offset` saves its first eight nesting levels inline. The context is built
  per frame, so the heap-backed save stack allocated on the first translated child of *every*
  frame.
- The i18n BCP-47 parent chain borrows prefixes of the language tag instead of allocating a
  `Vec<String>` on every lookup that misses the active language.
- The pie chart reuses its sector vertex ring, its percentage label buffer and its label-box
  list; the code editor's tab strip reads titles through a borrowed slot list instead of cloning
  one `String` per tab per frame.
- `virtual_table`/`data_grid` samples no longer rebuild every visible cell's text per frame: the
  sample table reports a revision, which is what lets a virtual table trust its window cache.
- `date_edit`, `date_time_edit`, `time_edit` (and its `time_picker` alias) and `color_picker`
  paint without allocating: the value readouts and the `#RRGGBBAA` text are written into reused
  buffers, and the date field's three section labels are formatted in place.
- `dialog::message_box::action_row_geometry` no longer builds an intermediate width list, which
  every dialog's action row paid for on each of its `draw`, `frame_rect` and `intrinsic_size`
  calls per frame.

### Fixed

- `MediaTransportBar`'s published `auto_hide_ms` now reaches its tick on a mounted bar: the control
  reports itself as animating while the countdown runs.
- The SVG snapshot exporter draws composite containers together with their mounted sample children,
  and pins the date fixtures, so `splitter`/`stacked_widget`/`scroll_area`/`mdi_area` and the date
  pickers regenerate reproducibly.
- Every measurement cache added for performance now keys on all inputs it reads (the whole font,
  the DPI and the layout rectangle, not just a size or a width), so a theme or geometry change
  cannot leave a stale measurement behind.

### Fixed

- **A control inside a mounted surface repaints it, and a container mounted as a surface paints its
  children.** `Platform::mount_surface` gives a widget its own painting box, and the platform asked
  `render_frame` for it — one widget, no descendants. A container's children are registry ids, so
  an `MdiArea` (or an `AdaptiveScaffold` with id slots) mounted that way showed its own chrome and
  none of its content. The cached surface entry point now renders a subtree frame when the widget
  has children (`render_frame` keeps its deliberate "exactly one widget" contract), a change to a
  surface bumps the epoch of the frame cached *for that surface* as well as its window's, and a
  repaint submitted by a control inside a surface falls through to the nearest surface ancestor
  when the backend truthfully rejects the child's id. `MdiArea` in `demo/control` is the case that
  exposed this.
- **`MenuBar::clear` and `MenuBar::detach_menu` request the frame they change.** The other mutators
  already did; these two left the old titles (and, for a detached open menu, the popup) on screen
  until something else asked for a repaint.
- **A mounted surface's tree frame is invalidated on change.** Containers cache their frame under
  the surface's own id, while `repaint_frame_owner` answers with the window; bumping only the window
  left the surface replaying its first frame.
- **The Control demo's MDI row is laid out inside the area and re-arranges on resize.**
  `add_sub_window` takes absolute coordinates, so the row now cascades from the area's rectangle
  instead of hard-coding positions outside it, and the window layout re-applies the arrangement the
  Shuffle button last chose (the frames do not follow the area by themselves).
- **Running the theme-fixture gate no longer dirties the tree.** `themes/generate.sh` writes every
  preset, including the host-dependent `macos-*.json` (system UI family); the gate snapshotted only
  `default`/`dark`, so on macOS it left those two rewritten (`Arial` → `SF Pro`). It now snapshots
  and restores every file the generator writes.
- **`check_icon_entry_contract.sh` works on a BSD host.** `wc -l < file` pads its count on macOS,
  and the claim scanner rejected the padded argument as a usage error; the count is trimmed first.
- **`check_widget_kind_count.sh` no longer reads somebody else's number as a widget-kind claim.**
  The cookbook's `IconName<br/>(4,323 variants)` row matched `323 variants`; the number patterns now
  reject a value preceded by a digit or a thousands separator.
- **`tools/lib_cargo_cache.sh` parses under macOS's bash 3.2.** A quoted word inside a command
  substitution (`case … in *" $name "*`) is a 3.2 parse error; the loop moved into a function, so
  the cache key is computed again instead of every gate silently running uncached.
- **Windows builds compile in the sized profiles.** `install_win32_wake_event` exists on every
  Windows profile (empty body when there is no loop to wake), and the modal-loop timer id is gated
  with its only uses, so `mini`/`embedded` on Windows build warning-free.

### Added

- **`TextChange::modified`.** The code editor captures whether the buffer differs from its save
  point at the moment it publishes a change, so a status-bar subscriber can show the save marker
  without querying a widget that is lent out for the edit. Undo back to the save point now clears
  the marker instead of leaving it set.
- **`rw_pump_frame` reports the cadence predicate** (`FrameOutcome::wants_fast_cadence`) rather than
  the animation bit alone, matching every platform loop: a host that paces itself on the answer now
  keeps display-rate frames while a resize/move trigger is still settling. Hosts that ignored the
  answer are unaffected.
- **`widget::runtime::surface_root_of`** names the nearest mounted surface above a control, which is
  what a repaint request from a surface's content uses.

## 4.1.0 (2026-11-04) — the closed-loop round (issue-20261104, 63/63)

Every item in `docs/issues/issue-20261104.md` is closed: the resize chain, the per-event costs, the
container content model, the handle layer, and the GPU subsystem's disposal. The detailed record is
`docs/log/log-20261104-2.md` §17–§18.

### Fixed

- **Resize actually re-lays out.** A JSON/declarative window replays its root layout on resize, the
  two layout registries now recurse into each other, nine layouts honour `LayoutContext`, and the
  reactive/view path follows the viewport inside one tier. `layout`/`declarative` gained a pooled
  child-geometry scratch, so a resize chain reuses its buffers instead of allocating per level.
- **Event-path costs.** Group selection repaints only its members, drag hit-testing descends the
  tree instead of scanning every mounted control, the pointer dispatch memo survives repaints that
  did not move anything, pointer events no longer clone a `DragPayload` per move, and tooltip
  hover forwarding stops cloning its manager set.
- **Window capability surface.** `WindowOptions`/`WindowHandle` gained `max_size`, `transparent`,
  `always_on_top`, `preferred_theme`, `content_protected` and `App::windows`/`active_window`;
  `remove_callbacks` now also clears key handlers, close handlers and window positions, and
  focus/moved subscriptions are torn down with the rest.
- **Container content model, JSON side.** `adaptive_scaffold` slots and pages, `mdi_area`
  sub-windows, `navigation_stack` pages, `carousel` pages, the app bar's own bottom strip, the 16
  container families and the `menu`/`menu_bar`/`tool_bar`/`status_bar`/`ribbon` entry model are all
  declarable. Each id-slot container places and shows the declared child and lets the tree painter
  draw it, so a declared page is interactive rather than just present.
- **Modal hiding.** All four "hide this control" spellings now release the modal layer at the
  backend, so a hidden modal can no longer keep input blocked.
- **Clipboard writes.** `APP-012` is published where the write succeeds, so the crate root, the
  C ABI and `ClipboardManager` share one event source.
- **Windows/macOS/wasm/GTK frame paths.** Windows invalidates the damaged rectangle instead of the
  whole window, Linux converts only the damaged row band, the GTK heartbeat drops to the idle
  interval when nothing animates, the CoreVideo callback skips frames that owe none, the wasm
  target drives frames from `requestAnimationFrame`, and a Windows canvas child honours `WM_SIZE`.

### Performance

- **Present path.** `bridge_render_commands_into` + an expansion scratch + a reused draw-command
  buffer remove the per-frame allocations of the GPU command path; the recorder is reused across
  frames, and its measurement delegate no longer allocates two full-frame RGBA buffers per frame
  (≈16 MB/frame at 1080p); the packer's side tables and clip stack live in `PackTables`; the blit
  bind group and the target view are cached per size.
- **Draw paths.** Rich-text lines, tree rows, range-slider tick labels, a docked panel's vertical
  title, path fills and damage compaction no longer allocate per row/command/frame; the layer
  eviction ring is reconciled only when a layer was actually dropped; 23 pure-read handle getters
  use the registry's read-only path.
- **Text change signals.** `Signal1::emit_lazy` builds a payload only when somebody is subscribed,
  so a text control with no `text_changed` handler no longer clones its value per keystroke.
- **Verified negative, therefore deleted.** A hand-rolled staging ring was measured against
  `Queue::write_buffer` (macOS/Metal): its encode+submit is 2.5–5× cheaper, but the per-frame slot
  remap costs 350–830 µs, so it is 2–149% *slower*. `GpuStagingBufferPool`, `GpuUploadBatcher` and
  their statistics are gone; the measurement stays in `src/gpu/upload_path_tests.rs`.

### Removed

- `src/gpu/buffer_pool.rs` (1075 lines: staging pool, upload batcher, allocation/statistics types).
- `src/app/wiring.rs`, `src/settings.rs`, `compat::MiniArena`, `App::poll_event`/`poll_triggered`/
  `run_async`, `open_path`/`save_path`/`select_directory`, and the image cache's zero-caller decode
  entry family.
- `src/render/backend/batch.rs` (2554 lines) and the `BatchRenderer`/`BatchId`/`BatchError`/
  `BatchCommand` recording surface, including its image registry (`BatchImage`,
  `SoftwarePaintBackend::register_image`). It had no production consumer, and replaying a second
  command vocabulary on the compose path would have been a negative optimisation: `SceneLayer`
  already stores and executes `RenderCommand`s directly.

### Verification

`cargo test` — 10097 passed, 0 failed; `cargo test --lib --features "gpu-wgpu,raw-window-handle,3d"`
— 9835 passed; `cargo check`/`clippy` on default, `gpu-wgpu`, `mini`, `embedded` and `tablet` — 0
warnings, 0 errors; `cargo fmt` clean; 26 repository gates re-run and passing.

## 4.0.1 (2026-11-03) — upstream feedback round (RW-101…RW-116)

Fixes and additive API from `docs/issues/feedback-20261103.md`. The manifest **protocol** changes
6 → 8, which is the version a manifest consumer checks.

### Fixed

- **RW-101** — Windows `WM_ACTIVATE`: `(wparam & 0xFFFF)` is narrowed to `u16` before comparing with
  `WA_INACTIVE`, so the shared Windows backend compiles on every profile. The profile matrix now has a
  `tablet@windows` cell: the stripped cells never compiled the `widgets_unstripped` half where the
  branch lives, and the existing Windows desktop cell named no device profile.
- **RW-105** — `map_overview`, `map_attribution`, `gantt_task_grid` and `terminal_find_bar` declare their
  property defaults, so their designer manifests export instead of answering `IncompleteDefaults`.
- **RW-106** — design-time data surfaces: `order_book`/`depth_chart` `bids`/`asks` records,
  `chapter_list_panel` `chapters` records, `lottie_widget.source` and `rive_widget`
  `source`/`progress`, `web_history_panel.entries`, plus property-route commands for them and for
  `quote_board`/`media_transport_bar`.
- **RW-109** — per-node `min_width`/`min_height`/`pref_width`/`pref_height`/`max_width`/`max_height`,
  `margin` and `overflow` child attributes; the generation solve now runs through the layout hint
  channel (`ChildInfo`), so the constraints reach the coordinates. `overflow` has no runtime carrier in
  this build and is reported as a dropped field rather than silently ignored.
- **RW-111** — the default product no longer claims to carry solved coordinates: its header says it does
  not, and `GenerationReport.layout_geometry_gaps` records the product-level fact. The stripped product
  is unchanged.
- **RW-112 / RW-113 / RW-114 / RW-115** — `CodeEditor::set_config` and the four display toggles;
  `set_goto_text`/`goto_to` (`LINE[:COLUMN]`); `shrink_selection` with an edit-cleared history;
  `code_lenses_enabled`/`set_code_lenses_enabled`.
- **Command tables** — seven published verbs were missing from the schema table (`reset`, `cancel`,
  `validate`, `validate_all`, `clear_errors`, `mark_completed`, `reset_all`), so manifests silently
  dropped them. Added, along with `previous_track`, `next_track`, `toggle_fullscreen`, `reset_swipe`.
- **Profiles** — `AutoCompleteEdit` was re-exported under a `widgets_unstripped` gate while the `api`
  module gates it on `full_widgets`; builds with the widget tree but no device profile (Wayland-only,
  the Windows controls set, HarmonyOS, wasm) failed to compile. It now keeps its real gate.

### Added

- **RW-102** — `DesignerCommand` and `DesignerConstraint` are re-exported from `widget::capability`
  (with `MANIFEST_PROTOCOL_VERSION` / `MANIFEST_MIN_PROTOCOL_VERSION`).
- **RW-103** — `DesignerCommand.tokens: Vec<String>` for an enum parameter, copied from the property the
  command writes. Manifest protocol **7**.
- **RW-107** — `DesignerManifest.companion_of: Vec<String>` and `companion_hosts(control)`, naming the
  control(s) a companion is built for. Manifest protocol **8**.
- **RW-116** — `GenerationReport.node_rects: Vec<NodeRect>` (`path`, `id`, `x`, `y`, `width`, `height`),
  the generation-time solve keyed on the document's `id`, so a host canvas does not re-solve the layout.
- **RW-104** — `swipe_to_dismiss` publishes `dismiss`/`reset_swipe`; `axis_picker` publishes
  `set_series_names`/`set_assignments`/`set_edges`.
- **Companion pairing** — `ChartDataTable::accept_series_updates` / `ZoomStrip::accept_zoom_updates` and
  the `ChartSeriesSnapshot` alias are public, so a chart implemented outside the parent crate can pair
  itself with the same queues the built-in charts use. Finance: `candlestick_chart` pairs with both
  companions; `volume_chart`/`indicator_chart` pair with the zoom strip.
- **Performance** — the property/command lookup hash and `same_key` take an ASCII fast path (the only
  spelling the tables use), removing the `char` iterator and `to_lowercase` machinery from the inner
  loop of `read_property` / `write_property` / `invoke_command`.

### Migration

- Manifest protocol is now **8**. A reader that refuses unknown keys must update; a reader that accepts
  protocol ≤ its own maximum sees `commands[].tokens` and `companion_of` as new keys.
- `chapter_list_panel` renames its read-only count property from `chapters` to `chapter_count`, because
  `chapters` is now the writable record list. A document that read `chapters` as a count must read
  `chapter_count`.
- `command_schema::designer_command_from` takes the control's property slice as a third argument (it
  derives an enum parameter's tokens from it).
- The default generated product's header now states that it does not carry the solved coordinates
  (it never did); use the stripped target for constant rects, or read `GenerationReport.node_rects`.
- Coarse per-node `margin` is applied by the `flex` layout only; the other kinds report it as a dropped
  field, as does `overflow` everywhere.

## 4.0.0 (2026-11-02) — the rustage-alignment round

**Major**: this release is published **in coordination with the `rustage` refactor**. It also
carries the **suite split**: five domain-specific widget groups moved to the optional
`rust-widgets-suites` package, and their **public paths changed** (see *Migration*). The parent
API keeps its existing signatures; two behaviour changes are observable to a host, which is why
the version is major rather than minor. Downstream hosts moving to the refactored `rustage`
should pin `4.0.0`.

### Packaging

- **`rust_widgets` is ~0.5 MiB smaller compressed.** Five families left the parent tarball:
  finance (candlestick/volume/depth/indicator/order-book/quote-board), maps (map view, overview,
  attribution, tile loader, zoom control, scale bar, compass), project (Gantt, Gantt task grid,
  timeline axis, dependency editor, kanban board/card/column header), devtools (terminal view,
  terminal find bar, diff viewer, diff file list) and media playback (video player, Lottie, Rive,
  audio visualiser, camera preview, chapter list, media player, transport bar, scrubber, subtitle
  bar). Everything a general-purpose UI needs — the primitives, the layout engines, the runtime,
  the platform backends, and the frequently used controls — stays in the parent.
- **The dependency still runs one way**: `rust-widgets-suites` depends on `rust_widgets`, never the
  reverse. `WidgetKind` stays in the parent, so a suite control keeps its kind and its signal
  semantics.

### `rust-widgets-suites`

- **Five new features**: `finance`, `maps`, `project`, `devtools`, `media-playback`, plus the
  existing `form` group. Each group installs through its own entry point —
  `install_form_group`, `install_finance_group`, `install_maps_group`, `install_project_group`,
  `install_devtools_group`, `install_media_playback_group` — and `install` runs every enabled
  group in registration order.
- **Every migrated control keeps its capability row**, including its aliases, property schemas,
  event payload kinds and declared defaults, so the designer manifest, the JSON loader and the
  generic property API see the same contract as before — they just read it from the shared table
  once the group is installed.

### Parent API

- **`apply_control_label`** (new, `widget::capability`): applies a constructor's `text` through the
  label property the control publishes. The suite constructors use it so the “which property
  carries a label” decision stays in one place.
- **`stroke_surface_border`** and **`RenderContext::draw_text_line_cow`** are now `pub`: the
  migrated controls paint their surfaces and fitted text through the same helpers they did before,
  and a second copy would have drifted.

### Command surface (RW-44)

- **746 additional `set_*` commands are published.** Every setter backed by a writable scalar
  property on a registered control is now reachable through the capability command table, so a
  designer or command palette can bind it. The command count is now **1191 instances / 615
  distinct names** across 240 registered controls.
- **`PROGRAMMATIC_ONLY_SETTERS`** (`widget::capability::programmatic_setters`) records the 777
  setters that stay outside the table, each with its exit class and reason (B programmatic only,
  C scalar decomposition, D theme/style channel). `tools/check_setter_census.sh` holds the ledger
  in agreement with the registry in both directions.
- **Behaviour change:** `command` overrides now delegate unhandled names to `default_command`;
  see *Migration* for the caller-visible difference.
- Command lookup in `invoke_command` is now a per-thread hash index over the static command list
  instead of a linear scan (collisions fall back to the exact linear rule).

### Unified row scrolling (RW-58)

- **New `ScrollableRows` trait** (`widget::container_widgets::scroll_surface`) with
  `scroll_row` / `scroll_to_row` / `visible_row_count` / `row_height` / `ensure_row_visible`.
  The unit is a **row index**; `row_height` answers `None` for variable-height containers
  (`data_grid`, `table_widget`, theme-derived menu rows).
- **31 registered row containers** implement it, plus the unregistered `SuggestionPopup`
  companion. `ScrollArea` and `MdiArea` keep `ScrollableSurface` (pixels) unchanged.
- **`scroll_row` is a property** on every row container, and `set_scroll_row` is published.
  `WidgetHandle::scroll_row()` / `set_scroll_row(row)` restore any row container without a
  downcast; pixel containers keep `scroll_position()` / `set_scroll_position()`.
- `tools/check_scrollable_census.sh` reports 48 candidates / 31 rows / 2 pixels / 15 named
  unit-based exclusions / 0 unclassified.

### Focus subscription (RW-63)

- **`WidgetHandle::on_focus_gained` / `on_focus_lost`** subscribe to the control's own
  `BaseWidget` focus signals. No handle-side focus table; the subscription dies with the control.
- `signal::subscriber_count(id, "focus_gained")` now answers on controls that override
  `event_signal_dyn` (e.g. `Button`) by falling back to the base signal.

### Migration

A host that uses a migrated control must depend on the suite package, enable the group and install
it before the first control is created or the first document is parsed:

```toml
[dependencies]
rust_widgets = "4.0.0"
rust-widgets-suites = { version = "4.0.0", features = ["finance", "maps"] }
```

```rust
// Before anything builds a control or parses a document:
rust_widgets::widget::register_shared_extension(rust_widgets_suites::install)
    .expect("the shared table was not built yet");
```

Rust-side paths move with the control: `rust_widgets::widget::chart_widgets::finance::CandlestickChart`
becomes `rust_widgets_suites::finance::CandlestickChart`, and the same shape applies to
`rust_widgets_suites::{maps, project, devtools, media_playback}`. The parent's re-exports
(`rust_widgets::widget::…`, `rust_widgets::api::widgets::…`, the crate root) no longer name them,
and the C-ABI `create_*` construction methods for those controls are gone — the factory name route
(`WidgetFactory::create("candlestick_chart", …)`) is the supported path after installing the group.

`demo/finance` is the worked example: it depends on the suite with `features = ["finance"]` and
imports the controls from `rust_widgets_suites::finance`.

**Command dispatch.** A control's `WidgetProperties::command` override now delegates names it
does not handle to `default_command`. For a `set_foo` whose `foo` property exists, the answer used
to be `UnknownCommand`; it is now `OutOfRange` ("supply a value"), which is what the property
route actually needs. A caller that treated `UnknownCommand` as "this control has no such
command" must treat `OutOfRange` as the same command with a payload route.

### Validation

- `cargo test --lib` 9920 passed; `cargo test --tests` and the suites' 931 lib tests pass;
  both crates are clippy-clean at `-D warnings`; `mini` / `embedded` stripped builds pass.

## 3.2.1 (2026-11-01) — the consumer-seam round

**Patch**: no existing signature changes. New capabilities are additive; the one behavioural change
(right-click context menus) is stated under *Migration* below.

### View layer

- **`DiffReport::removed` names every control an update destroyed**, subtree members included;
  `ApplyReport::removed_ids` carries the same list from `apply`/`mount`. A host can now unmount its
  own per-control state without inferring ids from the view's path shape.
- **`TreeIndex::key_of` is O(1)**: the snapshot derives an `id -> key` reverse map beside
  `key_to_id`, so a diagnostic lookup no longer scans every keyed node.

### Widgets

- **`PropertyItem::mixed` / `with_placeholder`**: a row can express “the selected objects differ”.
  The cell paints the placeholder in a muted ink, editing starts from an empty buffer, an empty
  commit keeps the row mixed, and a real commit clears the flag and reports `cell_changed` once.
- **`MenuHandle::new_submenu` + `MenuHandle::row_rect`**: a menu can create a nested menu under
  itself. The self-drawn backend appends a branch row to the parent model; `submenu_requested`
  tells the host which row was activated, and `row_rect` positions the child popup.
- **`ToolBar::set_item_text` / `item_mut` and `ToolBarHandle::set_item_text`**: one item can be
  relabelled without clearing and rebuilding the strip, preserving action ids and item state.
- **`ListBox` and `Button` publish `context_menu_requested`**: both controls now expose the
  `Signal1<Point>` (and handle-level subscriptions) the panel and editor surfaces needed.
- **Right-click selects before it asks**: `ListView`, `TableWidget`, `TreeTable`, `VirtualTable`,
  `TabWidget` and `DataGrid` select the row/tab/cell under the pointer before emitting the menu
  request, and expose the matching hit test (`row_index_at`, `tab_index_at`, or the existing
  public `cell_at`). `VirtualTable`/`DataGrid` no longer emit twice for one right-click.

### Styling and theme

- **`ComputedOrigin::span`** names the winning declaration's byte range in its sheet; both trace
  entry points (`trace_cascade` and `trace_cascade_prepared`) answer the same span. Rule
  registration does not pay for the source map.
- **`ThemeManager::load_theme_named`** registers a theme and returns the name recorded **in the
  file**, without activating it. `load_theme` keeps its existing signature and delegates.

### Documentation and gates

- **Capability matrix covers `Form` / `FormSet`** (239 rows = 230 `WidgetKind` variants + 9
  documented WebEngine wrappers). The generator's “external kind” wording now says the constructor
  lives in the optional package rather than claiming the kind is absent from the matrix, so
  `blue9_r6` and `check_platform_capability_matrix.sh` agree with the generated document.

### Migration

- The five control families above produce their menu request from `Widget::context_menu_event`, the
  hook the runtime calls for `Event::ContextMenu`. A host that dispatches the event directly through
  `handle_event` should call the hook instead; otherwise pointer handling still works but no request
  signal is emitted. This is what removes the previous duplicate emission.

## 3.2.0 (2026-11-01) — the presentation path and the `Smooth` GPU command stream

**Minor**: new modules and opt-in entry points, plus two new `PlatformIntegration` questions that
default to `false`. Nothing changes a picture unless the host asks for it: with
`FramePresentation::Default` — what every backend reports until a window is switched — frames reach
their window exactly as before. Evidence: `docs/plans/blue29.md` §7 (B29.07–B29.15) and
`docs/log/log-20261030-2.md` §10–§23.

### Presentation path

- **A window can be presented *into* instead of blitted.**
  `WindowHandle::set_frame_presentation` records one of
  `FramePresentation::{Default, Exact, Smooth}` per window and answers `bool`: the platform trait's
  new `frame_presentation_supported` asks "can this window be presented into right now" (per
  window, because a backend whose window was destroyed answers `false` again), and
  `canvas_presents_frames` answers the different question "will this canvas actually do it". Both
  default to `false`, so an unwired backend keeps its existing delivery, and a refused request
  leaves the window on `Default` rather than promising a change that would not happen. A backend
  the host never asked keeps its pre-existing frame delivery; nothing here branches on the
  operating system at the call site.
- **`FramePresenter` owns one target per window**: surface, device and a full-frame mirror, created
  from a `RawWindowHandle` on the thread that owns the window. `present(frame)` uploads only the
  damaged row bands (`PresentDamage`, at most `MAX_PRESENT_BANDS`; past that the gaps between bands
  are cheaper to copy than the extra submits), blits the mirror and presents — and when nothing is
  damaged it presents nothing. `present_commands` draws a command stream into the target with no
  readback. `PresentStats { frames_offered, frames_presented, frames_skipped, rows_uploaded }`
  answers "is this path doing anything" without touching the target.
- **Target selection is a decision, not a guess.** `choose_config` picks the 8-bit format family by
  quality (linear-space `*Srgb` first when a smoother edge is worth it, the exact family when byte
  equality is), rounds the physical size instead of truncating it, prefers an opaque alpha mode,
  and requests `COPY_SRC` only when the surface offers it; `is_supported_by` is what turns "none of
  those formats" into "this host cannot present". `fallback_present_mode` degrades `AutoVsync` to
  `Fifo`, and `needs_channel_swap` / `needs_srgb_decode` / `needs_premultiplication` name the three
  transforms the uploader owes a frame, so a BGRA or sRGB target is handled once
  instead of at each call site.
- **Failure has a meaning and a budget.** `SurfaceFailure` (`Lost`, `Outdated`, `Timeout`,
  `Occluded`, `OutOfMemory`, `DeviceLost`, `Validation`, `Other`) is classified from the acquire
  error, a configure failure and the device-lost observer; `RecoveryAction` says
  recreate/reconfigure/retry/stop, and `PresentHealth` counts against `PRESENT_TIMEOUT_BUDGET` (3)
  and `PRESENT_RECOVERY_BUDGET` (2) so a persistently failing target stops being retried. An
  occluded window is not a fault: it simply stops presenting until it is visible.
- **A canvas has three answers.** `present_window_frame` returns
  `WindowPresentOutcome::{Presented, Skipped, Unavailable}`. `Presented` means the frame is on the
  target and the canvas must **not** also blit it (that would draw the frame twice through two
  paths). `Skipped` (occluded, timed out, stopped) and `Unavailable` (no adapter, unsupported
  format, zero-sized window) both mean "blit the software frame", and an unavailable window is
  remembered so a host does not pay a failed adapter probe every frame. Both macOS canvases are
  wired; Android, Windows and HarmonyOS answer `frame_presentation_supported` but not yet
  `canvas_presents_frames`.
- **`examples/present_smoke.rs`** drives a real window: an `Exact` phase whose readback is
  byte-identical to the frame it sent (the 256000-byte first frame and band update, the 64000-byte
  resize), an idle phase where 60 s of invalidation submits nothing, and a `Smooth` phase that
  delivers the frame as draw commands. `tools/run_present_macos.sh` runs it against both macOS
  backends; a host with no live display reports `SKIP(host-limited)` instead of failing.

### The `Smooth` command stream

- **A finished frame can be a command stream instead of pixels.** `GpuPaintBackend` is a
  `PaintBackend` that records a `RenderCommand` stream, and `render::present::smooth` turns that
  stream into `WgpuDrawCommand`s the GPU draws directly. `classify` / `census` / `census_report`
  put **every** `RenderCommand` variant into exactly one class — `Mapped`,
  `MappedWithDivergence` (only where the documented divergence classes name a difference) or
  `ForcesCpu` with a written reason — and `classify`'s `match` has no wildcard arm, so a new
  variant fails the build until it is classified. A frame containing one `ForcesCpu` command falls
  back whole: the two rasterisers are never mixed, and the reason is recorded once per window
  (`smooth_fallback_reason`).
- **The audit and the bridge cannot disagree.** `bridge_render_commands` returns
  `Result<Vec<WgpuDrawCommand>, BridgeGap>`, where `BridgeGap { index, variant }` names the first
  command with no faithful form; a test walks the family list and asserts "classified
  non-`ForcesCpu` ⇔ converts".
- **What the stream covers**: rectangles, circles and rings, arcs (both the stamped strokes and the
  filled fan), rounded outlines, straight and stroked lines, borrowed paths (even-odd and non-zero),
  dashed polylines, sampled-grid AA lines, text and decorated text, images and bilinear scaled
  images, gradients (linear, radial and conic, each carrying the reference's own 256-entry ramp),
  box shadows including blurred ones, and the `Blur` command. Plain and cache-keyed layers whose
  pixels equal their clip become clips; a layer that has to isolate a foreground still forces the
  CPU.
- **Layer effects, matte composition, rounded and path clips, the recorded path variants and the
  five 3D commands stay on the CPU with a written reason** — those are 0–1 real call sites each.
  The census names them, so "`Smooth` fell back" is "`Smooth` fell back because X".
- **`RenderQuality::{ByteExact, Antialiased}`** is the stream-level quality tier. `ByteExact`
  refuses exactly the streams that cannot promise equality (edge-feathered shapes, and a translucent
  stream on a transparent target with no whole-frame clear); `Antialiased` — the default, because it
  preserves the pre-existing picture — keeps the SDF shapes on the GPU.
- **Frame-region blur is one primitive behind three commands.** `WgpuDrawCommand::BlurRegion` copies
  the region out of the frame, runs the reference's own three box widths as alternating
  horizontal/vertical passes with the reference's clamped integer window, and copies it back — so
  `Blur`, `BoxShadow` and `BoxShadowRounded` all blur **the frame**, which is what the software
  rasteriser does ("`blur(shadow over backdrop)`", not "`blur(shadow)` over the backdrop"). Measured
  byte-identical for `Blur` and for opaque and translucent square shadow bodies, and confined to the
  rim band (within the kernel's reach) for a rounded body, where the reference samples its corners on
  a 2×2 grid and the GPU spans them hard-edged. Two real defects were found by that comparison and
  fixed: the shader's window parameter is a **half** width (passing the full width doubled every
  window), and the per-region target cache keyed on the rectangle only, so a smaller kernel reused a
  larger pass count and indexed past its widths.
- **Fixed: a translucent fill did not composite on the CPU parity rasteriser.** The command
  stream's CPU fallback wrote a `FillRect` verbatim. The GPU rect pipeline may do that (it is
  `REPLACE`), but the reference composites, so a 19 %-opaque fill *erased* the pixels under it
  instead of darkening them. It now composites source-over under `Normal`; the documented rule for a
  translucent source under a blend mode is unchanged.

### Host seams

- **`TreeIndex` is generic over the id type** (`TreeIndex<Id = ObjectId>`) and
  `TreeIndexBuilder` builds one from a tree the caller owns, applying the same key-scoping and
  duplicate-key rules the engine uses. A designer canvas with durable node ids no longer needs a
  parallel index implementation.
- **The shared factory can be extended.** `WidgetFactory::new_with_extensions` and
  `register_shared_extension` install a package's controls into the one table `create_widget_of_kind`,
  the JSON loader and the designer catalogue read. Registration after the table is built is refused
  (`SharedFactoryError::AlreadyBuilt`), and an extension that collided is reported by
  `shared_extension_failures()`.
- **`Button` and `ToolButton` have an icon colour channel.** `set_icon_tint` / the `icon_tint`
  property give the icon its own colour, independent of the label ink; image icons are treated as
  monochrome masks. Both controls share one implementation (`widget::IconTint`), which composes
  once per `(source, tint, box)`.
- **Scaled image draws are a first-class primitive.** `RenderContext::draw_image_scaled` /
  `PaintBackend::draw_image_scaled` resample a `source_width × source_height` RGBA8 buffer into any
  destination rectangle. `draw_image` requires the buffer to *be* the rectangle's size, so every
  control that fitted an icon into a slot (or a photo into a frame) painted nothing when its source
  was smaller and the top-left corner when it was larger. All 32 `draw_image` call sites were
  audited; the 16 that pass native pixels into a different rectangle now use the scaled entry
  (`Button`, `ToolButton`, `Label`, `Avatar`, `TabWidget`, `MdiArea`, `Icon`, `LottieWidget`,
  `MediaPlayer`, `MapView`×2), while the 16 that already hand over an exactly-sized buffer keep the
  zero-copy blit. The identity case delegates to `draw_image`, so an image already at its slot size
  is byte-identical to before. The bilinear resampler moved to the ungated `crate::resample` so the
  render layer can use it in profiles that compile no image decoder.
- **`RenderCommand::DrawImageScaled`** carries a scaled draw through a backend that defers
  rasterisation, so the deferred path no longer resamples the source into a temporary buffer and
  copies it into an owned command — it records the destination box and the source extent once. The
  variant is ungated (it does not depend on the `3d` profile), and both the software surface and the
  SVG exporter render it at the destination extent. Batch replay uses it too: a
  `BatchCommand::DrawImageSubrect` whose crop is not already the destination's size used to be
  translated to a plain blit, which read the destination's stride out of a crop-sized buffer (the
  top-left corner, or nothing); the crop's clipped extent is now declared as the source grid.
- **Batch images carry their grid.** `SoftwarePaintBackend::register_image(id, pixels, width,
  height)` registers the pixels a `BatchCommand::DrawImage` / `DrawImageSubrect` names, and
  `BatchImage` keeps the size beside the bytes. A replay draws a plain blit when the command's
  rectangle *is* the registered size and `RenderCommand::DrawImageScaled` when it is not, so a
  batch that shows a 2×2 thumbnail in an 8×8 cell paints the cell instead of its corner. A
  registration whose buffer is shorter than its grid is dropped with a warning rather than painted
  partially. The registration is also the **single source of truth** for the grid:
  `BatchCommand::DrawImageSubrect` still carries `source_width`/`source_height` for source
  compatibility, but they are a checked duplicate — a declaration that disagrees gets a warning and
  the registration wins, so two stories about one image cannot silently mis-stride a crop. (The image
  cache used to hold bare bytes and had no public entry point at all, so a host could record
  `DrawImage` but never hand the replay its pixels.)
- **`CommandPalette` publishes `dismissed`**, emitted after Escape clears the query, so a host can
  close the surface without inferring the intent from focus loss.
- **Pointer gestures carry their position.** `PointerEvent` is now one shared type for press,
  release and double click; `MiniCanvas` reports `(position, button)` exactly as `Canvas` does, so a
  drag can start at the press point instead of a mirrored `mouse_moved` position.
- **`theme_snapshot()` / `ThemeSnapshot`.** One lock acquisition answers every global-theme question
  a caller composes, so reading two facts in one expression no longer deadlocks on the
  non-reentrant manager guard.
- **Designer manifest protocol 5 adds `category`**, the palette grouping token from
  `WidgetKind::designer_category`. Older documents read with an empty category.

### i18n

- **`{name}` template interpolation**: `translate_with_args`, `translate_into_with_args` and the
  standalone `i18n::interpolate_into`. Names match exactly and a placeholder with no value stays
  visible in the output.
- **System language detection**: `i18n::system_language()` and `InitOptions::from_system()` follow
  the platform locale, reduced to the primary subtag a catalogue is keyed by.
- **Load-time key-set validation**: `set_required_keys` plus `audit_against_required` (and
  `KeyAudit`) compare a catalogue with the declared contract in both directions;
  `load_translations` and reloads refuse a catalogue that lacks a required key.

### Suites

- **`rust-widgets-suites` installs into the shared table.** The crate's documented installation is
  now `register_shared_extension(rust_widgets_suites::install)` at startup, so `form` / `form_set`
  are visible to `create_widget_of_kind`, the JSON loader and the designer catalogue — one table
  instead of a host-maintained parallel factory. A compile-time test pins `install` against the
  `SharedFactoryExtension` signature.

### Rendering

- **Lines and stroked paths are drawn by the GPU at any angle.** The software rasteriser stamps a
  square of `2 × half_w` pixels at every Bresenham step and blends it, so the GPU now emits one
  instanced quad per step — the same squares, in the same order, byte-for-byte. An earlier round
  only claimed axis-aligned segments (where the stamps tile into a single rectangle); a diagonal
  segment used to send the line, and any path containing it, back to the CPU. Both now reproduce
  the stamped squares directly, and a stroked path keeps the CPU's per-segment clip window and its
  "zero width draws nothing" rule.
- **Blurred shadows are drawn by the GPU, and the software path's composite had a real bug.** A
  `BoxShadow` with a radius is now painted into its own offscreen layer (the CPU's own extent:
  `body ± radius`, clamped to the frame), filtered twice by a box kernel that repeats the software
  rasteriser's clamped integer moving average, and composited back where the command sits in the
  stream — the one 2D command whose GPU form is more than one pass. The shadow passes run before the
  frame's pass, so the frame only composites finished layers. Trying to match the CPU byte for byte
  exposed a defect on the CPU side: the feathered ramp was applied as both the source alpha and a
  coverage mask, squaring it and fading every blurred shadow twice. It is now composited once, which
  also makes software-rendered shadows slightly (and correctly) wider-edged.
- **Filled paths are drawn by the GPU.** `DrawPath { filled: true }` (even-odd) and
  `FillPathNonZero` (non-zero winding) are rendered in three passes over a triangle fan: the fan
  counts into a `Stencil8` attachment with the rule the command names, a cover quad paints where
  the count says "inside", and a third pass resets the count so the next path starts from zero.
  This is the one family whose edge cannot match the software rasteriser's scanline rule, so the
  tests assert geometry: the interior is filled, the outside is not, and a pentagram's centre is a
  hole under even-odd while non-zero fills it. Every 2D pass now carries the stencil attachment,
  which is a small per-frame cost even when no path is drawn.
- **The radial gradient is drawn by the GPU.** Its colour depends on the distance to a centre, so
  there is no per-row ramp to upload: the stop table travels as a texture and the fragment shader
  computes `sqrt(dx² + dy²) · (1 / radius)` in `f32` and picks the nearest stop, which is the
  software rasteriser's own expression. Measured byte-identical across stop counts and rectangle
  shapes, so the test asserts equality rather than a tolerance.
- **Axis-aligned gradients are drawn by the GPU.** `DrawGradient` (vertical) and
  `FillLinearGradient` (horizontal) are reduced to one colour per row (or column) by the software
  rasteriser's own stop rule and drawn as a one-pixel-wide image, so the frame is byte-identical
  while the per-pixel stop lookups disappear from the CPU.
- **Circle strokes, arcs and rounded-rectangle outlines are drawn by the GPU too.** One `shape`
  pipeline renders all three from a per-draw signed-distance field, selected by a mode uniform:
  a ring band for `DrawCircle`, a pie wedge or a two-pixel band for `DrawArc` (limited to the
  command's angular window), and the inset band for `StrokeRoundedRect`. Edges are feathered over
  one pixel, which is the GPU's convention here rather than the software rasteriser's hard edge;
  the tests assert the shape (band, hole, angular window, interior) and the background surviving
  around it.
- **Fixed: a drawn circle no longer erases its bounding box.** The SDF circle pipeline returns
  transparent coverage across most of its quad; with `REPLACE` blending that transparent black
  overwrote whatever the frame had already painted there, leaving a rectangular hole around every
  disc. It now composites source-over, like the image and text pipelines.
- **The `gpu-wgpu` backend draws text on the GPU too.** A text box's glyph coverage is painted by
  the same font-stack loop the software rasteriser blends, uploaded as a one-byte-per-pixel
  texture, and multiplied by the text colour in the fragment stage — so glyph shapes are identical
  and only the per-pixel colour work and the composite move to the GPU. Opaque text is
  byte-identical to the software frame; translucent text can differ by one level per channel,
  because fixed-function blending cannot reproduce the crate's un-premultiplied composite bit for
  bit (documented on the module, and asserted as "at most one level" in the test).
- **The `gpu-wgpu` backend draws more of the 2D command set on the GPU.** `WgpuDrawCommand::DrawImage`
  used to be rasterised on the CPU and then round-tripped through a texture; it is now one quad in
  the same single render pass as clears, rectangles and circles. **Filled rectangles, stroked
  rectangles and filled rounded rectangles** join it, and **`PushClip`/`PopClip` are now part of the
  dispatched stream**: a rectangle clip narrows the geometry it covers and becomes a scissor for
  circles and images. The image fragment fetches one texel per destination pixel at the integer
  source coordinate the software rasteriser computes, and the rounded-rectangle row spans come from
  the same function the CPU fill uses, so all of these are **byte-identical** to the software frame
  (pinned by tests that compare the two paths). A malformed image payload is now rejected **before**
  the dispatcher decides which path draws the stream, with the CPU rasteriser's own wording — so the
  error a caller sees is one error, not "depends on which backend you got".
- **GPU blend modes are an opt-in switch.** `WgpuRenderer::set_blend_modes_on_gpu(true)` (with
  `blend_modes_on_gpu()` to read it back) lets a stream that leaves `Normal` be drawn on the GPU
  instead of falling back. Off by default, because the path costs a copy of each blended command's
  frame rectangle: WebGPU cannot read the destination from a fragment shader, so the command is
  rendered into an offscreen layer and composited against a snapshot of the frame taken just before
  it, one composite per command — the formula is the software rasteriser's own, applied once. On an
  opaque frame the result is byte-identical; on a translucent backdrop the stored premultiplied
  values make it agree to within one level.
  The classes that can be blended this way are the rectangle family (`FillRect`, `StrokeRect`,
  `FillRoundedRect`, an unblurred `BoxShadow`, `DrawLine`, a stroked `DrawPath`) — whose layer is
  written straight by the `REPLACE` pipeline — plus `DrawImage` and the three gradient commands,
  whose source-over layer is premultiplied and is divided back out before the mode is applied. An
  image or gradient whose own pixels are opaque is byte-identical; a translucent one may differ by
  one level. `DrawText` is blended too: the glyph coverage is written straight into the layer, so the
  mode is applied to the colour and the result composited by that coverage — the order the CPU's
  own text path uses — and the two agree to within the one level the layer's 8-bit coverage costs.
  Circles, arcs, rounded outlines, filled paths and blurred shadows still fall back as a whole,
  because their coverage comes from an anti-aliased shader, a stencil or a shadow layer rather than
  from a coverage mask. The CPU raster path therefore
  remains, as that fallback and as the byte reference the GPU tests compare against.
- **A command stream can be handed to the host as a texture, with no readback.**
  `WgpuRenderer::with_draw_commands_texture` draws exactly what the frame-returning entry points draw
  and passes the target's view to a closure instead of copying the frame back and waiting for it. A
  stream the dispatcher refuses is rasterised on the CPU and uploaded into the same texture, so the
  caller sees one picture either way. It is the entry point for a host that consumes the frame on
  the GPU. The measurement behind it lives in `benches/wgpu_bench.rs`, which also documents why
  "draw it on the GPU" is not automatically faster for pixel-returning calls: at 720p a `clear` costs
  the CPU rasteriser 0.29 ms and the GPU path 1.07 ms, and the difference is almost entirely the
  round trip. The same harness shows where the GPU does win — an axis-aligned gradient (3.5×) and a
  full-frame `Multiply` (11.2×).
  Measured on a 1280×720 frame: a `clear` costs 25 µs to encode and submit and 266 µs including
  completion, against 830 µs through the readback path; summed over the harness's eleven workloads,
  texture delivery is 4.5× the dispatcher's chosen path and 12× the CPU rasteriser. A text-heavy
  frame is the exception where completion makes the two paths equal, because the per-box coverage
  uploads, not the readback, dominate it.
- **The borrowed entry point reads the frame back once.** `render_draw_commands_cached_rgba8` used to
  read the GPU frame into a fresh `Vec` and then copy it into the renderer's reusable buffer; the
  readback now writes into that buffer directly. Measured at 720p, the borrowed call had been 10–30 %
  slower than the owned one and is now level with it.
- **The borrowed frame entry point draws what the owned one draws.** `render_draw_commands_cached_rgba8`
  used to rasterise on the CPU no matter what the dispatcher would have done, so one command stream
  could produce two different pictures — the GPU one from `render_draw_commands_rgba8` and the
  software one from the borrowed call. It now makes the same dispatch decision, encodes on the GPU
  when the stream is claimed and copies the readback into the reusable buffer, and rasterises on the
  CPU when it is refused. The buffer, the borrow and the error contract are unchanged. One pre-existing difference is now documented rather than silent: the GPU circle
  pipeline anti-aliases its rim while the CPU rasteriser fills a hard-edged disc.

### Tooling

- **`tools/view_platform_gate_probe.rs` is back to its documented committed form.** It had been
  committed as the gate's *generated* copy, whose unconditional `use` broke
  `cargo check --all-targets` on `mini`/`embedded`; the import and the assertion are now gated on
  the same fact `cfg(declarative_view)` derives from, so the probe compiles trivially on every
  profile and `check_view_platform_gate.sh` still forces its own copy.

## 3.1.1 (2026-10-30) — code editor host seams and true multi-view

**Patch**: additive only — no existing public item changed or was removed. Closes the four gaps a host
reported against 3.1.0 (`docs/issues/feedback-20261029.md` §6/§7) and finishes the multi-view work so
one document can be shown twice without the host owning a second copy of the text or of the undo
stack. Evidence: `docs/log/archive/log-20261029-9.md` (seams) and `docs/log/archive/log-20261029-10.md` (multi-view).

### Host seams on `CodeEditor`

- **One document, several views.** `CodeEditorDocument` is a clonable handle to a document *set*;
  `CodeEditor::with_document(geometry, handle)` builds another view of it, and `document()` /
  `into_document()` hand a handle out of a live editor. Views share the buffer list, every buffer's
  text, the revision counter and each buffer's undo history. Each view keeps its own active buffer,
  caret, selection, extra cursors, scroll position and fold regions, so two views can sit on two
  tabs of one document at two places. `sync_with_document()` re-homes a view after another view
  opens or closes a buffer. `active_buffer_id()`, `buffer_ids()`, `activate_buffer_id(id)` and
  `close_buffer_id(id)` expose the stable buffer identity a host should store instead of a tab
  position.
- **Byte offsets ⇄ positions.** `CodeEditor::offset_of(TextPosition)` and
  `CodeEditor::position_of(byte_offset)` are the public inverse pair; both clamp, and the line lookup
  uses the document's prefix index (`O(log lines)`). A host mapping a diagnostic byte range onto the
  caret no longer needs its own column arithmetic.
- **Minimap summaries.** `MinimapBucket` and `MiniTone` are public, and a bucket carries
  `start_line` and `non_blank_lines` beside `indent`/`length`/`tone`/`blank`. `minimap_summary(rows)`
  builds on demand and returns the same summary the control paints from; `minimap_summary_cached()`
  never triggers a document pass.
- **Single-point visual rows.** `CodeEditor::visual_row_of` is public and returns `Option<usize>`,
  with `visual_line_at(byte_offset)` for the offset form. The lookup reads the row-prefix table and
  measures one line, so its cost does not grow with the document — unlike `visual_lines()`, which
  materialises every row (55.9 ms on the host's 1,000,000-line file, debug).

### Multi-view is real, not just shared text

- **Each buffer is its own document model**, and `CodeEditorDocument` owns the buffer slots (title,
  language, text model, history). `CodeEditor` points at the active slot, so switching tabs is a
  pointer swap: two views can show two different tabs of one document at the same time.
- **Fold regions are view state.** They moved off the model onto the view and ride along in the
  per-buffer `BufferViewState` next to caret and scroll, so one view collapsing a block leaves the
  other expanded.
- **Undo history is document-level.** Each buffer's `UndoStack` lives in the document and is shared by
  every view of it, so an edit made in one view is undone from the other. Tab switches never record
  history.
- **Buffers close safely.** Closing a buffer in one view lets the other re-home with
  `sync_with_document()` (also called from `draw` and `handle_event`). Each buffer carries a stable
  id and the per-buffer snapshot (caret, scroll, folds) is keyed by it, so closing an earlier tab
  only moves the position: another view keeps its buffer, its caret and its folds, and only a closed
  *active* buffer re-homes — to the tab that took its place. Re-opening a buffer starts from a fresh
  snapshot.

## 3.1.0 (2026-10-29) — optional widget suites, the form group, and a form-completeness round

**Minor**: no public signature changed. One new package and one new factory capability, plus the
fixes from the form-suite audit (`docs/issues/issue-20261029.md` chapter 4, items FM-01..FM-19).
Per-item evidence is in `docs/log/archive/log-20261029-3.md` (audit) and `log-20261029-4/5/6.md`
(implementation).

### New package: `rust-widgets-suites`

- **The form group.** `Form` (`form`, aliases `form_panel`, `form_layout`) lays out labelled fields
  in rows/columns, aggregates validity, and submits/resets. `FormSet` (`form_set`, aliases
  `formset`, `wizard_form`, `form_pages`) pages several forms with one active page, completed
  flags, `goto_page`/`move_page`, aggregate validity and an aggregate `dirty`.
- **Complete surface per control.** Property schemas with declared defaults, the Rust method API,
  typed events with `event_signal_dyn` arms, payload-free commands, every layout rectangle
  (`field_layouts`, `header_rect`, `content_rect`, …), and `WidgetCapability` rows installed by
  `install` / `install_form_group`.
- **Values stay in the child controls.** `value_of`/`set_value_of` read and write the child's own
  `text`/`value`/`current_text` property; the form keeps no second copy. The write probe mirrors
  the read probe (`text` → `current_text` → `value` as Int/UInt/Float).
- **Layout.** `show_labels = false` reclaims the label column/row; the boxes are cached on a layout
  revision and shared by draw, hit-testing and child placement, so a frame computes them once and
  clones nothing.
- **Validity.** Required rules plus per-field host rules (`set_field_validator`), `validate_field`,
  `focus_first_invalid`, and a themed error colour (`semantic_color(Error)` with a literal
  fallback). A forwarded event re-reads the fields and publishes `field_changed` plus the
  `dirty`/`valid` edges; `enabled = false` on the container disables the fields it hosts.
- **Accessibility.** `accessible_name` reports a form's title or a set's active page title; a set
  with no pages stays out of the tab order; an invalid page is marked in the set's header.

### Parent-crate additions

- **`WidgetKind::Form` / `FormSet`** are registered by the optional package (`kind-role: external`),
  with `css_name` arms, `FormSet` in the keyboard-focus list, routing arms, accessibility roles
  (`Form → Group`, `FormSet → TabGroup`/`Tab`), and the reachability example and documentation
  counts bumped to 230 kinds.
- **`WidgetFactory::register_property_defaults`** lets an external package declare its kinds'
  schema defaults. `default_property_value` now answers, in order, registered defaults → the named
  table → the per-kind table, so the factory, a designer and the docs read one declaration.
- **CI** runs the optional package's tests and clippy
  (`--manifest-path crates/rust-widgets-suites/Cargo.toml`).

### Audit fixes (FM-01..FM-19)

- Accessibility role arms for the two kinds; semantic error border/text; hover/pressed/disabled
  button states; invalid pages marked in the form-set header.
- `overflows()` so a host can choose between `size_hint` and a `ScrollArea`; `move_page`,
  `goto_page`, `validate_field`, `focus_first_invalid` and per-field validators.
- `key_codes` constants instead of raw key numbers; the `Form`/`FormSet` Enter and arrow paths use
  them.
- The package's test suite grew from 19 to 38 cases
  (`cargo test --manifest-path crates/rust-widgets-suites/Cargo.toml`).

### Upstream feedback (2026-10-29)

`docs/issues/feedback-20261029.md` reported three gaps against 3.0.0; each is closed here or in the
entry it concerns.

- **Windows sized-profile builds are gated.** `embedded` (and `mini`, the same prelude class) now
  have `check_profile_target_matrix.sh --cross` cells on `x86_64-pc-windows-msvc`. The reported
  failure was a `&'static str::to_owned()` in `platform/external.rs`, which compiled everywhere but a
  Windows target because the sized profiles use the **core** prelude. The line already uses
  `alloc::string::String::from(...)`; the missing piece was a gate, which is what this adds.
- **`designer_generate` solves against the project's own window size.** The document's
  `window.width`/`window.height` are the default; `--width`/`--height` override one axis, and
  1280×800 is only the fallback for a document that states no size. `--check` with no flags now
  reproduces the committed example (640×480) instead of reporting a false failure, and
  `tools/check_generated_sources.sh` regenerates with no size flags so that path stays covered.
- **The 3.0.0 entry now records the `Layout` change** (see that section’s *API changes*): `arrange`,
  `arrange_with_context` and `update_with_context` became required, with the `impl_layout_forward!`
  migration written out. The old “no other public signature changed” sentence was wrong and is fixed.

## 3.0.0 (2026-10-28) — deep-scan round: whole-app input safety, steady-state allocation closure, touch/focus completeness

Full re-scan of the crate (`docs/issues/issue-20261028-1.md`, 41 items), implemented item by item.
**Major** because one public signature changed: `ShortcutManager::set_focus_chain_lookup` now takes
`Fn(&mut Vec<ObjectId>)` so the host fills a reused buffer instead of returning a fresh `Vec` for
every key press (see *API changes*). Everything else keeps its signatures and its rendered output;
the performance work replaces per-frame allocations with caches, scratch buffers and revision keys.
Per-item evidence (file:line and the command that proved it) is in `docs/log/archive/log-20261028-3.md`.

### Correctness (hidden global defects)

- **A destroyed control can no longer leave its modality behind.** `unregister` now pops the widget
  from the modal stack (both id spaces) beside the existing popup-grab cleanup. A dead modal id used
  to sit on no live ancestor chain, so `modal_blocks` answered `true` for every id and the whole
  application stopped accepting input after a window or dialog was destroyed without `Dialog::close`.
- **The layer-cache eviction ring is bounded again.** Invalidation and replacement now drop the
  matching ring entries (`retain_resident_layer_order`), restoring “ring length ≤ resident layers”.
  Previously a control that repainted every frame neither filled the map nor triggered eviction, so
  the ring grew by one entry per frame for the life of the session.
- **The macOS window resize delegate no longer leaks per window.** `NSWindow.delegate` is a weak
  property; the delegate created with `new` had no owner. It is now retained as an associated
  object of its window (then the `+1` is balanced), so it is released with the window it describes.
- **Accessibility tables are torn down with their widget.** The objc2 backend drops its
  `NSView` pointer registration in `destroy_widget` (a late notification used to dereference a
  deallocated view), and the Harmony bridge drops the accessible name, which ids never reuse.
- **`CALLBACK_GENERATIONS` stops growing on every destroy.** The bump is now conditional on “this id
  actually held a callback” (or has one on a dispatch guard's stack), which keeps the D08-A-02 guard
  protocol while bounding the table to ids that were ever wired.
- **Android `display_info` reports logical pixels.** The physical `widthPixels`/`heightPixels` are
  divided by `densityDpi/160` like the same file's inset and pointer paths, so a 3× device no longer
  answers bounds three times too large while also reporting `scale = 3`.
- **`set_enabled` is one contract again.** The trait default now re-resolves the theme, requests a
  repaint and announces the state change to the accessibility pump; Button, CheckBox, ToggleButton
  and RadioButton converge on it (RadioButton previously did neither).

### Steady-state cost (per frame / per key / per command)

- **Runtime:** the dirty-frame path swaps its region tracker out for an idle one instead of
  building a tracker and copying every region (`DirtyTrackerScratch`); `word_ranges` is a cursor
  iterator, removing the temporary `Vec` from every wrapped label's frame.
- **Render:** the dash kernel gained `dash_line_segments_into`/`for_each_dash_segment` (one
  thread-local buffer, no `runs` vector) and all three call sites use it; `for_each_cluster` reuses
  a thread-local `String`; the rounded-clip outline is written into a reusable buffer.
- **Platform:** redox presents through `render_frame_tree_cached_shared` and skips the BGRA
  conversion and `sync()` when the cache hands back the frame already on screen; Windows converts
  only the damaged region to BGRA (the DIB describes the region, not the window); the Wayland portal
  keeps one session connection instead of building one per cache TTL.
- **Shortcuts:** `lookup` compares `ObjectId`s for control scopes (no `format!("control:{id}")` per
  focused control), reuses a thread-local focus-chain buffer, and skips the focus chain entirely when
  the chord bucket has no control-scoped binding.
- **Layout:** grid `place` takes its `emitted` buffer from a scratch stack instead of allocating it
  per pass.
- **Widgets:** the per-frame string/allocation iceberg is closed across summary rows, status bars,
  media scrubbers/transport bars, value spin boxes, calendar marks, Cupertino material/date pickers,
  camera previews, Lottie image providers (negative results are cached), chart reference lines and
  tooltips, Gantt flags and critical-path borrows, DataGrid merged-cell lookup (per-row index
  instead of a scan per visible cell), column chooser row snapshots, tool-bar hosted-widget bands,
  find bars, carousel indicators, progress dialogs, wizards, input dialogs, steppers, maps, kanban
  headers, aspect-ratio labels and AnimatedImage scaling (`nearest_scale_into` reuses the buffer).
- **Theme reads:** `active_profile()` is now a thread-local cache keyed by the theme revision, so
  draw/measure paths stop taking the global theme mutex once per control per frame.
- **Buttons:** the shortcut hint (formatted text + font) is cached under the same key discipline as
  the intrinsic-size hint instead of being rebuilt every frame.

### Consistency and capability completeness

- **Touch:** 27 interactive controls gained `TouchBegin`/`Tap`/cancel arms (text fields and editors,
  search fields, OTP/masked/mention/auto-complete/in-place/shortcut editors, toggle button, rating,
  tag, scrollbar, range slider, number picker, dropdown, cascader, multi-select/editable/font combo
  boxes, command link, suggestion and recent-value popups, validation bubble). Each arm routes into
  the same state transition the mouse arm uses; nothing is duplicated. `ime_preedit` and
  `progress_circle` are documented exceptions — they have no pointer state machine at all.
- **Focus:** the input-family controls that could be Tab-focused but painted no ring now draw
  `FocusRing::for_control` under `base.draws_focus_ring()` (so pointer focus still paints nothing).
- **Cursor:** the default `cursor_icon` table covers the newer controls — text-entry kinds are an
  I-beam, selectors/triggers are the pointer — so a text area no longer shows the default arrow.
- **Hover:** one weight. `HOVER_FILL_BLEND = 0.08` / `PRESSED_FILL_BLEND = 0.12` in
  `style::theme_state` are the single source; the preset theme, button/toggle-button transition
  paths, switch thumb, frame and label tints all read them (0.22 and 0.10 are gone).
- **Popups:** `Dropdown::set_highlighted` requests the repaint the keyboard path already did, and
  cascader / multi-select / suggestion / recent-value popups highlight the row under the pointer
  through the same setter the keyboard uses.

### API changes

- `ShortcutManager::set_focus_chain_lookup` takes `Box<dyn Fn(&mut Vec<ObjectId>) + Send + Sync>`.
  The closure `clear()`s the buffer and pushes the chain; the manager owns the buffer and reuses it
  across key presses. `clear_focus_chain_lookup`, `register_for_control` and the lookup semantics are
  unchanged.
- **`Layout`'s three context-carrying entries lost their default bodies.** `arrange`,
  `arrange_with_context` and `update_with_context` are now **required** methods, alongside the
  already-required `update`. A downstream `impl Layout` that compiled against 2.x must add them
  (`E0046: not all trait items implemented` otherwise).

  The reason is G-403: a wrapper that inherited a default silently fell back to `update` and dropped
  the `ChildInfo` hint channel (a width/height hint the layout must honour) or the device context (a
  DPI scale it must apply). A default made that loss invisible; removing it makes the miss a compile
  error, which is the only point where the information is still available to fix it.

  A wrapper that forwards to an inner layout migrates with the exported macro, which generates all
  four entries:

  ```rust
  impl Layout for Wrapper {
      // `update`, `update_with_context`, `arrange`, `arrange_with_context` forwarded.
      impl_layout_forward!(inner);
  }
  ```

  A wrapper that transforms the rectangle first uses the two-argument form
  (`impl_layout_forward!(inner, adjust_rect)`). A layout that cannot use the hint or the context
  states that itself rather than inheriting a default — for example, an `Area`-based workbench
  layout forwards `arrange`/`arrange_with_context` to its `update` and documents why the hint is
  not consumed; the signature is the place that decision has to be written down.
- No other public signature, property name, event name or rendered byte changed.

### Verification

- `cargo test --lib`: 10222 passed, 0 failed. Full `cargo test --no-default-features --features desktop`:
  every suite passes (the 21 ignored tests are the repository's existing `--ignored` set).
- `cargo clippy --all-targets --no-default-features --features desktop -- -D warnings`: clean.
- Cross-target type checks: desktop + `touch` + `3d`, `macos,cocoa-legacy`, `mini`/`embedded`/`tablet`,
  Android (`x86_64-linux-android`), HarmonyOS (`aarch64-unknown-linux-ohos`, `xcomponent`), Linux
  Wayland portal, **Windows msvc (`cargo xwin`) and gnu with the full `desktop` profile**, and both
  Redox targets via `tools/check_redox_cross.sh` (`-Z build-std`).

## 2.9.4 (2026-10-28) — build-matrix and lint-closure round

Second round over `docs/issues/issue-20261026.md`. 2.9.3 fixed hot paths; this round made the
matrix that proves them: every device profile now compiles *and* runs its tests, the second macOS
backend builds, and `clippy` is clean under `--all-targets -- -D warnings`. Per-item evidence is
in `docs/log/archive/log-20261027-1.md` (§15–§18).

### Build matrix

- `tools/check_profile_builds.sh` builds and tests `desktop`, `tablet`, `mobile`, `embedded` and
  `mini`, plus `--features macos` on Darwin, and fails on the first profile that does not.
- `mini` compiles again: `MaskEngine` is its own un-gated module
  (`widget/input_widgets/mask_engine.rs`), `input_companions` is split into a portable half and a
  `rich_edit`-only half that is gated where it is used, and the `label` mnemonic no longer reaches
  for `widget::runtime`.
- `mini`'s test target compiles as well (18 errors: bare `Vec`/`Box` in test modules, and the
  tests that mount controls into a registry are now gated to the profiles that have one).
- `tablet` no longer gates `AxisConfig`/`AxisScale` on the `chart` feature that its own struct
  fields always need; `mobile` and `embedded` stop assuming a native shell for the cross-thread
  stop seam.

### Packaging

- The `fonts-*` payloads moved into a sibling package, `crates/rust-widgets-font`
  (`rust-widgets-font`), and this manifest's `include` list now excludes `crates/**/*`. The
  library package drops from 10,918,287 bytes to ~8.8 MB: 2.9.3 shipped 10,357,752 bytes — 127 KB
  under crates.io's 10 MiB ceiling — and this round's code and tests pushed 2.9.4 over it, which
  crates.io answered with HTTP 413.
- Excluding the payloads *in place* does not work, and that is why they moved: they are
  `include_bytes!`d by the default profile, so a tarball without them fails `cargo package`'s
  verification build with `couldn't read …ttf`. Nothing about the data changed — same bytes, same
  subsets, same upstream revisions, same `NOTICE` record — and each `fonts-*` feature now maps
  onto one `rust-widgets-font` feature, so a build that asks for one face still gets one face.

### Platform

- New `src/platform/screen_sample.rs`. A screen sample used to come back as *transparent black*
  when the compositor returned a premultiplied-zero pixel, which an eyedropper then treated as a
  real colour; `presentable()` maps `alpha == 0` to `None`, and both macOS backends call it.
- The `macos` (objc2) backend is fixed and now provides SP-119 `sample_screen_pixel` and
  `pointer_position`: `NSAppearanceName*` reads are wrapped in `unsafe`, and the run-loop test
  takes the serial test seam it was silently stealing from a sibling test.

### Widgets

- `ScrollArea::ensure_widget_visible` resolves the "content is the root node" case before the
  registry lookup: a root-node rectangle needs no registry, so the path no longer fails in
  profiles that have none.

### Lints

- `cargo clippy --lib` and `cargo clippy --all-targets` are clean (53 → 0 for `--lib`). Complex
  types were **named** (`ChildPlacements`, `MapMetricsCache`, `ApplicationListeners`, …) rather
  than silenced with `#[allow]`; the few `too_many_arguments` allows that remain carry a comment
  explaining why the parameter list is the API.

## 2.9.3 (2026-10-27) — hot-path allocation and cache-lookup round

First implementation round over `docs/issues/issue-20261026.md`, in the report's own order
(chapter 1 → 2 → 3). Full per-item evidence, boundaries and the remaining worklist are in
`docs/log/archive/log-20261026-2.md`.

### Render and text

- Cached shaped cluster advances are shared as `Rc<[f32]>`; a cache hit no longer deep-copies the
  advance vector (G-002).
- Text measurement/shaping fingerprints use FNV-1a instead of two default SipHash passes
  (G-003).
- The glyph rasteriser's winding scratch comes from a bounded thread-local pool instead of a fresh
  multi-megabyte `i32` block per uncached glyph (G-004).
- `TextCluster::text` is `Arc<str>`, so a bidirectional reorder shares each cluster's text instead
  of copying it (G-006).
- Anti-aliased line, filled circle, stroked ring and affine image-quad draws intersect their
  bounding box with the clip before sampling, and the quad path advances `u`/`v` per row instead of
  dividing per pixel (G-007, G-012).
- Batch text uses an interned font family, removing one family allocation per replayed label
  (G-005).
- `embedded_engine_shared` has one body instead of two identical cfg-gated copies (G-021).

### GPU

- One backend→tier decision table (`GpuBackendTier::from_backend_name`) now feeds both the ladder
  and `AdapterInfo`, so the two cannot disagree (G-229).
- `GpuRenderer::vendor_info` reports the selected adapter's real name, and `memory_usage` returns
  `None` when the backend cannot query it instead of a constant/`0` (G-232).
- The WGPU CPU image scaler fills a column map once per draw rather than dividing per pixel
  (G-224).

### Widget runtime and layout

- `dirty_rects_into` reuses a thread-local tracker; `lent_present` short-circuits on an empty loan
  table; the point-hit window buckets are pooled (G-312, G-317, G-318).
- `composite_surface` intersects the surface rectangle with the window before compositing
  (G-315).
- The window title is drawn from a borrow instead of a per-frame `String` clone (G-320).
- `add_child_linked` now requests a layout, matching `add_child` (G-322); a truncated base-widget
  doc sentence is repaired (G-323).
- The flex cache key includes basis, order and baseline (LAY-001); dirty declarative layouts use an
  ordered set instead of a linear `Vec` (LAY-006).

### JSON, style and demos

- `JsonProject` keeps a path→node index built at parse time (G-501).
- Parsed stylesheets are memoised by source text, so applying one inline sheet to many controls
  parses it once (G-403).
- `demo/code_editor`'s `main` is a pure entry stub; exit-code mapping moved into `app::run`
  (DEMO-001).

### Breaking change

- `GpuRenderer::memory_usage` returns `Option<u64>` and `GpuRenderer::vendor_info` returns
  `Option<&str>`. Both had no in-repository callers; the old shapes reported fabricated values.
  Recorded under principle #21 (a stable identity replaces a fake value; callers audited).

## 2.9.2 (2026-10-26) — full-scan hardening: render/text caches, platform facts, widget contracts

Full-scan round over `docs/issues/issue-20261025.md`. The work is grouped the way the scan is: render pipeline, platform facts, widget contracts, companions, docs.

### Render pipeline and text

- Conic gradients record `stops` as a shared `Arc<[(f32, Color)]>`, and one content-addressed 256-entry ramp cache now serves both the command path and `fill_rect_gradient`; the duplicate `conic_stop_color` sampler is gone.
- `DrawPath`/`ClipPath` hold `Arc<[Point]>`, so bucket recording and per-region replay no longer deep-copy point vectors.
- Region bucketing reuses pooled command groups and emits through `dispatch_owned`; the damage merge is a single forward absorption pass.
- Layer cache hit/overflow paths no longer memmove the table (swap-to-newest on hit, ring overwrite on overflow); layer capture, isolated-layer clear and box blur use reusable surface scratch buffers.
- Batched `DrawImageSubrect` replay caches cropped subrects by source identity, and every bounded cache in the pipeline (`SHAPED_RUNS`, `CLUSTER_ADVANCES`, `BIDI_LEVELS`, `BAKED_IMAGES`, cropped images) now evicts FIFO instead of clearing.
- Rounded-rect fills split each row into corner bands and a solid middle band; axis-aligned wide lines fill by row/column; circle coverage tests squared distance before taking a square root; the mode blend computes the separable channels once.
- Shaping keys hold `Arc<str>` and hand back `Rc<ShapedGlyphRun>`; shaped bidi levels are cached with the run; the glyph atlas is now on the `draw_text` path for square and non-square cells (equal-bytes contract covered by tests).
- `glyph_rects` is a lazy iterator, text outline/colour scratch buffers are reused, and per-line `max_cell` is maintained incrementally.

### GPU, performance, memory

- Adapter selection has one ladder: the pin is honoured through `enumerate_adapters`, an unavailable pin reports the pin value instead of silently substituting, and the landed tier is published (`backend_tier`/`is_degraded_backend`).
- `GpuManager` keeps one state lock per frame; frame statistics are maintained incrementally; the texture atlas and upload batcher use ordered indexes instead of repeated linear scans.
- The wgpu backend's readback is bounded by a timeout instead of blocking forever, 2D rectangle runs draw as instances, backdrop blur avoids the double upload/readback, and blur/circle/gradient rasterisation uses sliding windows and row arithmetic.
- Memory pools reset on release only (with a debug witness), the stack allocator initialises lazily, and `render_dirty_regions_into` gives the frame path a reusable region buffer.

### Runtime, layout, style, theme, view

- `dirty_rects_into`, a hash-indexed damage queue, cached top-level-window resolution, pooled subtree snapshots, pooled overlay buffers and event-gated IME synchronisation remove the per-frame runtime costs; dead child ids are reclaimed on unmount.
- Grid keeps a cell-position index and a cached track allocation with independent row/column spacing; flex/border/wrap solve from borrowed slices; constraint ranking is Kahn; form rows support a natural-height policy.
- CSS declarations and rules are indexed and evicted one entry at a time; `border-radius` accepts the 1–4 value shorthand into `CornerRadii`; the known-property table and the apply arms are now one list, and the trace orders rules exactly as `apply_to` does.
- Theme gains `PaddingToken` and `IconTokens`/`IconSlot`, semantic-border resolution is cached per kind/state with revision validation, and cache eviction is least-recently-used.
- The view engine returns `Reused` before cloning, carries the new path on `Insert`/`Replace` patches, maintains both identity maps in one walk, and keyed containers hand back retained children while their revision is unchanged.

### Widgets

- Input family: in-place splices replace whole-string clones; hit tests and caret placement share one measurement ruler; type-ahead has one case-folding helper and one timeout; `combo_box` gained a real editor and visible completions; `masked_edit`, `text_edit`, `text_area`, `rich_edit` and `tag_input` gained caret blinking, undo merging, scrollbars and read-only guards; `range_slider`, `number_picker`, `otp_input`, `multi_select_combo_box` publish their missing properties; `tag_input` wraps its chips and shows suggestions.
- Display family: per-frame fonts, labels and tick tables are cached; `image_view` gained rotation, flip, zoom and pan; `rating` half steps and hover previews; `clock` distinguishes local and UTC; `color_history` uses one grid derivation.
- Containers: scroll area/tab widget/splitter/mdi area/toolbox/dock widget cache their geometry and chrome; carousel pages are clickable and orientable; group box collapses; dock widgets transfer across areas; safe areas forward child events.
- Data views and charts: DataGrid caches column prefixes and projections; virtual tables reuse per-row windows; multi-select, type-ahead, scroll-to APIs, per-column widths, sort indicators and disclosure glyphs were added; charts gained hover tooltips, legends, titles and crosshairs.
- Menus and dialogs: metrics and row geometry are cached; submenus open on hover and clip; file dialogs type, sort with direction, show column headers and scroll; message boxes wrap; input dialogs support password and multiline modes; progress dialogs support busy mode and keep text in step with the fill.
- Special, editor and finance: markdown/kanban/diff/terminal operate on cached line indexes and precomputed rows; canvas stores logical coordinates with layer caching; map tiles render; signature strokes cache their smoothing; code editor edits in place with a word index and diagnostics navigation; finance ladders, depth charts and indicators update incrementally.
- Companions: one `SuggestionPopup` (the two implementations were merged), plus `MenuPanel`, `SpeedDial`, `SwipeActions`, `DrawerSectionHeader`, `ValidationBubble`, `RecentValuesPopup`, `Chip`, `StepButtons`, `Scrollbar`, `FormatToolbar`, `StickyHeader`, `TagGroup`, `MenuPanel`, `LayerPanel`, `PlaylistPanel`, `ChartCrosshair`, `GridFindBar`, `ColumnChooser`, `ThumbnailCache`, `ModalHost`, `MediaTransportBar`, `MediaScrubber`, `WebFindBar`, `SubtitleBar`, `ValueSpinBox`, `PopupItemList` and the Cupertino navigation stack.

### Contracts, platform and docs

- The JSON marker route can be released as a group, focus markers reach the widget's own focus signals, `on_double_click` resolves through the published `double_clicked`, and gesture event names are documented as unpublished rather than invented.
- `is_wired`/`unwired_events` answer the wiring question at runtime; shortcuts have scope stacks, actions have a command stack, and `app::assemble_event_loop` wires the loop, shortcuts and actions in one call.
- Platform: canvas handle lookup is indexed, environment facts are cached behind one shared TTL helper with notification invalidation, the environment revision covers accent and reduce-transparency, derived revisions come from one helper, `fc-list` is cached, GTK reports clipboard generations, the five widget setters return `bool`, GUI mode is decided from the backend type, and the obsolete `clipboard_stubs` alias is gone.
- Version 2.9.2; the cookbook's API reference and a new **Widgets in Detail** chapter document the widget families, their properties, events, methods and companion pairings.

### Follow-up fixes (same release)

- **Rounded surfaces are rounded all the way round.** Every control that filled itself with the style's corner radius but stroked a square outline now strokes the same rounded outline through one helper (`widget::draw::stroke_surface_border`): fields (`line_edit`, `text_edit`, `text_area`, `rich_edit`, `list_box`, `combo_box`, `number_picker`, `spin_box`) and the surface borders of the view, display, special, media and misc families. The five setters' `Frame` outline follows its fill's radius too. Before this, the four corners showed the backdrop between the rounded fill and the square rule.
- **The SVG exporter escapes gradients correctly.** `LinearGradient`/`RadialGradient`/`stop` were emitted from raw strings containing `\"`, which produced invalid XML; the colour picker snapshots were unparseable. Every one of the 544 committed snapshots now parses as XML (checked in CI-shaped form).
- **All 544 snapshots are XML-valid and the gallery has companion pairings.** 21 primary+companion scenes (42 files) render the two controls together, with `control.md` and `snapshots/svg/README.md` listing them; `SpeedDial` captions moved to the side with room and the sample scenes were sized so every action and label is inside the canvas.
- **Capability events are connectable.** Published events that had no `event_signal_dyn` arm (`action_triggered`, `title_bar_action`, `leading_pressed`, `hover_preview_changed`, `selection_set_changed`, `download_progress_changed`, …) now resolve, so `connect_event` can deliver them; `tools/event_published_census.txt` and the generated payload table were rebuilt from the real signal types.
- **Rustdoc is warning-free.** The intra-doc link debt (449 warnings: private-item links, unresolved targets, redundant explicit targets, `fn`/`mod` ambiguity) was cleared; `missing_docs` remains denied, so public API coverage is still enforced.
- **The remaining rounded surfaces were found by scanning the committed snapshots, not by eye.** A geometry check over all 544 files looks for a rounded face whose outline is square at the same rectangle; it found 12 more controls (`banner`, `calendar`, `date_edit`, `date_time_edit`, `group_box`/`panel`, `key_sequence_editor`, `media_player`, `video_player`, `popup_window`, `refresh_control`, `scroll_area`, `time_edit`/`time_picker`) plus inner surfaces in `pagination`, `progressbar`, `tool_button`, `toggle_button`, `scrollbar`, `input_widgets::inplace_editor`, `code_editor` tabs/popups, `map_view`/`ZoomControl`, `date_range_picker` chips, `map_marker_detail`, `color_well`, `properties_panel` tooltips, `markdown_editor` search toggles and `column_chooser`. All now stroke the radius they fill with; the check reports zero mismatches.
- **Drum pickers no longer draw their arrow hints through the value.** `mobile_date_picker` and `DrumColumn` painted `^`/`v` at the top and bottom of a full-height wheel, which put a caret through the first and last row; the hints now sit in a leading gutter the row text leaves free, and the picker's today dot moved into the matching trailing gutter.
- **Companion scenes were re-reviewed as pictures.** The drawer pair's section header moved below the drawer's own 60 px title band (it was painted over the title), and the drum-picker pair was regenerated with the gutter fix.
- **`swipe_to_dismiss` themes its child again.** G-A12 moved the per-draw `apply_theme_to_widget(child)` to `set_child`, but the theme layer writes through `set_style` (not `set_state_theme_hook`), so an appearance switch left the wrapped label on its constructor ink and the control rendered identically in light and dark; the rendering census reported it as P3. The wrapper now themes its child from `set_style`, which is the one method `theme::apply` and `reapply_active_theme` write through, so both the creation funnel and a live switch reach the child while a settled frame still does no work.
- **Two hand-rolled border derivations moved to `Color::border_of`.** `chip_input` and `markdown_toolbar` derived a fallback border with `surface.blend(&Color::BLACK, 0.2)`; they now use the named relationship (0.15), which keeps `check_surface_style_is_declared_not_hand_rolled.sh` at its 28-file ceiling. The five remaining pre-existing matches (sparkline's last-point dot, clock's one-edge highlight, LCD bezel, validation-bubble surface, video-player border) are recorded in `tools/surface_style_allowlist.txt` with their pattern and reason.
- **An outline now lies *inside* the rectangle on every backend.** The snapshot's rounded outlines were emitted with SVG's default centred stroke, so half of every rule fell outside the picture: a viewer clipped it, and a 4 px corner arc — the only drawing that corner has — was the first thing to fade. `src/render/svg/convert.rs` gained `outline_rect_attrs` / `outline_radius`, which inset the path by half the stroke (`x=0.5 … rx=3.5` for a 1 px rule on a 4 px radius), so the band the SVG covers is the band the software and wgpu backends paint. A 60-file regression would not have caught the cause: the geometry is what was wrong, so `render::svg::convert` and `render::tests` now pin the band. The wgpu CPU ring also built its straight sections `radius` pixels in from the edge while its corner arcs sat on the true corner, leaving four real gaps; it is now the same "outer minus inset" predicate as the software path (`wgpu_backend::raster::rounded_stroke_hugs_the_edge_and_closes_its_corners`).
- **Four centring sites that only *looked* like a halved band were made explicit.** `progress_circle`'s ring reading and `slider`'s tick label now name the measured line height they subtract, and `range_slider`/`map_view_companions` take their centre from `Rect::center()` instead of re-deriving it from `height / 2`, so `check_text_vertically_centred.sh` no longer has to guess. `tools/implicit_size_exemptions.txt` records the 51 companion `size_hint`s added by this release as debt (the table's own status word), with the shared shape and the reason stated once.
- **A window can be rendered offscreen, surfaces included.** `widget::runtime::render_window_frame(id, size, clear)` draws what the platform's painters present: the widget tree, then every surface mounted under the window (`surfaces_of`) at its own rectangle, composited as straight RGBA. A tree-only render leaves holes where the surfaced controls are, because `Platform::mount_surface` gives a surface its own native view rather than a tree child — that is why the demo's paging and chart rows were empty in a `render_frame_tree` preview. `demo/control` and `demo/finance` now expose their `app` module as a library and ship a `preview` binary that writes both appearances to `target/demo-preview/*.ppm` without opening a window, sharing the same `build_window` / `apply_appearance_mode` the real window uses.
- **CJK text is painted, not just measured.** Two independent causes: `render::text::glyph_source::paint_active_at_weight` only consulted the outline face for a non-default weight, so at the default weight a face registered by the host at runtime was measured (correct advance) but painted from the compile-time `FontStack` (tofu); and `platform::fonts::register_family` registered Apple's bitmap-only `PingFangUI.ttc`, whose `cmap` answers but whose outlines are empty, in front of the `Hiragino Sans GB` face that can draw. The paint path now falls back to a registered face when the stack answers tofu, and registration skips any face that has no `glyf`/`CFF`/`CFF2` table (`face_has_outlines`) with a warning. `render::tests::a_registered_cjk_face_is_painted_not_just_measured` pins the painted half.
- **Chart y-tick labels thin out instead of stacking.** `chart_widgets::charts::draw_y_ticks` emitted a label at every tick whatever the tick spacing; in a short plot the five labels landed inside a band shorter than one of them and read as a black smear. The labels are now strided by the smallest multiple of the tick spacing that keeps neighbours a line box apart, while the gridlines stay at every tick because they carry the scale (`a_short_plot_thins_the_y_tick_labels_instead_of_stacking_them`, `a_tall_plot_keeps_every_y_tick_label`).
- **Finance labels stopped being clipped.** `order_book` reserves `PRICE_COLUMN`/`QUANTITY_COLUMN`/`COLUMN_GAP` before dividing the remainder between the two bars (the price had been squeezed to `12…`, and the ask side no longer hardcodes its width); `depth_chart` clamps its last x-axis label band inside the plot (it read `1213` for `121.36`); and `candlestick_chart` fills an opaque `chrome.surface` block behind its overlay legend so a resistance line no longer runs through the text like a strike-through.
- **The crate fits crates.io's 10 MiB upload ceiling.** 2.9.2 packaged at 10.2 MiB compressed, so `cargo publish` was answered with HTTP 413. Two causes, one of them a manifest trap: `include`'s `"README.md"` / `"LICENSE"` / `"CHANGELOG.md"` are gitignore-style patterns and therefore match at *any* depth, so the package carried `docs/*/README.md`, `cookbook/*/src/README.md`, `snapshots/svg/README.md`, `bindings/**/node_modules/**` metadata and 26 `.venv/**/LICENSE` files (155 KB nobody can use); and `tests/` was packaged although no part of the build surface needs it. The four file entries are now anchored (`/README.md`, `/LICENSE`, `/NOTICE`, `/CHANGELOG.md`, `/clippy.toml`, `/rustfmt.toml`, `/build.rs`) and `tests/**/*` is out of the list: 954 files, 9.9 MiB. `cargo publish --dry-run` packages, verifies the build from the tarball and uploads only as far as the dry-run stop; `tools/check_declared_targets_ship.sh` still passes, so every *declared* target still ships. Packaging now prints one warning per integration test file (`ignoring test …`), which is the visible price of the ceiling and is explained next to the list.

## 2.9.1 (2026-10-25) — four-level submenus, opt-in session state, pager jump, chart value easing

### Cascading submenus

- `DropdownMenu`, `MenuButton` and `Menu` open child panels up to **four levels** deep. The three controls share `widget::menu_toolbar::MAX_SUBMENU_DEPTH`, so they cannot disagree about the limit.
- Opening a branch replaces that level and everything below it; Escape/Left unwind one level per press, and only a leaf commits.
- A branch on the deepest level still announces `submenu_requested` but opens no fifth panel, and the deepest panel paints no disclosure arrow. The depth contract is documented on the constant.
- `Menu`'s hit test now accepts its child panels (the runtime previously rejected presses outside the popup rectangle), and `DropdownMenu`/`MenuButton` hit-test every open level.

### Session state

- New `SaveState` trait plus `collect_save_state` / `restore_save_state` and `SavedState { key, version, bytes }`. A control declares its user-visible state and a format version; the host supplies the explicit key, because `ObjectId`s do not survive a restart.
- The walk covers tree children **and** surfaces mounted under the window (`mount_surface`), so no hosted control is silently skipped. Entries are sorted by key; a version mismatch or malformed blob is refused without touching the control.
- Adopted by `Splitter` (pane layout), `TabWidget` (selection), `DockWidget`, `CollapsiblePane` and `Pagination` (page size and page).

### Pagination

- Optional jump-to-page cell (`set_show_jump_input`): digits, Enter jumps, Escape/outside press cancels, an out-of-range page clamps to the last page.
- Optional page-size selector (`set_show_page_size_selector` plus `set_page_size_options`): normalized ascending options, popup above or below the bar, Escape/outside press closes.
- Both are off by default; the numbered cells keep their previous layout when neither is enabled.

### Charts

- `BarChart::set_animate_value_changes(true)` eases a data update from the values currently painted to the new ones for single- and multi-series data, driven by a `PropertyDriver` (so reduce-motion applies). Shape changes and switching between the single- and multi-series models jump. Default `false` keeps the previous immediate behaviour.

### Demos, docs, release

- `demo/control` gained a pagination bar (jump plus page-size cells), an eased bar chart with a shuffle button, a tab strip, and an in-memory save/restore demonstration.
- README, tutorial, architecture notes and all three cookbooks document the new contracts; install snippets are 2.9.1.

### Verification

- `cargo test --lib`: 8849 passed; `runtime-fonts`: 8853; `3d`: 8907; `cargo test` (workspace, including 55 doctests): all pass.
- `cargo fmt --all -- --check`: clean. Three clippy profiles (default / `desktop,3d` / `macos`) with `--all-targets -D warnings`: clean.
- `check_profiles.sh`: all profile checks pass (mini/embedded/tablet/mobile included). `check_svg_snapshots.sh` and `check_control_rendering.sh`: 218/0. `check_cookbook.sh`: 228 API names, all three books build clean. Source-structure and event gates pass.
- All three demos `cargo check` clean.

## 2.9.0 (2026-10-22) — review round: theme-correct chrome, bounded per-frame work, leak-free teardown

This release is a full-project review pass over `docs/issues/issue-20261022.md` plus a new scan of
widget drawing, layout, styling and per-frame cost. It closes the residual `REND-N01`/`WDGT-N02`
gaps, fixes twelve user-visible drawing/layout defects found in this pass, and removes the
per-frame work that made still controls expensive.

### Drawing and layout

- Box-plot medians use the chart panel surface, so the line is visible on the default light panel (it was white on white). Pie-chart labels take the panel ink instead of a fixed dark grey (they were illegible on dark appearances), are measured and clamped into the control, and an empty pie now paints its frame plus `No data` like every other chart.
- Finance price/indicator axis labels are measured and right-aligned inside the reserved label column instead of being placed from a `7 px × character` guess that started left of the control. The depth chart's bid wash is anchored on the left edge of its span (bids are best-first, so the span runs right-to-left) and is derived from each side's own colour rather than a near-black literal.
- Video player: the time and playback-rate labels are laid out from the right-hand icon group with measured widths, so neither can overlap the fullscreen icon; the disabled face and frame now follow the theme.
- Theme fonts now reach `WizardDialog`, `CommandLink`, `CameraPreview`, `NavigationDrawer`, `PropertyGrid`, `SwipeToDismiss`, `ShortcutEditor`, `Cascader` and `Meter` (role fonts) instead of per-frame `Font::new("Arial"/"sans-serif")`.

### Per-frame cost

- Canvas and mini canvas replay their stored display list by reference (`execute_command_ref`), removing a deep clone of every text/font/point vector per frame.
- Every widget draw path now reads the theme through `resolved_theme_style_shared`: a cache hit is a refcount bump rather than a `WidgetStyle` clone (font-family string and gradient stops).
- `TreeView`'s projection is computed only as far as the viewport, and pointer hit-testing resolves a single row instead of materialising the whole document.
- `VirtualList` returns an `Rc` window; `DataGrid` caches its filter/sort projection; `TabBar` resolves chrome once per frame; `EmojiPicker`/`KanbanBoard`/`Lottie`/`ImageGallery`/`ShortcutEditor` no longer clone every visible item or font; `IndicatorChart` caches its computed series until an input changes; `GridTable` hoists its column spans; `DateEdit`/`Meter` reuse text buffers.

### Correctness

- Closing a widget now also drops its window, panel and declarative layout registrations, so create/destroy loops no longer leak a `Box<dyn Layout>` per window.
- `VideoPlayer` publishes `muted`, `playback_rate` and `controls_visible` through `get`/`set`/`property_names` and its capability schema, with defaults, so the designer/property route can drive the live setters.

### Verification

- `cargo test --lib`: 7610 passed. `cargo test --tests`: all suites pass. `cargo clippy --all --all-targets -D warnings` and `cargo fmt --check`: clean. `mini`, `embedded` and the three demos check. `tools/check_svg_snapshots.sh`: 188 controls × 2 appearances plus extras, 398 files, PASS (8 finance/video snapshots regenerated intentionally).

## 2.8.14 (2026-10-22) — 114-item sweep: off-thread media decode, cheaper frames, one property channel

This release closes every item in `docs/issues/issue-20261021.md` — 114 of 114, across the core
layer, widget infrastructure, widget families, rendering/layout/style, platform, media/IO and the
binding/JSON/export surface — and adds a review pass over the resulting code. The item-by-item
record with its verification evidence is in `docs/log/archive/log-20261021-2.md`.

### Media: decoding no longer runs on the frame loop

- In-memory video sources are demuxed through a seekable cursor instead of a temporary file, so opening a video no longer writes the whole buffer to disk and reads it back.
- `VideoEngine` decodes on a named worker thread with a bounded read-ahead queue. Seeks are generation-tagged: frames decoded for the previous position are dropped rather than shown, and `seek` still returns the decoder's error.
- `AudioEngine::load_async`, `poll_load`, `wait_for_load` and `is_loading` decode on a worker; `load` remains the synchronous shorthand. A new load supersedes an earlier one.
- `image::decoder::decode_async` returns an `ImageDecodeJob` (`wait` / `try_take`).
- All three fall back to synchronous decoding when a thread cannot be spawned, so the failure mode is "slower", never "nothing loads".

### Layout and rendering

- `ToolBar` computes its item bands once per draw and once per hit test instead of once per item.
- `FlexLayout` caches the last arrangement keyed by every input (configuration fields, rectangle, scale, touch and every child hint), so measure/arrange/paint repeats skip the solver; the cache misses instead of going stale.
- The wgpu renderer keeps one colour arena with dynamic uniform offsets, one bind group, a grow-only vertex buffer, a grow-only readback buffer and size-keyed offscreen targets across calls. The offset stride is read from the device's `min_uniform_buffer_offset_alignment` rather than assumed to be 256.
- `GpuStagingBufferPool` is documented as CPU-only accounting, with the condition under which it is deleted.

### Loading and the export surface

- JSON `create_widget` arms now only construct a widget; every published property goes through the same name-driven channel. Two gates assert that no arm re-implements a published property and that every factory name the registry accepts is constructible.
- The crate root exports each widget explicitly instead of `pub use widget::*`, so adding a widget is a deliberate act and the export surface can be audited.

### Verification

- 7550 library tests pass with `--features desktop`; 156 video/audio tests and 4 real GPU renderer tests (submit + readback) pass; `clippy --all-targets` is warning-free for `desktop` and `desktop,gpu-wgpu`; `mini`, `embedded` and the cross-target matrix build; `cargo fmt --check` is clean.

## 2.8.13 (2026-10-21) — composite content, correct labels, cheaper editor frames, mobile safe area

This release makes the non-basic controls show their own content and their own words, and removes
the last per-frame document walk in the editor.

### Composite content

- The snapshot/demo fill now supplies content for the controls that were shipping as empty frames: `ribbon_bar`, `pie_menu`, `kanban_board`, `timeline_widget`, `gantt_widget`, `breadcrumb`, `snackbar`, `notification_center`, `shortcut_editor`, `wizard_dialog`, `progress_dialog`, `input_dialog`, `segmented_button`, `chip`, `dial`, `bottom_navigation_bar`, `material_navigation_rail`, `refresh_control`, and the six finance charts (`candlestick_chart`, `volume_chart`, `indicator_chart`, `depth_chart`, `order_book`, `quote_board`). A control whose feature is its content is now reviewable in its own picture.

### Labels and layout

- `SplitButton`'s trailing column paints a chevron icon instead of the letter `v`.
- `RibbonItem` no longer seeds its icon with its own text, and large/small item labels are centred in their boxes instead of starting at the item's centre.
- `FindReplaceDialog`'s action buttons read `Rpl` and `Rpl All` instead of `R` and `RA`, and its flag toggles are centred.
- `Chip` is a rounded pill with a contrast-appropriate label ink, and no longer paints a full-width frame around a one-chip row.
- Dialog title bars are neutral (no accent-filled header) and action rows are inset from the rounded frame; `MessageBox`'s default button uses the theme's primary token.
- `MaterialNavigationRail` is an 80 px strip with resolved icon outlines and labels centred under them; its hit test uses the same strip.
- `Heatmap` row labels are centred on their rows; `RefreshControl`'s indicator strip is 56 px so the spinner and `Loading...` both fit; `DropZone` names the accepted type in the well.
- `DateRangePicker` puts January 2025's first day under Wednesday: the weekday conversion is Sunday-based, columns are derived from the available width (not the row height), and the hit test and the painted grid share one layout.

### Performance

- `CodeEditor::matching_brackets` caches its pair by `(revision, caret)`. Resolving a top-level brace scans to its partner, and the paint path called it every frame, so a still frame re-walked the document.

### Mobile services

- `crates/mobile-services` gains `Service::SafeArea` and `Service::Orientation`, with `safe_area()` / `set_orientation()` implemented for Android, iOS (orientation honestly unsupported) and HarmonyOS.

### Verification

- 7474 library tests and 7881 tests across the full suite pass, as do every demo, clippy and `cargo fmt --check`; `mini`, `embedded`, `wasm32`, Android, HarmonyOS and `x86_64-pc-windows-msvc` build; the SVG snapshot gate regenerates all 394 files byte-for-byte.

## 2.8.12 (2026-10-20) — feedback closure, single-page tab containers, cheaper frames, Windows link verification

This release closes the remaining defects in `docs/issues/feedback-20261020.md`, makes the tab
containers genuinely single-page, and takes the Windows backend from `cargo check` to a real
`lld-link` link.

### Profiles

- `create_tab_widget`, `create_splitter`, `create_grid_widget` and `create_dialog` are now gated
  with `widgets_unstripped`, matching the `WidgetKind` variants they name. `embedded`
  (`alloc_frugal = false`, `widgets_unstripped = false`) compiled the constructors against
  variants that did not exist, so the profile failed with four `E0599` errors.

### Creation path

- `create_widget_of_kind` falls back to the control backend's widget-tree mount when the platform
  reports no per-widget surfaces, and rejects a non-window kind whose parent is not mounted. The
  typed `create_*` constructors and the unified entry now have one success criterion.

### Input

- macOS and GTK normalise native key values to the framework's key codes at the platform boundary:
  Return/Enter, Escape, Backspace, Delete, arrows, Home/End, Page Up/Down and F1–F12. A command
  chord is delivered as a `KeyPress` with the upper-case letter code (`⌘A` → 65) instead of as
  text. On macOS this fixes Enter being read as Home and Escape being ignored; on GTK it fixes
  `0xFF0D`/`0xFF1B` never matching `13`/`27`.
- GTK synthesises `Event::MouseDoubleClick` from the toolkit's own double-click time and distance,
  so `ListBox::item_activated` and text selection by double click work in a real window.
- A pointer move with no button held repaints only when the hover target changed; a drag still
  repaints every sample. Moving the pointer over an idle 1280×800 window no longer repaints the
  whole software frame. All three backends share the rule: AppKit's `mouseMoved:`, Win32's
  `WM_MOUSEMOVE` (phase chosen from `GetKeyState`) and GTK's `GDK_MOTION_NOTIFY` (chosen from the
  event's button mask). `TrackMouseEvent(TME_LEAVE)` is still re-armed on every move, because the
  request is consumed by the leave message it produces.

### Repaint

- On GTK, invalidating a control inside a window resolves the control's top-level window before
  looking up the paint area. A `ListBox` rebuilt from a `schedule_on_main` callback now repaints
  instead of reporting success while the old rows stay on screen.

### Container content models

- `StackedWidget` and `ToolBox` now show exactly one page: the selected page fills the content
  box and every other page is hidden. Linking the child was only half the model, so the tree
  painter used to draw all pages on top of each other.
- `ToolBox::content_rect` reserves only the strip slots its tabs actually occupy. It previously
  reserved the strip's whole capacity (eight tabs), leaving the page a 44 px sliver at the bottom
  of a 300 px box with two tabs.
- `CollapsiblePane` hides its content when fully collapsed and places it on the main tree path.
  Clipping alone left the child clickable while invisible.
- `TabView` draws the selected page itself when no registry is set, and never draws an inactive
  page. A host-supplied registry keeps the existing draw/dispatch contract.

### Performance

- The window tree painter reads visibility, the child list, the descendant clip and the draw in
  one registry loan per node (three loans per node before).
- The loan markers use a small vector instead of four `BTreeSet`/`BTreeMap` insertions per node.
- `render_frame`, `render_frame_incremental` and `render_frame_tree` move the finished RGBA buffer
  out of the software surface instead of copying it; a 1280×800 frame no longer pays a 4 MB
  `memcpy` on the UI thread.
- The new `render_frame_tree` benchmark records 2.5 ms for a 9-widget and 15 ms for a 100-widget
  1280×800 frame on the reference Apple-silicon host.

### Platform verification

- The Windows backend now compiles for `x86_64-pc-windows-msvc` on all five device profiles and
  with `--all-targets`, and is clean under `clippy -D warnings`. The check found one real gap: the
  Win32 mouse entry points reported every `WM_MOUSEMOVE` as a drag, so `MousePhase::Move` was never
  constructed on Windows and each pointer sample invalidated the whole client area.
- Windows verification was then pushed past `check` to the link layer: `lld-link` produces the
  `mini` and `desktop` `cdylib` DLLs plus the `desktop` test-harness `.exe`, and all three PE images
  import the expected Win32 surface (`user32`/`gdi32`/`dwrite`/`dxgi`/`opengl32`, plus the UCRT
  `api-ms-win-crt-*` DLLs resolved from `~/.xwin`). This is `link-verified`, not `runtime-verified`:
  no `.exe` was executed. Linking surfaced a build-environment trap worth recording — `~/.xwin/crt`
  ships MSVC's own `intrin.h`, so putting that directory first in `-isystem` shadowed clang's
  intrinsic headers and turned `_mm_*` intrinsics in `minimp3-sys` into undefined external calls;
  clang's resource include directory must come first.
- `tools/pkgconfig_linux_cross_shim.sh` lets a macOS host type-check the GTK backend for
  `x86_64-unknown-linux-gnu`, so `src/platform/linux/**` is no longer verified by syntax alone. The
  shim only strips Apple `-framework` flags from the host's `.pc` files; it is for `check`/`clippy`,
  not for linking.

## 2.8.11 (2026-10-20) — workbench layout, panel factories, composite content, GTK resize repaint

This release closes the three optional/defect items in `docs/issues/feedback-20261020.md` and
adds the declarative and designer paths that keep the new layout usable outside Rust.

### Layout

- New `BorderLayout` (`layout::border`) with `BorderRegion::{North,South,West,East,Center}`:
  fixed pixel tracks on the edges, an elastic center, per-track extents, and overflow clamping so
  no track escapes the parent. `update_with_context` scales extents, spacing and margin by the
  larger of the layout/text scale. Edge extents are deliberately not grown to the minimum touch
  target: an explicit extent is caller intent.
- Declarative `"type": "border"` (spacing/margin) plus per-child `region` and `extent`. The loader
  places through `place_widget_in_region_layout`, and the generation-time solver takes the same
  border entry point, so mode 1 and mode 2 produce identical geometry for one document.
- Declarative grid cells now participate in the generation-time solve: `col`/`row`/`col_span`/
  `row_span` are applied to the concrete `GridLayout`/`UniformGridLayout`, so generated programs no
  longer auto-fill cells the document placed explicitly. Explicit placement also clears the prior
  `add_widget` placement, fixing documents whose declaration order differs from cell order (a
  widget could otherwise occupy two cells and be reported at the stale one).
- The layout schema describes `border`, adds `ParamKind::Region`, and reports `region`/`extent` as
  honoured child attributes for a border and dropped for every other kind.

### Panels

- `PanelHandle` gains child factories: `new_button`, `new_label`, `new_checkbox`,
  `new_radio_button`, `new_line_edit`, `new_combo_box`, `new_list_box`, `new_slider`,
  `new_progress_bar`, `new_spin_box`, `new_list_view`, `new_scroll_area`, `new_tool_bar`,
  `new_status_bar`, `new_panel` and `new_frame`. A child created this way is parented to the
  **panel**, not to the enclosing window.
- Panel layouts now recurse into nested panels after placing them (bounded to 64 levels), and the
  `set_layout` contract documents that a panel can still position a window-created child for
  backwards compatibility.
- `FrameHandle` (the panel-backed group box) now exposes the panel operations: `as_panel`,
  `set_layout`, `set_geometry`, `set_title`, and the common child factories. `new_frame` records the
  frame's geometry like `new_panel`, so a frame hosts and re-lays out children instead of silently
  behaving differently from a panel.
- Declarative (JSON / C ABI) layouts now re-run when an outer window or panel places their
  container, and recursively for nested declarative containers (bounded to 64 levels).

### Composite controls

The six controls with their own content models — pages, cells, viewport, panes, dialog content,
form fields — stay out of the generic `Layout` trait. A tab page is not a track, and admitting one
would let a caller describe a second, competing placement for the same child (rule #101). Their
handles now expose the model they actually own:

- New `WindowHandle` factories `new_tab_widget`, `new_grid_widget`, `new_splitter`,
  `new_dialog` and `new_group_box`, and matching root constructors `create_tab_widget`,
  `create_grid_widget`, `create_splitter` and `create_dialog`.
- `TabWidgetHandle`: `add_tab`/`remove_tab`/`tab_count`/`current_index`/`set_current_index`,
  `set_tab_text`, `set_closable`, `set_movable`, `set_tab_position`, `set_tab_shape`.
- `GridWidgetHandle`: `rows`/`columns`/`spacing` and their setters (clamped to at least one row
  or column).
- `SplitterHandle`: `add_pane`/`remove_pane`/`pane_count`, `orientation`/`set_orientation`,
  `set_ratio`/`ratio`.
- `DialogHandle`: `set_title`, `set_content_widget`/`content_widget`, `set_modal`, `open`,
  `close`, `content_rect`.
- `ScrollAreaHandle`: `content_width`/`content_height` are now real properties on the control,
  `set_content_size` writes them, and the handle reads back the **accepted** scroll offset rather
  than the requested one.
- `PanelHandle`/`FrameHandle`: `set_alignment`/`alignment`, `set_checkable`/`is_checkable` and
  `toggle`, so the panel-backed group box exposes the same fields as `GroupBox`.

Placement and painting:

- `Dialog` places its content child in the frame it actually paints: the resting box, inset by
  the title strip when there is a title, and the scaled box during the reveal animation. The child
  is an ordinary tree child, so the tree painter draws it after the chrome and the hit test reaches
  it without a forwarding registry.
- `TabWidget` places the selected page in its content box and hides the other pages. Previously
  every page was drawn at its construction rectangle, so switching tabs changed the strip and
  nothing else. The strip height now reads the shared `dimensions::TAB_HEIGHT` rather than a
  second literal.
- `Widget::children_clip` states the box a container's descendants are clipped to. The tree
  painter carries that rectangle per node and intersects it down the tree, so a scrolled child
  cannot paint outside its viewport. `ScrollArea` answers with its content box, excluding the
  scroll-bar bands.
- `ScrollArea` now places its content child in the viewport with the scroll offset in the
  child's **geometry** (not only in the paint call), so hit-testing and geometry queries see
  the scrolled box too. The content follows `set_geometry`, content extent, alignment,
  resizability, scroll-bar policy and every scroll position.
- `Splitter` reserves the divider's 5 px in its layout (`HANDLE_WIDTH` now feeds the layout,
  the paint and the drag threshold) and links its panes as ordinary tree children. Panes are
  placed from the same ratios the divider and drag use, and the gap remains the divider's grab
  area, so the pointer capture starts on the splitter rather than on a pane.
- `BaseWidget::add_child_linked` now removes the child from its **previous** parent's list and
  writes the parent link in the registry id space. Adopting a window-created control into a
  dialog's content box, a tab page, a scroll area's viewport or a splitter's pane therefore no
  longer paints it twice — the copy under the window was unclipped — and `parent()` names the
  id the tree walks actually use.
- `widget::runtime::set_geometry` takes the widget out of the registry for the duration of the
  call, the same discipline as `dispatch_event`. A container that places its children from
  `set_geometry` therefore no longer panics with `RefCell already mutably borrowed`.

### Linux / GTK

- `invalidate_surface` and `invalidate_surface_rect` resolve a **window** id to the `DrawingArea`
  that paints its tree, not only to mounted-surface canvases. This fixes the defect where a user
  resize re-ran the layout but left the old frame on screen until an unrelated expose arrived.
- The `Resized` trigger now explicitly requests a window repaint after the layout pass, so a
  layout whose children keep their geometry still updates the background around them.
- `examples/probe_resize_repaint` proves the end-to-end behaviour on real X11: `wmctrl` resizes
  480x320 to 760x320 with no input events, and `xwd` shows the progress-bar track reaching the new
  right edge (`OK`, 4/4 checks).

## 2.8.10 (2026-10-20) — host-feedback closure, GTK teardown, mini hygiene

This release closes the Linux `mini` build request from
`docs/issues/feedback-20261019.md` and the defects that a Linux host exposed for the first time
(the previous rounds only built the GTK path on macOS).

### Build and profile hygiene

- `linux` × `mini` compiles again: `locale::from_environment` has an allocation-frugal `None`
  arm, and the backend uses `crate::compat::Vec` instead of the removed prelude.
- `mini` now builds across the backend matrix (`wasm`, `harmony`, `ios`, `windows`,
  `linux-wayland`, `i18n`) with `--all-targets`: fixed the `Vec` import in the WASM backend,
  the `host_facts` gate in the Harmony backend, `DropEvent::files` in tests, and the
  `std::sync::Mutex`/`spin::Mutex` split in the lifecycle test lock.
- `examples/platform_diagnostics` declares `required-features = ["desktop"]`, so `--all-targets`
  on a stripped profile no longer compiles symbols that profile does not have.
- Tests and examples gate GTK on the crate's `unix_desktop` alias instead of
  `target_os = "linux"`; OpenHarmony reports `target_os = "linux"` too, so its `--all-targets`
  builds used to compile code that references the absent `gtk` crate.

### Linux / GTK

- The GTK backend compiles again on a Linux host: `EventConfigure::position()` is already
  integer, gtk-rs 0.18 types `configure-event` as `-> bool`, and `set_geometry_hints` takes
  `Option<&Geometry>`.
- `destroy_widget` now destroys the native toplevel (`gtk_widget_destroy` + `gdk_display_flush`)
  instead of only removing the bookkeeping entry. This also fixes the fcitx5
  `GObject-CRITICAL`: the IME context is owned by the window state, area signals hold only a
  `Weak`, and it is released (`focus_out`/`reset`) before the widget is torn down.
- GUI probes serialize themselves per display (`ProbeLock`) and the key injector takes an
  `flock`, so concurrent probes no longer steal each other's input focus.

### Platform and bindings

- The custom control backend tells `Platform::destroy_widget` about the host window it attached;
  previously every destroyed window leaked a platform record, and Android's one-Activity-window
  rule refused every later `create_window`.
- Android's unified probe now reports pass/skip/fail truthfully: a new JNI
  `nativePlatformProbeFailures()` carries the failed bits, and `NATIVE_METHOD_COUNT` is 17
  (it had drifted from the real export count).
- `crate::quit()` records at most one stop request, and the stop flag's unit tests share the
  loop-test serialization guard; one `quit()` can no longer stop the next session.
- `fonts_apple` is compiled only where a caller exists (`ios-uikit-ffi` on iOS), removing three
  dead-code warnings from the iOS cross-check.

### New API

- `WidgetHandle::on_ime_preedit(|text, cursor| ...) -> bool` observes each uncommitted IME
  composition frame before the commit; observers live with the widget registry and are cleared
  on `unregister`/`remove_callbacks`. Non-IME widgets are refused and counted as unwired.

### Verification

- 7401 tests pass; clippy and fmt are clean for the desktop profile.
- Linux: real X11 keyboard/IME (`fcitx5` preedit → commit), window on screen, window destroy,
  and two concurrent probes.
- Android: four ABIs compile; x86_64 emulator and a physical arm64 device both report
  `RESULT: PASS` for the unified probe.
- Windows: xwin cross-build links the library and `platform_diagnostics.exe`, which runs under
  Wine 9.0 reporting 11 pass / 1 skip / 0 fail.
- OpenHarmony: the full cross gate builds and links aarch64/armv7/x86_64 with the XComponent
  bridge; macOS/iOS/BSD type-check gates pass.

## 2.8.9 (2026-10-19) — BLUE28 platform completeness and full mobile services

This release closes the remaining BLUE28 platform-layer items and turns the optional
`crates/mobile-services` crate into a complete implementation for Android, iOS/Mac Catalyst and
HarmonyOS.

### Wayland

- `wl_data_device`/`wl_data_source` clipboard with text, HTML, RTF and application-defined MIME
  types; the capability is true only while a data device exists.
- XDG portal `org.freedesktop.appearance` for theme and contrast (no portal → `None`).
- `text-input-v3` IME (preedit/commit) and `wl_surface.frame` through `pre_present_notify`.

### IME and accessibility

- objc2 canvas implements `NSTextInputClient`; `keyDown:` routes through `interpretKeyEvents:`.
- iOS and HarmonyOS expose `rw_*_ime_marked_text`/`rw_*_ime_commit` over the shared state machine.
- objc2 publishes `NSAccessibility` role/label/frame and posts change notifications; other
  backends without a screen-reader tree keep `accessibility: false`.

### Mobile lifecycle and input

- Process-wide lifecycle/orientation state; suspend stops the animation clock, resume leaves a
  one-frame zero-delta request. Wired to Android, iOS scenes and HarmonyOS callbacks.
- Android rotation no longer recreates the Activity (`configChanges`).
- WASM `document.visibilitychange` uses the same animation switch.

### Platform fixes

- Linux `desktop` now enables `gtk-native`; GTK code remains Unix-gated.
- Android printing uses `PrintManager` with a Java `PrintDocumentAdapter`.
- Windows accessibility bridge compiles on every host, so its state tests run in the host suite.
- Mac Catalyst (`aarch64-apple-ios-macabi`), tvOS and visionOS are compile-checked in CI.

### Fonts

- `FontDialog` enumerates the host's installed families through a process-wide snapshot, paints
  scrollable Family/Style/Size columns, applies a clicked or arrow-key selection, and its drawn
  OK/Cancel buttons now respond to clicks.
- `FontComboBox::load_system_fonts()` fills the family list from the same snapshot; when a backend
  reports no installed fonts, both controls fall back to the families compiled into the build.
- With `runtime-fonts`, selecting a family whose backend reports a file (Linux/BSD, Android)
  registers it through `register_face`, so the chosen font is what the renderer draws.
- macOS/iOS/Mac Catalyst enumerate through CoreText and report each family's backing file
  (`kCTFontURLAttribute`); Windows enumerates through DirectWrite (`IDWriteFontFile` +
  `IDWriteLocalFontFileLoader`). Both dependencies are target-scoped and never part of the
  rendering path.
- New C ABI `rw_system_font_count`, `rw_system_font_family`, `rw_system_font_style` and
  `rw_refresh_system_fonts` (152 `rw_*` functions in total).

### Mobile services (optional crate, not part of the default build)

- Android: keep-awake, haptics (permission-checked; `VibrationEffect` on API 26/29+), permission
  query/request, notification channel + post, share, deep link.
- iOS/Mac Catalyst: `AVCaptureDevice`, `PHPhotoLibrary`, `UNUserNotificationCenter` queries and
  prompts; local notifications with the default sound; UIKit keep-awake/share/deep link, and
  `UINotificationFeedbackGenerator` for success/warning/error haptics.
- HarmonyOS: native `OH_WindowManager_SetWindowKeepScreenOn`, `OH_Vibrator_PlayVibration`,
  `OH_AT_CheckSelfPermission`, `OH_Notification_IsNotificationEnabled`; ArkTS-only actions are
  installed through `HarmonyHost` function pointers and otherwise answer `Unsupported`.
- Sensors and location remain explicitly `Unsupported` by design.

## 2.8.8 (2026-10-19) — Keyboard focus and IME on the GTK host, and an Orbital backend for Redox

This release closes the two open items in the 2026-10-15 designer feedback (§十六 and §十七) on the
real GTK/X11 session used to verify them, fixes the window hit-test that made a non-origin window
unclickable, and adds a Redox OS backend over Orbital. It also records what winit's platform set
looks like against this crate's backends, without depending on winit.

### 1. A pointer press moves keyboard focus

`dispatch_pointer_event` now calls `focus_on_pointer_press` for an enabled, focusable control under
the press. That entry point existed but had no production caller, so a click focused nothing: keys
went to whichever control the host had focused programmatically, or to the window. The predicate is
the same `Widget::is_focusable` the tab order uses, and its default is now derived from
`WidgetKind::wants_keyboard_focus` — previously it answered `false` for **every** control, so Tab
had an empty order to walk on every backend.

### 2. One key dispatcher per GTK window

The GTK window's `DrawingArea` used to own the key handler while the toplevel owned a second input
context. Measured, the window context could consume a key before the area saw it, which made an
IME opt-out impossible and duplicated the path. Keys are now dispatched at the **toplevel** (before
GTK's class closure), the area's handler remains only for host-created windows, and Tab is handled
in the same place. `printable_text` refuses a control chord, so `Ctrl+C` stays a copy instead of
inserting `c`, and an area grabs GTK focus when mapped and on the first press.

### 3. Edits notify the host without polling

`LineEdit` queues a `ValueChanged` trigger after a user edit that actually changed the value (a
navigation key queues nothing), addressed by the **registry** id rather than the widget's own id.
`on_value_changed` therefore fires on the next frame drain instead of the host reading
`get_widget_text` every 100 ms. `TextInput` and `ImeCommit` take the same path; programmatic
`set_text` deliberately does not, because the caller already knows the value it wrote.

### 4. Real input-method composition on GTK

The GTK backend now owns a `gtk::IMMulticontext` per drawing surface: it is focused with the
control, filters a key before the widget sees it, and delivers `ImePreedit` / `ImeCommit` through
the existing `platform::ime` join. `LineEdit` handles `ImePreedit` (inline preedit at the caret) and
clears the composition on `ImeCommit`. On the verification host, fcitx5 in `pinyin` produced
`n → ni → … → ni hao` preedit and committed `你好`; `keyboard-us` typed `abc` exactly once, so the
context and the ordinary key path never double-insert.

### 5. Hit testing a window root uses client coordinates

`widget_at` subtracted the root's `geometry()` unconditionally. A window's geometry holds the
position it was opened at while its children are in client coordinates, so a window at `(140,140)`
turned a press at client `(182,58)` into local `(42,-82)` and matched no control. It now uses
`frame_origin`, the one predicate that knows a window's frame starts at `(0,0)`; measured, the same
press reaches the field.

### 6. `create_window` says what it does

The doc example now calls `show_widget` after creating the window and states that a created window
is hidden until shown. The behaviour was already correct on GTK (the platform toplevel is created
on association); the documentation no longer implies that one call maps it.

### 7. Redox OS over Orbital

`src/platform/redox/` adds a real Orbital backend (reference: winit's `winit-orbital`, no winit
dependency): an `orbclient::Window` per library window, the control tree painted into its buffer
and presented with `sync`, pointer/key/text/wheel/resize/close records routed through the same
widget entry points, text clipboard support, and monitor size/scale from the compositor. Orbital
has no IME, accessibility, menu or file-picker protocol, so those capability bits are `false`.
`tools/check_redox_cross.sh` type-checks x86_64 and aarch64 Redox with `-Z build-std`; runtime
execution on a Redox host is **not** verified here and is recorded as an open item.

### 8. Mobile custom clipboard types and display enumeration

Android, OpenHarmony and iOS now carry an application-defined MIME type on their system clipboards
and enumerate their displays. Android uses `ClipDescription` + `ClipData.Item` (the `ClipData.new*`
factory methods hardcode a fixed type); the byte payload travels over the item's text channel with
a one-to-one ISO-8859-1 mapping, because `ClipData.Item` has no byte field. OpenHarmony uses UDMF's
general entry (`OH_UdmfRecord_AddGeneralEntry`/`GetGeneralEntry`), with a UTD lookup so a MIME the
platform already registers is negotiated by its UTD id. iOS uses `UIPasteboard`'s own
`setData:forPasteboardType:` channel. Every write is confirmed by a read-back.

`Platform::displays()` / `display_of_window()` / `display_generation()` are now implemented on all
three: Android reads `Display`/`DisplayMetrics` through JNI, OpenHarmony reads
`OH_NativeDisplayManager_CreateAllDisplays`/`GetDisplayPosition`, and iOS reads `UIScreen`. They
keep the honest absence (empty / `None` / `0`) when there is no context, no device binding, or the
call is off the main thread. Android was verified on an x86_64 emulator (API 34):
`nativePlatformProbe` returned `4095`, with 12/12 steps passing, including a custom-MIME payload
with non-UTF-8 bytes. HarmonyOS and iOS are cross-compile, link, or type-check only; no device or
simulator run was made for those two in this round.

### 9. The UIKit family, safe area, and the system's appearance

A comparison against the split winit workspace found three platform facts this crate had not
wired. First, the UIKit backend was selected by `target_os = "ios"`, so tvOS and visionOS compiled
`IosMobilePlatform` but never selected it and fell through to the unknown-runtime stub. A
`build.rs` alias, `apple_uikit`, now names `target_vendor = "apple" && target_os in {ios, tvos,
visionos}` once (watchOS is excluded because `objc2-ui-kit` has no `UIWindow` there), and every
selection and FFI gate uses it. Both tvOS and visionOS are now `cargo check` targets.

Second, `Platform::safe_area_insets(window)` returns `Option<SafeAreaInsets>`: `Some` is a
measurement, `None` is "this backend cannot tell", and the two are deliberately different from the
`SafeArea` widget's portrait-phone default. The UIKit backend reads the recorded window's
`UIView.safeAreaInsets` on the main thread; both macOS backends read `NSView.safeAreaInsets` from
the window's content view; Android reads `WindowManager.getCurrentWindowMetrics().getWindowInsets()`
(API 30+) and converts the pixels to logical units; Windows, GTK/X11, Wayland and Orbital answer
`Some(zeros)` because their client area has no system-UI overlay. HarmonyOS and the Web backend
answer `None` rather than inventing an inset. `SafeAreaInsets` moved to `platform::types` and is
re-exported by the widget layer, so the platform and the widget share one definition.

Third, `Platform::system_theme() -> Option<bool>` exposes the OS appearance as one fact (`Some(true)`
= dark, `None` = the OS did not say) rather than a `ThemeMode`, which is a policy the style layer
owns. `PlatformEnvironment::color_scheme` forwards it. Implementations: Windows reads
`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`; macOS reads
`NSApplication.effectiveAppearance`; iOS/tvOS/visionOS read
`UITraitCollection.currentTraitCollection().userInterfaceStyle`; Android reads
`Configuration.uiMode`. Android also reads `Configuration.fontScale` for `text_scale`, which had
been the trait's honest `1.0` until now. The Android probe covers all three new facts (bits 9, 10
and 11).

Fourth, `build.rs` gained `unix_desktop`, which names winit's `free_unix` once (`unix`, not Apple,
Android, OpenHarmony, Redox or wasm). The GTK, Wayland, IBus and AT-SPI modules, the backend
selection and the GTK/Wayland dependency table now use it, so FreeBSD, NetBSD and the other BSDs get
the same backend winit gives them instead of the unknown-runtime stub. The macOS objc2 backend also
gained `displays()`, `display_of_window()`, `display_generation()` and `safe_area_insets()`,
closing its parity gap with the cocoa backend. FreeBSD and NetBSD both `cargo check` the GTK and
Wayland paths; macOS objc2 is type-checked only (no Mac on this host).

Referencing winit's split platform crates filled two more gaps. Mobile `dpi_scale_factor()` now
reads the display service (`DisplayMetrics.densityDpi / 160` on Android, `UIScreen.scale` on iOS,
`OH_NativeDisplayManager` density on OpenHarmony) instead of inheriting the fabricated `1.0`, and
`capabilities().dpi_scaling` follows the binding that can actually answer. Android also gained a
soft-keyboard `ImeBridge` over `InputMethodManager.showSoftInput` /
`hideSoftInputFromWindow` (the same operation winit's Android backend performs); the emulator
logged `soft_keyboard=true` on focus-in and `soft_keyboard_hidden=true` on focus-out. On iOS,
`display_of_window` now answers the screen from the window's own `UIWindow.screen()` instead of
always returning the primary screen.

### Evidence and boundaries

* GTK/X11: `probe_keyboard_focus` (real XTEST click + keys) passes for `abc`, for fcitx5 `pinyin`
  (`你好`), and shows `on_value_changed` receiving `["a","ab","abc"]`; `probe_window_on_screen`
  passes with a viewable 480×320 window and 62 distinct colours.
* Full `cargo test --no-default-features --features desktop`: 7366 lib tests and every integration
  binary pass; `clippy -D warnings` is clean for the plain and `gtk-native` desktop builds.
* Cross-target `cargo check` passes for Windows (msvc), macOS (x86_64/aarch64), iOS, tvOS, visionOS,
  Android (4 ABIs), HarmonyOS, FreeBSD, NetBSD, wasm32 and Wayland. Redox is type-checked only
  (above); Orbital/Redox runtime remains unverified.
* The extended Android probe (12 bits) passes 12/12 on an x86_64/API 34 emulator, including the
  custom MIME round-trip, display enumeration, night-mode read, `fontScale` and `WindowMetrics`
  safe-area insets.
* An opt-out (`set_widget_ime_enabled(false)`) is **not** honoured by a GTK toplevel: GTK owns the
  window input context and filters before any signal the library can connect. The Linux backend
  reports that refusal rather than pretending the switch took effect.

## 2.8.7 (2026-10-16) — The macOS half of the platform contract, and a plan index that matches the tree again

This release closes the **macOS** half of the cross-platform feedback round — host-set custom
clipboard types, display enumeration, a bounded cocoa session that never ticked, and a cocoa
window that opened as a blank white sheet — and repairs documentation that had stopped describing
the repository.

No public signature changed and no capability bit was added, so the notes below are behavioural.

### 1. A host's own MIME type on the macOS clipboard

The feedback proposed carrying a custom type by writing the **MIME name** as the pasteboard type.
On a real Mac that assumption does not hold: a macOS pasteboard type is a **UTI**, and
`NSPasteboardItem setData:forType:` **refuses** `application/vnd.…+json` — AppKit logs "not a valid
UTI string" and the write is simply lost. The name-preserving channel is the older
`NSPasteboard declareTypes:owner:` / `setData:forType:` / `dataForType:` triple, which accepts any
type string and round-trips it byte for byte. The **cocoa** and **objc2** backends now both use it,
so `set_contents_with_type` / `has_format` / `get_contents_for_type` negotiate by name on macOS.
The same pass fixed `has_format("text/plain")` and `has_format("text/html")`, which had answered
`false` on macOS for the whole 2.x line.

### 2. Display enumeration on macOS — and an id-space defect only a real machine shows

`displays()` now reads the real screens (`Display { id, bounds, work_area, scale, is_primary }`,
with `id` the `CGDirectDisplayID`; measured on the verification host as one 1710×1112 screen at
`scale = 2` whose work area is contained in its bounds), `display_of_window` answers which screen a
window is on, and `display_generation()` is derived from the current configuration so a host can
compare it across frames.

`display_of_window` also exposed a defect the cross-compiler could not see: it read the cocoa
`handles` map with the **widget-registry** id, while that map is keyed by the **platform** id, so it
answered `None` for every real window. It now translates first, mirroring the Linux and Windows
backends. The same round repaired a compile regression an earlier round had introduced:
`--features mini,cocoa-legacy` and `--features mini,macos` failed with six `E0425`/`E0433` over a
missing `compat::Vec`.

### 3. A cocoa session that ticks to its deadline

The cocoa frame heartbeat was installed **per window**, so a session with no window never ticked and
a session whose window closed kept a run loop busy servicing timers — which `-[NSApplication stop:]`
alone does not interrupt (it sets a flag the loop only reads on its next return from
`nextEventMatchingMask:`). The heartbeat is now process-level, installed once by `run()` before
entering `-[NSApplication run]`, and `quit()` posts an `NSEventTypeApplicationDefined` event after
`stop:` so the loop wakes and observes it. Measured: a bounded session with a window ends one frame
after its deadline (0.417 s, down from 2.186 s), a self-scheduled one at 0.303 s, and a session with
no window at 0.306 s — where before it never ticked at all. The process still has exactly one frame
driver.

### 4. The cocoa window had no window-level painter

Opening a cocoa window produced a blank white sheet: `create_window` installed a plain `NSView` as
the content view, and `draw_rect` only ever called `render_frame_cached(widget_id)` — one widget.
Ordinary `create_*` controls are tree nodes, not mounted surfaces, so nothing painted them. This was
not new: `docs/log/archive/log-20260930-3.md` recorded "macOS cocoa / objc2 have no window-level
painter", and the 2026-10-03 fix gave the painter to **objc2 only**. cocoa now has the same shape —
a window canvas kept in a side table **separate** from `mounted_views` (so
`resize_surface`/`unmount_surface` cannot tear down a window), `draw_rect` routing a window canvas
through `render_frame_tree`, and `invalidate_surface_impl` resolving a repaint on a window (or any
control inside it) to that window's canvas, without which a library-side `request_repaint_subtree`
request lands nowhere. The measured window frame is 1 276 800 bytes with 319 200 non-white pixels and
138 distinct RGB values; `tests/window_tree_paints_visible_controls_test.rs` is 5/5.

The honest answer to "does every platform show a window?" is **no, not by one path**. The four
desktop window backends (Linux/GTK, Windows, macOS cocoa, macOS objc2) paint the whole tree; the
**host-pull** backends (Android, iOS, HarmonyOS, Wayland, WASM) paint only a surface the host
explicitly mounted, because the C ABI exposes `rw_render_surface_frame` (one widget) and no
whole-window entry. Adding one is a separate ABI change and was not attempted.

### 5. Three items verified on the machine, with no code change

The shared watcher classifies a deletion as `ChangeKind::Removed` (asserted end to end against a real
directory/file lifecycle — the same assertion Linux makes, so the host does not fork by platform);
the external-handler query reads `PATH` without spawning anything; and a cross-thread `quit()` is
recorded and honoured by the loop thread.

### 6. Documentation: the plan index had stopped describing the directory

`docs/plans/README.md` is the one place a reader learns which plan is what, and it had drifted: it
said the directory held **14** `.md` files while its own reproducible check printed **13** and the
directory holds **16**; `blue25.md` / `blue26.md` / `blue27.md` (all closed) appeared in neither the
plan table nor the archive table; and `research-icons.md` — the evidence file `blue25.md` §6 and
`blue27.md` §19.6 are built on — was absent from the reference table. All four are now indexed with
their real status, the counts are corrected, and the reason `blue25`–`blue27` stay in the root rather
than moving to `archive/` is recorded: `src/render/path/parser.rs`,
`src/render/path/flatten.rs`, `src/widget/icon_registry.rs` and `tools/check_icon_licences.sh` cite
them **by path**, so moving them would create dangling references rather than remove one.

Two smaller drifts in the same pass: `FUTURE.md` marked ITEM 5b (the cocoa off-main-thread crash)
unchecked while its body already said **Fixed 2026-09-11**, and the index's recitation of
`FUTURE.md` read "8 项中有 2 项已关闭" against a file of 12 items (now 6 closed). The third-round
macOS log had been written to `log-20262016-2.md`, a date no calendar produces; it is now
`log-20261016-3.md` (the third round of 2026-10-16, after `-1` and `-2`) with every reference
updated.

## 2.8.6 (2026-10-13) — One icon contract, and a composite fill that finally respects a hole

The icon system had every part a contract needs except the contract: a bundled token drew through
one code path, a host-registered name through a second, a file icon through a third, and a per-item
icon in a collection through four more — each with its own idea of what "fit the icon into this box"
meant. Underneath, the software backend filled **one polygon per contour**, so every outlined icon
that has a counter (`info`, `settings`, `mail`, `star`, …) was drawn as a solid disc: the inner ring
was painted over instead of cut out, and had been for the whole 2.x line.

This release unifies the content, the fill and the entries, and keeps every old entry point working.

### 1. A composite fill, so a counter is a hole

`render::CompoundPath` packs several closed contours into one command, and
`RenderContext::fill_path_non_zero` fills them with the **non-zero winding rule** — the same rule the
glyph rasteriser already used, which is why the icon side had been the odd one out. The command is
carried through the immediate software backend, the SVG backend (one `<path fill-rule="nonzero">`
instead of N `<path>` elements) and the independent WGPU command set.

Two consequences beyond correctness: an icon is now **one** render command instead of one per
contour, and the fill reuses a bounded intersection buffer instead of allocating per scanline. The
old `draw_path` keeps its per-polygon semantics for every existing caller.

Evidence, not assertion: `tools/icon_census.txt` now measures the **painted pixels** and the number
of opaque runs the middle scanline crosses (a ring crosses it twice or more; a solid disc once), and
`tests/icon_census_test.rs` adds C5 (the four named ring tokens must not paint their interior) and
C6, which checks every token's every pixel against an **independent crossing-number oracle** written
in the test. Both were shown to go red against the old per-contour fill before going green.

### 2. One content model, one shared measurement

* `IconSource::{Builtin, StaticGeometry}` — a widget stores *resolved content*, so an icon it was
  given directly does not need a name, a registry slot, or a file.
* `IconRef` — the borrowed view used for one measure/paint, so nothing is cloned per frame.
* `IconSpec::{Builtin, Resource}` — the persistable description, which unlike `IconSource` can cross
  a document boundary. `IconResourceResolver` is the host seam that resolves a project resource id;
  without one, a resource descriptor is refused rather than guessed at as a path.
* `SharedIconPixels` — an `Arc`-shared, validated RGBA8 handle. Moving an owned image in takes its
  buffer; cloning the handle clones a pointer. The image cache hands out the entry it already holds,
  so an icon costs no decode and no copy.
* `measure_icon` / `validate_icon` / `paint_icon` — the measurement, the size-independent validation
  and the draw. All three read the same `glyph_box` fit rule (square, `contain`, centred), which is
  what makes "the box I reserved" and "the glyph I drew" the same box; `IconPaintError` and
  `IconPaintOutcome` keep an empty slot, an unsupported source and a backend refusal distinct.
* `fit_image_into` is the one aspect-preserving rule for image content, shared with the legacy
  `Image` icon slots so the two cannot disagree.

The registry keeps its documented role: a 16-slot **legacy name adapter**, now with a detailed
`try_register_icon` refusal (`IconRegistrationError`) beside the `bool` wrapper. A directly supplied
geometry does not occupy a slot — asserted with every slot full.

### 3. The entries adopt it, keyed by real identity

`Button`, `ToolButton`, `Action`, `MenuButton`, `FAB` and the standalone `Icon` publish a typed
`icon_source` property beside their legacy one: the newest explicit set wins, a source with no
document form is **refused** on read (never reported as "no icon", which a round-trip would then
erase), and a resource descriptor is refused without a resolver.

Collections address per-item icons by the identity their item type actually has, not by position:
`Chip` by its host id, `DropdownMenu` by `DropdownItem::value`, `MenuButton` by `MenuItem::id`, and
`PieMenu` by a new stable `PieMenuItem::id` (so an insert no longer re-points an icon at a different
item). `Chip`, `DropdownMenu`, `MenuButton` and `PieMenu` also publish their items as **record rows**
so a document can read every item's typed icon; those rows are read-only where a row cannot express a
nested `submenu`/`children` or a recomputed pie angle — a write is refused with a named reason rather
than silently dropping a subtree.

### 4. Profile and platform boundaries are declared, then checked

* `icons` is still opt-in, and the opt-in gate now covers `embedded,icons` — a combination that did
  not compile, because the bundled outline table arrives with `icons` while the runtime registry
  belongs to the unstripped widget set and one `cfg` had been serving both.
* The Windows and macOS platform backends now compile on the **stripped** device profiles: their
  modules had been authorized correctly while their callers still referenced widget-tree symbols
  (`widget::runtime`, `super::canvas`, the AppKit input delegates). `tools/check_profiles.sh` can also
  run the Windows target off Windows now, by arming `cc-rs` from an `xwin` SDK splat — the step had
  been silently skipping, which is how hundreds of lines of Windows backend code went unbuilt.
* `native_menu_item_icons_supported()` answers whether the platform's **native** menu bar can present
  an icon, and `WindowHandle::new_menu_item_with_icon` consults it: an unsupported presentation is
  reported and the item keeps its text, instead of the icon being dropped and the row looking exactly
  like one whose icon failed to load. No desktop backend claims support yet — the OS image handle's
  update, destroy, DPI and threading behaviour has to be verified first — and the query is what makes
  that a statement rather than an omission. Window/installer icons keep the §13 file-path contract.

### 5. The Node binding: loadable everywhere, and its icon contract is gated

The binding was ported from `ffi-napi`/`ref-napi` to **koffi**, which ships prebuilt binaries: Node 16,
18, 20, 22 and 24 each pass the probe (17 checks) with no compiler involved, where the old dependency
could only be built against Node 16. The port came with four real binding defects fixed — a `BigInt`
argument the old ffi layer rejected, widget ids collapsing through `Number()`, a freed out-slot pointer
that aborted the *next* call, and a second `ref-napi` copy that core-dumped the process.

Two host-assumption defects were also fixed: the gate and the loader both hardcoded `librust_widgets.so`,
which never exists on macOS (cargo writes `.dylib`), so the gate rebuilt the library every run and then
failed to load it, and a macOS consumer could not load a locally built library at all.

### 6. Verification, and what it costs

New or extended gates: `tools/check_icon_entry_contract.sh` (every published owner must refuse a
non-persistable source; every item setter must reach a draw; every collection is either a record
channel or a **named** index-only exception; the token vocabulary is closed; the inventory in
`tools/icon_entry_inventory.txt` is regenerated and diffed), `tools/check_node_icon_contract.sh`,
and `tests/icon_allocations.rs`, which now reads a recorded U0 baseline
(`tools/icon_allocations_baseline.txt`, 22–279 allocations per draw before this work) and asserts
the current steady state of **zero** allocations per draw across whole frames. The SVG snapshots and
the census were regenerated, and the gate cache no longer hashes a 1 GB download cache it never read
(one gate step's key cost measured 8.6 s → 0.13 s).

### Source-compatibility notes

* `CapabilityValue` and `PropertyValueKind` gain an `IconSpec` variant, so a downstream `match` on
  either enum needs an arm. Same for `IconRegistrationError`, `IconPaintError`, `IconPaintOutcome`
  and `IconLoadOutcome` (all newly public).
* `IconItemError` is `Clone` rather than `Copy`, because it now carries string identities
  (`UnknownItemId` / `DuplicateItemId`) alongside the numeric ones.
* A submenu row no longer draws its shortcut: the trailing column is shared with the arrow, and
  nothing enforced "at most one of them" — an entry given both drew them on top of each other. The
  arrow wins (`Menu::row_shows_shortcut`), because hiding the arrow makes the subtree unreachable.
* Every legacy entry point keeps its signature and behaviour: `set_icon(&str)`, `set_icon(Image)`,
  `register_icon`, the text `icon_text` fields, and the emoji/symbol fallback in the navigation
  collections are unchanged.

## 2.8.5 (2026-10-12) — The designer contract: a schema that says what the parser does, and an identity map that admits when it cannot

Backward compatible for every public signature: this release only *adds* public items (a layout
schema, a command schema, a tree index, a CSS trace, a resource seam, target facts) and tightens
three paths that previously answered quietly —

* an out-of-range constrained property is now **refused** at the contract layers instead of applied,
* a declarative `"orientation": "column"` now means Vertical for `splitter`, as it already did for
  `flow` and `wrap` (the schema accepted the token and the splitter arm read it as Horizontal),
* the repository now passes its own `cargo fmt --all -- --check` gate.

Most of this release is the upstream-contract work planned in `docs/plans/blue26.md` for the Rustage
designer, so several of the sections below describe new *describable* surface rather than fixed
defects. The per-item evidence — including the reverse-injection proofs that each new gate can
actually fail — is in `docs/log/archive/log-20261011-1.md`.

### 1. One validator behind the three paths that write a property

`crate::widget::capability::types` publishes `validate_constraints` / `validate_property_value` as
the single implementation of "is this value inside the constraint the control declared", and both
the JSON loader and the Rust generator now call it. `apply_widget_property` refuses an out-of-range
value with the property name and the reason and logs it, instead of writing a value the control
would have to rewrite; `emit_node` reports a value the schema refuses as a `GenerationGap` instead
of emitting a `.prop(..)` call that was certain to be rejected. `ProgressCircle::set_value` still
clamps — the control's own behaviour is unchanged; it is the *contract* layers that now refuse. The
`Constraint` documentation was corrected to say that it is declared only for properties whose
control really bounds them, and that the validator's answer is always "refuse, and name the bound".

### 2. A collection property is a typed record list, not a JSON string

`crate::widget::capability::records` adds `RecordValue`/`RecordList` (an ordered, id-keyed list of
named-field records) with its declared `RecordSchema`, and `CapabilityValue::Records` carries it.
`chip.items` is the first property published this way — the chip's item list was previously reachable
only as a `set_items` *command*, whose argument the property API could not carry, so a document's
`"items": [{ "id": "a", "label": "A" }]` was **silently dropped**: `ProjectNode::scalar_properties`
skips arrays and nothing else looked at the key. It now travels end to end — the JSON loader, the
generated program, the C ABI (`RW_VALUE_RECORDS`) and the designer manifest all read and write the
same array-of-objects form.

What the type guarantees, and why each is a decision rather than a detail:

* **Identity is a field, not a position.** `RecordSchema::id_field` names the field an item's identity
  lives in, so `RecordList::move_item` (a row move) and `RecordList::move_field` (a column move) both
  leave every id untouched, and a selection, scroll anchor or pending edit survives a reorder.
* **A malformed list is refused with the record and the field named.** `validate_against` checks the
  whole list — required fields, unknown fields, per-field kinds, an empty id where one is required, a
  duplicate id where ids must be unique — before any item is replaced, so a refused (or withdrawn)
  update has nothing to roll back.
* **The library holds no business state.** A `RecordList` is a value the caller owns.

### 3. The declarative layout schema describes what the parser actually does

`crate::json` now re-exports a layout schema: `LAYOUT_KIND_SCHEMAS`/`layout_schema_for_type` (every
type token and alias with its parameters), `CHILD_ATTR_SCHEMA`/`validate_child_attrs`, and
`validate_layout_object`, which reports an unknown key, a wrong type, a value the parser would drop,
and a placement key a non-grid layout ignores. A parameter the constructor cannot honour is
reported as dropped rather than presented as working.

The axis tokens an `orientation` field accepts are now a **single list** read by both the schema and
the parser. `splitter` carried its own narrower match (`"vertical" | "v" | "V"`), so `"column"` passed
the schema's check and came back Horizontal — a document that validated cleanly and laid out along the
other axis. `splitter`, `flow` and `wrap` now agree on every token, and a test asserts the two readers
accept exactly the same set, in both directions.

### 4. Commands describe their payload, derived from the control

`crate::widget::capability::command_schema` publishes a typed description per command: its
signature (`Nullary`/`OneValue`/`Composite`/`Range`), its effect class, and for a composite payload
its arity and element type. A composite payload's shape is derived from the control's *own*
property list — a slider and a dial take `(i32, i32)`, an arc and a meter `(u32, u32)`, a
`range_slider` `(f64, f64)`, the code editor's cursor `(u32, u32)` — so a command cannot advertise a
shape its control does not have, and a payload that is genuinely not homogeneous reports `None`
rather than a shape that would not round-trip.

### 5. The view index records identity honestly

`crate::view::TreeIndex` (re-exported from `crate::view::identity`) is a read-only key → `ObjectId`
map for a mounted tree. A key claimed twice under the same parent is now mappable to **neither**
claimant and is reported through `duplicate_keys()`. A control that fails to materialise is not
indexed, a replaced control is a new identity, and two engines index their own trees — so a stale
index cannot answer for a node that no longer exists. `ObjectId` is deliberately not a persistent
node id; the key is.

### 6. Target facts keep the captured triple and the reader in step

`crate::widget::capability::target_facts` reports `TargetSpec`/`TargetProbe` — profile, target
triple and verification level — so a host can tell "queryable in this build", "verified by a real
build" and "unknown" apart instead of assuming a desktop answer holds for `mini`. The build script's
triple list is the single declaration, covering the hosts, the iOS device and simulator targets, the
three `*-unknown-linux-ohos` targets, the Android ABIs and wasm32; a test asserts the reader's arms
still agree with it, so a missing or misspelled arm fails the suite rather than degrading to
`"unknown"` in silence.

### 7. A CSS cascade trace that reports what apply cannot honour

`crate::style::css_trace` exposes a read-only `trace_cascade` over caller-described sheets — an
unsaved editor buffer and a registered sheet are treated alike — returning the winning declaration
per property with its selector, sheet and priority, and noting `UnparsedSelector`, `UnknownProperty`
and `InvalidValue`. It reuses the crate's parser and `apply_declarations` instead of restating the
cascade, and a declaration the apply path cannot honour is not counted as a winner.
`CssParser::parse_rules` is public so an inspector can run that same parser.

### 8. A logical resource seam for a designer's asset names

`crate::asset::resource` adds a platform-independent `ResourceId` (backslashes normalised, repeated
separators collapsed, a `..` segment refused), a `ResourceSource` trait whose `contains` and `get`
are separate so resolving a name need not produce bytes, an `EmbeddedSource` for a static package's
table, and a `ResourceResolver` that refuses an id two sources claim (`Ambiguous { claimants }`)
rather than letting registration order decide, with an explicit `resolve_preferring` for the
"override directory" case. The existing entry points stay path-keyed and are byte-content-keyed
underneath, so an embedded resource and a file with the same bytes still share one decode.

### 9. Verification and tooling

`render::text::bidi` gains regression cases for Arabic, mixed-direction lines, long lines, a missing
face and per-row wrapping (the probe found the engine already correct, so this adds coverage, not a
fix). The repository now satisfies the `rustfmt.toml` it already committed, which is what the CI
`quality-gates` job's `cargo fmt --all -- --check` asks for. The blur-cost test no longer compares
single timings: it interleaves the two radii and takes the minimum of five samples, and its
threshold is anchored on measured values (a sliding window costs ~2.9x, a recomputed one ~16.4x),
so a busy machine cannot read a working blur as broken.

## 2.8.4 (2026-10-10) — Verification pass: pointer-gesture ownership, end-to-end touch cancel, and theme fonts everywhere

Backward compatible for every public signature. This release closes gaps that a full source
re-verification of every item in `docs/issues/issue-20261008.md` uncovered — places that had been
*marked* fixed but were not, or were only half-wired.

### 1. A pointer release now returns to the control that was pressed

`dispatch_pointer_event` resolved every release against the pointer's *current* position, so a press
that dragged off a control and released elsewhere never reached that control. Its own press latch
(`grabbed`/`pressed`) stayed armed, and a **later, unrelated** release on the control could fire a
spurious `clicked`. The router now takes pointer capture on a press, delivers the following moves and
the final release back to the pressed control, and drops the capture when the gesture ends (a fresh
press re-targets). `Event` gains `starts_pointer_gesture` / `ends_pointer_gesture`.

### 2. A cancelled touch is no longer reported as a completed one

The internal `touch_cancel` event and its consumers already existed, but no backend produced it:
Linux (both the canvas and the window), macOS and Harmony still normalised `TouchCancel` to a bare
`TouchEnd`, so a system-withdrawn contact could still activate a control or commit a stroke. Each of
those backends now emits the cancel event. Windows' `TOUCHINPUT` carries no cancel flag, so it
honestly does not synthesise one.

### 3. Theme font and user text scale reach every ordinary control

The `effective_font` / `role_font` helpers were only partially wired. `textarea`, `textedit`,
`rich_edit`, `dropdown`, `tag_input`, `keyboard`, the `time_edit` clock face, `tab_bar`, and the
view/special/display widgets (`data_grid`, `grid_table`, `table_widget`, `tree_table`, `tree_view`,
`list_view`, `virtual_list`, `virtual_table`, `image_gallery`, `arc`, `color_picker`, `diff_viewer`,
`gantt_widget`, `timeline_widget`, `terminal_view`, `bezier_curve_editor`, `message_box`) now draw and
measure with the resolved theme font, so a custom face or a scaled body font reaches their text.

### 4. Python packaging

`bindings/python/setup.py` invokes `cargo` through `subprocess.run([...], cwd=project_root, check=True)`
rather than a shell string (a checkout path with spaces or shell metacharacters no longer breaks or
alters the build), and its distribution `url` now points at the real repository.

### 5. Lint and cross-target cleanliness

`cargo clippy --all-targets -- -D warnings` is clean on the host and on the OpenHarmony target; the
HarmonyOS cross-target gate (`tools/check_harmony_cross.sh`) passes all six steps, including a real
link of the ArkUI XComponent bridge against the SDK's `libace_ndk.z`.

## 2.8.3 (2026-09-30) — The Window Paints Its Own Controls Again: desktop resize, a real HarmonyOS input bridge, and one cross-platform layout contract

Backward compatible for every public signature; one new public accessor and one new module are
added. The theme of this release is **the library owns its pixels, so it must own the path that
puts them on screen** — and its own tests must measure that path rather than a neighbouring one.

### 1. Windows painted a blank board: `WM_PAINT` asked the wrong painter

`paint_window_tree` called `render_frame_cached`, whose chain bottoms out in `render_frame` — a
function that draws **one** widget and never walks `direct_children_of`. On the self-drawn
architecture an ordinary control (`create_button`, `create_label`, …) has no native control and is
not a mounted surface either, so the window's own painter is the *only* thing that can draw it.
The result was the window's background and chrome blitted over an otherwise empty client area.

The arm's own comment claimed the opposite — *"both call `render_frame_tree`, which walks the
window's child list"* — which is how the defect survived review. The Linux backend's `connect_draw`
painter has always called `render_frame_tree`; Windows now does too.

**Why the suite was green anyway:** `window_tree_paints_visible_controls_test.rs` called
`render_frame_tree` *directly*. It measured the function, not the wiring. Two tests now pin the
contract from both sides — that the per-widget painter must **not** reach the children (which is
what makes the choice a real decision), and that the tree painter must.

The size-keyed cache the old call took is dropped deliberately: a stale frame is a wrong picture,
while re-rasterising is only slow.

### 2. Windows never re-ran a layout the *user* asked for

The `WM_SIZE` arm resolved the window with `widget_id_by_native_handle` — the **platform** id — and
passed it to `crate::queue_resize_trigger`, which validates against `is_mounted` on **registry**
ids. Every other message in the same procedure (`WM_KILLFOCUS`, the mouse arms, `paint_target_for`,
`WM_CHAR`) performs the second hop through `window_widget_for`; this arm did not.

Both id spaces are allocated from small integers, so for a single-window application they coincide
and the mistake is invisible — which is why it lived this long. When they differ, the resize is
refused and the `false` return was discarded, so it failed **with no output at any log level**. It
now uses the two-hop helper and warns when the backend refuses.

### 3. Resize re-layout ignored the device context on every platform

`apply_window_layout` — the one place a top-level control's placement is decided — called
`Layout::update`, which carries no `LayoutContext`. The three layouts that honour a context
(`BoxLayout`, `FlexLayout`, `WrapLayout`) therefore laid the window's own children out with
unscaled gaps and no minimum-touch floor, while the *same* layout nested inside a
`CompositeBuilder` scaled correctly. Both the window path and the panel recursion now call
`update_with_context`. The ten layouts that do not override it inherit the trait default, which
forwards to `update`, so nothing else changes.

New `WindowHandle::layout_context_scale()` publishes which scale the last pass ran with — the fact
a host diagnosing "my layout ignores the text-size setting" actually needs.

### 4. HarmonyOS: the XComponent bridge was bound, wired, and delivering nothing

`set_mounted_widget` had **zero production callers** — only its own unit test. Every input callback
in `xcomponent.rs` opens with `mounted_widget() else { return; }`, and that is the bridge's own
record, written only by that function. So `bind()` registered its callbacks successfully, reported
success, and then dropped every touch, mouse, hover, key, focus and blur on the first line.
`Platform::mount_surface` now informs the bridge, and `resize_surface`/`unmount_surface` follow.

Three more closure items in the same bridge:

| Item | Was | Now |
|---|---|---|
| Key modifiers | hard-coded `0`, so no Ctrl/Shift chord could fire | bound `OH_NativeXComponent_GetKeyEventModifierKeyStates` (`@since 20`), with the ArkUI→widget bit mapping written out — the two disagree (`CTRL=1,SHIFT=2` vs `SHIFT=1,CTRL=2`), so passing the word through would swap Control and Shift |
| Hover-leave position | passed `surface_offset()` — the component's origin in the *ArkUI* tree — as the pointer point, which hit-tests in the *widget* tree | the last position the mouse arm saw; an unrecorded one means the pointer never entered |
| Accessibility | advertised in the module doc, unbound and uncalled | new `HarmonyAccessibilityBridge` over `ArkUI_AccessibilityProvider` (`@since 13`), plus `SetNeedSoftKeyboard` (`@since 12`) so a text control raises the on-screen keyboard |

`capabilities().accessibility` now tracks the same `cfg` as the method that backs it. `ime` stays
`false` on purpose: key input and a soft-keyboard request are not an input-method **client**, and
over-claiming is the one direction a capability flag must never err.

The accessibility bridge deliberately does **not** register the provider's query callbacks — those
must answer over C callbacks that cannot name Rust types, and a provider that can only answer "not
found" is worse than none, because the service would treat it as authoritative.

### 5. The HarmonyOS bridge became testable on any machine

`build.rs` emitted `-lace_ndk.z` for **every** target. That library exists only in the OpenHarmony
sysroot, so *any* host `cargo test` failed at link — meaning nothing under `src/platform/harmony/`
could be unit-tested anywhere, including CI. The link directives are now emitted only for
`target_env = "ohos"`, and the FFI declarations and call sites are gated to match, so
`--features "harmony xcomponent"` on a host is a configuration that compiles, runs its tests, and
whose bridge is honestly inert.

Five accessibility tests now run that previously could not run at all.

### 6. One residual gap, in the same class, closed by a new gate

`src/lib.rs` gates the whole `bindings` module on `any(desktop, jni, mobile-api)`.
`rw_harmony_bind_xcomponent` lives there, so a build with `xcomponent` but **no device profile**
compiled the bridge out entirely and linked no `libace_ndk.z` — while still succeeding. The
HarmonyOS cross gate now builds the bridge for all three linkable ABIs and asserts three things:
`libace_ndk.z.so` is a `NEEDED` entry, the `OH_NativeXComponent_*`/`OH_ArkUI_*` references exist,
and the C entry point is **exported**. All three pass with 42 bound symbols.

Found by the gate rather than assumed: an earlier reading of "21 symbols" had come from a
different feature set.

### 7. Other cross-platform fixes

| Fix | Where |
|---|---|
| `--features harmony xcomponent` needed a device profile for the bridge to have an entry point | `tools/check_harmony_cross.sh` |
| `mobile.rs::run()` logged and never drained, so a queued resize was delivered to nobody | `src/platform/mobile.rs` |
| `embedded` popped each trigger and discarded it while still counting it as dispatched | `src/lib.rs` |
| Wayland attributed every `xdg_toplevel` configure to one overwritten slot, so a second window stole the first's resizes | `src/platform/wayland/platform_impl.rs` |
| `set_widget_text` never requested a repaint, unlike every sibling setter | `src/control_backend/custom/` |
| `window_hwnd_for_widget_id` fell back to `unwrap_or(id)`, so an unassociated registry id could invalidate a different window's `HWND` and report success | `src/platform/windows/mod.rs` |
| Attaching a window's host object did not request a repaint, leaving the empty frame the host had already drawn | `src/control_backend/custom/` |
| `RenderFrame` for an unresolvable size was dropped with no diagnostic | `src/app/handle.rs` |
| `TouchPhase` was dead in a `gtk-native` build without `touch` | `src/platform/linux/canvas.rs` |
| Python and Node bindings were missing `rw_dispatch_pointer_event` and `rw_dispatch_event_to_widget` — the only entry points for a host that owns its own event loop | `bindings/` |

### Verification

| Check | Result |
|---|---|
| `cargo test --lib --features desktop` | 6429 passed; 0 failed |
| `cargo check` × {desktop, tablet, mobile, embedded, mini} | all pass, 0 warnings |
| `cargo clippy --lib --features desktop -- -D warnings` | 0 warnings |
| Windows cross `cargo clippy -- -D warnings` | 0 warnings |
| Wayland `cargo clippy -- -D warnings` | 0 warnings |
| `cargo test platform::harmony` (host, `xcomponent`) | 22 passed |
| `tools/check_android_cross.sh` | 4/4 ABI |
| `tools/check_harmony_cross.sh` | all pass; 3 ABIs link `libace_ndk.z.so` with 42 symbols |
| `tools/check_abi.sh` | 142 `rw_*` functions |
| `tools/check_binding_symbol_coverage.py` | 143 symbols, all bindings |
| `tools/check_profiles.sh` | all profile checks passed |

**Honest boundaries.** There is no Windows, HarmonyOS or Apple host on the machine this was
developed on, so the Windows and HarmonyOS fixes rest on cross-compilation plus line-by-line id and
call-path tracing, **not** on runtime evidence. macOS was not touched, and `grep render_frame_tree
src/platform/macos*/` finds zero matches: like Windows before this release, macOS has no
window-level painter, so a control that is not mounted as a surface will not appear.

## 2.8.2 (2026-09-28) — The SVG snapshot tells the truth again: fonts, icons, alignment, and a gated gallery

Backward compatible for every public signature; one new public helper is added. The theme of this
release is **the snapshot is a picture of the control, not of the renderer's shortcuts**. Three
classes of defect made `snapshots/svg/` disagree with the pixels, and each is now closed at its
root rather than patched per control.

### 1. The `desktop` profile carried no vector font, so every snapshot was bitmap

`snapshots/svg/` is exported with `--features desktop`, and that profile listed **no `fonts-*`
feature** — so the SVG backend's outline branch was compiled out and every glyph fell through to
the `font8x8` **bitmap**. `button.svg` rendered as `M96 53h1v1h-1zM97 53h1v1h-1z…` (one 1×1
rectangle per set bit) while the same build's rasteriser reported `source=Open Sans ink=Coverage`.
The file and the pixels disagreed about which control they described.

Fixed by moving the font/icon payload into the **device profiles** (`desktop`/`tablet`/`mobile`),
leaving the *sized* profiles (`embedded`/`mini`) free of it, and inverting the two opt-in gates to
match. `default` reaches the payload through `desktop`, so a plain `cargo build` and the snapshot
exporter finally render the same control.

### 2. Sixteen — then five more — controls drew a Unicode *symbol* where they meant an icon

A control that wanted a tick, a chevron or an arrow called `draw_text("▼")`. No bundled face
covers the Geometric Shapes / Arrows / Dingbats blocks, so each fell through the outline path to an
8×8 **bitmap**, and the character carried no geometry contract for any test to assert on.

Fixed with an `IconName` outline at every site. Two shared free functions are the mechanism,
reexported at `crate::widget`:

| Function | Use |
|---|---|
| `draw_icon_at(ctx, rect, color, name)` | paint an `IconName` outline into a rect |
| `draw_icon_centered(ctx, box, side, color, name)` | a centred square inside a control's box |
| `draw_icon_named(ctx, rect, color, name)` | resolve a **host string** to an outline, returning `false` when it names no icon |

`draw_icon_named` is the new public helper. It closes the one remaining gap — controls whose icon
is a caller-supplied string (`BottomNavigationBar::add_nav_item`, `AdaptiveScaffold::add_nav_item`)
— **without** changing that API: a token like `"star"` now draws a real outline, a host-registered
name still draws the host's outline, and a legacy symbol string keeps the text path it always had.
The migration is a change a host opts into, not one this crate forces.

A new gate, `tools/check_icons_not_symbol_glyphs.sh`, scans every `draw_text` for a symbol-block
character so the class cannot return; it found two further sites (`action`, `menu_button`) the
moment it was switched on.

### 3. Three `RenderCommand`s were silently dropped by the SVG backend

`SetBlendMode` and `DrawConicGradient` were `// skip`ed, `Blur` emitted a `<filter>` **no element
referenced**, and a conic gradient was silently **downgraded to a linear** one — a wrong picture
rather than a missing one. `BoxShadow` drew at twice the software backend's alpha and with a
rounded corner the rasteriser never draws.

All four now emit their equivalent, and a compile-time-plus-runtime test
(`every_render_command_variant_reaches_the_svg_backend`) makes a newly added variant fail the
build until the backend handles it. A separate case — a glyph that *is* covered but whose outline
clips away in a narrow cell — used to fall back to a bitmap letter inside a vector word; it now
draws nothing, which is what the rasteriser draws.

### 4. Content alignment for every content-bearing control

Twenty-one controls took a new `alignment` property (`left` / `centre` / `right`), resolved through
one shared coercion helper so the accepted set and its spelling cannot drift. Table families are
deliberately excluded: column alignment is a column-model concern, not a per-control one.

`list_box` was rebuilt on the `list_view` pattern while adding it — its current row had been
white-on-white, its colours hard-coded and theme-blind, and it had no hover, no truncation and no
content inset.

### 5. `control.md` is now a multi-column gallery

The generated gallery listed one control per section as two **stacked** images, which put a
screenful between any two comparisons in a page whose whole purpose is comparison. Each family is
now a table — `控件 | 深色 | 浅色` — one row per registry name, 188 rows across 17 families, and the page
fell from ≈1500 lines to 360. The snapshot gate counts rows instead of headings for the same check.

### Verification

```
cargo test  --no-default-features --features desktop --lib   → 6145 passed / 0 failed
cargo clippy --all-targets --no-default-features --features desktop -- -D warnings → 0 warning
five profiles (desktop/tablet/mobile/embedded/mini)          → all Finished
tools/check_svg_snapshots.sh        → checked=188 skipped=0 failed=0
tools/check_icons_not_symbol_glyphs.sh → passed (with reverse injection)
tools/check_icon_data_is_opt_in.sh / check_font_data_is_opt_in.sh / check_icon_licences.sh → all pass
```

`snapshots/svg/` holds no 8×8 text-bitmap run in any file, on either appearance.

## 2.8.1 (2026-09-28) — Disabled-state contrast, a Cupertino collapse, and signature-pad fidelity

Backward compatible for every public signature. This release is **defects removed from paths that
were reachable but never measured**, plus the shared primitives that make the fix structural rather
than a per-control patch. Two of the three defects below were invisible to the rendering census,
because the census draws every control **enabled** — so each is pinned by a new pixel-level probe
rather than by a snapshot.

**New on `BaseWidget`:** `disabled_ink_on(ink, surface)` and `disabled_surface_near(surface, window)`.
They are deliberately two names and not one configurable weight: ink recedes by stepping **toward**
its surface's contrast colour, a fill by stepping **toward the page**. Applying the ink rule to a
fill does the opposite of what it says — measured on `masked_edit` at `8.16:1` disabled against
`1.95:1` enabled, i.e. the disabled state painted *more* prominently than the enabled one.

### 1. A disabled control could be less legible than an enabled one — and sometimes more prominent

The crate carried **three contradictory disabled mechanisms**, and the newest one's own documentation
already named the others as the defect it replaced:

| Mechanism | Behaviour | Light-appearance contrast |
|---|---|---|
| `Color::DISABLED_FOREGROUND` (`rgb(153,153,153)`) | appearance-blind | **2.48:1** |
| 20 local blend weights (`0.15`–`0.50`) | per-control | 1.41–3.88:1 |
| `dimensions::DISABLED_VEIL_ALPHA` (`0.55`) | relative to the surface | **4.57:1** |

`0.55` is not arbitrary: it is the smallest weight that clears the 4.5:1 body-text floor on **both**
appearances (`0.50` gives 3.88:1 on the light one).

Fixed, each measured on the painted picture:

| Control | Defect | Before | After |
|---|---|---|---|
| `collapsible_pane` | panel blended half-way toward its own ink | 1.03:1 / 1.65:1 | 5.03:1 / 4.58:1 |
| `app_bar` | fixed `DISABLED_FOREGROUND` for title, rule and action | 2.48:1 (light) | 4.57:1 |
| `navigation_drawer` | panel stepped toward ink | 1.13→**5.73** (more prominent) | 1.24→1.14 |
| `search_bar`, `masked_edit`, `search_box`, `tag_input` | field blended toward a fixed white | 1.95→**5.15** | 1.95→1.29 |
| `floating_label` | fixed `rgba(180,180,180)` | below the floor on light | derived from the field |
| `image_gallery` | disabled placeholder dimmed to a local `0.38` | 3.56:1 / 2.63:1 | 5.91:1 / 4.57:1 |

A further fourteen controls used the **inverted** shape (`ink.blend(&surface, w)` — stepping the ink
half-way to the surface it sits on, which is by construction the lowest-contrast point between them);
all now derive from the surface by the shared weight. `DISABLED_FOREGROUND` itself is unchanged, and
remains correct where it is used — a chart series or a progress arc is a graphic **on the window**
(measured 7.37–8.96:1), not text on a panel.

### 2. `cupertino_navigation_bar`'s large title collapsed in one frame

`large_title: bool` was a hard switch driving four things at once — bar height (`96`↔`44`), title
point size (`34`↔`18`), and the title's x and y. iOS's signature large-title collapse was a
one-frame swap. It is now a `collapse: PropertyDriver` that `draw` reads as a fraction, measured
`88 → 62 → 44` across frames, and settling at exactly `44` so a settled bar stays byte-identical to
the un-animated one.

### 3. `signature_pad` polygonised a fast stroke

`extend_stroke` accepted a point when it was far enough away **by distance alone**, which cannot tell
"moving slowly, enough points already" from "moving fast, far too few". A stroke drawn quickly was
sampled once per input event, so every segment was a long straight edge: the pad recorded where the
pointer *was*, never where it *went*. Time is now a second dimension (`min_point_interval_ms`, default
10 ms, both a schema property and a C capability), and a gap wider than the pad's own resolution is
filled by interpolation — so a fast stroke and a slow one land at the same fidelity. Measured
`5 events → 4 segments` before, `5 events → 136 segments` after.

Timestamp source: the **OS monotonic clock**. The event payloads carry position, pressure and tilt
but no time, and a drawing surface must not acquire a network dependency for a value the OS already
provides — a network timestamp answers a different question (*provenance*, "when was this signed"),
which is the caller's to attach.

### Evidence

Each fix was verified by **reverse injection** — reintroducing the defect and confirming the probe
goes red — and the probes assert the quantity that was promised rather than a proxy:

* `tests/disabled_text_contrast.rs` — disabled text clears 4.5:1 on **both** appearances, on real pixels.
* `tests/disabled_surface_probe.rs` — a disabled surface is never more prominent than the enabled one,
  and a control it cannot measure is asserted **unmeasured** rather than silently skipped.
* `tests/image_gallery_disabled_probe.rs`, `tests/image_gallery_accent_probe.rs`.
* `tests/signature_pad_smoothness_probe.rs`, `tests/camera_preview_chrome_probe.rs`.

`camera_preview`'s active-viewfinder overlay was a sixth instance of the same class: eight hard-coded
near-whites that measured **1.13–1.47:1** against the light stage the theme actually resolves, while
the census rendered only the inactive branch and so never saw it. The overlay ink is now derived from
the stage.

### The icon set grows to 68, and adding one is no longer a six-place edit

`IconName` shipped 31 tokens. It now ships **68**, covering the icons a UI actually reaches for and
was missing: the `chevron_*` family (the disclosure triangle on every menu, combo box and tree
node), `folder` / `file` / `save` / `copy` / `print`, `undo` / `redo` / `cut` / `paste` /
`attachment` / `link`, `success` / `help` / `block` / `schedule` / `hourglass`, the transport
controls (`play` / `pause` / `stop` / `skip_next` / `volume_up` / `volume_off`), `sort` /
`bar_chart` / `calendar` / `table`, and `chat` / `call` / `send` / `notifications_off`.

Two changes make that maintainable rather than merely larger:

* **The token set is declared once.** `tools/icon_tokens.txt` is the single source of truth;
  `tools/gen_icon_names.py` generates the whole `IconName` type from it (the enum, `as_str`,
  `from_name`, `ALL`, `all_tokens`, `data`). Adding an icon used to mean editing six hand-written
  places — the variant, two match arms, two arrays and three separate `31` length literals — where
  missing one is a bug the compiler cannot see. It is now a two-line edit plus a generator run.
  `tools/gen_icon_data.py` reads the same list, so the data and the enum cannot disagree.
* **A host can register its own.** `register_icon(name, paths)` (and `register_icon_on_grid` for a
  source on a 24-unit viewBox) adds an icon the crate does not ship; it draws through exactly the
  same path a bundled one does. The built-in set stays a closed, tested vocabulary — the registry is
  the open extension point beside it, not a widening of the enum.

### Notes

* No snapshot changed: every fix is on a **disabled** or **un-censused** path. The probes are the
  evidence, and `snapshots/svg/` is unchanged for all 188 controls.
* The `icon_sheet` snapshots gain the 37 new icons; `tools/icon_census.txt` is regenerated and
  asserts every token draws ink and no two draw one picture.
* `docs/plans/blue23.md` is complete and archived to `docs/plans/archive/blue23.md`; its six
  tool references, one source doc-link and one `Cargo.toml` reference were updated with it.

---

## 2.8.0 (2026-09-28) — Material Symbols icon data, a real SVG-path renderer, and a defect sweep across the theme and capability layers

Backward compatible for every public signature. The release is mostly **defects removed from paths
that were reachable but untested** — 37 planned items plus 10 found while fixing them — and one new
default. Where something was removed it had zero consumers, and each removal is listed.

**New, on by default:** `icons` bundles the Material Symbols outlines and is in `default`, so a plain
`cargo build` draws the real geometry. It is deliberately absent from every device profile (a sized
`mini`/`embedded` build should not inherit a payload the caller did not ask for), and a build without
the feature keeps the hand-drawn shapes exactly as before.

**New, default-on:** `event::key_codes` (named key codes), `TextMetrics::for_font` (the one line-box
derivation both backends now share), and `render::path::{parser, flatten}` (SVG `d` → curves →
polylines, reusing the glyph flattener).

**Removed (zero consumers, verified by grep and by a new gate):** `render/text_overflow.rs`,
`event/legacy_types.rs`, `GraphemeProcessor`, three unused queue types, and the `switch_on` snapshot
(byte-identical to `switch.svg` once animations were settled before export).

---

### 1. Every control can finally show its `:hover` / `:pressed` / `:disabled` state

`WidgetState`, `resolve_style_for_state` and `apply_active_theme` were all implemented and all
correct, and none of them was reachable: `set_enabled` / `set_hovered` / `set_pressed` wrote the flag
and stopped, so a theme author's `"button:hover"` was declared and carried nothing.

The fix is at the trait layer, once, for all 188 controls: a new
`Widget::set_state_theme_hook()` (object-safe, no `where Self: Sized`) that the three setters call, so
the state key is **re-resolved** whenever the state changes. It is called through `dyn Widget`, which
is why an object-safe hook was needed rather than a generic method: `Widget` is used as a trait object
in the routing table, so a `where Self: Sized` bound made the method uncallable from exactly the code
that had to call it.

Two controls overrode the setters and skipped the hook (`Button`, `CheckBox`); both now delegate to
the trait default, which is what makes "every control re-resolves" a property of the type rather than
a list someone maintains.

### 2. The theme's spacing reaches controls

`role_base_style` wrote `padding: Padding::all(theme.spacing.medium)` and
`margin: Margin::all(theme.spacing.small)`, and neither `merge_theme` nor `merge` copied either field
— so every themed control kept `Padding::all(0)` and the `touch_target` / spacing tokens were
write-only. This is a full-control geometry change and **moves control snapshots**
(`calendar`, `command_link`); both were reviewed line by line and regenerated.

### 3. Material Symbols icon data (`icons`, on by default)

`Icon` declared 31 names and drew 28 hand-written shapes, `Close` and `Cross` shared one method, and
the module docs admitted "visually distinct names do not always produce distinct output". There was
**no link between declaring an icon and having geometry for it**.

* `tools/vendor_material_symbols.py` vendors the per-icon SVG outlines at a **pinned commit SHA**
  (`bd8cb85b…`), with the upstream `LICENSE` copy and an `UPSTREAM_HAS_NO_NOTICE` probe.
* `tools/gen_icon_data.py` generates `src/widget/icon_data.rs` offline. It refuses to run without
  `--license=apache-2.0` (exit 2), and **refuses to emit two tokens with byte-identical outlines**, so
  the `Close == Cross` defect cannot return through an upstream rename.
* `IconName::data()` is **total** under the feature — it answers `IconData`, not `Option` — so a
  variant added without data is a compile error rather than a silent placeholder.
* `render::path::parser` reads the full SVG command set (`M/L/H/V/C/S/Q/T/A/Z` + relative forms),
  including the **bare-number repeat rule** and the **smooth-curve reflection** (`S`/`T`); arcs are
  converted to cubics at parse time (SVG F.6.5) so a `Subpath` only carries curves the flattener
  knows. `render::path::flatten` feeds them to the **existing** `raster.rs` subdivider rather than
  growing a second one.
* `tools/check_icon_data_is_opt_in.sh`, `tools/check_icon_licences.sh` and
  `tests/icon_census_test.rs` assert the gate, the Apache-2.0 chain, and that no two icons draw one
  picture.

### 4. `ROW_ROWS`, and other generated tables that were their own transcription

`event_payloads.rs` shipped a 332-entry `ROW_ROWS` table that was literally `[0, 1, 2, …, 331]`, on
the stated belief that "a macro expansion cannot do arithmetic on a `static`". That belief is false —
a `const fn` indexing a `static` compiles — so the table was a second copy of `0..n` that had to be
regenerated in lockstep and could only ever be wrong. It is gone, and the generator that emitted it
was changed too (a first attempt that edited only the output was reverted by the next `--check`).

### 5. Named key codes

19 files compared `Event::KeyPress.key` against the literals `13`, `27`, `8`, `37`, `40`. Those
numbers say nothing about what they mean and a typo (`37` for `47`) is not a compile error.
`event::key_codes` names them, and a test asserts each constant equals what
`shortcut::Key::from_key_code` maps to the matching variant — so the two tables cannot drift.

### 6. The two text backends agreed about nothing, then agreed about the line box

The software surface and the SVG backend each derived the line-box triple inline, and they had
drifted: the SVG backend applied a `.max(1.0)` to the font's leading that the software surface did
not. Because the ascent is `leading * 0.8`, a small leading made them place the **baseline**
differently while agreeing on the height — a control sized against one backend rendered a line
off-centre in the other. `TextMetrics::for_font` is now the single derivation, and a test exercises
both backends across the divergence case.

### 7. Honest capability reporting

`platform/types.rs` inferred `native_menu` from `family()` and hard-coded `low_memory_mode: true`, so
a backend that forgot to override reported a capability it did not have. Both now default to the
honest "absent" (`false` / `None`) and a backend must state what it supports.

### 8. Disabled icons no longer lose the caller's colour

`Icon::draw` pinned a grey for the disabled appearance and then restored `self.color = None` — not
the value it saved. A `set_color(red)` icon therefore **permanently** lost red the first time it was
painted disabled. A draw path may not write a control's resolved state.

### 9. Snapshot export no longer photographs mid-animation

`sample_fill` turns feature states on, which starts a transition; the exporter drew the very next
frame, so `switch.svg` was a blend of the off and on endpoint colours (`travel ≈ 0.10`) — a frame no
user rests in. The exporter now settles a transition before drawing, and draws a **perpetual**
animation (a spinner, a skeleton shimmer) at a fixed phase so its snapshot stays reproducible.

### 10. `data-loss`-class fixes in the image path

`ImageData::to_rgba8` and `decode_animation_codec` used `unreachable!()` to express "the guard above
makes this impossible". Both are now written out: the first returns the idempotent clone, the second
returns the same error its caller would have, so the guarantee lives in one place instead of a
`match` plus a panic that a later edit could turn into a crash on a draw path.

### Gates added or repaired this release

| gate | what it now prevents |
|---|---|
| `check_semantic_state_has_a_consumer.sh` | a declared `:error` key no control reads |
| `check_alias_tables_agree.sh` | `alias_factory_name` and `alias_for_name` drifting |
| `check_icon_data_is_opt_in.sh` | the icon payload entering `default` or a device profile |
| `check_icon_licences.sh` | an icon shipping without its licence copy, header or NOTICE section |
| `tests/icon_census_test.rs` | two icon names drawing one picture; a stale census |
| `check_implicit_size_uses_metrics.sh` **(repaired)** | was reporting 101 findings because 156 of its 226 `path:line` exemptions had gone stale; re-keyed on the owning type |

Nine dead `:error` theme keys were deleted, and `line_edit:error` — the only one with a consumer —
stays.

---

## 2.7.0 (2026-09-24) — From Correct Geometry to Live State: a State Channel, an Animation Bus, and a Layering Language

Backward compatible: no public signature was removed or changed. `Widget` gained three defaulted
methods (`widget_state` strengthened, `tick`, `is_animating`), `BaseWidget` gained four interaction
fields with accessors, `Colors`'s presets gained state overrides, `View` gained a defaulted
`build_with`, `Node` gained `host`/`on_mount`/`on_unmount`, and `ProgressBar` gained an indeterminate
state. One speculative API (`children_if`) was removed because it had no consumer.

---

### 1. The state channel: every control can now say what it is

`WidgetState` (12 variants), `resolve_style_for_state`, and `apply_active_theme` were all implemented
and all correct — and `fn widget_state` had exactly **one** implementation (the trait default), so a
theme author's `"button:hover"` was unreachable. One control reported hover; the other 187 reported
`Normal` forever.

The four facts every control shares now live on `BaseWidget`, recorded from the primitive input events
the runtime already routes:

| field | who writes it |
|---|---|
| `hovered` | `MouseEnter` / `MouseLeave` (synthesised by the runtime) |
| `pressed` | `MousePress` (inside, enabled) / `MouseMove` / `MouseRelease` |
| `grabbed` | the same, but `MouseMove` does not clear it |
| `focus_reason` | `FocusGained { reason }` / `FocusLost` |

`widget_state()`'s default now answers disabled > pressed > hovered > focused > resting, so a control
that overrides **nothing** gets the whole state channel. `StateOverlay` carries the states that hold at
once (a focused *and* hovered control) as a separate, non-transitioned draw layer.

The presets ship **26 state overrides** each (`:hover` 0.08 / `:pressed` 0.12 toward the ink,
`:disabled`, `:checked`, and `:error` — which gives the previously unused `error` role its first
consumer). Resting appearance is byte-identical: 376 snapshots unchanged.

### 2. The animation bus: one frame driver, and a still window costs nothing

Eleven controls implemented the same `tick(delta_ms) -> bool`; **not one production caller existed**.
The engine was written, tested, and unreachable.

`Widget::tick`/`is_animating` lift the contract onto the trait (defaulted, so 180 controls needed no
change), and `runtime::tick_animations` is the crate's **only** frame driver: it advances whatever
answers `true` to its own `is_animating()`, and returns `false` once nothing is moving — so a static
frame pays nothing. `has_animating_widgets()` lets a host decide before paying for a sweep.

`ProgressBar` gained an indeterminate sweep (a looping phase, a third-of-the-run band, no fabricated
percentage).

### 3. The layering language: seven roles, all consumed

`scrim`, `surface_container`, `surface_container_high`, `inverse_surface`/`on_inverse_surface` and
`outline_variant` all sat in the presets with at most one consumer each. `style::LayerColor` +
`layer_color()` is now the single resolution point, and each role has its consumer: modal scrims read
`Scrim`, a panel's face reads `SurfaceContainer`, a tooltip reads `InverseSurface`, and table grid lines
read `outline_variant` (visibly weaker than the focus ring's `outline`).

### 4. The declarative layer gained the dimensions it was missing

* **`portal`** — `Node::portal()` marks a node created into an engine-owned **overlay layer** while
  keeping its declared identity. A menu is a child in the tree and an overlay on screen; a pure tree
  could not express both.
* **Lifecycle** — `Node::on_mount` / `on_unmount` are *carried* and run by the engine after the patch
  batch lands, never during `build`, which keeps `build` a pure function of state.
* **Context** — `view::Context` resolves into concrete node properties at build time, so `diff` still
  compares value-settled trees and the context never becomes a comparison key.
* **Error boundary** — a node that cannot be created no longer costs the whole window: its siblings
  still mount, `ViewError` names it (`widget#key`, plus the ancestor chain), and `ApplyReport` exposes
  the failure set and ready-made placeholders. "A node cannot be expressed" no longer escalates to
  "everything disappears".
* **`children_if` removed** — it had no consumer outside its own test; a plain `if` covers the case.

### 5. Gates

Four new gates, each with a working reverse injection:

| gate | the defect it makes unrepresentable |
|---|---|
| `check_state_source_is_the_base` | a second, drifting source of hover/press/focus |
| `check_animation_has_a_driver` | an animation the bus cannot advance |
| `check_declared_tokens_have_consumers` | a colour role nothing reads |
| `check_lifecycle_hooks_are_not_build_time` | a side effect fired while a tree is described |

### 6. Text coverage is now stated

The crate draws **Latin/ASCII only** by default (an 8x8 bitmap face, no font data). This was always
true and never documented; `lib.rs` and both READMEs now say so, and a test pins that a CJK character
takes the fallback glyph — so the docs cannot silently overstate what is drawn.

### 7. The text layer: glyphs became data, and the line became Unicode-correct

The crate answered "what does this character look like?" in one place — an accessor returning
`[u8; 8]` straight from an 8x8 table. That return type was the defect: it hard-codes the cell size,
so a CJK glyph (16x16) cannot be expressed and a second face cannot be added without editing every
renderer. **Three** renderers had grown their own copy of the loop, and the GPU path even answered
`'?'` where the other two answered the box glyph — three ideas of "unsupported" that no test could
compare.

Glyphs now come from a **source**, chosen by a **stack**, resolved once:

| piece | what it is |
|---|---|
| `render::text::GlyphSource` | "do you have this character, and what are its pixels?" — 1-bit bitmap or 16x16 CJK |
| `render::text::FontStack` | "among the faces I have, which wins?" — first hit, in order |
| `render::text::for_each_cluster` | the crate's one grapheme-clustering rule |
| `render::text::estimate_cluster_advance` | the crate's one advance model |
| `render::text::bidi` | UAX #9 ordering, applied to the permutation of whole clusters |

**Coverage is opt-in data, and the default build is byte-identical.** `fonts-cjk-bitmap` adds a
generated 16x16 CJK face (2 361 glyphs, 84 996 bytes of generated array) whose data is read on
demand and never resident. Latin output does not move: a face is *appended* to the stack, and the
default stack has exactly one entry. All 376 SVG snapshots are byte-for-byte unchanged, before and
after.

**Bidirectional text is now ordered correctly** in every profile, including `mini`: an Arabic or
Hebrew run draws right to left. Reordering is applied to the cluster permutation, never to characters
— a grapheme is the unit that must not be split.

**Real shaping, from an opt-in face.** `RustybuzzShaper` reads a face's `GSUB`/`GPOS` when one of the
`fonts-*` features supplies it; the renderer honours `Font::family`, so enabling a face never changes
a label's metrics behind the caller's back. Two faces ship as generated subsets, both OFL, both
recorded in `NOTICE` with their upstream digests: a Latin face (35 896 bytes) and an Arabic face
(70 576 bytes) whose joining features turn `بيت` into the word rather than three isolated letters.

Six new gates, each with a working reverse injection:

| gate | the defect it makes unrepresentable |
|---|---|
| `check_font_data_is_opt_in` | a profile that grows a binary by enabling font data |
| `check_glyph_source_is_the_only_glyph_path` | a fourth renderer reaching a face table directly |
| `check_font_licenses` | third-party glyphs shipped without a licence record |
| `check_generated_font_table_integrity` | a table whose binary search cannot find its own glyphs |
| `check_text_model_is_single_sourced` | a second clustering loop or advance model |
| `check_text_coverage_claim_matches_features` | a coverage claim that no longer matches the features |

The second gate earned its keep immediately: it found `src/wgpu_backend/raster.rs` reading
`BASIC_FONTS` directly, the third glyph path, and the one place `'?'` was still substituted for an
uncovered character.

Still not implemented, and stated rather than implied: **antialiased outline rasterisation** and
**colour emoji**. Both need a glyph representation that can hold per-pixel coverage (which a
`&'static` 1-bit row array cannot) and an outline path for the SVG backend, so they are a redesign of
the layer's allocation contract rather than an increment on it.

---

## 2.6.1 (2026-09-23) — Controls Stop Being Their Container: a Metrics System, a Size Channel, and a Real Click Contract

Backward compatible: no public signature was removed or changed. `FocusGained` gained a payload
field, `Widget` gained two defaulted methods, `Layout` gained a defaulted method, `Colors` gained
seven roles with serde defaults, and `WidgetStyle` gained one defaulted field. The rendering changes
are geometric — a control's chrome is now its own size instead of a scaling of the rectangle it was
given.

---

### 1. The root cause: a control treated its `rect` as a drawing instruction

Every control is rendered into a rectangle by whatever placed it — a layout, a designer, a census
cell. That rectangle is the area it was **given**. The question "how big should I draw?" is a
different question, and conflating the two is why `switch.svg` was a 240x120 stadium, `radio_button`
drew `r=30`, and `progress_bar` was a solid slab:

```text
CENSUS_RECT = 240x120        // a roomy cell, so a multi-part control has room for all its parts
switch.svg   = rect 0,0,240,120 rx=60      // the control IS the cell
```

A common toolkit answers the second question with one formula, and the load-bearing term is the `max`:

```text
implicitWidth = max(implicitBackgroundWidth + leftInset + rightInset,
                    implicitContentWidth   + leftPadding + rightPadding)
```

The **background is a minimum tappable floor**, not decoration — which is why a button labelled with
5 px text is still 100x40 rather than 100x18.

`src/widget/metrics.rs` is that formula as Rust value types, plus the numeric half of the same
system: **one** `dimensions` table for every control dimension (track sizes, thumb radii, field
heights, toolbar heights, paddings, spacings, font base, density step), so "how thick is a progress
bar" has exactly one answer in the crate.

The helpers that follow from it:

| helper | the question it answers |
|---|---|
| `implicit_size(content, padding, floor)` | how big should I be? |
| `content_box(rect, padding)` | where may my content go? |
| `center_in` / `centered_square` / `centered_disc` | centre my fixed chrome, clamped never expanded |
| `centered_band` / `full_width_band` | full width, *my* height, vertically centred |
| `top_band` / `bottom_band` / `band_inset` | pin a bar to an edge and let content follow |
| `leading_box` | a fixed-size indicator at my leading edge |
| `painted_box` | a panel, at most my intrinsic size, never zero-extent |
| `FocusRing::for_control` + `focus_ring_color` | the keyboard focus ring, inset so it never overlaps a neighbour |

**174 controls** now derive their drawn box from this system instead of from `rect` directly.

### 2. The second root cause: a layout could not ask a child how big it wanted to be

`Layout::update` was `fn update(&self, rect, &mut dyn FnMut(ObjectId, Rect))` — it could **write**
child geometry but not **read** a child's wish, because it held `ObjectId`s and not widgets. The
crate's workaround made that concrete:

```rust
/// Size hints indexed by position within items (set before update).
pub fn set_child_sizes(&mut self, sizes: Vec<Size>);   // "call before update for proper sizing"
```

The caller had to work out every child's size and hand it to the layout *before* asking the layout to
lay anything out. `Wrap` and `Absolute` carried their own variants; `Flow` bypassed the protocol
entirely by storing `Box<dyn Widget>` itself.

`src/layout/hints.rs` opens that channel:

```rust
pub struct AxisHints { pub min: u32, pub pref: u32, pub max: u32 }   // normalised on construction
pub struct Hints     { pub width: AxisHints, pub height: AxisHints }
pub struct LayoutParams { pub fill: bool, pub stretch: u32, pub margins: EdgeOffsets }
pub struct ChildInfo { pub id: ObjectId, pub hints: Hints, pub params: LayoutParams }
```

Three decisions worth naming:

- **Three values per axis, not four opposite-axis functions.** A parameterised
  `getMinIntrinsicWidth(height)` makes the answer depend on the other axis, and the toolkit that
  ships it describes its own wrapper as "a speculative layout pass" that is "O(N²) in the depth of
  the tree". `min`/`pref`/`max` are computed once by the control from its own content; a layout
  reads them directly. What this gives up is width-for-height coupling, which no control here needs.
- **`min` is the value this crate was missing.** A floor ("you may squeeze me to 64x40 but no
  further") is what makes a control stay tappable, and a single `size_hint` cannot express it without
  a wrapper.
- **`fill` is declared separately from size.** A slider's `pref` and a button's `pref` can be the
  same number, yet the slider should be stretched across a form and the button should not. Size
  cannot distinguish them, so the flag is its own bit — a layout's `fillWidth`.

`Layout::arrange(rect, &[ChildInfo], out)` is the read-write entry point, and its **default
implementation forwards to `update`**, so the fifteen existing layouts keep working untouched and can
adopt hints one at a time. `FlexLayout` implements it, which is what proves the channel is real: it
lays children out from their own hints with no `set_child_sizes` call, and produces byte-identical
geometry to the legacy path given the same sizes.

`Widget::hints()` defaults to a **faithful translation** of the existing `size_hint` (the reported
size becomes both the preferred value and the floor, with no ceiling). Unconstrained-by-default
would have *loosened* every existing layout the moment a caller adopted the channel; this way the
migration is invisible until a control opts into a real floor or ceiling.

### 3. `released` was treated as `clicked`, and neither existed for the keyboard

`Button` emitted `clicked` on **any** release the host routed to it — including a drag that began
outside and merely ended on top, and including a secondary-button click, which is how a host opens a
context menu. There was no `canceled` signal, so a caller routing a destructive action could not tell
a completed activation from an abandoned one, and `MouseLeave` cleared only the hover flag while
leaving the press latch armed for an unrelated later release.

The four-segment contract (`handlePress`/`handleMove`/`handleRelease`/`handleUngrab`):

| event | result |
|---|---|
| press (primary, enabled, inside) | take the grab, `pressed = true`, emit `pressed` |
| move | `pressed` follows whether the pointer is still inside |
| release inside | `pressed = false`, emit `released` + `clicked` |
| release outside | `pressed = false`, emit `released` + **`canceled`**, **no** `clicked` |
| ungrab (focus loss / disable) | clear the grab, emit `canceled` |

Three things this required that a naive version gets wrong:

- **`pressed` and the grab are different bits.** `pressed` answers "should I paint pressed" and
  follows the pointer; the grab answers "is this gesture mine" and lasts from press to release.
  Folding them into one flag made the move arm that restores `pressed` unreachable — caught by a test
  asserting that dragging off and back re-arms the button.
- **`MouseLeave` clears `pressed` but keeps the grab**, because it fires the instant the pointer
  crosses the edge and a drag that returns should still be able to complete. The **release's landing
  point** decides the outcome.
- **`cancel_gesture()` is one place.** Focus loss, disabling and (in future) an explicit ungrab all
  route through it, so they cannot drift into three slightly different notions of cancellation.

`fab` had the identical defect one file over — the same "fixed the instance, missed the family" shape
`tools/check_click_requires_release_inside.sh` now catches.

### 4. A focus ring that appears when the user is on the keyboard, and not when they are not

"This widget has focus" and "the user is navigating with the keyboard" are different facts, and only
the second should draw a ring. The rule is
`visualFocus = activeFocus && (reason == Tab | Backtab | Shortcut)`.

`Event::FocusGained` gained a `reason: FocusReason` payload (`Pointer` / `Tab` / `BackTab` /
`Shortcut` / `Programmatic`) and `FocusReason::draws_focus_ring()` is the single predicate controls
read. The reason travels **with the event** rather than being queryable from a shared focus manager,
because a control must decide while handling the event and a draw pass happens later still — a query
would answer about whatever move happened most recently, not the one this control is handling.

`Button`, `CheckBox`, `RadioButton` and `Switch` now track focus, hover and the focus ring; the ring
is drawn **inside** the control's rectangle (nothing clips a child at this layer, so a ring outside
would overlap whatever the layout placed next to it) and follows the control's own corner radius.

The ring colour comes from the theme's new `outline` role rather than from `foreground`, because a
focused control used to look identical to a merely bordered one.

### 5. A theme palette that can grow

`Colors` had eleven roles against the forty-odd a full Material-derived palette carries and the
twenty-one a stock control set uses. Adding one was expensive for a mechanical reason: there was no
`Default for Colors`, so every `Colors { .. }` literal in the crate had to be found and extended.
Seven roles are added, all with serde defaults so
an older theme file still loads, and `impl Default for Colors` makes the next one a local change:

| role | the defect it removes |
|---|---|
| `outline` | a focus ring and a divider were the same line |
| `outline_variant` | no weaker secondary separator existed |
| `scrim` | a modal dimmed by *darkening*, which does nothing on a dark theme |
| `surface_container` / `surface_container_high` | cards and panels had nothing to step to |
| `inverse_surface` / `on_inverse_surface` | an inverting surface and the ink legible on it |

The two presets now use struct-update syntax (`..Colors::default()`), so a preset names only the
roles it deliberately overrides.

### 6. The controls that were drawing as their container

Each of these was verified by exporting the SVG and reading it, and each row is a fixed size now
rather than a scaling of the 240x120 cell:

| control | was | is |
|---|---|---|
| `button`, `toggle_button` | `rect 240x120` | `rect 0,40,240,40` |
| `label` | text at `y=0` | text at `y=53` (vertically centred) |
| `switch` | — | 52x32 track, 28 px thumb, both centred |
| `check_box` | — | 18x18 box, `r=2`, 2 px stroke |
| `radio_button` | — | `r=8` ring, 2 px stroke; the dot took the *surface* colour, so checked and unchecked were identical |
| `progress_bar` | — | 4 px centred band; a 0-value bar emitted a **zero-width** fill element |
| `slider` | 16x120 thumb slab | 20 px disc on a 4 px track |
| `scroll_bar` | 24x120 thumb | 8 px trough, 48 px minimum thumb |
| `line_edit` | `rect 240x120` | `rect 0,36,240,48` |
| `otp_input` | six 36x120 columns | six 36x48 cells, ending exactly at x=240 |
| `tool_bar` | `rect 240x120` | `rect 0,32,240,56` |
| `menu_bar` | `rect 240x120` | `rect 0,0,240,28` |
| `tooltip` | full-canvas bubble, text at `y=6` | 24 px bubble, text vertically centred |
| `pagination` | 48 px glyphs in a 120 px column | 32 px row, glyphs sized from the band |
| `avatar` | `r=60`, half-clipped at the edge | 40 px disc, centred |
| `spinner`, `rating`, `badge`, `roller`, `chip` | stretched | fixed chrome, centred |
| every `dialog` | full-canvas frame, literal text `y` | `painted_box` (at most intrinsic, centred, rounded), text on its own band |
| `table_widget`, `list_view`, `tree_view`, `data_grid`, `property_grid`, `properties_panel` | first row at `y=0`, text half a line low | inset header row, text on its band |
| `meter` | gauge hard-left at x=4, reading below the arc | figure centred, reading under the arc |
| `heatmap`, `chart`, `pie_chart`, `sparkline`, `arc` | labels at or past the canvas edge | every label constrained inside the band it labels |

### 7. Defects that only became visible once the geometry was forced to agree

- **`scroll_bar`'s two directions were not inverses.** `value_to_pixel_pos` subtracted the arrow
  cells; `pixel_pos_to_value` did not, so value 0 at x=24 read back as 111. This is the *same* defect
  class as the `slider` round-trip fixed in 2.6.0 — the earlier lesson was not scanned for siblings,
  which is why both now share one inset and carry a round-trip test.
- **`tag_input`'s chip close buttons were unclickable** — their hit circles sat 36 px above the chips.
- **Four input controls could be focused by clicking below them**, because the hit test used
  `geometry()` while the ink used the painted band.
- **`otp_input`'s last cell ran to x=241** in a 240 px row: `index * slack / boxes` truncates,
  overspending the trailing half.
- **`menu` never reserved its heading** when clamping an open position, and charged a bare separator
  the full item height while painting it a rule's height, so its reported height disagreed with its
  ink by 16 px.
- **`masked_edit::set_text` discarded its argument when no mask was set.** The loop iterated the
  mask's segments, which is empty without a mask, while `set_mask` documents "if the mask is empty,
  all input is accepted". The control painted nothing, and the legibility test passed anyway because
  an **empty `<text>` element still has a `fill`** — a test asserting on something that should not
  have existed.
- **`fab` and `floating_label`** carried the same release contract and hardcoded-duration defects as
  their better-tested siblings.
- **`mini` and `embedded` did not compile.** `Transition` and `Button::tick` named `crate::theme`
  directly, which is behind `#[cfg(device_profile)]`. Motion tokens are now read through the
  `crate::style` facade.

### 8. Gates

**Five** new source gates, each proven failable by injection and each carrying an exemption table
whose entries name a mechanism and a reason (a bare path is not an entry):

- `tools/check_click_requires_release_inside.sh` — a control that emits `clicked` and handles
  `MouseRelease` must test containment on the release, abandon the press on `MouseLeave`, or be
  listed with the mechanism its containment rests on. It found `fab` and two verified defects in
  `radar_chart` and `property_grid`.
- `tools/check_transition_durations_are_tokens.sh` — an interaction transition must be priced from
  `theme.motion`, not a literal. It found `floating_label`.
- `tools/check_implicit_size_uses_metrics.sh` — a `size_hint` must come from the metric system.
  Writing it found four controls that had made a private copy of "how big am I?": `checkbox` and
  `radiobutton` both wrote `text.len() * 8 + 24` (with a comment naming `INDICATOR_SIZE`, a constant
  living elsewhere, as a literal), `label` wrote `text.len() * 8 + 4`, and `button` wrote
  `self.text().len() as u32 * 8` with the words "the crate's usual `len * 8`" beside it. All four
  now read `ControlMetrics`, through two new pure primitives:

  ```rust
  // one cluster's advance under the renderer's own model -- 0.6 em narrow, 1.0 em wide,
  // 0.33 em blank, tracking paid on the n-1 gaps -- spelled as a pure function so a control
  // with no RenderContext can measure honestly.
  pub fn estimate_text_width(text: &str, font: &Font, scale: f32) -> u32
  pub fn estimate_line_height(font: &Font, scale: f32) -> u32
  ```

  Its exemption table is a **158-entry debt list**, and says so in its header: unlike the other two
  tables (one or two permanent entries each), this one records a backlog and shrinks as controls
  are converted. Keyed on `path:line`, so an entry cannot outlive the code it records.
- `tools/check_spacing_is_not_sibling_layout.sh` — `Style::spacing` means one thing (the gap from a
  control's **own** indicator to its **own** text); the gap between two siblings belongs to the
  layout. A control that reads the field without a `label_gap` accessor has put one number into two
  roles, and a theme can no longer change either.
- `tools/check_focus_ring_respects_reason.sh` — a ring painted from a `focused: bool` appears under
  the cursor on a click, because the pointer is the one reason that must not draw one. The gate
  requires the shared predicate (or the file's own classification of the reason) **and asserts it
  found at least one construction**, so it cannot pass vacuously.

All 376 snapshots were regenerated. **No snapshot contains a zero-width/zero-height element or an
empty text element** — both classes are now at zero, down from three and six.

---

### 9. Both backends now resolve `HorizontalAlignment` the same way

`RenderCommand::DrawText` carries a `HorizontalAlignment`, and `RenderContext::draw_text`'s
contract is that `origin` is that alignment's **anchor**. The software rasteriser implemented it
(shifting the pen before the first glyph); the **SVG backend dropped the field**. Every centred or
right-aligned label in the crate was therefore left-aligned in SVG output while appearing centred
on the raster — a wizard's `Cancel`/`Back`/`Finish` all started at their button's left edge in the
committed snapshots.

The fix resolves the alignment in the backend, using the same measurement as the rasteriser
(`estimate_cluster_advance`), so both compute one absolute `x` from one rule. A `text-anchor`
attribute was rejected: it would move the resolution into SVG's layout engine while the raster keeps
resolving in Rust, i.e. two implementations of one rule.

### 10. A composite is assembled by a layout, and the layout's own defects surfaced

`src/widget/composite.rs` adds the declare → assemble → apply chain the code path was missing while
the JSON path had it all: `CompositeBuilder` creates children through the registry, **reads each
child's own `hints()`**, hands them to `Layout::arrange`, and applies the rectangles that come back.
It contains no layout algorithm — no direction, no wrap rule, no alignment. `ActionRow` is the
§B.7 `dialog_with_actions` template on top of it, whose right-alignment is expressed as
`justify_content = FlexEnd` rather than as arithmetic.

Routing real composites through `arrange` exposed **three defects in `FlexLayout`** that are
invisible on paper and affect every layout that uses the channel:

- the leftover room was dumped on the last child, so `justify_content` could never see any —
  `FlexEnd` was unreachable and a fixed-width row came back flush left;
- the shrink branch applied each child's `min_size` and then a "cap at available" pass that cut
  straight through it, down to zero — two 100 px buttons in a 120 px band came back 57 px each;
- `consumed` added each child's leading margin on top of a size that already included it, so every
  gap was counted twice and a 240 px band's 20 px of spare room read as 8.

A fourth, narrower one: a child's floor is expressed in its own box while the solver works in outer
sizes, so a 64 px floor with a 6 px margin was laid out at an outer 64 and drawn 58 wide. The floor
now carries the margins, and the floor is honoured by **overhanging** rather than by shrinking —
CSS flexbox's `min-width: auto` and a control class's `implicitMinimumWidth` make the same choice,
because a button narrower than its label is a button whose label elides.

`min` and `fill` are separate declarations and both now survive the hand-off: `fill` is a
zero-weight request to absorb the leftover, so it is translated into a grow weight rather than
being indistinguishable from "no parameters at all".

### 11. Eleven observable defects fixed, each with a test that fails when reverted

Found by scanning for the *pattern* after the reported ones, not by fixing only what was reported:

| # | Defect | Effect |
|---|---|---|
| 1 | SVG backend dropped `HorizontalAlignment` | every centred/right-aligned label, crate-wide |
| 2 | `Button` treated `BUTTON_PADDING_H` as a left anchor | label not horizontally centred |
| 3 | `Calendar` drew day numbers at the cell's top-left plus 3 px | numbers and grid visibly disagreed |
| 4 | `Calendar`'s weekday headings spanned to the grid's right edge | based on a false "1 em per character" premise; `Mon` is 20 px, not 36 |
| 5 | `EmptyState`'s icon box overlapped its title by 28 px | caption painted across the glyph |
| 6 | `Keyboard` key caps top-anchored (comment claimed otherwise) | 124 keys, each half a line high |
| 7 | `Gantt`/`Timeline` row labels, same | every task name |
| 8 | `draw_arc_segments` used a fixed 40 samples | zero-length lines; a 115 px arc collapsed to 3 distinct pixels |
| 9–11 | the three `FlexLayout` defects above | every layout on the hint channel |

### 12. `control.md` — every control's two snapshots, grouped and gated

The repository root now carries a generated gallery: 188 controls in 17 families, each with its dark
and light snapshot. It is produced by `tools/generate_control_index.py` from the registry and the
source tree — a *view* of the snapshots, not a second copy of them — and `check_svg_snapshots.sh`
gained a step that regenerates it and requires a byte-identical match.

That step's first version was **vacuous**: it ran the generator (which rewrites `control.md` in
place) and then compared, so a hand-edit was erased before the comparison and the gate passed.
Injection proved it. It now preserves the committed copy first, and the injection fails as it
should.

---

## 2.6.0 (2026-09-22) — Every Label Sits Where It Belongs, and the Controls That Were Invisible Are Visible

Backward compatible: no public signature was removed. The additions are one rendering primitive
(`text_line`), one new source-level gate, one property on `floating_label` and one on `tab_widget`,
plus corrections inside existing controls.

---

### 1. The largest single class of visual defect this crate had: 76 labels drawn half a line low

`RenderContext`'s text origin is the glyph box's **top-left** edge, not its baseline. So the
expression every author reaches for when they mean "centre this label in its band":

```rust
y = band.y + band.height / 2;          // ← puts the box's TOP edge on the middle line
```

does the opposite of centring. Centring is `band.y + (band.height - line_height) / 2`, which needs
the renderer to have *measured* the line.

That one shape appeared **76 times across 40-odd files**: buttons, checkboxes, radio buttons, combo
boxes, date/time editors, status bars, banners, ratings, tool buttons, six dialog button rows,
`mdi_area` window titles, the properties panel, five data tables, the menu bar, the toolbar, tab bands,
keyboard key caps, tag input, popovers, toasts, chips, breadcrumbs, segmented controls, split buttons,
ribbon bars, dropdown menus and the chart empty state.

Every one of them passed every gate that existed. It is valid Rust, it compiles, the ink stays inside
the control, and the SVG is well-formed. `tools/audit_text_y.py` could *see* the result but could not
prove intent — it infers the band from neighbouring rectangles, which is why it is documented as an
audit aid rather than a check.

**The fix is one primitive plus a mechanical migration.** `RenderContext::text_line(band, font)`
returns the line box a single line occupies, centred in `band`; `draw_text_line` is the one-call form.
Both are pure additions, so the ~440 existing text call sites kept their behaviour until each was
migrated deliberately. The audit's suspicious placements fell from **38 to 6**, and the six remaining
were each examined and recorded as false positives (a decorative icon bottom-aligned in its own band,
and three controls — `label`, `ime_preedit`, `swipe_to_dismiss` — that paint only text and so have no
band of their own to centre in).

**`tools/check_text_vertically_centred.py`** now makes the class unrepresentable. It asks the exact,
source-local question — is a text origin derived by halving a height that is not the measured line
height? — and it was **reverse-injected** to prove it fails: reintroducing the shape in `chip.rs`
produced `failed: 1`, and it returned to `failed: 0` when reverted. It is wired into CI beside its
sibling `check_text_origin_is_a_top_edge.sh`, which guards the same contract from the other side.

### 2. Eight controls were invisible, and the gate that should have caught them was excused

Each of these was drawn, and the user could not see it:

| Control | Defect |
|---|---|
| `badge` | `style.background_color.or(themed_bg).unwrap_or(level.color())` — the middle arm was never `None` (the theme resolves *nowhere-to-go* as the window fill), so every severity colour was unreachable and the pill was filled with the window's own colour |
| `scroll_bar` | the thumb and the trough read the **same** field, so the two rectangles were byte-identical |
| `switch` | the ON state could never be green — the theme always writes `background_color` for this role, so the accent arm was dead |
| `drop_zone` | no visible well in the idle state |
| `signature_pad` | the pad's face *was* the window |
| `otp_input` | 5 of 6 cells had no face at all |
| `progress_bar` | the trough was the accent colour (a solid orange slab) and the percentage was hardcoded black on it |
| `group_box` | the checkable indicator's tick was pure `rgb(0,0,0)` — on a dark appearance the least readable stroke in the control, and the very part the user toggles |

**Four financial charts were also theme-blind by a single copied literal.** `candlestick_chart`,
`volume_chart`, `depth_chart` and `indicator_chart` all filled their plot pane with
`Color::rgb(18, 22, 28)`, so a light-appearance chart was a near-black slab under light-theme axis
labels. The four snapshot pairs differed by only four lines each — a fact hidden until now because all
four carried a **stale data-colour exemption** that the gate should have rejected.

The panes now resolve through one shared derivation in `finance/layout.rs`, `indicator_chart` uses the
same pane margins as the other three (its `x=52 w=180` was `x=48 w=184` for no reason, which the shared
`IndexAxis` exists to prevent), and all four draw their axes and a `No data` message in the empty state
instead of returning after the slab. The check then **reported the four stale exemptions for removal** —
the behaviour the table is designed for — and they are gone. The price-direction and
indicator-identity colours are unchanged: those really are data.

### 3. Three dialogs whose content area had height zero

`color_dialog`'s picker, `font_dialog`'s three list columns and `file_dialog`'s file list were all
collapsed to 0 px (and 8 px in the last case), because each derived its height by subtracting a
reserved band from a value that had *already* had that band removed — the minuend and the subtrahend
measured different things. `color_dialog.svg` contained two `<rect … height="0">`; `font_dialog.svg`
three. All three now stack downward from the elements actually drawn above and below them.

The same class produced the **`meter`'s tick ring being 90° out of phase with its own arc** (the tick
formula omitted the arc's `-90°` offset, so `meter.svg`'s first tick pointed 135° while the arc started
at 45°) and its ticks varying in length (each end was rounded independently).

### 4. `tab_widget` declared a feature it did not have, and one it had but never showed

- `movable` was published, stored and read by nothing — `grep drag` in the file found zero hits. It is
  **implemented**, not deleted: a press arms a drag session, moving past a neighbour reorders the tabs
  live and emits the newly published `tab_moved(from, to)` signal. `set_movable(false)` cancels a live
  drag. The signal's payload schema was generated rather than hand-written (`derive_event_payloads.py`).
- The constructor built a tab widget with **zero tabs**, so `Draw`'s `for i in 0..self.tabs.len()` ran
  zero times and the control was a bare content rectangle with no tab band at all — and because
  `TabWidget::set` had no `text`/`title` arm, the factory's `text` argument was silently dropped. Two
  tabs are now seeded (as `create_tab_bar` already did) and `text`/`title` are published, with matching
  schema rows and defaults so the schema and the contract cannot disagree.
- Tab widths were the literal `100`, so a two-character title reserved as much space as a nine-character
  one and a long one was clipped at a fixed point. Widths are measured from the titles and clamped to
  the same `[40, 200]` window `tab_bar` uses; when the tabs no longer fit, they share the strip equally
  rather than the later ones being drawn outside the control.

### 5. A control named for floating labels had no floating label

`floating_label` publishes `text`/`placeholder`/`focused` but not `label`, and the shared `label()`
helper took the **first** property that hit from `["text", "title", "message"]` — so the census's
`Sample` landed in `text` and the caption was empty in every appearance. Its snapshot showed a plain label where the
whole point of the control is the float.

`label` is now published (with schema row and default), `label()` prefers the most descriptive property
through one shared `widget_label_property_name` used by all three call sites, and a new
`floating_label_behavior` property (`auto`/`always`/`never`) actually changes what is drawn: `always`
floats the caption above the field even when unfocused, `never` keeps it inline, `auto` follows
focus-or-content.

### 6. Also corrected

- **`tool_bar`** had six hardcoded chrome colours in one loop (its background had been fixed in an
  earlier round, the items had not), including a checked fill that was *lighter* than its own hover fill,
  and a vertical divider whose colour disagreed with the horizontal one beside it.
- **`tool_bar` / `menu_bar`** item labels were positioned at the entry's **midpoint** and then drawn
  `Left`, so a label began at the middle of its button and ran off its right edge (`menu_bar`'s four-
  character titles overlapped their neighbour by 9.6 px).
- **`masked_edit`** drew its body text at `rgb(33,33,33)` on a `rgb(69,69,69)` field — **1.35:1**.
- **`mini_chart`** read its surface and ink only from its own style, never the theme, so it was
  theme-blind whenever nothing had styled it; its grid was the brightest thing in the control on the
  dark appearance.
- **`date_edit` / `time_edit` / `date_time_edit` / `shortcut_editor` / `combo_box` / `status_bar` /
  `banner` / `rating` / `action` / `breadcrumb` / `chip` / `heatmap` / `segmented_control` /
  `split_button` / `dropdown_menu` / `menu_button` / `ribbon_bar` / `collapsible_pane` /
  `masonry_layout` / `toolbox` / `line_edit` / `search_box` / `font_combo_box` / `dropdown` /
  `code_editor` / `empty_state` / `image_view`** — the rest of the half-line migration.
- **`tab_bar`** drew all three `TabShape` values identically (and its `Triangular` arm's comment
  described work that was not done); it now draws three genuinely different shapes and gives the strip
  an overflow rule so no tab escapes the control.
- **`toolbox`** reduced its page to zero height at small sizes (`rect.height - 32 * n`) and let items
  paint outside the control; the page now has a floor and the strip has a scroll offset.
- **`dial`**'s `notches_visible` / `notch_target` were fully declared and read by nothing. The tick ring
  is implemented, sharing the dial's own angle mapping so it cannot drift out of phase with the needle,
  and the `notch_target` unit is now stated (pixels of arc, the unit a dial's tick ring is defined
  in) instead of documented as degrees while doing nothing.
- **`badge`**'s dot was `min(w, h) / 2` — a 12 px dot in a 24 px cell and a 60 px disc in a 240×120 one.
  It is a fixed-size marker now, like the checkbox's indicator and the switch's track.
- **`bottom_sheet`**'s modal scrim **brightened** a dark backdrop (it blended toward the foreground, so
  `rgba(121,121,121)` was laid over `rgba(18,18,18)`); it now darkens toward black, as every platform's
  scrim does.
- **`progress_circle`**'s arc defaulted to a hardcoded literal while `progress_bar`'s came from the
  theme; both now read the same token, and the caller's explicit colour still wins.
- **`color_dialog`** filled its OK and Cancel buttons with the *same* colour.
- **`meter`**, **`otp_input`** (including an unreachable `else` branch), **`banner`**'s action labels,
  **`status_bar`**'s message blending direction, **`tool_button`**'s label, **`rating`**'s stars,
  **`command_link`**'s two-line stack, and **`bar_chart`**'s value labels.
- **A theme race in the test suite** was found and fixed: `find_replace_dialog`'s appearance test held
  the global theme guard only *inside* its render helper and then restored the appearance outside it,
  so a concurrent test rendering while reading the theme could observe a half-switched state. Guarding
  the whole test is what makes its restore atomic with respect to every other reader.

---

### Evidence

| Command | Result |
|---|---|
| `cargo test --no-default-features --features desktop` | **5605 passed, 0 failed** |
| `cargo clippy --no-default-features --features desktop --all-targets -- -D warnings` | clean |
| `cargo check` on all five profiles (`desktop`/`tablet`/`mobile`/`mini`/`embedded`) | 0 errors, 0 warnings |
| `bash tools/check_svg_snapshots.sh` | `checked=188 skipped=0 failed=0` |
| `bash tools/check_control_rendering.sh` | `checked=188 skipped=0 failed=0` (P1–P5) |
| `bash tools/check_text_vertically_centred.sh` | `failed: 0`, **reverse-injected to prove it fails** |
| `bash tools/check_text_origin_is_a_top_edge.sh` | `failed: 0` |
| `python3 tools/audit_text_y.py` | suspicious placements **38 → 6**, each remainder audited |
| `python3 tools/audit_text_contrast.py` | 28 occurrences, unchanged; **nothing below the large-text floor** |

The 376 committed snapshots were regenerated: the diff *is* the record of what moved.

## 2.5.3 (2026-09-22) — Both Backends Now Agree About Where Text Is, and an `ascent` in a Text Origin Is Now Impossible

Backward compatible: no public signature was removed. The additions are new builder methods on
`Node`, one new `Color` method, one new gate and one new audit tool, plus colour and geometry
corrections inside existing controls.

---

### 1. The two text backends disagreed, and the snapshots showed the wrong one

The root finding of this round. The software rasteriser treats `DrawText`'s `origin.y` as the glyph
box's **top** edge — `draw_bitmap_glyph` blits rows downward from it — and every call site in the
crate positions text against that contract. The SVG backend wrote the same value straight into SVG's
`y` attribute, where SVG means **baseline**.

So the two backends put the same ink in different places. A title centred with
`rect.y + (band - height) / 2` sat correctly on screen and half a line too high in every snapshot,
which means `snapshots/svg/` — the human-reviewable artifact this project added precisely to catch
what assertions cannot — was showing chrome the rasteriser never produced. Seven controls were
affected (`dock_widget`, `tab_bar`, `popup_window`, `collapsible_pane` ×2 sites, `group_box`,
`navigation_stack`), and the `P5` overflow judgement was reading the same wrong model, so it could
not see them either.

The fix is one attribute: the backend now emits `dominant-baseline="text-before-edge"`, which
restates SVG's semantics as the renderer's — `y` is the top edge of the text box. Emitting it rather
than adding an ascent to the number is what keeps this a one-place change: the ~40 call sites that
already measured and offset against the top-origin contract stay correct, and none of them has to
know which backend it is painting into.

**220 of the 376 committed snapshots changed.** That number is the measure of how long the two
backends had been disagreeing.

### 2. Chart axis chrome: the `bar_chart` half of a fix that had only been applied to `line_chart`

2.5.2 moved the cartesian axes off three fixed light-chart greys and onto a surface-to-ink
derivation (`axis_chrome`). `bar_chart` was missed: it draws its **own** axes even with the `chart`
feature on, and its value labels and category labels were still `Color::DARK_GRAY` — **1.81:1** on
the dark appearance's surface, present in the pixel census and unreadable to a person.

The same literal was also in both `not(feature = "chart")` fallbacks (`bar_chart`, `line_chart`)
and in `pie_chart`'s outline, so the tablet and mobile profiles drew near-invisible charts. The
derivation is now shared (`axis_chrome_color`), which is what stops the literal coming back in one
file at a time.

### 3. `terminal_view` was a dark slab on a light theme

The worst text ratio in the snapshot set (**1.13:1**) was not a text defect. The terminal's body was
`text_edit`'s resolved fill stepped 8 % toward the ink, and on the light appearance that lands at
`rgb(166,166,166)` — a mid-grey slab on a light theme, onto which a success-green prompt was then
drawn. The surface was wrong; the text ratio was the symptom.

A terminal body is a *field*, so it is now derived the way every other field in the crate derives
one: from the window fill, stepped toward the ink, with a caller's own colour still winning. The
prompt colour additionally goes through `nudge_apart`, which keeps a semantic token's *hue* while
rejecting a lightness that would render it invisible.

### 4. `calendar`: a header band that became mid-grey, and a `1.30:1` today-highlight

Three defects, all from a light-theme assumption written as arithmetic:

* the weekday header blended the fill **halfway toward a literal white**, so on the dark appearance
  `rgb(18,18,18)` became `rgb(137,137,137)` — a heavy band no mainstream calendar has (a standard
  calendar's `onSurfaceVariant` — whether from a palette or a native date picker — keeps the header
  within a few percent of the body). It is now a small step toward the calendar's own ink.
* the weekend columns carried a literal `rgb(180,60,60)` which measured **1.64:1** on that band. The
  weekend indicator is *semantic* (it says "not a working day"), so it now reads
  `theme.colors.error` and is nudged away from the calendar surface — 4.42:1 light, 6.53:1 dark.
* the "today" highlight was 39 %-opaque amber with a near-white day number on top: **1.30:1**, the
  worst text ratio in the set. It now reads the theme's `warning` token, and both the selected and
  today day-numbers take the contrast colour of their own composited tint.

### 5. Grouping containers that rendered as nothing

An audit of every container control against three established widget toolkits found three that failed
"an empty container must still show its structure":

* **`splitter`** guarded its divider with `pane_count() > 1`, and `Splitter::new` builds **zero**
  panes — so the default-rendered control had no handle at all, `detail = 0` in the census. The
  divider *is* the affordance; it is now always drawn, centred when there are no ratios to place it
  by.
* **`tool_box`** filled its content area with the *window* fill, so the two rectangles in its
  snapshot were byte-identical and the toolbox read as a bare border with a hole. The other four
  containers already detect exactly this case; `tool_box` now does too.
* **`image_gallery`**'s empty state hardcoded a near-white panel and a light-grey label: theme-blind
  *and* **2.02:1**. Both now resolve the theme. The gate reported the control's now-stale
  data-colour exemption itself, and it was removed.

### 6. `font_dialog`: column headers that collided with the title bar

`list_y` was a fixed `rect.y + 38` and the headers were placed 10 px above it — `rect.y + 28`,
which is exactly the title bar's bottom edge, in a 12 px strip shorter than the 14 px font it held.
The headers are now derived from the font's own line box and the columns follow them, which is what
makes the strip and the text agree by construction instead of by a tuned pair of literals.

### 7. The declarative layer gains its completeness conditions

`Node` could express a *list* (`children_of`) but not a *condition*. Conditional rendering is the
completeness condition of a declarative tree — an `if` inside a children list in any of the major
declarative UI frameworks — and without it a caller had to interrupt
the builder chain with an imperative `if`.

Four methods added, each with tests that assert the *diff* behaves correctly and not merely that the
node is built:

* `child_if(condition, child)` — include or omit one child. The `false` branch drops the node from
  the tree entirely rather than marking it hidden, so a keyed diff sees the `Insert`/`Remove` the
  state change actually is instead of matching a node that was never really there.
* `child_if_else(condition, then, else)` — the two branches are usually *different controls*, which
  is why both are required rather than one `Option`.
* `children_if(condition, make)` — a whole group, with the generator **not called** when the
  condition is false.
* `children_keyed(items, key_of, make)` — the key becomes a required argument, so a list cannot be
  built keylessly by accident. Keylessness is the precondition for BLUE18 rule #87's identity drift;
  it stays available through `children_of`, and the diff still reports positional matches when it is
  used.

### 8. A new evidence tool: `tools/audit_text_contrast.py`

Reads the committed SVGs, finds the element painted under every `<text>` origin, and reports the WCAG
contrast ratio. It is deliberately **not** a gate — a disabled label and a watermark are *supposed*
to be faint — it is the fact generator that says which of 188 controls deserve a look. This round
used it to go from **131** sub-4.5:1 occurrences to **113**, with every one of the worst cases fixed
and the remainder classified as data colours or intentional secondary text.

### 9. A text origin is a top edge, so an `ascent` term in it is always wrong

The judgement that round 61's `P5` could not make. `draw_text`'s `origin` is the glyph box's top-left
edge — the rasteriser blits downward from it and the SVG backend pairs it with
`dominant-baseline="text-before-edge"` — which makes `+ metrics.ascent` a *placement error* in every
context. It fails two ways: a centred label written `(box - height) / 2 + ascent` starts half a line
low, and a top-aligned label written `top + ascent` starts a full ascent below the edge its layout
chose.

Round 61 fixed the eight instances whose glyph box escaped its **control**, because that is what `P5`
measures. The instances that stayed inside their control were invisible to every gate, and roughly
forty survived across twenty-odd files — mis-centred labels in `app_bar`, `video_player`,
`number_picker`, `search_bar`, `bottom_navigation_bar`, `adaptive_scaffold`, `modal_bottom_sheet`,
`navigation_drawer`, `segmented_button`, `tab_view`, `image_gallery`, `cupertino/nav_bar`,
`cupertino/segmented_control`, `lottie_widget`, `rive_widget`, `animated_image`, `radar_chart`,
`swipe_to_dismiss`, `refresh_control` and `avatar`, plus `+ ascii * 0.78`-style hand-tuned baselines in
`code_editor` and `heatmap`.

All fixed, and a new source-level gate makes the class unrepresentable going forward:

* **`tools/check_text_origin_is_a_top_edge.sh`** (with `check_text_origin_is_a_top_edge.py`) scans every
  `draw_text`/`draw_text_fitted` call, resolves the identifiers in its arguments back to their `let`
  definitions, and fails if any of them mentions `ascent`. It is registered in `run_all_gates.sh`
  automatically (the runner globs `tools/check_*.sh`). It was **reverse-injected** to prove it fails: an
  early version inspected only the call's own arguments and stayed green against an injected defect,
  because the origin is usually computed one line above; resolving the definitions is the fix for that
  false green.

### 10. One shared legibility primitive, used everywhere instead of three private copies

`Color::legible_on(surface, min_ratio)` already existed — it keeps a colour's hue and pushes its
lightness away from `surface` until the ratio is met, returning `contrast_color()` in the worst case.
What this round changed is that it becomes the *rule* rather than one control's local helper: the
private `nudge_apart` in `terminal_view` is now a named call site delegating to it, and about fifteen
more sites across `markdown_editor`, `bezier_curve_editor`, `pie_chart`, `meter`, `cupertino/date_picker`,
`shortcut_editor`, `file_dialog`, `query_builder`, `cascader`, `tag_input`, `chart` and `code_editor`
now go through it instead of blending a colour a fixed fraction of the way toward something. The
repeated need *is* the evidence the abstraction removes real duplication rather than being speculative
(principle #51).

### 11. Controls that were a light-theme rectangle on a dark theme

Three controls satisfied the appearance-change judgement only because *some* pixel moved, while the
panel that dominates the render did not:

* **`chart`** painted `fill_rect(rect, rgb(255,255,255))` and a `rgb(200,200,200)` border while
  `draw_truncated_label` *did* read the theme — so on the dark appearance the axis labels were the dark
  theme's ink on a hardcoded white slab (**2.52:1**). Panel and labels now share one derivation
  (`ChartWidget::panel_colors`).
* **`emoji_picker`** was a wholesale set of light-theme literals (`252,252,254` panel, `244,245,248`
  field, `238,240,244` strip, `40,44,52` ink); its light and dark renders differed **only** in the
  window behind them. The shell now resolves through `EmojiPicker::chrome_colors`, and only the
  caller's glyphs are content.
* **`color_picker`** was the same, over its spectrum. The panel, its rails and the hex readout are now
  theme-derived; the spectrum itself is untouched, because it is the value being picked.

All three then had their now-stale data-colour exemptions **reported by the gate itself** and removed —
which is the behaviour that table wants: an exemption is only valid while the exempted thing dominates.

### 12. Selection bands, dimmed ink and fixed-direction blends

A cluster of controls derived the ink for a selected row from the *token the band was built from*
rather than from the band the glyph is painted on, and blended "secondary" ink toward a fixed colour:

| Control | Defect | Result |
|---|---|---|
| `pagination` | current-page label used the bar's own background to "invert" | 2.35:1 → `selected.contrast_color()` |
| `roller` | selection label blended 92 % back toward a *light* surface | 2.14:1 → `selected.contrast_color()` |
| `number_picker` | centre value used the picker's surface ink on the band; neighbours blended 45 % toward a fixed target | 2.94:1 / 3.73:1 → `contrast_color()` / bounded dim |
| `mobile_date_picker` | selected number was the accent *token* on an accent-derived band | 1.88:1 → `highlight.contrast_color()` |
| `cupertino_date_picker` | selected text derived from `accent` while the band is the accent over the *wheel*; wheel rows used the raw `muted` token | 2.52:1 / 2.07:1 → band composite `contrast_color()` / `legible_on` |
| `tooltip` | label chosen against the *undimmed* bubble, then drawn on the dimmed one | 2.78:1 → derived after dimming |
| `meter` | needle and ticks blended toward a literal black | 3.34:1 on dark → pushed away from the surface |
| `pie_chart` | percentages in a fixed white on the slice; slice labels kept panel ink when the box was clamped onto the slice | 1.85:1 → per-slice `contrast_color()` |
| `code_editor` | `Plain`/`Identifier`/`Operator` spans took the palette's light preset instead of the resolved ink; status bar `dim_ink` derived against the surface but painted on the chrome band | 1.38:1 / 2.99:1 → resolved ink / legible on the band |
| `tag_input` | input field, caret and close button were fixed light-theme literals | 1.25:1 → theme-derived |
| `cascader`, `shortcut_editor`, `file_dialog`, `query_builder`, `image_gallery` placeholders | fixed-fraction "secondary" blends | 2.48–3.90:1 → bounded by the text floor |

### 13. Layout arithmetic that only fitted one font size

Three controls reserved a fixed pixel height for a line box and then drew a larger font into it, which
is how a number ends up on top of the ramp it belongs under:

* **`heatmap`** reserved 10 px for the legend's endpoint numbers while drawing them at 14 px, so the
  higher endpoint's top rows landed on the ramp colour (**1.15:1**). The reservation is now the line box
  the font actually has, and the labels are positioned from the ramp's bottom edge rather than from the
  band's, so the two are adjacent by construction.
* **`color_picker`** reserved 44 px for a bottom stack that needed the readout's own 14 px line, so the
  hex readout was drawn over the spectrum's bottom edge. The stack is now derived from its parts.
* **`tag_input`**'s chip label used the chip's midpoint as its origin, and **`tooltip`**'s label added a
  full `ascent` below a top-aligned position — both are the origin-model error of §9 in a place the
  gate's `draw_text` scan does not reach (a raw arithmetic expression rather than a named local).

### 14. The text-contrast audit, measured

`tools/audit_text_contrast.py` over the committed snapshots, before and after this round:

| | occurrences below 4.5:1 | worst case |
|---|---|---|
| at the start of the round | **131** | 1.13:1 |
| after §1–§8 (round 62's first half) | 110 | 1.15:1 |
| after this half of the round | **28** | 4.04:1 |

Every remaining occurrence is between 4.04:1 and 4.5:1 and is deliberate secondary text (status bars,
empty-state hints, non-selected wheel rows, star glyphs). No occurrence is below 4.0:1, so nothing is
below the large-text floor and nothing is unreadable.

The tool itself gained one correction: its containment test is now **half-open** on the bottom and
right edges. A fill and the label below it routinely share a boundary pixel, and the closed test
attributed the label to the fill *above* it — which reported a correctly placed readout as 2.65:1
against a colour it no longer touches.

## 2.5.2 (2026-09-21) — The Fifth Rendering Judgement: Every Control Now Has to Paint Inside Itself

Backward compatible: no public signature was removed and no existing behaviour was changed. The one
file removed is a leftover diagnostic example whose imports only resolved on a device profile.

---

### 1. Why a fifth judgement was needed

The four judgements added in 2.5.1 are all measured from a **raster**, and a raster is bounded by the
surface it was rendered into. A control that paints *outside* its own rectangle therefore produces a
perfectly normal census: the escaped pixels are clipped away, the rest are counted, and nothing looks
wrong. The SVG snapshots are the opposite — absolute coordinates and no bound at all — so the same
defect appears there as drawing that leaves the picture.

**Two backends disagreeing about where the ink is, is the defect.** `group_box` shipped a title whose
text sat at `y = -8`, more than half of it above its own frame, while every raster assertion passed.

So `P5` renders each control through the SVG backend and requires every element it emits — `rect`,
`circle`, `line`, `text`, `path` — to lie inside the control's rectangle. It found **68 controls** with
real appearance defects, and they reduce to a handful of root causes:

* **Two coordinate spaces mixed.** `group_box`/`panel` built their title rectangle in *parent* space and
  painted it as *child* space, moving the glyph box half a line down (and therefore half of every title
  outside the frame). `splash_screen` placed its logo block above a box whose height it had taken from
  the wrong reference, putting the logo at `y = -20`.
* **An estimate and a measurement that disagreed.** `TabBar` laid tabs out from `text.len() * 8`
  (bytes!) but drew with a 14 pt font, so a two-character CJK title measured four times its drawn width.
  The estimate now mirrors the renderer's own advance model, and the real metrics are measured before
  the first tab is placed.
* **A line box read as a baseline.** `TextMetrics::ascent` is *inside* the line box, not above it, but
  eight controls centred text with `y + (box - height) / 2 + ascent` — which moves the glyph down by
  almost a full line. This alone pushed the last row of the date pickers, the last line of `empty_state`
  and the status rows of `code_editor`/`terminal_view` clean out of their controls.
* **Half-widths left out of the arithmetic.** A stroke is centred on its chord, a disc extends `r` in
  every direction, and a drop shadow is offset: `line`/`divider` painted outside their box by half a
  thickness, `slider`'s handle sat half outside the track at its minimum, `sparkline`'s last-point dot
  hung over the edge, and `fab`/`popover` grew past their frame once the shadow was added.
* **Text with no width bound at all.** A glyph advances `font.size()` pixels, so a 14 pt label advances
  14 px per character and a long one simply carried on past the control. Around forty call sites did
  this. They now go through one new entry point, `RenderContext::draw_text_fitted`, which takes the
  **rectangle** the text belongs in — every call site already had that rectangle in hand, and passing
  it makes "forgot to bound the text" impossible by construction.

### 2. Two defects in the judgement itself, fixed the same round

A gate that is wrong in the strict direction wastes as much time as one that passes everything, and an
earlier round had already shipped one of each. So `P5`'s first version was audited against every
violation it reported, and **25 of the 68 findings turned out to be the check's fault**:

* it estimated text width as one em per character, where the renderer charges a full em only for wide
  scalars and **0.6 em for everything else** — reporting a 106 px title as 182 px and demanding that
  forty controls truncate text that fits perfectly well;
* it treated the default `stroke-width` as a *half*-width, so **any** element flush with `x = 0` was
  reported as an escape.

Both are corrected. The advance model is now mirrored from the renderer rather than re-invented.

### 3. `map_view` stopped being exempt from the theme

`map_view` was registered in the data-colour table as `map-content`, on the assumption that its palette
*was* the map's. It draws no map at all — the control has no tile pipeline — so what it actually painted
was four hardcoded light colours, and a map inside a dark window was a white rectangle no theme could
change. Those four are chrome (they frame geographic content rather than being it) and now resolve the
theme; the parts that really are data (the grid step, the marker colours, which encode place and
selection) are unchanged. The stale exemption was removed, and the gate reported it as stale itself.

### 4. A second pass: labels that hugged an edge, and one button that was two colours

`snapshots/svg/` is only worth committing if somebody reads it, and reading it found more:

* **`wizard_dialog`.** Its three navigation buttons were laid out **twice** — once in `draw` from
  a 72 px column and once in `handle_event` from a fixed 80 px one placed 20 px and 8 px elsewhere.
  Two of the three did not respond where they appeared. There is now one `nav_button_rects`
  function for both, so a button cannot drift from its own click target. Every label was also
  hugging the top of its 36 px button instead of centring, and the filled button read
  `background_color` — which for a `Surface`-role control is *the dialog's own fill* — so it came
  out grey; on the last step a second token (`success`) took over, making one affordance look like
  two controls. It now reads the theme's `primary`, which is what an action colour is for.
* **A systematic case of the same mistake.** The renderer's text origin is the glyph's **top-left**
  and it paints *downward*, but `TextMetrics::ascent` was read as though it were space *above* the
  line box. So the idiom `centre + ascent` — and its `centre`-only cousin — pushed labels half a
  line down in **`tab_bar`, `menu`, `badge`, `snackbar`, `emoji_picker`, `dock_widget`,
  `command_palette`, `input_dialog`/`dialog`, `popup_window`, `web_engine`, `query_builder`,
  `number_picker`** and made the `heatmap` legend's reserved band one line too short. All are fixed,
  and the arithmetic is now expressed as `box.y + (box.height - line_box) / 2` so the mistake has
  nowhere to hide.
* **`heatmap`'s legend band** was `18` px while its contents (8 px ramp + 2 px gap + 10 px line)
  needed 20. The reservation is now *derived* from the parts instead of guessed, which is why the
  numbers no longer sit on the control's last row.

### 5. The cookbook had drifted two releases behind

`cookbook/` was still pinned at **2.5.0** in all three languages, and two chapters carried pins that
would not resolve at all (`version = "1.0"` and `version = "2.4"`). English also still said **179**
widget kinds where the registry has 180. All three languages are now on **2.5.2** with consistent
counts, and the web-engine chapter no longer calls `WebEngineViewEnhanced` a "full browser engine" —
it is a page model with no HTML/CSS pipeline, which is what `has_real_engine()` says. All three
mdbook builds pass.

> The cookbook had no gate watching it, which is why it drifted. The version now appears in eight
documentation files across four trees; a check that they agree would have caught this the moment
`Cargo.toml` moved.

### Measured facts

| Quantity | Value |
|---|---|
| Controls covered by the rendering census | **188** |
| Judgements asserted (`P1`–`P5`) | **5** |
| Controls with an appearance defect found by `P5` | **68** |
| Of those, findings that were the *check's* fault and were corrected | **25** |
| Root causes the 68 reduce to | **6** |
| Additional label-placement defects found by reading the snapshots | **13 controls** |
| `P5` overflow exemptions | **0** (empty by evidence, not by assumption) |
| Data-colour exemptions after removing the stale `map_view` row | **18** |
| SVG snapshots regenerated | **376** (188 × 2 appearances) |
| Cookbook version pins brought forward (2.5.0 / 1.0 / 2.4 → 2.5.2) | **48** across 3 languages |
| Library tests | **5279 passed, 0 failed** |
| Profiles built clean (`--all-targets`) | **5 / 5** (`desktop`, `tablet`, `mobile`, `mini`, `embedded`) |
| `clippy -D warnings` | **clean** |

### Upgrading

Nothing to do. `draw_text_fitted` is additive, the exemption tables only lost a row that had gone
stale, and the SVG snapshots are generated artifacts that regenerate byte-for-byte.

## 2.5.1 (2026-09-21) — A Control's Rendering Became a Verified Dimension, the WebEngine Stopped Claiming What It Could Not Do, and Three Broken Builds Were Fixed

Backward compatible: no public signature was removed and no existing behaviour changed. The one
removed item is a **private** trait (`NativeWebEngine`) that had a single implementation which never
displayed anything — see "The WebEngine became honest" below.

---

### 1. The rendering dimension — 188 controls now have their pixels checked

Every gate before this one was built on **declarations**: does the control publish a property, does
it publish an event, does it `impl Draw`. Round 58 shipped four defects the user saw with their own
eyes — a control laid out off-canvas, a window fill covering its children, a theme switch that did
nothing, `list_box` painted in the window's own colour — and **every one of them satisfied all 64
gates that existed**, because none of those gates looked at a rendered pixel.

This release adds that dimension, in five layers:

* **A rendering golden table.** All **188** controls are constructed, rendered twice (light and dark)
  into an in-memory raster, and asserted on four judgements: `P1` it painted at least one pixel
  distinguishable from its background; `P2` its dominant colour is not the surface it sits on; `P3`
  its dominant colour differs between the two appearances; `P4` each of the four semantic tokens
  (`error`/`warning`/`success`/`info`) has a real consumer and moves with the appearance. The
  traversal unit is the **canonical name**, never `WidgetKind`: 13 kinds are shared by 2–5 controls,
  so a kind sweep would have silently skipped 19 of them.
* **A data-colour exemption table.** `P3` would otherwise fail a chart whose *series* colour is
  deliberately constant. Controls whose colour **is** the data (series palettes, K-line red/green,
  the colour spectrum, meter thresholds, map tiles) are registered in
  `tools/control_color_exemptions.txt` **with a written reason**; the four controls that carry
  *semantic* colours (`banner`, `calendar`, `progress_dialog`, `message_box`) are refused entry, so
  "the theme declares four semantic tokens and nobody reads them" cannot be legalised.
* **A declaration/implementation alignment gate.** Three assertions that no existing gate could make:
  `Q1` every declared property is answered by the control that declares it (with its declared
  writability); `Q2` every `draw` body actually paints — an empty `impl Draw` is what principle #5
  forbids; `Q3` every published event list is a set and carries a payload shape.
* **376 SVG snapshots** under `snapshots/svg/`, one per control per appearance, named by canonical
  name, committed, with a regenerate-and-compare gate. A wrong-looking control is not something an
  assertion can catch; a diffable image is.
* **A WebEngine that reports what it is**, below.

### 2. Real defects this dimension found (and fixed)

These were **not** visible from any declaration, and every one of them is now covered by an
assertion with a reverse-injection record:

| Defect | How it was found |
|---|---|
| `message_box` declared `modal` as neither readable nor writable while the control had a working getter and setter | `Q1` — the designer was hiding a property that works |
| `order_book::show_spread` answered `TypeMismatch` for a non-bool write and `ReadOnlyProperty` for a bool one | `Q1` writability — a caller was told "wrong type" about a name that can never accept a write |
| The JS engine **documented arithmetic** and `1 + 2` returned `undefined` | `Q1`'s investigation — the docs promised what the code did not do |
| The SVG exporter rendered every control with the theme never applied, so `<name>.svg` and `<name>.light.svg` were byte-identical apart from a comment | `check_svg_snapshots.sh` step [4] — the snapshots existed and proved nothing |
| One example and one test used a crate-level `#![cfg]` without `required-features`, so `cargo check --all-targets` on `mini` failed with `E0601: main function not found` | `check_profiles.sh` |
| The clipboard test raced other tests on the process-wide clipboard and failed intermittently under the parallel harness | repeated `cargo test` runs |

### 3. Three build configurations that were already broken are now fixed

`cargo check --no-default-features --features mini`, `... --features embedded`, and
`--features "windows desktop-runtime controls-native controls-custom"` **failed at the previous
tag**: the widget layer referenced `crate::theme` from ~120 files, while that module is gated on
`device_profile` and those three configurations do not set it (78 errors in the last one).

Widening the theme module was not the fix — it needs `serde` and the capability registry. The fix
is a single always-available entry point in `src/style/` (`resolved_theme_style`,
`resolved_theme_style_for`, `theme_manager`, `semantic_color`, plus the type shapes), so one path
compiles in every profile and answers "no theme" where there is no theme. `mini` has no colour
model at all, and now says so instead of failing to compile.

### 4. The WebEngine became honest

`WebEngineView` models a web page; it does not render one, and now says so.

A real engine used to be reachable on Linux behind the `webkit-engine` feature: **76 lines** of
one-line forwards to `webkit2gtk`, one platform, and the `WebView` was **never added to a GTK
container** — so no user could ever have seen a page through this library, while the feature list
and the docs said otherwise. It was removed rather than completed, because completing it means
500–1500 lines per platform plus a hard dependency on system libraries, and because JavaScript
evaluation (the other half of "web support") runs on the pure-Rust `boa` engine and never went
through that trait at all.

What replaced it:

* `Platform::supports_web_engine()` — a capability question, answered `false` on every current
  backend, instead of an `Option` whose `None` conflated "no engine exists" with "the engine could
  not be constructed".
* `WebEngineViewEnhanced::has_real_engine()` — the degradation is now **queryable** from the widget
  itself. It previously was not: the constructor's doc told a caller that had to know to "query the
  platform directly", which is impossible when the *widget* is what held the engine. That made
  "this is a simulated view" undetectable — the same defect class as an event that is published but
  never emitted.
* `tools/check_web_engine_honest.sh` fails if any of the removed names returns.

### 5. Two toolchain-independent gate defects (false failures on Windows)

Four gates reported failures that were about the *host*, not the code: TOML manifests written with a
native Windows path (`\` starts an escape, so the file was unparsable), and `cargo package --list`
output compared verbatim against forward-slash paths. Also, `check_android_cross.sh` /
`check_ios_cross.sh` reported a missing toolchain as `FAIL` rather than `SKIP`, so an unavailable
target was counted as a defect in the code under test. All four now report accurately.

### Measured facts

- `cargo test --no-default-features --features desktop` → **5543 passed / 0 failed** (45 suites).
- `cargo clippy --no-default-features --features desktop --all-targets -- -D warnings` → **clean**.
- `cargo check --no-default-features --features <desktop|tablet|mobile|mini|embedded> --all-targets`
  → **0 errors, 0 warnings** on all five (three of which did not build at the previous tag).
- Rendering census: **checked=188, skipped=0, failed=0**.
- Declaration alignment: **checked=188, skipped=199 (each with a reason), failed=0**.
- SVG snapshots: **376 files** (188 controls × 2 appearances), regeneration byte-identical.
- Semantic tokens: all four have consumers; none is an empty declaration.
- WebEngine: zero residue from the removed wrapper; `supports_web_engine()` is `false` everywhere.

See [`docs/log/archive/log-20260921-3.md`](docs/log/archive/log-20260921-3.md) for the per-change evidence, the
reverse-injection records, and the layer-by-layer counts.

## 2.5.0 (2026-09-21) — Events Became a Typed Contract, a Project Document Becomes Rust Source, and the Designer Is Gated and Committed

Backward compatible. **No public signature was removed and no existing behaviour changed.** This
release is one coherent piece of work in three parts, all of it additive:

1. **The event side became a typed contract.** `WidgetCapability.events` changed from a name array to
   a schema carrying each event's payload kind, derived from the control's real signal declaration;
   the designer's manifest round-trips through JSON byte-identically; the JSON event path and the
   capability event table were merged into one route.
2. **A project document can now become Rust source.** `rust_widgets::designer::generate` emits a
   compilable Rust function for hardware targets that cannot run the runtime JSON loader at all.
3. **The generator is gated and its artifacts are committed and verified.** The `designer` feature is
   on for `desktop` (the profile that hosts a designer) and off elsewhere; the generated sources are
   checked in, with a regenerate-and-compare gate that makes committing them safe.

See [`docs/log/archive/log-20260921-1.md`](docs/log/archive/log-20260921-1.md) and
[`docs/log/archive/log-20260921-2.md`](docs/log/archive/log-20260921-2.md) for per-change evidence.

### Measured facts

- `cargo test --no-default-features --features desktop` → **5479 passed / 0 failed**.
- `cargo clippy --no-default-features --features desktop --all-targets -- -D warnings` → clean.
- `cargo check --no-default-features --features <desktop|tablet|mobile|mini|embedded> --all-targets`
  → **0 errors, 0 warnings** on all five. `--features desktop,no-declarative-view` and
  `--features tablet,designer` are clean as well.
- `bash tools/check_designer_feature_gate.sh` → passes; `desktop` resolves `rust_widgets::designer`,
  the other four profiles do not, and `tablet,designer` does.
- `bash tools/check_generated_sources.sh` → passes: the committed artifacts carry the generated
  marker, regeneration reproduces them byte for byte, they compile under `-D warnings`, and both
  reverse injections go red as required.
- `bash tools/check_declared_targets_ship.sh` → passes; `tools/designer_generate.rs` was added to
  the `include` list, so the target the new example declares now ships.
- `bash tools/run_all_gates.sh` → **PASS=42 FAIL=1 TIMEOUT=0 SKIP=1**. The FAIL is
  `check_profiles.sh`, which needs MSVC's `lib.exe` on an `x86_64-pc-windows-msvc` target this Linux
  host does not have — a host-tooling gap reproduced by stashing every change, so it is unrelated to
  this round. The SKIP is `check_apple_native.sh`, which needs macOS.

### The generator became a capability with a boundary, not code that is always there

The generator exists (see the section below). This release also decides **where it is allowed to
exist**, and answers that with a feature: `designer` is a **development-time** capability — a
code generator plus an artifact writer that writes Rust source into the tree — and `desktop` enables it by default, because `desktop`
is the profile a designer **host** runs on.

`tablet`, `mobile`, `mini` and `embedded` leave it off, and the reason is not tidiness. They are the
**targets** of a generation, not its hosts: a device that receives `ui_stripped.rs` never runs the
program that wrote it. Linking a code generator and `std::fs::write` into a shipping application is
exactly the weight mode 2 exists to remove, so the default is the narrow one and a caller who wants
the tool elsewhere asks for it by name — `--features tablet,designer`.

### The gate is an alias in `build.rs`, not a bare `feature = "designer"`

The condition is a **conjunction**: a real device profile, not a stripped widget set, *and* the
caller having opted in. A conjunction hand-written at more than a couple of call sites drifts, which
is what rule #47 forbids, so it is written once as the `designer_tooling` alias that `build.rs`
emits, and `src/lib.rs` reads `#[cfg(designer_tooling)]` rather than the feature. The alias is also
registered with `cargo:rustc-check-cfg`, so a typo in the `cfg` is a build error instead of a
condition that is silently false.

Folding it into the existing `full_widgets` alias would have compiled, and would have been wrong:
`full_widgets` answers "does this build have the widget tree?", which every `tablet` and `mobile`
application needs, while `designer_tooling` answers "is this build **also** a design tool?", which
none of them do.

The boundary is checked by compiling rather than by grepping. A grep for `"designer"` in
`Cargo.toml` proves nothing about what the compiler sees, so `tools/check_designer_feature_gate.sh`
compiles a probe crate whose only job is to *name* `rust_widgets::designer`. It fails in both
directions that matter: the tool leaking into a delivery profile (someone copies `"designer"` into
`tablet`, and every tablet binary silently ships a generator) and disappearing from `desktop` (the
designer can no longer be built by its own host profile). A third step keeps the gate a *default*
and not a prohibition, by requiring the explicit `tablet,designer` opt-in to resolve.

### Generated sources are committed, and that is a trade with a price

`blue19.md` §5.1.6 left this open. It is now decided: **generated sources are committed**, for
reviewability. A generated file in the tree is a diff — a reviewer sees that a control was added,
moved or had a property changed, in the same pull request as the project document that caused it. A
file generated at build time is invisible until it breaks the build.

Committing has a cost, and it is stated rather than glossed: **the tree can hold a stale file.** A
designer edits `project.json`, commits the document, and forgets to regenerate. The tree now claims
to describe a UI it does not, and nothing about the committed `.rs` file looks wrong — it is valid
Rust that compiles. That is why the decision is only safe **with** a regenerate-and-compare gate:
`regenerate → `cmp` → fail on drift`, the same shape `tools/check_abi.sh` already uses for the C
header, for the same reason. Both halves are load-bearing — committing without the gate is how a
stale artifact ships, and the gate without committing has nothing to compare against.

`tools/check_generated_sources.sh` asserts four things: that every committed artifact carries the
generated marker, that regenerating reproduces the committed bytes exactly, that the committed
artifacts compile under `-D warnings`, and that both of those can fail. The last is not decoration:
a `cmp` against a file the tool just wrote passes trivially, so the gate edits the project document
and requires different bytes to come out. It also restores the tree and re-verifies it in sync
before exiting, because a gate that corrupts the tree on its way out is worse than one that fails.

### A write is refused if the text lacks the generated marker

Every file the generator writes starts with `GENERATED_MARKER`. Two things depend on it, and the
second explains why the *writer* enforces it rather than only the gate reading it: a file without
the marker is classified by the drift gate as **not generated** and skipped, so a marker-less write
would silently disable the drift check for that file while every gate still reported green.
`write_one` therefore returns an error instead of writing, and the refusal leaves nothing behind.

`--check` in `tools/designer_generate.rs` applies the same distinction on the reading side: a file
that exists without the marker is reported as "not a generated file" rather than as a diff against a
hand-written module that happens to share the path.

### The designer calls the generator through an API and a CLI

`designer::artifact::regenerate_into` returns a per-file outcome — `created`, `updated` or
`unchanged` — so a designer's status area can distinguish "saved" from "no change" instead of
re-announcing a write that did not happen. `ArtifactOutcome::wrote()` is that distinction as a
predicate, and the gate's success criterion is the same fact: it treats a run that changed nothing
as the expected outcome.

`tools/designer_generate.rs` is the same generation from a shell, because a build script, a reviewer
checking a colleague's committed artifact, and the gate itself all need it and none of them should
re-implement the argument handling. One line per file, `created|updated|unchanged <path>`, then a
summary, so a script and a status area read the same output. `--check` detects drift without
writing, which is what lets it run on a read-only checkout; its exit statuses are distinct — `1` for
stale artifacts, which is a **finding**, and `2` for a broken tool, which is not.

### Two files, not one, because the two templates emit mutually un-compilable code

The committed artifacts are `examples/generated_project/src/generated/ui_default.rs` and
`ui_stripped.rs`. One file was never an option: the default template names `crate::view`, which a
`mini` build does not compile, and the stripped template names nothing from it, so a single file
would fail to build on every target. One file per template keeps the choice in `Cargo.toml` — which
target compiles which file — rather than in generated `cfg` attributes the generator cannot reason
about.

The names are keyed on the **profile**, not the template, because the profile is what a reader
builds: `ui_default.rs` is compiled by `--features desktop`, `ui_stripped.rs` by `--features mini`.
`desktop`, `tablet` and `mobile` share one file because they emit **identical** code, so a reader
looking for `ui_tablet.rs` is looking for something that should not exist.

### The committed artifacts are verified twice, and the second check found a defect

The sync check answers "is the file in the tree the file the generator would produce?".
`tests/generated_artifacts_are_lint_clean_test.rs` answers the other question — "is what is
committed any good?" — by compiling the **committed** files, not freshly generated text, under
`RUSTFLAGS="-D warnings"`.

That check found a real defect on its first run, which is why it is a gate and not a nicety. The
generator's `mut` placement was a guess, and it was wrong in **both directions at once**:
`warning: variable does not need to be mutable` on every child whose setters ran inside their own
block (the outer binding is read once, by `add_child`), and `error: cannot borrow root as mutable` on
the root, which does need it. Neither showed up in `tools/check_generator_output_compiles.sh`,
because that gate's fixture happened to have a child with no setters at the root level. A generated
file that warns under the host's own lints fails a downstream `-D warnings` build for a reason that
has nothing to do with the project document.

### Why the reverse injection for that step is a `mut` and not something else

The gate re-introduces exactly the defect the lint step was written for: it restores the
unconditional `mut` in the generator, regenerates, and requires the lint step to **fail**. An
injection that was caught by a different assertion in the same file (a compile error, say) would
prove the file runs, not that the step can see the class of defect it exists for — the same
distinction `tools/check_mode_consistency.sh` makes when it omits a child and requires a red gate.
The generator source is restored and the artifacts regenerated afterwards, so the tree is left
exactly as it was found; a gate that leaves drift behind makes every later gate fail for a reason
it did not cause.



#### A project document can now become Rust source, and "it compiles" is a gate

##### Measured facts

- `cargo test --no-default-features --features desktop` → **5462 passed / 0 failed**.
- `cargo clippy --no-default-features --features desktop --all-targets -- -D warnings` → clean.
- `cargo check --no-default-features --features <desktop|tablet|mobile|mini|embedded> --all-targets`
  → **0 errors, 0 warnings** on all five.
- `bash tools/check_generator_output_compiles.sh` → passes; a generated program is compiled for real
  against `desktop`, `tablet`, `mobile`, `mini` and `embedded`. The gate takes **~33s**, down from
  265s once the probe crates were made to share the workspace target directory and the injection step
  stopped re-running all four cases.
- `bash tools/check_mode_consistency.sh` → passes (6 tests), with reverse injection.
- `bash tools/check_generator_reuses_wire_rules.sh` → passes, with reverse injection.
- `bash tools/run_all_gates.sh` → **PASS=40 FAIL=1 TIMEOUT=0 SKIP=1**. The single FAIL is
  `check_profiles.sh`, which needs MSVC's `lib.exe` on an `x86_64-pc-windows-msvc` target this Linux
  host does not have — a host-tooling gap reproduced by stashing every change, so it is unrelated to
  this round. The SKIP is `check_apple_native.sh`, which needs macOS.

### A design document can now become Rust source, not only be interpreted

Mode 1 already existed: `crate::json` reads a project document and builds the UI at run time, so
editing the document costs no recompilation. That is the right shape for the design loop and the
wrong shape for shipping. `rust_widgets::designer::generate` adds the other direction — it parses the
same document (through `JsonProject::parse`, the *same* parsed-project type mode 1 reads, so the two
modes cannot disagree about what a document means) and returns Rust source plus a `GenerationReport`.

Both modes exist because they answer different questions, and for two profiles mode 2 is not an
alternative but the **only possible output**: `crate::json` and `crate::view` are both compiled out
of `mini` and `embedded`, and the `alloc_frugal` budget admits neither. A device running `mini`
cannot run the generator either — it is the **target** of one — and that is stated plainly in the
module rather than glossed: a designer runs on a desktop host, and `mini`/`embedded` receive the
generated file.

### Two templates, not one template with flags

The generator emits one of two shapes, keyed by `TargetProfile`:

| Target | Emitted shape |
|---|---|
| `desktop` / `tablet` / `mobile` | a `Node` tree plus a `ViewEngine::mount` call |
| `mini` / `embedded` | imperative construction plus `add_child`, coordinates solved at generation time |

The split is not stylistic. Sharing one template would mean every line carrying a conditional, and
`create_button` and its family are gated behind `cfg(not(alloc_frugal))` — a mistake that way leaks
`create_button` into a `mini` build, compiles fine on the desktop host, and fails only on the target.
`TargetProfile::Default` covers three profiles rather than three values because the difference
between them is device capability discovered at run time, not a difference in the API surface —
collapsing them is what keeps a designer from maintaining three copies of one template.

### A property of the output that a text assertion could not check: it compiles

BLUE19's definition of done for this task does not accept "should work": the stripped template's
output must compile for real under `--no-default-features --features mini` and `--features embedded`.
`tools/check_generator_output_compiles.sh` writes the generated text into a throwaway crate, depends
on this library with the target's feature set, and runs a real `cargo check` — for the stripped output
under `mini` and `embedded`, and for the default output under `desktop`, `tablet` and `mobile`.

This is the only check that can find the class of defect the requirement exists for, because every
member of it **compiles fine on the desktop host**. Four were found this way during the work, one per
run, and all four are now recorded in the generator and the gate:

- a reference to `crate::view` from a stripped build, where the module does not exist;
- a call into `widget::runtime` (which is `cfg(not(alloc_frugal))`) — the stripped template first
  reached for `runtime::register` to obtain a control id, when a stripped target has no registry and
  the id the control already owns is the only one to hand a parent;
- `Button::new("Go", ..)`, where the constructor takes `String` and the stripped profile has `alloc`
  but not the standard prelude, so a bare `&str` does not coerce;
- `Slider::new(text, geometry)`, where the constructor takes geometry only, producing "unexpected
  argument".

This is why the gate is a compile rather than a `grep`: a test asserting that the output contains
`add_child` would pass against code that never builds.

### Mode consistency is a gate with reverse injection

"The two modes agree" is not one testable claim, so it is asserted as three facts a user can observe,
each able to fail on its own: **structure** (the same controls in the same parent/child arrangement),
**properties** (the same names with the same values) and **declared handlers** (the same published
events reachable). `tools/check_mode_consistency.sh` runs `tests/mode_consistency_test.rs`, which
reads mode 1's tree from the loader and mode 2's from the **emitted text** — comparing the generator
against the loader directly would compare mode 1 with its own input, so mode 2 is read back from the
source it wrote.

A compile check alone cannot catch this: a generator that emitted a **smaller, still-correct** tree
would compile perfectly while losing a control the user drew. That is why the gate's second step is
reverse injection: it makes the generator omit the last child of every node and **requires the gate to
go red**, then restores the source and requires it green again. Injection is what makes the claim
falsifiable rather than decorative.

### The generator reuses the runtime's wire rules, and that has a gate too

The generator does not restate the type-compatibility rules a wire must satisfy; it consults
`WIRE_RULES`, the same table the runtime uses, exported through `is_wire_key` and
`shared_wire_rule_count`. The failure mode this guards against is **not a missing call** — it is a
*second table* that happens to agree today and drifts the first time a `PropertyValueKind` variant is
added, at which point the designer accepts a wire the generated program rejects, and nothing in the
generator's own tests shows it. `tools/check_generator_reuses_wire_rules.sh` checks that the
generator names the table, then injects a local verdict and requires the gate to fail — so a
generator that named the table and ignored it (decorative reuse) would not pass.

### Capacity and layout are resolved at generation time

Layout is solved before any control exists: the generator runs the real `crate::layout` engine at
generation time and emits the resulting coordinates as literals, so the generated program carries no
second layout engine that could drift from the runtime's. Capacity is checked the same way, and the
bound is **per target** because it is a storage fact, not a policy: `mini`'s `BaseWidget::children` is
a fixed-capacity `MiniVec` (`MINI_CHILD_CAPACITY = 64`) and exceeding it **silently drops** the extra
children. A generated program that did so would look complete and be missing controls, so a container
over capacity is **reported** in `GenerationReport::capacity_overflow`, not emitted. A heap-allocating
target has a sanity bound (`DEFAULT_CHILD_CAPACITY = 4096`) rather than a storage limit, and the test
asserts the report is empty there — reporting those would be noise.

The same "reported, not silently dropped" contract covers everything the generator cannot express:
`GenerationReport::unsupported` names each node it refused with a reason. A generator that quietly
omitted a control would produce a program that looks right and is not.


#### Events became a typed contract, and the designer manifest round-trips

##### Measured facts

- `cargo check --no-default-features --features <profile>` → **0 errors, 0 warnings** on all five
  of `desktop`, `tablet`, `mobile`, `mini`, `embedded`.
- `python3 tools/check_event_payload_types.py` → **187 controls covered, 326 published pairs**,
  every declared payload matching the Rust type of its signal.
- `bash tools/check_designer_manifest_roundtrip.sh` → **4 passed / 0 failed**.
- `bash tools/check_event_signal_dyn.sh` → passes (3 converted controls resolve every name their
  capability publishes).
- `bash tools/check_json_event_route.sh` → passes: 8 compatibility keys declared, 326 published
  events in the table, reverse injection detected.
- `bash tools/check_enabled_is_honoured_containers.sh` → passes (6 container files with ungated
  emitting mutators, 29 accepted with no emitting mutator or a written reason).

### Events became a typed contract instead of a list of strings

`WidgetCapability.events` was `&'static [&'static str]` — the library stated *that* a control
emits `value_changed` but not *what arrives with it*. A designer reading that list can draw a
wire it cannot label, and a manifest that describes a payload as a scalar when the signal
carries a tuple is asserting something the control never does.

The field is now `&'static [EventSchema]`, with the payload expressed as two orthogonal fields
rather than one wider enum:

```rust
pub struct EventSchema {
    pub name: &'static str,
    pub payload: Option<PropertyValueKind>,   // what the value is; None = no payload
    pub shape: Option<EventPayloadShape>,     // how the value is arranged; None = no payload
}
```

Splitting the two is what lets the table be honest about the cases that motivated the change.
`PaneLayoutChanged` carries `Vec<f32>`, `TabMoved` carries `(usize, usize)`, and
`RichEdit::selection_changed` carries `Option<(usize, usize)>`. Folding those into
`PropertyValueKind` leaves only two options, and both are wrong: combinatorial variants
(`Tuple2UInt`, `ListFloat`, …), or a claim that discards a component — calling a pair of
integers `UInt` loses the second half, calling it `String` loses the fact that both halves are
numbers. So `shape` carries the arity and `payload` carries the element type, and the two
never contradict each other. Across the **326** published pairs the measured distribution is
`Scalar=192`, `-=91` (no payload), `Tuple2=16`, `OptionalScalar=10`, `Mixed=8`, `ListScalar=5`,
`Tuple4=2`, `Tuple3=1`, `OptionalTuple2=1`; `payload` is `String=101`, `UInt=80`, `Bool=27`,
`Int=13`, `Float=9`, `Color=4`, `Rect=1`.

The same reasoning applies to the values that were *not* invented. Domain types (`Font`,
`DateRange`, `BarcodeResult`, `Shortcut`, and the rest) are all carried as token strings with
`payload = String`, because a designer that does not understand a domain object can still
display it and forward it, whereas inventing a JSON encoding for each one would be
manufacturing semantics the library does not have. `Color` and `Rect` are the exception: they
already have `CapabilityValue` variants and stay on that existing pipeline.

### The payload type is derived, not written down, and a gate re-derives it independently

Three hundred and twenty-six hand-written payloads would be 326 opportunities to guess wrong,
and a wrong declaration is worse than a missing one: the designer draws a connection that
cannot be made. `tools/derive_event_payloads.py` therefore reads each payload off the
**signal declaration itself** — struct name, then `pub <name>: SignalN<T>` or
`pub fn <name>_signal()`, then `T` recursed through `Option`/`Vec`/tuples — and exits with an
error if any step cannot resolve, rather than skipping. The published *names* are kept separate
in `tools/event_published_census.txt` so the deriver can never take its own previous output as
the source of names; that confusion is what let an empty table survive rounds, because "the
derivation failed" and "this control publishes nothing" look identical.

The gate `tools/check_event_payload_types.sh` is a **second independent reader**, not a
comparison against the generator — comparing the table to the generator's output would be
tautological, since any generator bug would appear on both sides. It parses the `EventSchema`
rows actually declared in `src/widget/capability/event_payloads.rs`, re-derives each pair from
the signals, and reports control, event and both answers on a mismatch, along with coverage in
both directions. Reverse injection proves the gate can fail:
`python3 tools/check_event_payload_types.py --inject=slider.value_changed` reports that the row
claims `payload=Bool/shape=Scalar` while the signal `Signal1<i32>` is `payload=Int/shape=Scalar`
and exits 1 — and the gate itself fails if an injection does **not** produce a failure, so a
comparison that only ever prints `ok` cannot pass as a check.

### The designer manifest round-trips byte-identically

`capability_manifest_json(factory, control)` exports one control's capability description and
`DesignerManifest::from_json` reads it back through an **independent parser**. Serialisation is
hand-written rather than `serde`-derived, and the reason is a measured feature fact: `serde` is
in the `desktop`, `tablet` and `mobile` feature lists but **not** in `mini` or `embedded`, so a
`derive(Serialize)` on the capability layer would make that layer's data shape depend on the
profile — and a second, `cfg`-gated description is exactly the duplication the project sets out
to avoid. The handwritten encoder gives a stable field order and a diffable document.

`tests/designer_manifest_roundtrip_test.rs` exports a control, loads it with the independent
parser, exports again, and asserts the two strings are equal — for **every one of the 187
controls, not a sample** — plus sentinels (`slider.value_changed` carries `"payload": "int"`
and `slider_pressed` carries `"payload": null`) so that "two empty strings are equal" cannot
pass. A byte-identical assertion is what makes the load half real: it is what rejected an
ingenious-looking `Color` default written as `[1,2,3,4]` when the capability table actually
stores `"#DCDCDCFF"`, and it caught a trailing comma the writer emitted before `}`.

### One call wires every published event, and "is it wired?" is queryable

`EventSignalBinder::forward_all(widget)` wires **every** event the control publishes in a single
call, instead of one `connect_event` per name. Alone that is convenience; what makes it safe is
`event_is_wired(widget, event_name)`, which answers a question `connect_event` cannot. Wiring
18 of a control's 20 events is a silent failure: every call returns success, nothing is
reported, and the two events that were missed simply never arrive.
`tests/event_wiring_test.rs` covers the lifecycle directly — one call wires a unit event and a
payload-carrying event, every published event of a converted control resolves, an unwired event
reports unwired rather than succeeding, an unknown name reports false, a detached binder
reports nothing wired, and a control with no events reports zero.

`bash tools/check_event_signal_dyn.sh` covers the converted controls independently, resolving
every published name of `button` (4), `check_box` (2) and `slider` (4) through the dynamic
signal path.

### The JSON event route was merged: one path had no gate at all

`src/json/` held a second, independent event path of **eight hard-coded `on_*` keys**
(`on_click`, `on_change`, `on_close`, `on_double_click`, `on_focus`, `on_blur`,
`on_selection_changed`, `on_value_changed`) matched by hand in the loader. The two sets did not
intersect in the way that matters: `on_click` is not a published name — `clicked` is — and
adding a published event to a control never made it declarable in JSON. Nothing covered the
path, so it could drift, and it had.

A node can now declare handlers against the **published name**, resolved against the capability
table:

```json
{ "button": { "text": "Go", "events": { "clicked": "on_go" } } }
```

The `on_*` keys are **kept**, and the reason is that they are not a second spelling of the same
thing: `on_close` means the trigger intent `Closed`, `on_selection_changed` means
`SelectionChanged`, and neither is a name the published table carries; `on_double_click`,
`on_focus` and `on_blur` exist because a pointer-driven control routes them through a value
callback the published signal cannot address. Each key now carries an explicit trigger marker
in one table (`MARKER_KEYS`) rather than being extracted by two positional functions, and
`tools/check_json_event_route.sh` asserts the boundary mechanically in both directions: every
`on_*` key the loader reads must carry a stated marker, and every `events:` name must be one the
capability table publishes. The eight keys and 326 published events are reported by the gate on
every run, with a reverse injection proving it fails when the single key source is broken.

### Mirror fields are individually classified, and containers honour `enabled`

Every `WindowState` field is now either a documented fallback or has a **named test proving it
is read** (`src/app/handle.rs`). "Written but never read" is a mirror that drifts into a false
fact, and the classification is parsed against the struct by the test itself, so adding a 14th
field fails until someone states which category it is in and names the test that backs the
claim. The 13 fields split into platform-first fallbacks (six backends return `None` from
`window_icon` and `window_min_size`; the flag mirrors use `mirrored_flag`), values read by
`center_on_screen`, and `close_callback`, which is authoritative because `close()` is its only
reader.

The handler gate covered the entry point — a control that consumes input must consult
`is_enabled()` — and had a structural blind spot at the exit: the container that owns a
*programmatic* mutator. `StackedWidget` was allowlisted as "passive: its handler only
delegates to the base", and the handler did delegate; but `set_current_index` emitted
`current_changed` while the control was disabled, so a subscriber reloaded a page the user
could not reach. `handle_event` was never on the path, so the existing gate could not see it.
`tools/check_enabled_is_honoured_containers.sh` covers the exit point the way the handler gate
covers the entry point: every programmatic signal this library emits from an allowlisted
container file must be gated by `enabled`, be absent, or carry a written reason.
