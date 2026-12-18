// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Gallery-style composite example scenes.
//!
//! Each scene is a composed control (a `Plot2D`, `PolarChart`, `PlotFigure`, `ParasitePlot`
//! composition, `Chart3D` or a `Plot2D` + live-data controller) rather than an isolated sub-item,
//! matching the reference gallery conventions. Every scene exposes its creation steps so the window can
//! show them beside the picture and the SVG exporter renders the same construction.

use std::path::Path;

use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::theme::{global_theme_manager, AppearanceMode};
use rust_widgets::widget::runtime::{register, render_frame_tree, with_widget_mut};
use rust_widgets::widget::svg::render_widget_to_svg;
use rust_widgets::widget::{Widget, Window};

pub mod common;
pub mod figure;
pub mod interaction;
pub mod live;
pub mod meters;
pub mod multi_axis;
pub mod plot2d;
pub mod polar;
pub mod spatial3d;

/// One scene entry: metadata, creation steps, export size and the widget builder.
pub struct SceneSpec {
    /// File-stem identifier used by the SVG exporter.
    pub id: &'static str,
    /// Display title shown in the side bar and header.
    pub title: &'static str,
    /// Group label shown in the header.
    pub category: &'static str,
    /// One-line description shown under the header.
    pub summary: &'static str,
    /// Ordered creation steps shown in the lower panel.
    pub steps: &'static [&'static str],
    /// Suggested SVG export size `(width, height)`.
    pub export_size: (u32, u32),
    /// Builds the composed control for the supplied rectangle.
    pub build: fn(Rect) -> Box<dyn Widget>,
}

