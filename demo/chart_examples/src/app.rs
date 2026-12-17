//! Chart Examples Demo — Gallery 风格组合图表示例。
//!
//! 左侧是示例导航，右侧上方是场景标题与说明，中间挂载组合图表控件，下方展示该场景的
//! 创建步骤；状态栏显示最近一次操作。`Oscilloscope` 与 `Real Time Plot` 场景会在
//! 标题下方显示 `Start / Clear / Help / Symbols / Points / Delay` 实时控制条。
//!
//! `render_offscreen` 与 SVG 导出共用同一个 `scenes::build_scene`，因此窗口里看到的
//! 组合与导出的矢量图不会出现两套实现。

use std::any::Any;
use std::sync::{Arc, Mutex, OnceLock};

use rust_widgets::app::{
    App, AppConfig, ButtonHandle, CheckBoxHandle, CheckState, LabelHandle, SpinBoxHandle,
    StatusBarHandle, SurfaceHandle, WidgetHandle, WindowHandle,
};
use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::theme::global_theme_manager;
use rust_widgets_plots::base::{CyclicPointSeries, Interval};
use rust_widgets_plots::engine::plot2d::PlotAxis;
use rust_widgets_plots::engine::{Plot2D as Plot2DControl, PlotItem};

use crate::scenes;
use crate::scenes::live;

/// Demo window width.
pub const WINDOW_WIDTH: u32 = 1280;
/// Demo window height.
pub const WINDOW_HEIGHT: u32 = 860;

const SIDEBAR_X: i32 = 16;
const SIDEBAR_W: u32 = 208;
const NAV_FIRST_Y: i32 = 48;
const NAV_STEP: i32 = 34;
const NAV_HEIGHT: u32 = 30;
const APPEARANCE_Y: i32 = 604;

const HEADER_X: i32 = 240;
const TITLE_Y: i32 = 14;
const SUMMARY_Y: i32 = 42;

const LIVE_Y: i32 = 68;
const LIVE_H: u32 = 26;
const HIDDEN_X: i32 = -4000;

const SCENE_X: i32 = 240;
const SCENE_Y: i32 = 100;
const SCENE_W: u32 = 1024;
const SCENE_H: u32 = 536;

const STEPS_HEADER_Y: i32 = 644;
const STEPS_FIRST_Y: i32 = 668;
const STEPS_STEP: i32 = 22;
const STEP_LABELS: usize = 5;

const STATUS_HEIGHT: u32 = 26;

fn scene_rect() -> Rect {
    Rect::new(SCENE_X, SCENE_Y, SCENE_W, SCENE_H)
}

/// Handles of the live-control strip shared by the oscilloscope and real-time scenes.
struct LiveControls {
    start: ButtonHandle,
    clear: ButtonHandle,
    help: ButtonHandle,
    symbols: CheckBoxHandle,
    points_label: LabelHandle,
    points: SpinBoxHandle,
    delay_label: LabelHandle,
    delay: SpinBoxHandle,
    unit_label: LabelHandle,
}

fn place<H: WidgetHandle>(handle: &H, x: i32, shown: bool, width: u32) {
    let x = if shown { x } else { HIDDEN_X };
    handle.set_geometry(x, LIVE_Y, width, LIVE_H);
}

impl LiveControls {
    fn set_shown(&self, shown: bool) {
        place(&self.start, 240, shown, 64);
        place(&self.clear, 308, shown, 64);
        place(&self.help, 376, shown, 64);
        place(&self.symbols, 448, shown, 110);
        place(&self.points_label, 566, shown, 50);
        place(&self.points, 620, shown, 86);
        place(&self.delay_label, 714, shown, 46);
        place(&self.delay, 764, shown, 78);
        place(&self.unit_label, 846, shown, 24);
    }
}

/// Shared application state captured by the control callbacks.
struct AppState {
    active: usize,
    surface: Option<SurfaceHandle>,
    buttons: Vec<ButtonHandle>,
    title_label: Option<LabelHandle>,
    summary_label: Option<LabelHandle>,
    step_labels: Vec<LabelHandle>,
    status: Option<StatusBarHandle>,
    live: Option<LiveControls>,
    realtime_series: CyclicPointSeries,
    realtime_next_x: f64,
}

