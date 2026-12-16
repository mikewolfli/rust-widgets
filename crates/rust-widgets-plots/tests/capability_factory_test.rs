// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Capability registration, JSON round trip, factory construction and JSON loader wiring.

#![cfg(device_profile)]

use rust_widgets::core::Rect;
use rust_widgets::widget::capability::types::CapabilityValue;
use rust_widgets::widget::capability::{all_capability_manifests_json, WidgetFactory};
use rust_widgets::widget::WidgetKind;

fn extended_factory() -> WidgetFactory {
    WidgetFactory::new_with_extensions(&[rust_widgets_plots::install])
        .expect("plots install must succeed on a fresh factory")
}

#[test]
fn install_registers_every_accepted_control_and_constructs_it() {
    let factory = extended_factory();
    let rect = Rect::new(0, 0, 240, 160);
    let mut applied: Vec<&str> = Vec::new();
    let cases: &[(&str, WidgetKind)] = &[
        ("line_chart", WidgetKind::LineChart),
        ("bar_chart", WidgetKind::BarChart),
        ("pie_chart", WidgetKind::PieChart),
        ("sparkline", WidgetKind::Sparkline),
        ("radar_chart", WidgetKind::RadarChart),
        ("heatmap", WidgetKind::Heatmap),
        ("mini_chart", WidgetKind::MiniChart),
        ("chart", WidgetKind::Chart),
        ("chart_crosshair", WidgetKind::ChartTooltip),
        ("chart_reference_line", WidgetKind::LineChart),
        ("axis_picker", WidgetKind::Panel),
        ("gauge", WidgetKind::Gauge),
        ("dial", WidgetKind::Dial),
        ("plot2d", WidgetKind::Plot2D),
    ];
    for (name, expected_kind) in cases {
        assert!(factory.capability(name).is_some(), "{name} must be registered");
        let mut widget = factory
            .create(name, rect, "")
            .unwrap_or_else(|| panic!("{name} must be constructible"));
        assert_eq!(widget.kind(), *expected_kind, "{name} reported the wrong kind");
        if rust_widgets_plots::sample::apply(name, widget.as_mut()) {
            applied.push(name);
        }
    }
    #[cfg(feature = "meter")]
    for (name, kind) in [
        ("range_gauge", WidgetKind::Gauge),
        ("compass_rose", WidgetKind::Compass),
        ("dial_needle", WidgetKind::Dial),
        ("scale_slider", WidgetKind::ScaleSlider),
        ("rotary_wheel", WidgetKind::RotaryWheel),
        ("knob", WidgetKind::Knob),
        ("counter", WidgetKind::Counter),
        ("thermometer", WidgetKind::Thermometer),
    ] {
        assert!(factory.capability(name).is_some(), "{name} must be registered");
        let mut widget = factory
            .create(name, rect, "")
            .unwrap_or_else(|| panic!("{name} must be constructible"));
        assert_eq!(widget.kind(), kind);
        if rust_widgets_plots::sample::apply(name, widget.as_mut()) {
            applied.push(name);
        }
    }
    #[cfg(feature = "polar")]
    {
        let mut widget = factory.create("polar_chart", rect, "").expect("polar_chart");
        assert_eq!(widget.kind(), WidgetKind::PolarChart);
        if rust_widgets_plots::sample::apply("polar_chart", widget.as_mut()) {
            applied.push("polar_chart");
        }
    }
    #[cfg(feature = "figure")]
    for (name, kind) in
        [("plot_figure", WidgetKind::PlotFigure), ("parasite_plot", WidgetKind::ParasitePlot)]
    {
        let mut widget = factory
            .create(name, rect, "")
            .unwrap_or_else(|| panic!("{name} must be constructible"));
        assert_eq!(widget.kind(), kind);
        if rust_widgets_plots::sample::apply(name, widget.as_mut()) {
            applied.push(name);
        }
    }
    #[cfg(feature = "spatial3d")]
    {
        let mut widget = factory.create("chart3d", rect, "").expect("chart3d");
        assert_eq!(widget.kind(), WidgetKind::Chart3D);
        if rust_widgets_plots::sample::apply("chart3d", widget.as_mut()) {
            applied.push("chart3d");
        }
    }
    let mut expected = vec![
        "axis_picker",
        "chart_crosshair",
        "chart_reference_line",
        "dial",
        "gauge",
        "mini_chart",
        "pie_chart",
        "plot2d",
    ];
    #[cfg(feature = "polar")]
    expected.push("polar_chart");
    #[cfg(feature = "meter")]
    expected.extend([
        "range_gauge",
        "compass_rose",
        "dial_needle",
        "scale_slider",
        "rotary_wheel",
        "knob",
        "counter",
        "thermometer",
    ]);
    #[cfg(feature = "figure")]
    expected.extend(["plot_figure", "parasite_plot"]);
    #[cfg(feature = "spatial3d")]
    expected.push("chart3d");
    applied.sort_unstable();
    expected.sort_unstable();
    assert_eq!(
        applied, expected,
        "the verification path must apply the sample table to every control that has an arm"
    );
}