/// Every scene in side-bar order.
pub const SCENES: &[SceneSpec] = &[
    SceneSpec {
        id: "simple_plot",
        title: "Simple Plot",
        category: "2D Plots",
        summary: "Curve item with circular symbols, steel blue stroke and a legend.",
        steps: &[
            "1. Plot2D::new(rect) 创建控件，set_title / set_x_axis / set_y_axis 设置坐标轴",
            "2. set_grid_enabled(true) 打开网格，刻度由 PlotAxis::with_tick_count 控制",
            "3. CurveItem::new(\"Some Points\", points) 构造曲线并设置颜色与线宽",
            "4. with_symbol + with_show_symbols(true) 叠加圆形符号",
            "5. plot.model_mut().add_item(Box::new(curve)) 注册；窗口用 mount_surface 挂载",
        ],
        export_size: (620, 430),
        build: plot2d::build_simple_plot,
    },
    SceneSpec {
        id: "scatter_plot",
        title: "Scatter Plot",
        category: "2D Plots",
        summary: "Dense purple point cloud (4200 markers) with auto axes.",
        steps: &[
            "1. 创建 Plot2D 控件并设置 X/Y 范围与刻度数",
            "2. set_legend_visible(false) 隐藏图例",
            "3. 用确定性伪随机序列生成 4200 个 Marker::new(x, y)",
            "4. MarkerItem::from_markers(\"\", markers).with_symbol(Circle).with_color(purple)",
            "5. item.set_size(1.4) 调整点径后加入 plot.model_mut()",
        ],
        export_size: (820, 610),
        build: plot2d::build_scatter_plot,
    },
    SceneSpec {
        id: "bar_chart",
        title: "Bar Chart",
        category: "2D Plots",
        summary: "Grouped bars with three series and a top-right legend.",
        steps: &[
            "1. 创建 Plot2D 控件，X 轴按组中心 -0.5..4.5 设置",
            "2. MultiBarItem::with_samples(Vec<SetSample>) 构造分组样本",
            "3. set_group_width(0.72) 控制组宽，set_series_color 设置三色",
            "4. legend_mut().clear() 后逐条 add_entry(\"Bar N\", color)",
            "5. 加入 plot.model_mut() 并让控件统一绘制",
        ],
        export_size: (602, 432),
        build: plot2d::build_bar_chart,
    },
    SceneSpec {
        id: "box_chart",
        title: "Box Chart",
        category: "2D Plots",
        summary: "Two box series with whiskers, outliers and a legend.",
        steps: &[
            "1. 创建 Plot2D 控件并设置 Sample/Value 坐标轴",
            "2. BoxSample::with_whiskers(x, samples, low, high) 生成统计样本",
            "3. BoxPlotItem::new 设置描边、填充、线宽与离群点半径",
            "4. layout_config_mut().legend_width = 150 预留图例宽度",
            "5. 两组 BoxPlotItem 依次加入 plot.model_mut()",
        ],
        export_size: (702, 532),
        build: plot2d::build_box_chart,
    },
    SceneSpec {
        id: "spectrogram",
        title: "Spectrogram",
        category: "2D Plots",
        summary: "96x96 density matrix rendered with the viridis colour map.",
        steps: &[
            "1. 创建 Plot2D 控件并关闭图例",
            "2. 按行列循环生成 96x96 高度矩阵 values",
            "3. SpectrogramItem::from_matrix(\"\", rows, cols, values, x, y)",
            "4. item.set_preset(ColorMapPreset::Viridis) 选择色带",
            "5. 加入 plot.model_mut()，网格与坐标轴由 Plot2D 统一绘制",
        ],
        export_size: (610, 430),
        build: plot2d::build_spectrogram,
    },
    SceneSpec {
        id: "vector_field",
        title: "Vector Field",
        category: "2D Plots",
        summary: "Arrow field coloured by magnitude using the plasma map.",
        steps: &[
            "1. 创建 Plot2D 控件并设置 -10..10 的方形范围",
            "2. 在 2 步长网格上生成 VectorSample::new(x, y, vx, vy)",
            "3. VectorFieldItem::new(\"Vector Field\", samples)",
            "4. set_color_map(Some(Box::new(ColorMapPreset::Plasma.linear())))",
            "5. set_line_width(1.4) 后加入 plot.model_mut()",
        ],
        export_size: (620, 480),
        build: plot2d::build_vector_field,
    },
    SceneSpec {
        id: "trading_chart",
        title: "Trading Chart",
        category: "2D Plots",
        summary: "OHLC candlestick series with up/down colours.",
        steps: &[
            "1. 创建 Plot2D 控件并设置 Day/Price 范围",
            "2. 用确定性随机游走生成 OhlcSample::new(t, open, high, low, close)",
            "3. TradingItem::new(\"BMW\", samples).with_style(TradingStyle::Candlestick)",
            "4. setUp_color / set_down_color 设置涨跌色，set_bar_width(0.62)",
            "5. 加入 plot.model_mut() 并由控件绘制",
        ],
        export_size: (610, 420),
        build: plot2d::build_trading_chart,
    },
    SceneSpec {
        id: "polar_plot",
        title: "Polar Plot",
        category: "Polar",
        summary: "Spiral and rose curves on a radial grid with a legend.",
        steps: &[
            "1. PolarChart::new(rect) 创建极坐标控件并设置标题与边距",
            "2. set_radial_scale / set_angular_scale / set_tick_counts 配置刻度",
            "3. add_item(PolarGrid::new().with_ticks(4, 12)) 绘制极坐标网格",
            "4. PolarCurve::new(\"Spiral\", points).with_color/with_line_width/with_markers",
            "5. 同样方式加入 Rose 曲线，图例由 with_legend 注册",
        ],
        export_size: (680, 620),
        build: polar::build_polar_plot,
    },
    SceneSpec {
        id: "figure_sheet",
        title: "Figure Sheet",
        category: "Figure",
        summary: "2x2 panels plus a spanning multi-axis row via fractional layout.",
        steps: &[
            "1. PlotFigure::with_grid(rect, 3, 2) 创建 3x2 容量并设置标题",
            "2. FractionalLayout::insert(0..4, FractionRect) 排 2x2 面板",
            "3. insert(4, (0, 0.67, 1.0, 0.33)) 让第五个面板跨两列",
            "4. set_layout_mode(Fractional) + set_fractional_layout(Some(layout))",
            "5. add_chart 加入 Line/Bar/Scatter/Area 及带次轴的 LineChart",
        ],
        export_size: (960, 640),
        build: figure::build_figure_sheet,
    },
    SceneSpec {
        id: "multi_axes",
        title: "Multi Axes Plot",
        category: "Figure",
        summary: "Parasite axes on all four edges around shared curves and bars.",
        steps: &[
            "1. ParasitePlot::new(rect) 创建共享画布与寄生轴容器",
            "2. set_gutter_width(28) 设置每条轴占用的像素宽度",
            "3. attach_axis_with_range(edge, label, min, max) 在四边挂多条轴",
            "4. Plot2D 模型关闭自身坐标轴/图例，只保留网格与曲线、柱形",
            "5. 在 Draw 中先画到 model.canvas_rect()，再画 ParasitePlot 的轴",
        ],
        export_size: (960, 620),
        build: multi_axis::build_multi_axis,
    },
    SceneSpec {
        id: "surface_3d",
        title: "3D Surface",
        category: "3D",
        summary: "Sampled ripple surface with viridis colours, frame and axis labels.",
        steps: &[
            "1. Chart3D::new(rect) 创建 3D 控件，model_mut().set_background(WHITE)",
            "2. Camera::new(eye, target, up) 设置 Z 朝上的等角视角",
            "3. Function3D::new(x_interval, y_interval, 37, 37).with_color_map(Viridis)",
            "4. function.sample(|x, y| ...) -> Surface3D -> to_mesh -> add_mesh",
            "5. add_line 绘制包围框，add_label 放置 X/Y/Z 标签",
        ],
        export_size: (820, 600),
        build: spatial3d::build_surface_3d,
    },
    SceneSpec {
        id: "enrichments_3d",
        title: "3D Enrichments",
        category: "3D",
        summary: "Cone, box, arrow, dot, crosshair, helix line and scatter ring.",
        steps: &[
            "1. Chart3D 设置白底相机，Function3D 采样一块小型底面",
            "2. Cone3D / Box3D / Arrow3D / Dot3D / CrossHair3D 实现 Enrichment3D",
            "3. 调用 to_mesh() 并把生成的网格 add_mesh 到模型",
            "4. Line3D::new(helix).with_color/with_width 添加 3D 曲线",
            "5. Scatter3D::from_points(..).with_point_size(5.0) + add_scatter",
        ],
        export_size: (820, 600),
        build: spatial3d::build_enrichments_3d,
    },
    SceneSpec {
        id: "oscilloscope",
        title: "Oscilloscope",
        category: "Live",
        summary: "Waveform trace driven by Start/Clear/Symbols/Points/Delay controls.",
        steps: &[
            "1. Plot2D 设置 Samples 0..1000、Signal -1.2..1.2 与网格",
            "2. 由 Points 决定采样数，Delay 平移相位，生成正弦叠加波形",
            "3. CurveItem 叠加 Circle 符号（Symbols 勾选时显示）",
            "4. 点击 Start 重建条目并替换同标题的旧条目",
            "5. Clear 清空波形，Symbols/Points/Delay 变化后立即重绘",
        ],
        export_size: (900, 560),
        build: live::build_oscilloscope,
    },
    SceneSpec {
        id: "realtime",
        title: "Real Time Plot",
        category: "Live",
        summary: "CyclicPointSeries ring buffer that scrolls as samples arrive.",
        steps: &[
            "1. Plot2D 设置 Time 0..120 与 Value -1.5..1.5，保留图例",
            "2. CyclicPointSeries::new(120).with_title/with_color 创建环形缓冲",
            "3. 预填 120 个样本，push 超出容量时自动丢弃最旧样本",
            "4. 点击 Start 继续 push 新样本并替换模型里的同标题条目",
            "5. Clear 清空缓冲并重置时间游标",
        ],
        export_size: (900, 560),
        build: live::build_realtime,
    },
    SceneSpec {
        id: "dials_compass",
        title: "Dials and Compass",
        category: "Meters",
        summary: "Three compass roses, two dials and a zone gauge in a 3x2 board.",
        steps: &[
            "1. 按 3x2 网格计算六个子矩形（含 16px 间距）",
            "2. CompassRose::new 设置直射/扇形玫瑰与 heading",
            "3. Dial::new 设置 set_range/set_value/set_notches_visible",
            "4. Gauge::new 设置 needle style 与三段 GaugeZone 阈值",
            "5. 组合控件在 Draw 中更新子矩形并依次绘制",
        ],
        export_size: (760, 500),
        build: meters::build_dials_compass,
    },
    SceneSpec {
        id: "interaction",
        title: "Axis Interaction",
        category: "Interaction",
        summary: "Wheel zoom, drag pan, seeded crosshair and hover tooltip.",
        steps: &[
            "1. Plot2D 创建两条曲线并开启符号叠加",
            "2. attach_interactions(PlotInteractions::new()) 启用滚轮缩放与拖拽平移",
            "3. layout_in(rect).canvas + PointMapper 计算数据点像素位置",
            "4. ChartCrosshair::show_at_data(anchor, (x, y)) 后 attach_crosshair",
            "5. ChartTooltip::show_at(anchor, lines) 后 attach_tooltip",
        ],
        export_size: (900, 560),
        build: interaction::build_interaction,
    },
];

