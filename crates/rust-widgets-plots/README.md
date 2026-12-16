# rust-widgets-plots

Optional plotting suite for `rust_widgets`. The parent crate stays one layer; this
nested package owns the chart controls, the 2D drawing engine, the item framework,
interaction, polar, meter, figure and 3D families.

## Install

```rust
rust_widgets::widget::register_shared_extension(rust_widgets_plots::install)
    .expect("register plots before the shared factory is first used");
```

The dependency is one-way: `rust_widgets_plots` depends on `rust_widgets`, never the
reverse. A host adds the path dependency and picks exactly one device profile
(`desktop`, `tablet` or `mobile`). The default feature set is
`["desktop", "charts", "interact"]`; mobile and tablet hosts build with
`default-features = false` and their single profile feature.

## Layout

- `base/` — interval, samples, clipping, color maps, scales, series, rasters, splines
- `engine/` — migrated engine plus item traits, point mapping, layout, legend, export, chart surface and `Plot2D` control
- `items/` — 2D plot item family and chart controls (`LineChart`, `BarChart`, `Heatmap`, `Sparkline`, `MiniChart`), plus `AnnotationItem`, `BulletChartItem`, `WaterfallItem`, `ColorBarItem`, `HexbinItem`, `ViolinItem`, `StackedAreaItem`
- `interact/` — selection, picker, zoom/pan/rescale and data point picking
- `polar/` — polar plot family and controls (`polar` feature)
- `meter/` — gauge/dial/meter family and `RangeGauge` (`meter` feature)
- `figure/` — multi-plot containers and controls (`figure` feature)
- `spatial3d/` — 3D data, rendering and the `Chart3D` control (`spatial3d` feature)
- `companions/` — `AxisPicker` family

## Session API versus direct `Plot2D`

`engine::PlotSession` is the convenient stateful front end: it tracks the active axes and
the colour cycle, and its `plot`/`bar`/`scatter` helpers lower to the same `items` primitives
and delegate SVG/PNG/PDF export to the existing engine paths. `engine::plot2d::Plot2D` is
the composable model underneath; hosts that need direct item composition keep using it.
The session never renders on its own path.

## Capability schema export

`examples/export_capability_schema.rs` explicitly installs this package's extension and writes
the combined capability manifest:

```sh
cargo run --manifest-path crates/rust-widgets-plots/Cargo.toml --example export_capability_schema -- target/plots-capability-schema.json
```

The core crate's `examples/export_capability_schema.rs` continues to export the core-only
`docs/capability_schema.json`; both documents are generated from the same `WidgetFactory` API.

## Feature groups

`charts` (migrated controls + engine + selected items), `interact` (selection/zoom/pan/rescale/pick),
`polar`, `meter`, `figure`, `spatial3d`, `export-png`, `export-pdf`. `desktop`/`tablet`/`mobile`
forward the single parent device profile. The 3D container reports `RasterizerUnavailable` when no
GPU rasterizer is available rather than claiming CPU rendering (D3).

## SVG snapshots

`snapshots/plots-svg/` holds a dark and a light SVG for every registered plot control, exported
with the representative `sample::apply` state so each picture shows real data:

```sh
cargo run --manifest-path crates/rust-widgets-plots/Cargo.toml \
    --features "polar,meter,figure,spatial3d" --example export_plots_svgs
```

`tools/check_plots_snapshots.sh` regenerates the set and requires a byte-for-byte match, and the
**Plots controls** section of the repository `control.md` embeds the same dark/light pairs.
