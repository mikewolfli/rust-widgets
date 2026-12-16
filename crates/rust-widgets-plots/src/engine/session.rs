// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Stateful high-level plotting session over [`Plot2D`].

use rust_widgets::core::Color;

use crate::base::ColorCycle;
use crate::engine::plot2d::Plot2D;
use crate::engine::style_spec::{StyleSpec, StyleSpecError};
use crate::items::{BarsItem, CurveItem, CurveStyle};

/// Owns the current axes list, active axes index and series colour cycle.
///
/// Convenience constructors (`plot`, `bar`, `scatter`) lower to the regular
/// `items` primitives and add them to the active [`Plot2D`]. Export helpers
/// delegate to the existing engine export paths.
pub struct PlotSession {
    axes: Vec<Plot2D>,
    current_axis: usize,
    color_cycle: ColorCycle,
}

impl Default for PlotSession {
    fn default() -> Self {
        Self::new()
    }
}

impl PlotSession {
    /// Creates a session with one empty axes.
    pub fn new() -> Self {
        Self { axes: vec![Plot2D::new()], current_axis: 0, color_cycle: ColorCycle::new() }
    }

    /// Adds another axes with `title` and returns its index.
    pub fn add_axes(&mut self, title: impl Into<String>) -> usize {
        let index = self.axes.len();
        self.axes.push(Plot2D::new().with_title(title));
        index
    }

    /// Number of axes in the session.
    pub fn axes_count(&self) -> usize {
        self.axes.len()
    }

    /// The active axes index.
    pub fn current_axis_index(&self) -> usize {
        self.current_axis
    }

    /// Switches the active axes; returns `false` for an out-of-range index.
    pub fn select_axis(&mut self, index: usize) -> bool {
        if index >= self.axes.len() {
            return false;
        }
        self.current_axis = index;
        true
    }

    /// The active axes.
    pub fn current_axes(&self) -> &Plot2D {
        &self.axes[self.current_axis]
    }

    /// Mutable access to the active axes.
    pub fn current_axes_mut(&mut self) -> &mut Plot2D {
        let index = self.current_axis;
        &mut self.axes[index]
    }

    /// All axes in registration order.
    pub fn axes(&self) -> &[Plot2D] {
        &self.axes
    }

