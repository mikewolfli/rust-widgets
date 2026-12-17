// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar plot item protocol.

use crate::base::PolarPoint;
use crate::engine::types::ChartContext;

use super::layout::PolarLayout;

/// A drawable item registered in a [`crate::polar::chart::PolarChart`].
pub trait PolarItem {
    /// The item's identifying title.
    fn title(&self) -> &str;

    /// Whether the item is currently painted.
    fn is_visible(&self) -> bool {
        true
    }

    /// Sets whether the item is painted.
    fn set_visible(&mut self, visible: bool);

    /// Optional label shown in a legend.
    fn legend_label(&self) -> Option<&str> {
        None
    }

    /// Swatch colour used when the item appears in the chart legend.
    fn legend_color(&self) -> Option<rust_widgets::core::Color> {
        None
    }

    /// Optional tooltip text for a polar position.
    fn tooltip(&self, _point: PolarPoint) -> Option<String> {
        None
    }

    /// Data points offered to the shared nearest-point picker.
    fn pick_points(&self) -> Vec<PolarPoint> {
        Vec::new()
    }

    /// Draws the item using `layout` and the chart context.
    fn draw(&self, layout: &PolarLayout, ctx: &mut dyn ChartContext);

    /// Whether the item requests a repaint of its dirty region.
    fn dirty_notify(&self) -> bool {
        false
    }
}