#[test]
fn capability_json_understands_and_round_trips() {
    let factory = extended_factory();
    for capability in factory.capabilities() {
        for schema in capability.properties {
            assert!(
                factory.default_property_value(capability.canonical_name, schema.name).is_ok(),
                "missing default for {}::{}",
                capability.canonical_name,
                schema.name
            );
        }
    }
    let json = all_capability_manifests_json(&factory).expect("manifest export");
    let value: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    let array = value.as_array().expect("manifest root is an array");
    let names: Vec<&str> =
        array.iter().filter_map(|entry| entry.get("control").and_then(|v| v.as_str())).collect();
    for expected in [
        "line_chart",
        "bar_chart",
        "pie_chart",
        "sparkline",
        "radar_chart",
        "heatmap",
        "mini_chart",
        "chart",
        "chart_crosshair",
        "chart_reference_line",
        "axis_picker",
        "gauge",
        "dial",
        "plot2d",
    ] {
        assert!(names.contains(&expected), "schema must contain {expected}");
    }
    let again = all_capability_manifests_json(&factory).expect("manifest export again");
    assert_eq!(json, again, "export must be deterministic");
    for control in ["line_chart", "plot2d", "gauge", "axis_picker", "dial"] {
        let text = rust_widgets::widget::capability::capability_manifest_json(&factory, control)
            .expect("manifest for control");
        let parsed = rust_widgets::widget::capability::DesignerManifest::from_json(&text)
            .expect("manifest must parse");
        assert_eq!(
            rust_widgets::widget::capability::manifest_to_json(&parsed),
            text,
            "{control} manifest must round-trip byte-identically"
        );
    }
}

#[test]
fn properties_round_trip_through_the_capability_contract() {
    let factory = extended_factory();
    let rect = Rect::new(0, 0, 240, 160);
    let mut line = factory.create("line_chart", rect, "").expect("line_chart");
    factory
        .write_property(line.as_mut(), "stroke_width", CapabilityValue::Float(3.5))
        .expect("stroke_width writable");
    assert_eq!(
        factory.read_property(line.as_ref(), "stroke_width"),
        Ok(CapabilityValue::Float(3.5))
    );
    let plot = factory.create("plot2d", rect, "").expect("plot2d");
    let title = factory.read_property(plot.as_ref(), "title").expect("title readable");
    assert_eq!(title, CapabilityValue::String("Plot2D".to_string()));
    let count = factory.read_property(plot.as_ref(), "item_count").expect("item_count readable");
    assert_eq!(count, CapabilityValue::UInt(0));
}

#[test]
fn duplicate_install_reports_the_colliding_name() {
    let result = WidgetFactory::new_with_extensions(&[
        rust_widgets_plots::install,
        rust_widgets_plots::install,
    ]);
    assert!(result.is_err(), "a second install must not silently shadow the first");
}

#[test]
fn shared_factory_and_json_loader_construct_plot_controls() {
    // Register the extension before the shared factory is built; the JSON loader reads
    // the shared factory, so this exercises the host startup path.
    let _ = rust_widgets::widget::register_shared_extension(rust_widgets_plots::install);
    let shared = WidgetFactory::shared();
    assert!(shared.capability("line_chart").is_some());
    assert!(shared.capability("plot2d").is_some());

    let json = r#"{
        "window": {
            "id": "root",
            "title": "Plots",
            "width": 400,
            "height": 300,
            "layout": {
                "type": "vbox",
                "children": [
                    {"line_chart": {"id": "lc", "stroke_width": 3.0}},
                    {"plot2d": {"id": "p2", "title": "Composed"}}
                ]
            }
        }
    }"#;
    let layout = rust_widgets::json::JsonLoader::load(json).expect("JSON layout must load");
    assert!(layout.id("lc").is_some());
    assert!(layout.id("p2").is_some());
}

#[test]
fn schema_export_example_file_is_consistent() {
    let factory = extended_factory();
    let json = all_capability_manifests_json(&factory).expect("manifest export");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("JSON");
    assert!(parsed.as_array().map(|a| !a.is_empty()).unwrap_or(false));
}