impl AppState {
    fn new() -> Self {
        Self {
            active: usize::MAX,
            surface: None,
            buttons: Vec::new(),
            title_label: None,
            summary_label: None,
            step_labels: Vec::new(),
            status: None,
            live: None,
            realtime_series: live::initial_realtime_series(),
            realtime_next_x: live::REALTIME_CAPACITY as f64,
        }
    }
}

fn lock_state(state: &Arc<Mutex<AppState>>) -> std::sync::MutexGuard<'_, AppState> {
    state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn set_status(state: &Arc<Mutex<AppState>>, text: impl Into<String>) {
    let status = lock_state(state).status.clone();
    if let Some(status) = status {
        status.set_text(&text.into());
    }
}

fn repaint_active(state: &Arc<Mutex<AppState>>) {
    let surface = lock_state(state).surface.clone();
    if let Some(surface) = surface {
        rust_widgets::widget::runtime::request_repaint(surface.raw_id());
    }
}

fn switch_scene(win: &WindowHandle, state: &Arc<Mutex<AppState>>, index: usize) {
    if index >= scenes::SCENES.len() {
        return;
    }
    let (old_surface, previous, is_live, status) = {
        let mut guard = lock_state(state);
        if guard.active == index && guard.surface.is_some() {
            return;
        }
        let old = guard.surface.take();
        let previous = guard.active;
        guard.active = index;
        (
            old,
            previous,
            matches!(scenes::SCENES[index].id, "oscilloscope" | "realtime"),
            guard.status.clone(),
        )
    };
    if let Some(surface) = old_surface {
        surface.unmount();
    }
    let rect = scene_rect();
    let widget = scenes::build_scene(index, rect);
    let mounted = win.mount_surface(widget, rect);
    let mount_error = mounted.as_ref().err().map(|error| format!("{error:?}"));
    {
        let mut guard = lock_state(state);
        guard.surface = mounted.ok();
        if let Some(spec) = scenes::SCENES.get(previous) {
            if let Some(button) = guard.buttons.get(previous) {
                button.set_text(&format!("  {}", spec.title));
            }
        }
        if let Some(button) = guard.buttons.get(index) {
            button.set_text(&format!("> {}", scenes::SCENES[index].title));
        }
        if let Some(label) = &guard.title_label {
            label.set_text(&format!(
                "{}  —  {}",
                scenes::SCENES[index].title,
                scenes::SCENES[index].category
            ));
        }
        if let Some(label) = &guard.summary_label {
            label.set_text(scenes::SCENES[index].summary);
        }
        let steps = scenes::SCENES[index].steps;
        for (position, label) in guard.step_labels.iter().enumerate() {
            label.set_text(steps.get(position).copied().unwrap_or(""));
        }
        if let Some(live_controls) = &guard.live {
            live_controls.set_shown(is_live);
        }
    }
    if let Some(status) = status {
        match mount_error {
            Some(error) => {
                status.set_text(&format!("挂载 {} 失败: {error}", scenes::SCENES[index].title))
            }
            None => status.set_text(&format!(
                "{} — {}",
                scenes::SCENES[index].title,
                scenes::SCENES[index].summary
            )),
        }
    }
}

fn live_values(controls: Option<&LiveControls>) -> (usize, i32, bool) {
    match controls {
        Some(live) => (
            live.points.value().clamp(10, 1000) as usize,
            live.delay.value().clamp(0, 100),
            live.symbols.is_checked(),
        ),
        None => (live::OSCILLOSCOPE_POINTS, live::OSCILLOSCOPE_DELAY, true),
    }
}

fn replace_item(plot: &mut Plot2DControl, title: &str, item: Box<dyn PlotItem>) {
    plot.model_mut().remove_item(title);
    plot.model_mut().add_item(item);
}