/// Builds the widget for scene `index`, falling back to the first scene when out of range.
pub fn build_scene(index: usize, rect: Rect) -> Box<dyn Widget> {
    let spec = SCENES.get(index).unwrap_or(&SCENES[0]);
    (spec.build)(rect)
}

/// Renders a contact sheet of six gallery scenes to a PNG through the software rasteriser.
///
/// The grid reuses [`build_scene`], so the committed README picture is painted by the same
/// production widgets that the interactive demo and the SVG exporter use.
pub fn export_gallery_png(path: &Path) -> Result<(), String> {
    const WIDTH: u32 = 1200;
    const HEIGHT: u32 = 900;
    const MARGIN: i32 = 16;
    const GAP: i32 = 12;
    const COLUMNS: usize = 3;
    const ROWS: usize = 2;
    const SCENE_IDS: [&str; COLUMNS * ROWS] =
        ["simple_plot", "bar_chart", "box_chart", "polar_plot", "surface_3d", "dials_compass"];

    rust_widgets::widget::census::install_preset_appearances();
    {
        let mut manager = global_theme_manager();
        let _ = manager.set_appearance(AppearanceMode::Light);
    }

    let root = register(Box::new(Window::new(
        "rust_widgets — Charts gallery".to_string(),
        Rect::new(0, 0, WIDTH, HEIGHT),
    )))
    .ok_or_else(|| "the widget registry did not accept the gallery window".to_string())?;

    let cell_w = (WIDTH as i32 - MARGIN * 2 - GAP * (COLUMNS as i32 - 1)) / COLUMNS as i32;
    let cell_h = (HEIGHT as i32 - MARGIN * 2 - GAP * (ROWS as i32 - 1)) / ROWS as i32;
    for (slot, id) in SCENE_IDS.iter().enumerate() {
        let index = SCENES
            .iter()
            .position(|spec| spec.id == *id)
            .ok_or_else(|| format!("scene `{id}` is not registered"))?;
        let column = (slot % COLUMNS) as i32;
        let row = (slot / COLUMNS) as i32;
        let rect = Rect::new(
            MARGIN + column * (cell_w + GAP),
            MARGIN + row * (cell_h + GAP),
            cell_w as u32,
            cell_h as u32,
        );
        let widget = build_scene(index, rect);
        let child = register(widget)
            .ok_or_else(|| format!("the widget registry did not accept scene `{id}`"))?;
        with_widget_mut(root, |parent| parent.add_child(child));
    }

    let frame = render_frame_tree(root, Size::new(WIDTH, HEIGHT), Color::rgb(248, 249, 251))
        .ok_or_else(|| "the gallery frame could not be painted".to_string())?;
    let decoded = rust_widgets::image::DecodedImage::new(
        rust_widgets::image::ImageFormat::Rgba8,
        rust_widgets::image::ImageData::Rgba8(frame),
        WIDTH,
        HEIGHT,
    );
    let png = rust_widgets::image::encode(&decoded, rust_widgets::image::ImageFormat::Png)
        .map_err(|error| format!("PNG encode failed: {error:?}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    std::fs::write(path, png)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    Ok(())
}

/// Renders scene `index` into an SVG document at the supplied size.
pub fn render_scene_svg(index: usize, width: u32, height: u32) -> Option<String> {
    if width == 0 || height == 0 {
        return None;
    }
    let spec = SCENES.get(index)?;
    let rect = Rect::new(0, 0, width, height);
    let mut widget = (spec.build)(rect);
    let draw = widget.as_draw_mut()?;
    Some(render_widget_to_svg(draw, rect))
}

/// Writes every scene SVG into `dir` using each scene's suggested export size.
pub fn export_all_svgs(dir: &Path) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    let mut written = Vec::with_capacity(SCENES.len());
    for (index, spec) in SCENES.iter().enumerate() {
        let (width, height) = spec.export_size;
        let svg = render_scene_svg(index, width, height)
            .ok_or_else(|| format!("scene {} produced no SVG", spec.id))?;
        let path = dir.join(format!("{}.svg", spec.id));
        std::fs::write(&path, svg)
            .map_err(|error| format!("could not write {}: {error}", path.display()))?;
        written.push(path.display().to_string());
    }
    Ok(written)
}
