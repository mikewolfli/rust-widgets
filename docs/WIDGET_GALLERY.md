# Widget gallery

> This page is a **pointer**, not a list.

The authoritative gallery is [`control.md`](../control.md). It is generated from the
widget registry by `tools/generate_control_index.py` and verified by
`tools/check_svg_snapshots.sh` (one row per registered control, two appearances each).

## Why this page no longer carries a table

It used to claim "all available widgets" while listing 60 rows against a 188-name
registry, last edited 2026-06-09. A hand-maintained list drifts **silently**: the page
simply stops mentioning a control and nothing fails. `control.md` is a *view* of the
registry rather than a second copy of it, so it cannot drift; this path is kept so
existing links still resolve.

- Full gallery: [`control.md`](../control.md) — core controls, companion pairings, **suites controls**
  (`snapshots/suite-svg/`) and **plots controls** (`snapshots/plots-svg/`), each with dark and light
  snapshots; the plots item snapshots live at the end of the same page.
- Presentation-only controls (no events / no commands, with reasons):
  [`docs/PRESENTATION_ONLY_CONTROLS.md`](PRESENTATION_ONLY_CONTROLS.md)
- Snapshot assets: `snapshots/svg/`
- Plot/chart controls live in [`crates/rust-widgets-plots`](../crates/rust-widgets-plots/README.md)
  and register through `rust_widgets_plots::install`; the core registry covers 230 of the 241
  `WidgetKind` variants, while the 11 kind-only plot entries (`Plot2D`, `PolarChart`, `Chart3D`,
  `PlotFigure`, `ParasitePlot`, `ScaleSlider`, `RotaryWheel`, `Knob`, `Counter`, `Thermometer`,
  and the migrated chart kinds) are constructed by that package.
- Regenerate with the full control set (the editor controls are independent features, so a
  profile-only build would silently export fewer than all 230 cards):
  `cargo run --no-default-features --features "desktop,code-editor,markdown-editor,builtin-languages" --example export_control_svgs`,
  then `python3 tools/generate_control_index.py`. Suite and plot control snapshots are regenerated
  with `cargo run --manifest-path crates/rust-widgets-suites/Cargo.toml --no-default-features --features "form,finance,maps,project,devtools,media-playback,webview" --example export_suite_svgs`
  and `cargo run --manifest-path crates/rust-widgets-plots/Cargo.toml --features "polar,meter,figure,spatial3d" --example export_plots_svgs`
  (checked by `tools/check_suite_snapshots.sh` and `tools/check_plots_snapshots.sh`).