fn live_step(state: &Arc<Mutex<AppState>>) -> String {
    let (active, surface, values) = {
        let guard = lock_state(state);
        let values = live_values(guard.live.as_ref());
        (guard.active, guard.surface.clone(), values)
    };
    let Some(spec) = scenes::SCENES.get(active) else {
        return "当前没有活动场景".to_string();
    };
    let Some(surface) = surface else {
        return format!("{} 尚未挂载完成", spec.title);
    };
    let (points, delay, symbols) = values;
    match spec.id {
        "oscilloscope" => {
            let curve = live::oscilloscope_curve(points, delay, symbols);
            let updated = surface
                .update(move |widget| {
                    let Some(plot) = (widget as &mut dyn Any).downcast_mut::<Plot2DControl>()
                    else {
                        return false;
                    };
                    replace_item(plot, "Signal", Box::new(curve));
                    true
                })
                .is_some();
            if updated {
                format!("Oscilloscope: 已重采样 {points} 点，Delay={delay}，Symbols={symbols}")
            } else {
                "Oscilloscope: 更新失败（控件已卸载）".to_string()
            }
        }
        "realtime" => {
            let (series, next_x) = {
                let mut guard = lock_state(state);
                let mut series = guard.realtime_series.clone();
                let mut next_x = guard.realtime_next_x;
                let samples = points.min(live::REALTIME_CAPACITY);
                for _ in 0..samples {
                    series.push(next_x, live::realtime_value(next_x));
                    next_x += 1.0;
                }
                guard.realtime_series = series.clone();
                guard.realtime_next_x = next_x;
                (series, next_x)
            };
            let end = next_x;
            let start = (end - live::REALTIME_CAPACITY as f64).max(0.0);
            let updated = surface
                .update(move |widget| {
                    let Some(plot) = (widget as &mut dyn Any).downcast_mut::<Plot2DControl>()
                    else {
                        return false;
                    };
                    plot.set_x_axis(
                        PlotAxis::new("Time", Interval::new(start, end)).with_tick_count(6),
                    );
                    replace_item(plot, "live signal", Box::new(series));
                    true
                })
                .is_some();
            if updated {
                format!("Real Time: 已推入 {points} 点，窗口 {start:.0}..{end:.0}")
            } else {
                "Real Time: 更新失败（控件已卸载）".to_string()
            }
        }
        _ => format!("{} 没有实时数据源（仅 Oscilloscope / Real Time 响应 Start）", spec.title),
    }
}

fn live_clear(state: &Arc<Mutex<AppState>>) -> String {
    let (active, surface) = {
        let guard = lock_state(state);
        (guard.active, guard.surface.clone())
    };
    let Some(spec) = scenes::SCENES.get(active) else {
        return "当前没有活动场景".to_string();
    };
    let Some(surface) = surface else {
        return format!("{} 尚未挂载完成", spec.title);
    };
    match spec.id {
        "oscilloscope" => {
            let curve = live::empty_oscilloscope_curve();
            let updated = surface
                .update(move |widget| {
                    let Some(plot) = (widget as &mut dyn Any).downcast_mut::<Plot2DControl>()
                    else {
                        return false;
                    };
                    replace_item(plot, "Signal", Box::new(curve));
                    true
                })
                .is_some();
            if updated {
                "Oscilloscope: 波形已清空".to_string()
            } else {
                "Oscilloscope: 清空失败（控件已卸载）".to_string()
            }
        }
        "realtime" => {
            let series = {
                let mut guard = lock_state(state);
                guard.realtime_series = live::empty_realtime_series();
                guard.realtime_next_x = 0.0;
                guard.realtime_series.clone()
            };
            let since = live::REALTIME_CAPACITY as f64;
            let updated = surface
                .update(move |widget| {
                    let Some(plot) = (widget as &mut dyn Any).downcast_mut::<Plot2DControl>()
                    else {
                        return false;
                    };
                    plot.set_x_axis(
                        PlotAxis::new("Time", Interval::new(0.0, since)).with_tick_count(6),
                    );
                    replace_item(plot, "live signal", Box::new(series));
                    true
                })
                .is_some();
            if updated {
                "Real Time: 环形缓冲已清空，时间轴已复位".to_string()
            } else {
                "Real Time: 清空失败（控件已卸载）".to_string()
            }
        }
        _ => format!("{} 没有可清空的实时数据", spec.title),
    }
}