    /// Sets the active axes title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.current_axes_mut().set_title(title);
    }

    /// Enables or disables the grid on the active axes.
    pub fn set_grid_enabled(&mut self, enabled: bool) {
        self.current_axes_mut().set_grid_enabled(enabled);
    }

    /// Shows or hides the legend on the active axes.
    pub fn set_legend_visible(&mut self, visible: bool) {
        self.current_axes_mut().set_legend_visible(visible);
    }

    /// Advances the colour cycle and returns the next colour.
    pub fn next_color(&mut self) -> Color {
        self.color_cycle.next()
    }

    /// The current colour-cycle index.
    pub fn color_index(&self) -> usize {
        self.color_cycle.index()
    }

    /// Resets the colour cycle to its start.
    pub fn reset_color_cycle(&mut self) {
        self.color_cycle.reset();
    }

    /// Adds a line curve using the next cycle colour.
    pub fn plot(&mut self, title: &str, points: Vec<(f64, f64)>) -> usize {
        let color = self.next_color();
        self.plot_with_color(title, points, color)
    }

    /// Adds a line curve with an explicit colour.
    pub fn plot_with_color(&mut self, title: &str, points: Vec<(f64, f64)>, color: Color) -> usize {
        let item = CurveItem::new(title, points).with_style(CurveStyle::Lines).with_color(color);
        self.current_axes_mut().add_item(Box::new(item))
    }

    /// Parses `style` and adds a styled line curve.
    pub fn plot_styled(
        &mut self,
        title: &str,
        points: Vec<(f64, f64)>,
        style: &str,
    ) -> Result<usize, StyleSpecError> {
        let spec = StyleSpec::parse(style)?;
        let color = spec.color.unwrap_or_else(|| self.next_color());
        let mut item =
            CurveItem::new(title, points).with_style(CurveStyle::Lines).with_color(color);
        spec.apply_to_curve(&mut item);
        Ok(self.current_axes_mut().add_item(Box::new(item)))
    }

    /// Adds a bar item using the next cycle colour.
    pub fn bar(&mut self, title: &str, points: Vec<(f64, f64)>) -> usize {
        let color = self.next_color();
        let mut item = BarsItem::from_points(title, points);
        item.set_color(color);
        self.current_axes_mut().add_item(Box::new(item))
    }

    /// Adds a scatter item using the next cycle colour.
    pub fn scatter(&mut self, title: &str, points: Vec<(f64, f64)>) -> usize {
        let color = self.next_color();
        self.scatter_with_color(title, points, color)
    }

    /// Adds a scatter item with an explicit colour.
    pub fn scatter_with_color(
        &mut self,
        title: &str,
        points: Vec<(f64, f64)>,
        color: Color,
    ) -> usize {
        let item = CurveItem::new(title, points).with_style(CurveStyle::Symbols).with_color(color);
        self.current_axes_mut().add_item(Box::new(item))
    }

    /// Parses `style` and adds a styled scatter item.
    pub fn scatter_styled(
        &mut self,
        title: &str,
        points: Vec<(f64, f64)>,
        style: &str,
    ) -> Result<usize, StyleSpecError> {
        let spec = StyleSpec::parse(style)?;
        let color = spec.color.unwrap_or_else(|| self.next_color());
        let mut item =
            CurveItem::new(title, points).with_style(CurveStyle::Symbols).with_color(color);
        spec.apply_to_curve(&mut item);
        Ok(self.current_axes_mut().add_item(Box::new(item)))
    }

    /// Renders the active axes through the existing SVG export path.
    pub fn render_svg(&self, width: u32, height: u32) -> String {
        self.current_axes().to_svg(width, height)
    }

    /// Writes the active axes SVG to `path`.
    pub fn save_svg(&self, width: u32, height: u32, path: &str) -> Result<(), String> {
        std::fs::write(path, self.render_svg(width, height)).map_err(|error| error.to_string())
    }

    /// Renders the active axes through the existing PNG export path.
    #[cfg(feature = "export-png")]
    pub fn render_png(&self, width: u32, height: u32) -> Result<Vec<u8>, String> {
        use rust_widgets::core::Rect;
        crate::engine::export::render_png(width, height, |ctx| {
            self.current_axes().draw(ctx, Rect::new(0, 0, width, height));
        })
    }

    /// Renders the active axes through the existing PDF export path.
    #[cfg(feature = "export-pdf")]
    pub fn render_pdf(&self, width: u32, height: u32) -> Result<Vec<u8>, String> {
        use rust_widgets::core::Rect;
        crate::engine::export::render_pdf(width, height, |ctx| {
            self.current_axes().draw(ctx, Rect::new(0, 0, width, height));
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(feature = "export-png", feature = "export-pdf"))]
    use rust_widgets::core::Rect;

    #[test]
    fn session_state_axes_switching_and_colour_cycle() {
        let mut session = PlotSession::new();
        assert_eq!(session.axes_count(), 1);
        assert_eq!(session.current_axis_index(), 0);
        let first = session.next_color();
        assert_eq!(session.color_index(), 1);
        let second = session.next_color();
        assert_ne!(first, second);
        session.reset_color_cycle();
        assert_eq!(session.color_index(), 0);
        assert_eq!(session.next_color(), first);

        session.set_title("Main");
        assert_eq!(session.current_axes().title(), "Main");
        let second_index = session.add_axes("Second");
        assert_eq!(second_index, 1);
        assert_eq!(session.axes_count(), 2);
        assert!(session.select_axis(1));
        assert_eq!(session.current_axes().title(), "Second");
        assert!(!session.select_axis(9));
        assert_eq!(session.current_axis_index(), 1);
        session.set_grid_enabled(false);
        session.set_legend_visible(false);
        assert!(!session.current_axes().grid_enabled());
        assert!(!session.current_axes().legend_visible());
    }

    #[test]
    fn convenience_constructors_add_items_and_styled_variants_apply() {
        let mut session = PlotSession::new();
        session.set_title("Session");
        let points = vec![(0.0, 1.0), (1.0, 3.0), (2.0, 2.0)];
        assert_eq!(session.plot("line", points.clone()), 0);
        assert_eq!(session.bar("bar", points.clone()), 1);
        assert_eq!(session.scatter("dots", points.clone()), 2);
        assert_eq!(session.current_axes().item_count(), 3);
        let svg = session.render_svg(320, 200);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("Session"));
        assert!(svg.contains("line"));

        let styled =
            session.plot_styled("styled", points.clone(), "#ff0000 * size=6").expect("style");
        assert_eq!(styled, 3);
        let scatter = session
            .scatter_styled("scatter-styled", points.clone(), "blue o size=4")
            .expect("style");
        assert_eq!(scatter, 4);
        assert!(session.plot_styled("bad", points.clone(), "bogus").is_err());
        // Degenerate inputs still add renderable items.
        assert_eq!(session.plot("empty", Vec::new()), 5);
        assert_eq!(session.scatter("single", vec![(1.0, 1.0)]), 6);
        assert_eq!(session.bar("out", vec![(1.0e9, 1.0e9)]), 7);
    }

    #[test]
    fn svg_export_matches_the_existing_plot2d_path() {
        let mut session = PlotSession::new();
        session.set_title("Parity");
        session.plot("a", vec![(0.0, 0.0), (1.0, 2.0)]);
        let direct = session.current_axes().to_svg(300, 180);
        assert_eq!(session.render_svg(300, 180), direct);

        let path = std::env::temp_dir()
            .join(format!("rust_widgets_plots_session_{}.svg", std::process::id()));
        let path_text = path.to_string_lossy().into_owned();
        session.save_svg(300, 180, &path_text).expect("save svg");
        assert_eq!(std::fs::read_to_string(&path).expect("read svg"), direct);
        std::fs::remove_file(&path).ok();
    }

    #[cfg(feature = "export-png")]
    #[test]
    fn png_export_matches_the_existing_export_path() {
        let mut session = PlotSession::new();
        session.set_title("PNG");
        session.plot("a", vec![(0.0, 1.0), (1.0, 2.0)]);
        let direct = crate::engine::export::render_png(120, 80, |ctx| {
            session.current_axes().draw(ctx, Rect::new(0, 0, 120, 80));
        })
        .expect("direct png");
        assert_eq!(session.render_png(120, 80).expect("session png"), direct);
        assert_eq!(
            session.render_png(0, 80),
            Err("PNG export needs a non-zero size, got 0x80".to_string())
        );
    }

    #[cfg(feature = "export-pdf")]
    #[test]
    fn pdf_export_matches_the_existing_export_path() {
        let mut session = PlotSession::new();
        session.set_title("PDF");
        session.plot("a", vec![(0.0, 1.0), (1.0, 2.0)]);
        let direct = crate::engine::export::render_pdf(120, 80, |ctx| {
            session.current_axes().draw(ctx, Rect::new(0, 0, 120, 80));
        })
        .expect("direct pdf");
        assert_eq!(session.render_pdf(120, 80).expect("session pdf"), direct);
    }
}
