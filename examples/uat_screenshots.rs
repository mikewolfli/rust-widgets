// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Renders a few complex, composed user interfaces to PNG through the **real** widget tree and
//! the software rasteriser — no window server, no GPU, no screenshot of a mock.
//!
//! ```text
//! cargo run --example uat_screenshots
//! ```
//!
//! Output: `docs/screenshots/{dashboard,settings,gallery}.png`.
//!
//! Every control is the production widget created by `WidgetFactory`, mounted through
//! `widget::runtime::register`, laid out with real geometry, and painted by `render_frame_tree`
//! (the same tree walker the Linux/GTK path uses). The table is a real `DataGrid` bound to a
//! `VecTableModel`; the charts are real `BarChart`/`LineChart` instances with series data.

use std::sync::Arc;

use rust_widgets::core::{Color, ObjectId, Rect, Size};
use rust_widgets::widget::capability::{CapabilityValue, WidgetFactory};
use rust_widgets::widget::chart_widgets::bar_chart::BarSeries;
use rust_widgets::widget::chart_widgets::line_chart::LineSeries;
use rust_widgets::widget::chart_widgets::{BarChart, LineChart};
use rust_widgets::widget::runtime::{register, render_frame_tree, with_widget_mut};
use rust_widgets::widget::view_widgets::{DataGrid, TableModelDataSource, VecTableModel};
use rust_widgets::widget::{Widget, Window};

const OUT_DIR: &str = "docs/screenshots";
const CANVAS: Color = Color::rgb(244, 246, 250);

struct Scene {
    root: ObjectId,
    width: u32,
    height: u32,
}

impl Scene {
    fn new(title: &str, width: u32, height: u32) -> Self {
        let root =
            register(Box::new(Window::new(title.to_string(), Rect::new(0, 0, width, height))))
                .expect("a test thread has a widget registry");
        Self { root, width, height }
    }

    fn add(&self, widget: Box<dyn Widget>) -> ObjectId {
        let id = register(widget).expect("a test thread has a widget registry");
        with_widget_mut(self.root, |parent| parent.add_child(id));
        id
    }

    fn named(
        &self,
        factory: &WidgetFactory,
        name: &str,
        rect: Rect,
        text: &str,
    ) -> Option<ObjectId> {
        let mut widget = factory.create(name, rect, text)?;
        widget.set_geometry(rect);
        Some(self.add(widget))
    }

    fn label(&self, factory: &WidgetFactory, rect: Rect, text: &str) -> ObjectId {
        self.named(factory, "label", rect, text).expect("label is a core control")
    }

    fn button(&self, factory: &WidgetFactory, rect: Rect, text: &str) -> ObjectId {
        self.named(factory, "button", rect, text).expect("button is a core control")
    }

    fn group(&self, factory: &WidgetFactory, rect: Rect, title: &str) -> ObjectId {
        self.named(factory, "group_box", rect, title).expect("group box is a core control")
    }

    fn set(&self, id: ObjectId, name: &str, value: CapabilityValue) {
        let _ = rust_widgets::write_widget_property_by_id(id, name, value);
    }

    fn save(&self, name: &str) {
        let size = Size::new(self.width, self.height);
        let frame = render_frame_tree(self.root, size, CANVAS).expect("the tree paints a frame");
        let decoded = rust_widgets::image::DecodedImage::new(
            rust_widgets::image::ImageFormat::Rgba8,
            rust_widgets::image::ImageData::Rgba8(frame),
            self.width,
            self.height,
        );
        let png = rust_widgets::image::encode(&decoded, rust_widgets::image::ImageFormat::Png)
            .expect("the encoder writes a PNG");
        let path = format!("{OUT_DIR}/{name}.png");
        std::fs::write(&path, png).expect("the screenshot is writable");
        println!("wrote {path} ({} bytes)", std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0));
    }
}

fn main() {
    std::fs::create_dir_all(OUT_DIR).expect("the screenshots directory is creatable");
    set_appearance(rust_widgets::theme::AppearanceMode::Light);
    dashboard("dashboard");
    set_appearance(rust_widgets::theme::AppearanceMode::Dark);
    dashboard("dashboard-dark");
    set_appearance(rust_widgets::theme::AppearanceMode::Light);
    settings();
    gallery();
}

/// Switches the process-wide appearance, dropping the manager guard before any widget is built
/// (the guard is non-reentrant, and control construction reads the theme).
fn set_appearance(mode: rust_widgets::theme::AppearanceMode) {
    let mut manager = rust_widgets::theme::global_theme_manager();
    let _ = manager.set_appearance(mode);
}