fn live_parameters_changed(state: &Arc<Mutex<AppState>>) -> String {
    let (active, surface, values) = {
        let guard = lock_state(state);
        let values = live_values(guard.live.as_ref());
        (guard.active, guard.surface.clone(), values)
    };
    let Some(spec) = scenes::SCENES.get(active) else {
        return "当前没有活动场景".to_string();
    };
    let (points, delay, symbols) = values;
    match spec.id {
        "oscilloscope" => {
            let Some(surface) = surface else {
                return "Oscilloscope 尚未挂载完成".to_string();
            };
            let curve = live::oscilloscope_curve(points, delay, symbols);
            let updated = surface
                .update(move |widget| {
                    let Some(plot) = (widget as &mut dyn Any).downcast_mut::<Plot2DControl>()
                    else {
                        return false;
                    };
                    replace_item(plot, "Signal", Box::new(curve));
                    true
                })
                .is_some();
            if updated {
                format!("Oscilloscope: 参数更新 Points={points} Delay={delay} Symbols={symbols}")
            } else {
                "Oscilloscope: 参数更新失败（控件已卸载）".to_string()
            }
        }
        "realtime" => "Real Time: Points 控制每次 Start 推入的采样数量".to_string(),
        _ => "当前场景不使用 Symbols / Points / Delay 参数".to_string(),
    }
}

// ═══════════════════════════════════════════════════════════════════════════════
// CJK face registration (shared with `demo/control`)
// ═══════════════════════════════════════════════════════════════════════════════

static CJK_SCAN: OnceLock<Mutex<Option<std::thread::JoinHandle<Option<String>>>>> = OnceLock::new();

fn prewarm_cjk_face() {
    let _ = CJK_SCAN.set(Mutex::new(preview_common::prewarm_cjk_face()));
}

fn register_cjk_face() {
    let worker = CJK_SCAN
        .get()
        .and_then(|slot| slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take());
    let _ = preview_common::finish_cjk_face(worker);
}

