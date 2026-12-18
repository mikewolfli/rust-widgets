# Chart Examples Demo

组合式图表示例工程：每个示例都是**组合控件**（坐标轴 + 刻度 + 网格 + 图例 + 数据同图），
左侧选择示例，右侧显示组合图、说明与 5 条创建步骤；`Oscilloscope` 与 `Real Time Plot`
会显示实时控制条（`Start / Clear / Help / Symbols / Points / Delay`）。

## 运行

```sh
cd demo/chart_examples
cargo run                     # 打开窗口（加 --light 使用浅色外观）
cargo run --bin export_scenes # 把 16 个场景导出到 target/chart_examples_svg/*.svg
cargo run --bin preview       # 离屏渲染窗口到 target/demo-preview/chart-examples-demo-*.ppm
cargo run --bin gallery_png   # 生成六场景图表画廊到 docs/screenshots/charts-gallery.png
```

## 示例清单

| id | 标题 | 组合内容 |
|---|---|---|
| `simple_plot` | Simple Plot | 曲线 + 圆形符号 + 图例 |
| `scatter_plot` | Scatter Plot | 4200 点紫色散点云 |
| `bar_chart` | Bar Chart | 三分组柱状图 + 图例 |
| `box_chart` | Box Chart | 两组箱线图（须线 + 离群点） |
| `spectrogram` | Spectrogram | 96×96 密度场 + viridis 色带 |
| `vector_field` | Vector Field | 向量场箭头（plasma 着色） |
| `trading_chart` | Trading Chart | OHLC 蜡烛图 |
| `polar_plot` | Polar Plot | 极坐标网格 + 螺线 + 玫瑰线 + 图例 |
| `figure_sheet` | Figure Sheet | 2×2 面板 + 底部跨列多轴面板 |
| `multi_axes` | Multi Axes Plot | 四边寄生轴 + 共享画布内曲线与柱形 |
| `surface_3d` | 3D Surface | 采样波纹曲面 + 包围框 + X/Y/Z 标签 |
| `enrichments_3d` | 3D Enrichments | Cone/Box/Arrow/Dot/CrossHair + 3D 曲线 + 散点环 |
| `oscilloscope` | Oscilloscope | 波形 + Symbols/Points/Delay 实时控制 |
| `realtime` | Real Time Plot | `CyclicPointSeries` 环形缓冲滚屏 |
| `dials_compass` | Dials and Compass | 3 罗盘 + 2 表盘 + 1 区域仪表 |
| `interaction` | Axis Interaction | 滚轮缩放 / 拖拽平移 / 十字线 / 提示框 |

## 从零创建一个组合图表场景（创建步骤教程）

### 1. 新建独立 demo crate

`demo/` 下的示例都是独立 crate（不在根 workspace 中），只通过 path 依赖主库：

```toml
[package]
name = "chart-examples-demo"
version = "0.1.0"
edition = "2021"
publish = false

[dependencies]
rust_widgets = { path = "../..", features = ["runtime-fonts"] }
rust-widgets-plots = { path = "../../crates/rust-widgets-plots", features = [
    "polar", "meter", "figure", "spatial3d",
] }
preview-common = { path = "../preview_common" }
```

同时准备 `src/lib.rs`（暴露 `app` / `scenes`）、`src/main.rs`（只调用 `app::run()`），
并在 `tools/check_demo_crates.sh` / `tools/check_version_consistency.sh` / `.gitignore`
登记新 crate。

### 2. 用 `Plot2D` 组合一个 2D 场景

场景函数接收控件矩形，返回 `Box<dyn Widget>`；窗口挂载与 SVG 导出共用这同一个构造函数：

```rust
use rust_widgets::core::{Color, Rect};
use rust_widgets::widget::Widget;
use rust_widgets_plots::base::Interval;
use rust_widgets_plots::engine::plot2d::PlotAxis;
use rust_widgets_plots::engine::Plot2D;
use rust_widgets_plots::items::{CurveItem, MarkerSymbol};

pub fn build_simple_plot(rect: Rect) -> Box<dyn Widget> {
    let mut plot = Plot2D::new(rect);
    plot.set_title("Plot Demo");
    plot.set_x_axis(PlotAxis::new("X Axis", Interval::new(0.0, 5.0)).with_tick_count(5));
    plot.set_y_axis(PlotAxis::new("Y Axis", Interval::new(0.0, 10.0)).with_tick_count(5));
    plot.set_grid_enabled(true);
    let mut curve = CurveItem::new("Some Points", vec![(0.0, 4.5), (1.0, 3.0), (2.0, 4.6)])
        .with_color(Color::rgb(70, 130, 180))
        .with_symbol(MarkerSymbol::Circle)
        .with_symbol_size(4.5)
        .with_show_symbols(true);
    curve.set_line_width(2.0);
    plot.model_mut().add_item(Box::new(curve));
    Box::new(plot)
}
```

更多组合构造见 `src/scenes/`：

- `plot2d.rs` — 曲线、散点、柱状图、箱线图、频谱、向量场、K 线
- `polar.rs` — 极坐标网格 + 曲线 + 图例
- `figure.rs` — `PlotFigure` + `FractionalLayout` 实现 2×2 + 跨列面板
- `multi_axis.rs` — 演示内组合控件：`Plot2D` 模型绘制在 `ParasitePlot` 共享画布内
- `spatial3d.rs` — `Chart3D` + `Function3D` / `Enrichment3D` / `Line3D` / `Scatter3D`
- `live.rs` — `CurveItem` 波形与 `CyclicPointSeries` 环形缓冲
- `meters.rs` — 多个 `meter` 控件在组合控件内 3×2 排布
- `interaction.rs` — `PlotInteractions` + `ChartCrosshair` + `ChartTooltip`

### 3. 挂载到窗口

```rust
let rect = Rect::new(240, 100, 1024, 536);
let widget = scenes::build_scene(scene_index, rect);
let surface = win.mount_surface(widget, rect).expect("backend mounts surface");
```

切换示例时先 `surface.unmount()` 再挂载新场景；实时场景通过
`surface.update(|widget| { /* 修改模型并返回 true 触发重绘 */ })` 更新数据。

### 4. 导出 SVG / 离屏预览

```rust
let svg = scenes::render_scene_svg(scene_index, 960, 640).expect("scene svg");
std::fs::write("chart.svg", svg).expect("write svg");
```

`cargo run --bin export_scenes` 会按每个场景的 `export_size` 写出
`target/chart_examples_svg/<scene id>.svg`；`cargo run --bin preview` 通过
`render_window_frame` 把整窗（导航、标题、场景、步骤、状态栏）离屏渲染为深/浅两张 PPM。