/// A finance-style analytics dashboard: header, navigation, KPI cards, two charts, a data table
/// and a status footer.
fn dashboard(name: &str) {
    let factory = WidgetFactory::new_with_defaults();
    let scene = Scene::new("Atlas Analytics — Dashboard", 1000, 700);

    // Header.
    scene.label(&factory, Rect::new(24, 44, 320, 34), "Atlas Analytics");
    scene.label(&factory, Rect::new(24, 74, 420, 20), "Operations overview · FY 2026 · live");
    for (x, text) in [(590, "Overview"), (684, "Reports"), (778, "Settings"), (872, "Sign out")] {
        scene.button(&factory, Rect::new(x, 52, 96, 32), text);
    }

    // Sidebar.
    let nav = scene.group(&factory, Rect::new(16, 112, 200, 520), "Workspace");
    let _ = nav;
    for (index, text) in
        ["Dashboard", "Customers", "Orders", "Inventory", "Billing", "Team", "Audit log"]
            .iter()
            .enumerate()
    {
        let y = 152 + (index as i32) * 44;
        scene.button(&factory, Rect::new(28, y, 176, 34), text);
    }
    let health = scene.named(&factory, "progress_bar", Rect::new(28, 596, 176, 12), "health");
    if let Some(id) = health {
        scene.set(id, "value", CapabilityValue::Int(82));
    }
    scene.label(&factory, Rect::new(28, 612, 176, 18), "Service health 82%");

    // KPI cards.
    for (x, (title, value, delta)) in [
        (232, ("Revenue", "$1.24M", "+12.4%")),
        (424, ("Orders", "18,402", "+8.1%")),
        (616, ("Customers", "7,915", "+3.7%")),
        (808, ("Churn", "1.9%", "-0.4%")),
    ] {
        scene.group(&factory, Rect::new(x, 112, 176, 84), title);
        scene.label(&factory, Rect::new(x + 14, 138, 148, 28), value);
        scene.label(&factory, Rect::new(x + 14, 166, 148, 18), delta);
    }

    // Charts.
    let mut bars = BarChart::new(Rect::new(232, 212, 360, 200));
    bars.set_title("Revenue by quarter");
    bars.set_show_legend(true);
    bars.set_series(
        vec![
            BarSeries::new("Revenue", vec![42.0, 55.0, 48.0, 72.0]),
            BarSeries::new("Cost", vec![28.0, 31.0, 34.0, 39.0]),
        ],
        vec!["Q1".to_string(), "Q2".to_string(), "Q3".to_string(), "Q4".to_string()],
    );
    scene.add(Box::new(bars));

    let mut line = LineChart::new(Rect::new(608, 212, 376, 200));
    line.set_title("Active users (weekly)");
    line.set_series(vec![
        LineSeries::new(
            "Desktop",
            vec![(0.0, 120.0), (1.0, 148.0), (2.0, 141.0), (3.0, 176.0), (4.0, 190.0)],
        ),
        LineSeries::new(
            "Mobile",
            vec![(0.0, 82.0), (1.0, 96.0), (2.0, 118.0), (3.0, 126.0), (4.0, 152.0)],
        ),
    ]);
    scene.add(Box::new(line));

    // Real virtualised table.
    let mut grid = DataGrid::new(Rect::new(232, 428, 752, 204));
    grid.set_data_source(Arc::new(TableModelDataSource::new(Arc::new(VecTableModel::with_rows(
        vec![
            "Order".to_string(),
            "Customer".to_string(),
            "Status".to_string(),
            "Amount".to_string(),
        ],
        (0..24)
            .map(|index| {
                vec![
                    format!("INV-{:04}", 1040 + index),
                    ["Aurora", "Northwind", "Contoso", "Fabrikam"][index % 4].to_string(),
                    ["Paid", "Pending", "Refunded"][index % 3].to_string(),
                    format!("${}", 120 + index * 37),
                ]
            })
            .collect(),
    )))));
    grid.set_header_labels(&["Order", "Customer", "Status", "Amount"]);
    scene.add(Box::new(grid));

    // Footer.
    let status = scene.named(&factory, "progress_bar", Rect::new(232, 648, 520, 10), "sync");
    if let Some(id) = status {
        scene.set(id, "value", CapabilityValue::Int(64));
    }
    scene.label(&factory, Rect::new(764, 642, 220, 20), "Synced 2 min ago · 24 orders");

    scene.save(name);
}

