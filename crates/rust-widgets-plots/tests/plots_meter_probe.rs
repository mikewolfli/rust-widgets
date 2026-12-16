// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Meter-family integration probe for the capability path (W9-24).
//!
//! `RangeGauge` is the meter control registered through the plots capability table. This probe
//! mounts it through the factory, subscribes to its published `value_changed` event, applies the
//! verification sample, and renders it through the real draw bridge.

#![cfg(all(feature = "meter", device_profile))]

use std::sync::{Arc, Mutex};

use rust_widgets::core::Rect;
use rust_widgets::widget::capability::coercion::widget_as_mut;
use rust_widgets::widget::capability::types::CapabilityValue;
use rust_widgets::widget::capability::WidgetFactory;
use rust_widgets::widget::WidgetKind;
use rust_widgets_plots::meter::RangeGauge;

#[test]
fn range_gauge_mounts_emits_draws_and_takes_the_sample() {
    let factory = WidgetFactory::new_with_extensions(&[rust_widgets_plots::install])
        .expect("plots install must succeed");
    let capability = factory.capability("range_gauge").expect("range_gauge is registered");
    assert_eq!(capability.kind, WidgetKind::Gauge);
    for name in ["value_changed", "band_clicked"] {
        assert!(
            capability.events.iter().any(|event| event.name == name),
            "range_gauge publishes `{name}`"
        );
    }

    let rect = Rect::new(0, 0, 200, 160);
    let mut widget = factory.create("range_gauge", rect, "").expect("range_gauge constructs");
    assert_eq!(widget.kind(), WidgetKind::Gauge);
    assert_eq!(widget.geometry(), rect);

    let signal = widget.event_signal_dyn("value_changed").expect("value_changed resolves");
    assert_eq!(signal.name(), "value_changed");
    let seen = Arc::new(Mutex::new(None));
    let seen_slot = Arc::clone(&seen);
    let connection = signal.subscribe(Box::new(move |value| {
        if let CapabilityValue::Float(value) = value {
            *seen_slot.lock().expect("seen lock") = Some(*value);
        }
    }));
    factory
        .write_property(widget.as_mut(), "value", CapabilityValue::Float(72.0))
        .expect("value is writable");
    assert_eq!(*seen.lock().expect("seen lock"), Some(72.0));
    assert!(signal.disconnect(connection));
    assert_eq!(signal.slot_count(), 0);

    assert!(rust_widgets_plots::sample::apply("range_gauge", widget.as_mut()));
    assert_eq!(factory.read_property(widget.as_ref(), "value"), Ok(CapabilityValue::Float(64.0)));
    assert_eq!(
        factory.read_property(widget.as_ref(), "label"),
        Ok(CapabilityValue::String("CPU load".to_string()))
    );

    let gauge = widget_as_mut::<RangeGauge>(widget.as_mut()).expect("factory built a RangeGauge");
    assert_eq!(gauge.value(), 64.0);
    assert_eq!(gauge.range(), Some((30.0, 80.0)));
    assert_eq!(gauge.target(), Some(85.0));
    let svg = rust_widgets::widget::svg::render_to_svg(gauge);
    assert!(svg.starts_with("<svg"), "range gauge renders an SVG document");
    assert!(svg.contains("</svg>"), "range gauge closes its SVG document");
    assert!(svg.len() > 500, "range gauge paints its dial, range band and readout");
}