/// Builds the whole window: navigation, scene header/steps, live controls and the first scene.
fn build_window(app: &mut App, dark: bool, state: &Arc<Mutex<AppState>>) -> WindowHandle {
    register_cjk_face();
    preview_common::apply_appearance_mode(dark);

    let win =
        app.new_window("Chart Examples Demo - rust_widgets", 80, 80, WINDOW_WIDTH, WINDOW_HEIGHT);

    let sidebar_title = win.new_label("Chart Examples", SIDEBAR_X, 14, SIDEBAR_W, 24);
    let _ = sidebar_title;

    let mut buttons = Vec::with_capacity(scenes::SCENES.len());
    for (index, spec) in scenes::SCENES.iter().enumerate() {
        let y = NAV_FIRST_Y + index as i32 * NAV_STEP;
        let button =
            win.new_button(&format!("  {}", spec.title), SIDEBAR_X, y, SIDEBAR_W, NAV_HEIGHT);
        let state_for_click = Arc::clone(state);
        let win_for_click = win.clone();
        button.on_click(move || {
            switch_scene(&win_for_click, &state_for_click, index);
        });
        buttons.push(button);
    }

    let appearance = win.new_button("Toggle appearance", SIDEBAR_X, APPEARANCE_Y, SIDEBAR_W, 30);
    let state_for_appearance = Arc::clone(state);
    appearance.on_click(move || {
        let next_dark = !preview_common::dark_active();
        preview_common::apply_appearance_mode(next_dark);
        repaint_active(&state_for_appearance);
        set_status(
            &state_for_appearance,
            format!("外观已切换为 {}", if next_dark { "深色" } else { "浅色" }),
        );
    });

    let title_label = win.new_label("", HEADER_X, TITLE_Y, SCENE_W, 26);
    let summary_label = win.new_label("", HEADER_X, SUMMARY_Y, SCENE_W, 20);

    let start = win.new_button("Start", 240, LIVE_Y, 64, LIVE_H);
    let state_for_start = Arc::clone(state);
    start.on_click(move || {
        let message = live_step(&state_for_start);
        set_status(&state_for_start, message);
    });

    let clear = win.new_button("Clear", 308, LIVE_Y, 64, LIVE_H);
    let state_for_clear = Arc::clone(state);
    clear.on_click(move || {
        let message = live_clear(&state_for_clear);
        set_status(&state_for_clear, message);
    });

    let help = win.new_button("Help", 376, LIVE_Y, 64, LIVE_H);
    let state_for_help = Arc::clone(state);
    help.on_click(move || {
        set_status(
            &state_for_help,
            "选择左侧示例查看创建步骤；Axis Interaction / Multi Axes 支持拖动与缩放",
        );
    });

    let symbols = win.new_checkbox("Symbols", 448, LIVE_Y, 110, LIVE_H);
    symbols.set_check_state(CheckState::Checked);
    let state_for_symbols = Arc::clone(state);
    symbols.on_value_changed(move |_| {
        let message = live_parameters_changed(&state_for_symbols);
        set_status(&state_for_symbols, message);
    });

    let points_label = win.new_label("Points", 566, LIVE_Y, 50, LIVE_H);
    let points = win.new_spin_box(620, LIVE_Y, 86, LIVE_H);
    points.set_range(10, 1000);
    points.set_value(live::OSCILLOSCOPE_POINTS as i32);
    let state_for_points = Arc::clone(state);
    points.on_value_changed(move |_| {
        let message = live_parameters_changed(&state_for_points);
        set_status(&state_for_points, message);
    });

    let delay_label = win.new_label("Delay", 714, LIVE_Y, 46, LIVE_H);
    let delay = win.new_spin_box(764, LIVE_Y, 78, LIVE_H);
    delay.set_range(0, 100);
    delay.set_value(live::OSCILLOSCOPE_DELAY);
    let state_for_delay = Arc::clone(state);
    delay.on_value_changed(move |_| {
        let message = live_parameters_changed(&state_for_delay);
        set_status(&state_for_delay, message);
    });
    let unit_label = win.new_label("ms", 846, LIVE_Y, 24, LIVE_H);

    let live_controls = LiveControls {
        start,
        clear,
        help,
        symbols,
        points_label,
        points,
        delay_label,
        delay,
        unit_label,
    };

    let steps_header =
        win.new_label("创建步骤 (Creation Steps)", HEADER_X, STEPS_HEADER_Y, 600, 20);
    let _ = steps_header;
    let mut step_labels = Vec::with_capacity(STEP_LABELS);
    for position in 0..STEP_LABELS {
        let y = STEPS_FIRST_Y + position as i32 * STEPS_STEP;
        step_labels.push(win.new_label("", HEADER_X, y, SCENE_W, 18));
    }

    let status = win.new_status_bar(
        "就绪 — 选择左侧示例",
        0,
        WINDOW_HEIGHT as i32 - STATUS_HEIGHT as i32 - 4,
        WINDOW_WIDTH,
        STATUS_HEIGHT,
    );

    {
        let mut guard = lock_state(state);
        guard.buttons = buttons;
        guard.title_label = Some(title_label);
        guard.summary_label = Some(summary_label);
        guard.step_labels = step_labels;
        guard.status = Some(status);
        guard.live = Some(live_controls);
        if let Some(live_controls) = &guard.live {
            live_controls.set_shown(false);
        }
    }

    switch_scene(&win, state, 0);
    win
}

/// Renders the demo window offscreen and returns its RGBA pixels.
pub fn render_offscreen(dark: bool, width: u32, height: u32) -> Option<Vec<u8>> {
    let mut app = App::with_config(
        AppConfig::default()
            .with_app_name("Chart Examples preview")
            .with_organization("rust_widgets"),
    );
    app.init();
    let state = Arc::new(Mutex::new(AppState::new()));
    let win = build_window(&mut app, dark, &state);
    let clear = global_theme_manager()
        .current_theme()
        .map(|theme| theme.colors.background)
        .unwrap_or(Color::WHITE);
    rust_widgets::widget::runtime::render_window_frame(
        win.raw_id(),
        Size::new(width, height),
        clear,
    )
}