/// A grouped settings form with text, numeric, choice and boolean controls.
fn settings() {
    let factory = WidgetFactory::new_with_defaults();
    let scene = Scene::new("Atlas Analytics — Settings", 820, 640);

    scene.label(&factory, Rect::new(24, 44, 420, 32), "Workspace settings");
    scene.label(
        &factory,
        Rect::new(24, 74, 520, 20),
        "Changes apply to every member of this workspace.",
    );

    scene.group(&factory, Rect::new(24, 112, 372, 360), "Account");
    for (y, text) in [(148, "Display name"), (200, "Email"), (252, "Seat count"), (304, "Region")] {
        scene.label(&factory, Rect::new(44, y, 130, 24), text);
    }
    let name = scene.named(&factory, "line_edit", Rect::new(180, 144, 196, 30), "name");
    if let Some(id) = name {
        scene.set(id, "text", CapabilityValue::String("Atlas Operations".to_string()));
    }
    let email = scene.named(&factory, "line_edit", Rect::new(180, 196, 196, 30), "email");
    if let Some(id) = email {
        scene.set(id, "text", CapabilityValue::String("ops@atlas.example".to_string()));
    }
    if let Some(id) = scene.named(&factory, "spin_box", Rect::new(180, 248, 120, 30), "seats") {
        scene.set(id, "value", CapabilityValue::Int(48));
    }
    if let Some(id) = scene.named(&factory, "combo_box", Rect::new(180, 300, 196, 30), "region") {
        for item in ["Global", "Europe", "North America", "Asia Pacific"] {
            let _ = rust_widgets::combo_box_add_item(id, item);
        }
        let _ = rust_widgets::combo_box_set_current_index(id, 1);
    }
    if let Some(id) = scene.named(&factory, "check_box", Rect::new(44, 356, 320, 28), "notify") {
        scene.set(
            id,
            "text",
            CapabilityValue::String("Email me about billing changes".to_string()),
        );
        scene.set(id, "checked", CapabilityValue::Bool(true));
    }

    scene.group(&factory, Rect::new(424, 112, 372, 360), "Preferences");
    scene.label(&factory, Rect::new(444, 148, 150, 24), "Refresh interval");
    if let Some(id) = scene.named(&factory, "slider", Rect::new(444, 184, 320, 28), "interval") {
        scene.set(id, "value", CapabilityValue::Int(64));
    }
    scene.label(&factory, Rect::new(444, 228, 150, 24), "Cache budget");
    if let Some(id) = scene.named(&factory, "slider", Rect::new(444, 264, 320, 28), "cache") {
        scene.set(id, "value", CapabilityValue::Int(38));
    }
    if let Some(id) = scene.named(&factory, "toggle_button", Rect::new(444, 316, 150, 32), "beta") {
        scene.set(id, "checked", CapabilityValue::Bool(true));
    }
    scene.label(&factory, Rect::new(610, 322, 170, 22), "Beta features");
    if let Some(id) = scene.named(&factory, "progress_bar", Rect::new(444, 372, 320, 12), "storage")
    {
        scene.set(id, "value", CapabilityValue::Int(73));
    }
    scene.label(&factory, Rect::new(444, 392, 320, 20), "Storage used 73% of 250 GB");

    // Footer actions.
    scene.button(&factory, Rect::new(532, 512, 120, 36), "Cancel");
    scene.button(&factory, Rect::new(664, 512, 132, 36), "Save changes");
    scene.label(&factory, Rect::new(24, 520, 460, 20), "Last saved 2026-12-07 09:41 · by mike");

    scene.save("settings");
}

/// A component gallery: two rows of the production controls, side by side.
fn gallery() {
    let factory = WidgetFactory::new_with_defaults();
    let scene = Scene::new("Atlas Analytics — Component gallery", 1000, 1080);

    scene.label(&factory, Rect::new(24, 44, 520, 32), "Component gallery");
    scene.label(
        &factory,
        Rect::new(24, 74, 620, 20),
        "Production widgets, painted by the software rasteriser.",
    );

    let names: &[(&str, u32, u32)] = &[
        ("button", 180, 34),
        ("toggle_button", 180, 34),
        ("check_box", 180, 28),
        ("radio_button", 180, 28),
        ("switch", 120, 28),
        ("line_edit", 180, 32),
        ("spin_box", 180, 32),
        ("combo_box", 180, 32),
        ("slider", 180, 28),
        ("progress_bar", 180, 14),
        ("segmented_control", 180, 32),
        ("date_edit", 180, 32),
        ("time_edit", 180, 32),
        ("cascader", 180, 32),
        ("breadcrumb", 180, 28),
        ("pagination", 180, 30),
        ("tab_widget", 240, 120),
        ("accordion", 240, 120),
        ("list_view", 240, 120),
        ("tree_view", 240, 120),
        ("scroll_area", 240, 120),
        ("bar_chart", 240, 140),
        ("line_chart", 240, 140),
        ("pie_chart", 240, 140),
        ("gauge", 160, 120),
        ("qr_code", 140, 140),
        ("timeline_widget", 240, 120),
        ("command_link", 180, 32),
    ];

    let columns = 4;
    let cell_w = 220;
    let cell_h = 132;
    for (index, (name, w, h)) in names.iter().enumerate() {
        let column = index % columns;
        let row = index / columns;
        let x = 24 + (column as i32) * cell_w;
        let y = 112 + (row as i32) * cell_h;
        scene.label(&factory, Rect::new(x, y, 190, 20), name);
        let rect = Rect::new(x, y + 24, *w, *h);
        let _ = scene.named(&factory, name, rect, name);
    }

    scene.save("gallery");
}