/// Starts the demo application.
pub fn run() {
    let _ = rust_widgets::widget::register_shared_extension(rust_widgets_plots::install);
    println!();
    println!("╔══════════════════════════════════════════════════════════╗");
    println!("║   rust_widgets  —  Chart Examples Demo                  ║");
    println!("║   组合图表 · 创建步骤 · 交互与 3D 演示                 ║");
    println!("╚══════════════════════════════════════════════════════════╝");
    println!();

    prewarm_cjk_face();

    let state = Arc::new(Mutex::new(AppState::new()));
    let mut app = App::with_config(
        AppConfig::default().with_app_name("Chart Examples").with_organization("rust_widgets"),
    );
    let backend = rust_widgets::backend_name();
    let gui_mode = rust_widgets::runtime_gui_mode();
    println!("[run] backend={backend} gui_mode={gui_mode:?}");
    if gui_mode == rust_widgets::RuntimeGuiMode::PreviewOrStub {
        println!(
            "[run] 提示: 当前后端不创建窗口。Linux 桌面请以 `gtk-native` feature 构建。\
             无窗口环境可运行 `cargo run --bin export_scenes` 导出全部示例 SVG。"
        );
    }
    app.init();
    let want_light = std::env::args().any(|arg| arg == "--light");
    let win = build_window(&mut app, !want_light, &state);
    win.show();
    app.run();
    println!("[run] event loop exited");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenes::multi_axis::MultiAxisPlot;
    use rust_widgets_plots::figure::PlotFigure;
    use rust_widgets_plots::polar::PolarChart as PolarChartControl;
    use rust_widgets_plots::spatial3d::Chart3D as Chart3DControl;

    fn scene_index(id: &str) -> usize {
        scenes::SCENES.iter().position(|spec| spec.id == id).unwrap_or_else(|| panic!("scene {id}"))
    }

    #[test]
    fn every_scene_spec_has_metadata_and_five_steps() {
        assert!(scenes::SCENES.len() >= 12, "the demo must cover the reference example families");
        for (index, spec) in scenes::SCENES.iter().enumerate() {
            assert!(!spec.id.is_empty(), "scene {index} needs an id");
            assert!(!spec.title.is_empty(), "{} needs a title", spec.id);
            assert!(!spec.category.is_empty(), "{} needs a category", spec.id);
            assert!(!spec.summary.is_empty(), "{} needs a summary", spec.id);
            assert_eq!(spec.steps.len(), 5, "{} must carry five creation steps", spec.id);
            assert!(
                spec.steps.iter().all(|step| !step.is_empty()),
                "{} has an empty step",
                spec.id
            );
            assert!(spec.export_size.0 > 0 && spec.export_size.1 > 0, "{} export size", spec.id);
            assert!(
                !scenes::SCENES[..index].iter().any(|other| other.id == spec.id),
                "duplicate scene id {}",
                spec.id
            );
        }
    }

    #[test]
    fn every_scene_renders_a_composite_svg() {
        let _guard = rust_widgets::theme::theme_test_guard();
        preview_common::apply_appearance_mode(false);
        for (index, spec) in scenes::SCENES.iter().enumerate() {
            let (width, height) = spec.export_size;
            let svg = scenes::render_scene_svg(index, width, height)
                .unwrap_or_else(|| panic!("{} must produce an SVG", spec.id));
            assert!(svg.starts_with("<svg"), "{} must start an SVG document", spec.id);
            assert!(svg.ends_with("</svg>"), "{} must close its SVG document", spec.id);
            assert!(svg.contains("<path"), "{} must paint vector content", spec.id);
            assert!(svg.len() > 500, "{} must paint real content", spec.id);
        }
    }

    #[test]
    fn plot_scenes_compose_their_models() {
        let _guard = rust_widgets::theme::theme_test_guard();
        preview_common::apply_appearance_mode(false);

        let mut simple = scenes::build_scene(scene_index("simple_plot"), Rect::new(0, 0, 620, 430));
        let plot = (simple.as_mut() as &mut dyn Any)
            .downcast_mut::<Plot2DControl>()
            .expect("simple plot builds a Plot2D control");
        assert!(
            plot.model().legend().entries().iter().any(|entry| entry.label == "Some Points"),
            "simple plot must register its legend entry"
        );
        assert_eq!(plot.model().item_count(), 1, "simple plot holds one curve item");

        let mut polar = scenes::build_scene(scene_index("polar_plot"), Rect::new(0, 0, 680, 620));
        let chart = (polar.as_mut() as &mut dyn Any)
            .downcast_mut::<PolarChartControl>()
            .expect("polar plot builds a PolarChart control");
        assert_eq!(chart.item_count(), 3, "polar plot holds grid + spiral + rose");
        assert_eq!(chart.title(), "Polar Plot Demo");

        let mut figure =
            scenes::build_scene(scene_index("figure_sheet"), Rect::new(0, 0, 960, 640));
        let figure = (figure.as_mut() as &mut dyn Any)
            .downcast_mut::<PlotFigure>()
            .expect("figure sheet builds a PlotFigure control");
        assert_eq!(figure.model().chart_count(), 5, "figure sheet composes five panels");

        let mut multi = scenes::build_scene(scene_index("multi_axes"), Rect::new(0, 0, 960, 620));
        let multi = (multi.as_mut() as &mut dyn Any)
            .downcast_mut::<MultiAxisPlot>()
            .expect("multi axes builds the composed plot");
        assert_eq!(multi.axis_count(), 10, "multi axes attaches axes on every edge");
        assert_eq!(multi.item_count(), 3, "multi axes draws bars and two curves");

        let mut surface = scenes::build_scene(scene_index("surface_3d"), Rect::new(0, 0, 820, 600));
        let chart = (surface.as_mut() as &mut dyn Any)
            .downcast_mut::<Chart3DControl>()
            .expect("surface scene builds a Chart3D control");
        assert_eq!(chart.model().item_count(), 1, "surface scene registers its sampled mesh");
        assert_eq!(chart.model().line_count(), 12, "surface scene draws the 12 box edges");
        assert_eq!(chart.model().label_count(), 3, "surface scene labels X, Y and Z");

        let mut enrichments =
            scenes::build_scene(scene_index("enrichments_3d"), Rect::new(0, 0, 820, 600));
        let chart = (enrichments.as_mut() as &mut dyn Any)
            .downcast_mut::<Chart3DControl>()
            .expect("enrichments scene builds a Chart3D control");
        assert_eq!(chart.model().item_count(), 6, "surface + five enrichment meshes");
        assert_eq!(chart.model().scatter_count(), 1, "enrichments scene adds a scatter ring");
        assert_eq!(chart.model().line_count(), 1, "enrichments scene adds the helix curve");
        assert_eq!(chart.model().label_count(), 5, "enrichments scene labels every marker");
    }

    #[test]
    fn live_and_interaction_scenes_attach_their_controllers() {
        let _guard = rust_widgets::theme::theme_test_guard();
        preview_common::apply_appearance_mode(false);

        let mut scope = scenes::build_scene(scene_index("oscilloscope"), Rect::new(0, 0, 900, 560));
        let plot = (scope.as_mut() as &mut dyn Any)
            .downcast_mut::<Plot2DControl>()
            .expect("oscilloscope builds a Plot2D control");
        let items = plot.model().items();
        assert_eq!(items.len(), 1, "oscilloscope draws one trace");
        assert_eq!(items[0].title(), "Signal");
        let samples = items[0].series_data();
        assert_eq!(
            samples.first().map(|entry| entry.1.len()),
            Some(live::OSCILLOSCOPE_POINTS),
            "oscilloscope trace carries the configured sample count"
        );

        let mut realtime = scenes::build_scene(scene_index("realtime"), Rect::new(0, 0, 900, 560));
        let plot = (realtime.as_mut() as &mut dyn Any)
            .downcast_mut::<Plot2DControl>()
            .expect("realtime builds a Plot2D control");
        let items = plot.model().items();
        assert_eq!(items.len(), 1, "realtime draws one rolling series");
        assert_eq!(items[0].title(), "live signal");
        let samples = items[0].series_data();
        assert_eq!(
            samples.first().map(|entry| entry.1.len()),
            Some(live::REALTIME_CAPACITY),
            "realtime ring buffer starts full"
        );

        let mut interaction =
            scenes::build_scene(scene_index("interaction"), Rect::new(0, 0, 900, 560));
        let plot = (interaction.as_mut() as &mut dyn Any)
            .downcast_mut::<Plot2DControl>()
            .expect("interaction builds a Plot2D control");
        assert!(plot.is_crosshair_attached(), "interaction attaches a crosshair");
        assert!(plot.is_tooltip_attached(), "interaction attaches a tooltip");
        assert!(plot.is_interactions_attached(), "interaction attaches the wheel/drag bundle");
    }
}
