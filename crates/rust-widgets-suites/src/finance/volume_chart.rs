// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The volume pane — the histogram that sits under a K-line chart.
//!
//! # Why it takes the price series rather than a list of volumes
//!
//! A volume bar's colour is the direction of its own price bar: green when the bar
//! closed up, red when it closed down. Given only the volumes, a caller would have to
//! pass a parallel colour vector and keep it aligned — the off-by-one this crate's
//! `PriceSeries` exists to prevent. Taking the series means the direction is read from the
//! same bar the volume came from, so it cannot disagree.
//!
//! # Why it shares the index axis rather than owning one
//!
//! A volume pane is only readable against the price pane above it: bar 17's volume must
//! sit under bar 17's candle. Both derive their `IndexAxis` from the same
//! [`PlotArea::index_axis`] with the same count, so the alignment is arithmetic rather
//! than a convention two widgets must keep.

use alloc::vec::Vec;

use crate::finance::layout::{panel_colors, IndexAxis, PanelColors, PlotArea, PANEL_MIN_CONTRAST};
use crate::finance::types::Bar;
use crate::finance::types::PriceSeries;
use rust_widgets::core::{Color, Point, Rect};
use rust_widgets::event::EventHandler;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::companions::ZoomStrip;
use rust_widgets::widget::metrics::role_font;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// Which colour a volume bar is drawn in.
///
/// An enum with two variants rather than a `bool`, because it selects a *policy* — how
/// the colour is decided — and a caller reading `set_color_mode(VolumeColorMode::Close)`
/// learns what it does, where `set_use_close(true)` does not say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VolumeColorMode {
    /// Green for an up bar, red for a down bar — the usual convention.
    #[default]
    Direction,
    /// A single flat colour, for a pane where the candle colours are already doing the
    /// directional work and a second colour scale would be noise.
    Uniform,
}

impl VolumeColorMode {
    /// The factory spelling of this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            VolumeColorMode::Direction => "direction",
            VolumeColorMode::Uniform => "uniform",
        }
    }

    /// Parses a factory spelling into a mode.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "direction" => VolumeColorMode::Direction,
            "uniform" => VolumeColorMode::Uniform,
            _ => return None,
        })
    }
}

/// The volume histogram control.
pub struct VolumeChart {
    base: BaseWidget,
    series: PriceSeries,
    color_mode: VolumeColorMode,
    /// The volume the pane scales against, as a fraction of the maximum.
    ///
    /// Below `1.0` so the tallest bar does not touch the top of the pane, which reads as
    /// clipped. A caller can raise it to `1.0` for a pane with no headroom wanted.
    headroom: f64,
    hovered_index: Option<usize>,
    /// The bars shown, or `None` for every bar. Kept in step with the K-line pane by the host.
    view: Option<(usize, usize)>,
    /// Emitted with the visible `[start, end)` bar range after every view change.
    pub view_changed: Signal1<(usize, usize)>,
    /// The attached zoom strip, when one is paired (RW-106).
    zoom_strip: Option<super::chart_companions::ZoomStripBinding>,
    /// Emitted with the bar index when a volume bar is clicked.
    pub bar_clicked: Signal1<usize>,
    /// Emitted with the bar index as the pointer moves across bars.
    pub bar_hovered: Signal1<usize>,
}

impl VolumeChart {
    /// Creates an empty volume pane.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::VolumeChart, geometry, "VolumeChart"),
            series: PriceSeries::new(),
            color_mode: VolumeColorMode::default(),
            headroom: 0.92,
            hovered_index: None,
            view: None,
            view_changed: Signal1::new(),
            zoom_strip: None,
            bar_clicked: Signal1::new(),
            bar_hovered: Signal1::new(),
        }
    }

    /// The series being drawn.
    pub fn series(&self) -> &PriceSeries {
        &self.series
    }

    /// Replaces the series and requests a repaint.
    pub fn set_series(&mut self, series: PriceSeries) {
        self.series = series;
        // The window was measured against the old bars, so it is re-clamped through the one
        // emitting entry point; assigning the clamped value directly moved the view silently and
        // left a host mirroring `view_changed` showing the old window. The K-line pane already
        // routes its replacement this way.
        self.set_view_range(self.view);
        if self.hovered_index.is_some_and(|index| index >= self.series.len()) {
            self.hovered_index = None;
        }
        self.base.request_redraw();
    }

    /// Appends one bar, returning its index.
    ///
    /// The streaming counterpart of [`Self::set_series`]: a live feed can push a bar without
    /// rebuilding the whole series. The visible window and the hover index are re-validated
    /// exactly as they are after a full replacement.
    pub fn append_point(&mut self, bar: Bar) -> usize {
        self.series.push(bar);
        self.set_view_range(self.view);
        self.base.request_redraw();
        self.series.len() - 1
    }

    /// Rewrites the newest bar, returning whether the series had one.
    ///
    /// This is the tick primitive a live candle needs: only the last bar changes, so the history
    /// does not have to be copied on every update.
    pub fn update_last(&mut self, bar: Bar) -> bool {
        let Some(index) = self.series.len().checked_sub(1) else {
            return false;
        };
        let updated = self.series.set_bar(index, bar);
        if updated {
            self.base.request_redraw();
        }
        updated
    }

    /// Removes every bar and restores the full-series view.
    pub fn clear(&mut self) {
        self.series = PriceSeries::new();
        self.hovered_index = None;
        // Routed through the emitting entry point for the same reason as `set_series`: a host
        // mirroring `view_changed` must learn that the window is gone.
        self.set_view_range(None);
        self.base.request_redraw();
    }

    /// The visible bar range, or `None` when every bar is shown.
    pub fn view_range(&self) -> Option<(usize, usize)> {
        self.view
    }

    /// Restricts the pane to `range`, the same contract the K-line pane uses.
    pub fn set_view_range(&mut self, range: Option<(usize, usize)>) {
        let range = self.clamped_view(range);
        if self.view == range {
            return;
        }
        self.view = range;
        let (start, end) = self.view_bounds();
        self.view_changed.emit((start, end));
        // The window moved under a stationary pointer: a hover outside it names a bar the pane no
        // longer draws, so `hovered_summary`/`hovered_price` would report values for it.
        if let Some(previous) = self.hovered_index {
            if previous < start || previous >= end {
                self.hovered_index = None;
            }
        }
        self.base.request_redraw();
    }

    /// Restores the full series view.
    pub fn reset_view(&mut self) {
        self.set_view_range(None);
    }

    // ── Companion pairing (RW-106) ──

    /// Follows `strip` as this pane's zoom control.
    ///
    /// The volume pane has one series and no per-series visibility, so it pairs with a
    /// `ZoomStrip` only: a `ChartDataTable` would offer row toggles this control cannot honour,
    /// which is the "success for something that did not happen" its contract forbids.
    pub fn attach_zoom_strip(&mut self, strip: &mut ZoomStrip) {
        let factor = super::chart_companions::zoom_factor(self.series.len(), self.view_range());
        self.zoom_strip = Some(super::chart_companions::ZoomStripBinding::attach(
            strip,
            self.base.redraw_requested_signal().clone(),
            factor,
        ));
        self.base.request_redraw();
    }

    /// Stops following the attached strip; the last applied view stays.
    pub fn detach_zoom_strip(&mut self) {
        if self.zoom_strip.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`ZoomStrip`] is attached.
    pub fn is_zoom_strip_attached(&self) -> bool {
        self.zoom_strip.is_some()
    }

    /// Applies the strip's requests and mirrors the pane's view back.
    pub fn poll_zoom_strip(&mut self) -> bool {
        let total = self.series.len();
        let view = self.view_range();
        let mut next = view;
        let mut record = |range: Option<(usize, usize)>| {
            next = range;
        };
        let changed = super::chart_companions::poll_zoom_strip(
            &mut self.zoom_strip,
            total,
            view,
            &mut record,
        );
        if next != view {
            self.set_view_range(next);
        }
        changed
    }

    fn clamped_view(&self, range: Option<(usize, usize)>) -> Option<(usize, usize)> {
        range.and_then(|(start, end)| {
            let total = self.series.len();
            // A window over no bars names nothing; keeping one would also make the first bar
            // appended later inherit a one-bar window instead of the full view.
            if total == 0 {
                return None;
            }
            let start = start.min(total - 1);
            let end = end.clamp(start + 1, total);
            Some((start, end))
        })
    }

    /// The visible `(start, end)` bar indices.
    fn view_bounds(&self) -> (usize, usize) {
        match self.view {
            Some((start, end)) => (start.min(self.series.len()), end.min(self.series.len())),
            None => (0, self.series.len()),
        }
    }

    /// The colour policy.
    pub fn color_mode(&self) -> VolumeColorMode {
        self.color_mode
    }

    /// Sets the colour policy.
    pub fn set_color_mode(&mut self, mode: VolumeColorMode) {
        if self.color_mode == mode {
            return;
        }
        self.color_mode = mode;
        self.base.request_redraw();
    }

    /// The fraction of the pane height the tallest bar occupies.
    pub fn headroom(&self) -> f64 {
        self.headroom
    }

    /// Sets the headroom fraction, clamped to `0.1..=1.0`.
    ///
    /// Clamped rather than validated with a `Result`: a headroom outside that range
    /// produces a pane that is unusably small or overflows its frame, and neither is a
    /// caller mistake worth halting over — the useful range is what gets applied.
    pub fn set_headroom(&mut self, headroom: f64) {
        if headroom.is_finite() {
            self.headroom = headroom.clamp(0.1, 1.0);
            self.base.request_redraw();
        }
    }

    /// The bar index under the pointer.
    pub fn hovered_index(&self) -> Option<usize> {
        self.hovered_index
    }

    /// The hovered bar's readings, ready for a `ChartTooltip`.
    ///
    /// The label (or the bar index when the host supplied none) and the volume, painted in
    /// the bar's own colour — the same pair the pane draws, so a tooltip cannot disagree
    /// with the bar under the pointer (COMP-J02).
    pub fn hovered_summary(&self) -> Vec<rust_widgets::widget::companions::TooltipLine> {
        use rust_widgets::widget::companions::TooltipLine;
        let Some(index) = self.hovered_index else { return Vec::new() };
        let Some(bar) = self.series.bars().get(index) else { return Vec::new() };
        alloc::vec![
            TooltipLine::new(match self.series.label_at(index) {
                Some(label) => alloc::string::String::from(label),
                None => alloc::format!("#{index}"),
            }),
            TooltipLine::colored(alloc::format!("vol {:.0}", bar.volume), self.bar_color(index)),
        ]
    }

    /// The hovered bar's anchor and suggested tooltip content, for an external read-out.
    ///
    /// The anchor is the top centre of the bar the pointer is over, so a companion bubble
    /// appears beside the datum rather than at a fixed corner (gap 10).
    pub fn hover_anchor(
        &self,
    ) -> Option<(Point, Vec<rust_widgets::widget::companions::TooltipLine>)> {
        let index = self.hovered_index?;
        let (start, end) = self.view_bounds();
        if index < start || index >= end {
            return None;
        }
        let bars = self.series.bars();
        let visible = bars.get(start..end)?;
        if visible.is_empty() {
            return None;
        }
        let max_volume = visible
            .iter()
            .filter(|bar| bar.volume.is_finite())
            .map(|bar| bar.volume)
            .fold(0.0f64, f64::max);
        let bar = bars.get(index)?;
        if max_volume <= 0.0 || !bar.volume.is_finite() || bar.volume <= 0.0 {
            return None;
        }
        let area = self.plot_area();
        if area.rect.width == 0 || area.rect.height == 0 {
            return None;
        }
        let index_axis = area.index_axis(visible.len().max(1));
        let x = index_axis.center_for(index - start);
        let usable_height = (area.rect.height as f64 * self.headroom).max(1.0);
        let height = (bar.volume / max_volume * usable_height).round().max(1.0) as i32;
        let y = area.bottom() - height;
        Some((Point::new(x, y), self.hovered_summary()))
    }

    /// The plot area for this control's geometry.
    fn plot_area(&self) -> PlotArea {
        // `volume_pane` reserves the shared horizontal margins and a bottom row for the
        // index ticks this pane draws itself (FIN-01), so bar 17 here sits under bar 17 in
        // the price pane above.
        PlotArea::volume_pane(self.base.geometry())
    }

    /// The pane's chrome, resolved from this control's own style first and the theme second.
    ///
    /// Named rather than inlined because the empty state and the populated state are two
    /// branches of one draw: taking the colours from two places is how a pane can end up with
    /// a background that does not match the grid drawn on it.
    fn chrome(&self) -> PanelColors {
        panel_colors(Some(self.base.style()))
    }

    /// A volume bar's colour under the current policy.
    fn bar_color(&self, index: usize) -> Color {
        match self.color_mode {
            VolumeColorMode::Uniform => Color::rgb(96, 125, 139),
            VolumeColorMode::Direction => {
                let rising = self.series.bars().get(index).is_some_and(|bar| bar.is_rising());
                if rising {
                    Color::rgb(38, 166, 91)
                } else {
                    Color::rgb(220, 68, 70)
                }
            }
        }
    }
}

impl Widget for VolumeChart {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("volume_chart")
    }
    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn as_draw_mut(&mut self) -> Option<&mut dyn Draw> {
        Some(self)
    }
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why this is explicit
    ///
    /// `connect_event` validates a name against the capability table and registers a hub slot; only
    /// `event_signal_dyn` joins that name to the signal the control actually **emits**. Without an
    /// arm a published name is valid and inert, which is the silent failure
    /// `tools/check_event_signal_dyn.sh` exists to make impossible: the arm set is compared against
    /// the capability's published names, so the two cannot drift.
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "bar_clicked" => Some(EventSignalRef::mapped("bar_clicked", &self.bar_clicked, |v| {
                CapabilityValue::UInt(*v as u64)
            })),
            "bar_hovered" => Some(EventSignalRef::mapped("bar_hovered", &self.bar_hovered, |v| {
                CapabilityValue::UInt(*v as u64)
            })),
            "view_changed" => {
                Some(EventSignalRef::mapped("view_changed", &self.view_changed, |v| {
                    CapabilityValue::Tuple(rust_widgets::compat::Vec::from([
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                    ]))
                }))
            }
            _ => None,
        }
    }
}

impl EventHandler for VolumeChart {
    fn handle_event(&mut self, event: &rust_widgets::event::Event) {
        use rust_widgets::event::Event;
        // A strip click shows on this frame: the request queue is drained before routing.
        self.poll_zoom_strip();
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
                let area = self.plot_area();
                let (start, end) = self.view_bounds();
                let visible = end.saturating_sub(start);
                let index_axis = area.index_axis(visible);
                // The pane's bottom strip is its index axis, so a y test is part of "inside":
                // testing only x let the axis row hover a bar.
                let next = if area.contains_y(pos.y) {
                    index_axis
                        .index_at(pos.x)
                        .map(|index| start + index)
                        .filter(|index| *index < end)
                } else {
                    None
                };
                if next != self.hovered_index {
                    if let Some(index) = next {
                        self.bar_hovered.emit(index);
                    }
                    self.hovered_index = next;
                    self.base.request_redraw();
                }
            }
            Event::MouseLeave { .. } if self.hovered_index.take().is_some() => {
                self.base.request_redraw();
            }
            // Wheel zoom, the same gesture and the same factors the K-line pane uses, so a
            // host linking the panes sees one behaviour. The pointer's bar — or the middle
            // of the view when the pointer is not over one — stays in place (FIN-02).
            Event::Wheel { delta, .. } if delta.y != 0 => {
                let total = self.series.len();
                if total > 4 {
                    let (start, end) = self.view_bounds();
                    let anchor = self.hovered_index.unwrap_or((start + end) / 2);
                    let span = (end - start).max(4);
                    let factor = if delta.y > 0 { 1.25 } else { 0.8 };
                    let new_span = ((span as f64 * factor).round() as usize).clamp(4, total);
                    let half = new_span / 2;
                    let new_start = anchor.saturating_sub(half).min(total - new_span);
                    // `None` is the spelling for "every bar", the same one `reset_view` and the
                    // strip's Fit produce.
                    let range = if new_span >= total {
                        None
                    } else {
                        Some((new_start, new_start + new_span))
                    };
                    self.set_view_range(range);
                }
            }
            Event::MousePress { pos, .. } | Event::PointerPress { pos, .. } => {
                let area = self.plot_area();
                let (start, end) = self.view_bounds();
                let visible = end.saturating_sub(start);
                let index_axis = area.index_axis(visible);
                if area.contains_y(pos.y) {
                    if let Some(index) = index_axis
                        .index_at(pos.x)
                        .map(|index| start + index)
                        .filter(|index| *index < end)
                    {
                        self.bar_clicked.emit(index);
                    }
                }
            }
            Event::MouseDoubleClick { .. } => self.set_view_range(None),
            #[cfg(feature = "touch")]
            Event::Tap { pos } => {
                // A tap is the touch equivalent of a primary press on a bar.
                let area = self.plot_area();
                let (start, end) = self.view_bounds();
                let visible = end.saturating_sub(start);
                let index_axis = area.index_axis(visible);
                if area.contains_y(pos.y) {
                    if let Some(index) = index_axis
                        .index_at(pos.x)
                        .map(|index| start + index)
                        .filter(|index| *index < end)
                    {
                        self.bar_clicked.emit(index);
                    }
                }
            }
            _ => {}
        }
        self.base.handle_event(event);
    }
}

impl Draw for VolumeChart {
    fn draw(&mut self, context: &mut RenderContext) {
        // A strip click shows on this frame: the request queue is drained before painting.
        self.poll_zoom_strip();
        let area = self.plot_area();
        if area.rect.width == 0 || area.rect.height == 0 {
            return;
        }
        // The pane surface resolves the caller's style first and the theme second, so the
        // histogram sits on the appearance's own surface. The bar colours below are the
        // bar's direction and stay exactly as they are: they are data, not chrome.
        let chrome = self.chrome();
        context.fill_rect(area.rect, chrome.surface);

        let bars = self.series.bars();
        let (start, end) = self.view_bounds();
        let visible = &bars[start..end];
        let max_volume = visible
            .iter()
            .filter(|bar| bar.volume.is_finite())
            .map(|bar| bar.volume)
            .fold(0.0f64, f64::max);
        // Empty, or every volume zero or unusable: there is no scale to draw against, and a
        // zero-height bar for each would be invisible anyway. The pane still owes the reader
        // its frame, so this is where the grid and the message go rather than a bare return
        // that left a solid slab behind.
        if visible.is_empty() || max_volume <= 0.0 {
            draw_empty_pane(context, &area, chrome, &role_font(self.style(), 12.0));
            return;
        }
        let usable_height = (area.rect.height as f64 * self.headroom).max(1.0);
        let index_axis = area.index_axis(visible.len());
        let body_width = index_axis.body_width();
        let baseline = area.bottom();

        // The volume gridlines, drawn under the bars: without a scale a histogram is a row
        // of coloured blocks whose relative heights cannot be read as quantities.
        let axis_font = role_font(self.style(), 10.0);
        let label_left = area.rect.x - area.left_margin;
        let label_width = (area.label_x() - label_left).max(0) as u32;
        for step in 0..=3 {
            let fraction = step as f64 / 3.0;
            // The gridlines cover the same band the bars are scaled into. Spanning the full
            // height labelled the top line `max_volume` at a y no bar could reach, so every bar
            // read back as `headroom ×` its value.
            let y = baseline - (usable_height * fraction).round() as i32;
            context.draw_line(
                rust_widgets::core::Point { x: area.rect.x, y },
                rust_widgets::core::Point { x: area.right(), y },
                chrome.grid,
            );
            // The quantity that gridline stands for, so the bars have a readable scale.
            let value = max_volume * fraction;
            with_axis_label(|text| {
                let _ = core::fmt::Write::write_fmt(&mut *text, format_args!("{value:.0}"));
                let line_height = context.measure_text(text, &axis_font).height.max(1);
                context.draw_text_fitted_ellipsis(
                    Rect::new(label_left, y - line_height as i32 / 2, label_width, line_height),
                    text,
                    &axis_font,
                    chrome.ink.with_alpha(190),
                    rust_widgets::core::HorizontalAlignment::Right,
                );
            });
        }

        for (offset, bar) in visible.iter().enumerate() {
            if !bar.volume.is_finite() || bar.volume <= 0.0 {
                continue;
            }
            let height = (bar.volume / max_volume * usable_height).round().max(1.0) as u32;
            context.fill_rect(
                Rect::new(
                    // The body starts one pixel inside its slot and is centred on the marker
                    // that names it; `x_for` left it flush left and off-centre.
                    index_axis.body_x_for(offset),
                    baseline - height as i32,
                    body_width as u32,
                    height,
                ),
                self.bar_color(start + offset),
            );
        }

        // The index axis under the pane, so a bar can be dated from the picture (FIN-01).
        draw_index_ticks(
            context,
            &area,
            start,
            end,
            |index, label| match self.series.label_at(index) {
                Some(text) => label.push_str(text),
                None => {
                    let _ = core::fmt::Write::write_fmt(&mut *label, format_args!("{index}"));
                }
            },
            &axis_font,
            chrome.ink.with_alpha(190),
        );

        // A crosshair marking the hovered column, matching the price pane's.
        if let Some(index) = self.hovered_index.filter(|index| *index >= start && *index < end) {
            let x = index_axis.center_for(index - start);
            context.draw_line_stroke(
                rust_widgets::core::Point { x, y: area.rect.y },
                rust_widgets::core::Point { x, y: area.bottom() },
                chrome.crosshair,
                1,
            );
        }
        crate::veil_if_disabled(&self.base, context);
    }
}

thread_local! {
    /// One reused label buffer for the finance panes' axis labels.
    ///
    /// Every grid line and every index tick formats a label on every frame, and a live feed
    /// redraws these panes continuously, so a fresh `String` per label was an allocation on
    /// the frame path. The grid loop and the index axis never run inside each other, so one
    /// buffer serves both and the steady state allocates nothing.
    static AXIS_LABEL: rust_widgets::compat::RefCell<alloc::string::String> =
        const { rust_widgets::compat::RefCell::new(alloc::string::String::new()) };
}

/// Runs `draw` with the shared axis-label buffer, cleared.
///
/// Callers write into the buffer with `core::fmt::Write` or `push_str`, so formatting a
/// label reuses the existing allocation instead of building a new `String`.
pub(crate) fn with_axis_label(draw: impl FnOnce(&mut alloc::string::String)) {
    AXIS_LABEL.with(|label| {
        let mut label = label.borrow_mut();
        label.clear();
        draw(&mut label);
    });
}

/// Draws an index axis under a time-series pane.
///
/// The bars are the x axis, and a chart with no labels under it cannot answer "when was
/// this bar?". The step is chosen from the pane's width (about one tick per 80 px) so a
/// zoomed-out history does not paint a hundred overlapping labels, and the label itself
/// comes from the series' own `label_at` — the caller's timestamps, falling back to the bar
/// index when the host supplied none (FIN-01).
///
/// One implementation for the K-line, volume and indicator panes: they share the index
/// mapping, so a tick drawn by one must be under the same bar as in the others.
///
/// `label_at` writes the label for a tick into the buffer it is handed rather than
/// returning a fresh `String`: these panes redraw on every live push, and the buffer is
/// the shared thread-local one, so a tick that falls back to its index number allocates
/// nothing in the steady state.
pub(crate) fn draw_index_ticks(
    context: &mut RenderContext,
    area: &PlotArea,
    start: usize,
    end: usize,
    label_at: impl Fn(usize, &mut alloc::string::String),
    font: &rust_widgets::core::Font,
    ink: Color,
) {
    let visible = end.saturating_sub(start);
    // A pane that reserved no room for an axis row cannot show one; drawing anyway would
    // paint the labels onto the pane below it.
    if visible == 0 || area.bottom_margin < 14 {
        return;
    }
    let axis = area.index_axis(visible);
    let target = (area.rect.width as i32 / 80).max(1) as usize;
    let step = visible.div_ceil(target).max(1);
    let band_width = (axis.slot_width * step as i32).max(28) as u32;
    let mut index = start;
    while index < end {
        let band = index_tick_band(area, &axis, index, start, band_width);
        with_axis_label(|text| {
            label_at(index, text);
            context.draw_text_fitted_ellipsis(
                band,
                text,
                font,
                ink,
                rust_widgets::core::HorizontalAlignment::Center,
            );
        });
        index += step;
    }
}

/// The band one index tick's label occupies, kept inside the plot area.
///
/// A band centred on the tick ran past the plot's right edge, so a long label from the host
/// (a date rather than a bar index) could be painted over the control beside it. Sliding the
/// band inward, and narrowing a band wider than the plot, is the treatment the depth pane
/// already gives its own tick bands.
///
/// The trade is exact centring at the two edges: the first and last labels sit against the
/// plot's edge instead of being split around their bar. Keeping the label inside the pane it
/// describes is worth more than a half-outside glyph, and interior ticks stay centred.
fn index_tick_band(
    area: &PlotArea,
    axis: &IndexAxis,
    index: usize,
    start: usize,
    band_width: u32,
) -> Rect {
    let plot_width = area.rect.width as i32;
    let band = (band_width as i32).max(1).min(plot_width.max(1));
    let x = axis.center_for(index - start);
    let left = (x - band / 2).clamp(area.rect.x, (area.right() - band).max(area.rect.x));
    Rect::new(left, area.bottom() + 2, band as u32, (area.bottom_margin - 2).max(10) as u32)
}

/// Draws a pane's frame and a `No data` message for a pane with nothing to plot.
///
/// # Why this is not a method on the control
///
/// It depends solely on the plot area and the resolved chrome — nothing about which series
/// or which mode a pane holds — so making it a method would be four identical copies, one
/// per control, which is the duplication the shared layout module exists to remove. It lives
/// beside the derivation it consumes because the two have to agree: the message's colour is
/// derived with [`PANEL_MIN_CONTRAST`] from the very surface passed in, so it cannot be
/// painted in an ink that ignores the panel it lands on.
pub(crate) fn draw_empty_pane(
    context: &mut RenderContext,
    area: &PlotArea,
    chrome: crate::finance::layout::PanelColors,
    font: &rust_widgets::core::Font,
) {
    context.draw_rect(area.rect, chrome.grid);
    // A hairline at mid-height, where a series with no data would plot, so the pane reads as
    // "a scale with nothing on it" rather than as a filled rectangle.
    let mid_y = area.rect.y + area.rect.height as i32 / 2;
    context.draw_line(
        rust_widgets::core::Point { x: area.rect.x, y: mid_y },
        rust_widgets::core::Point { x: area.right(), y: mid_y },
        chrome.grid,
    );
    let line = context.text_line(area.rect, font);
    context.draw_text_fitted_ellipsis(
        line,
        "No data",
        font,
        chrome.ink.legible_on(chrome.surface, PANEL_MIN_CONTRAST).with_alpha(160),
        rust_widgets::core::HorizontalAlignment::Center,
    );
}

/// Test module for the volume pane.
impl WidgetProperties for VolumeChart {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "series" => {
                let mut text = alloc::string::String::new();
                for (index, bar) in self.series.bars().iter().enumerate() {
                    if index > 0 {
                        text.push(',');
                    }
                    text.push_str(&alloc::format!("{}", bar.volume));
                }
                Ok(CapabilityValue::String(text))
            }
            "color_mode" => {
                Ok(CapabilityValue::String(alloc::string::String::from(self.color_mode.as_str())))
            }
            "headroom" => Ok(CapabilityValue::Float(self.headroom)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "series" => {
                let CapabilityValue::String(text) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let mut series = PriceSeries::new();
                for token in text.split([',', ' ', ';']).filter(|token| !token.is_empty()) {
                    let volume: f64 =
                        token.trim().parse().map_err(|_| CapabilityAccessError::OutOfRange)?;
                    series.push(Bar::flat(0.0, volume));
                }
                self.set_series(series);
                Ok(())
            }
            "color_mode" => {
                let CapabilityValue::String(text) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let mode =
                    VolumeColorMode::from_name(&text).ok_or(CapabilityAccessError::OutOfRange)?;
                self.set_color_mode(mode);
                Ok(())
            }
            "headroom" => {
                // Accepts both a float and a uint, because `0.75` and `1` are both
                // natural ways to write a fraction and refusing one would be a
                // type-system detail leaking into the API.
                let headroom = match value {
                    CapabilityValue::Float(value) => value,
                    CapabilityValue::UInt(value) => value as f64,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_headroom(headroom);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["series", "color_mode", "headroom", BASE_PROPERTY_NAMES]
    }

    /// Runs one of the commands `volume_chart` publishes.
    ///
    /// Every published name is a value-carrying `set_*`, so the convention answers
    /// [`CapabilityAccessError::OutOfRange`] for a bare invocation and the caller writes the
    /// property instead.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        self.default_command(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finance::types::fixtures;
    use crate::finance::types::{Bar, PriceSeries};
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use rust_widgets::event::EventHandler;

    /// The pane carries the series it was given.
    #[test]
    fn a_volume_pane_carries_its_series() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 480, 160));
        assert!(chart.series().is_empty());
        chart.set_series(fixtures::sample_series(30));
        assert_eq!(chart.series().len(), 30);
    }

    /// The colour mode defaults to direction and can be changed.
    ///
    /// `Direction` is the default because it is the convention on every platform, and a
    /// pane that came up uniform would silently lose the up/down reading.
    #[test]
    fn the_colour_mode_defaults_to_direction() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 480, 160));
        assert_eq!(chart.color_mode(), VolumeColorMode::Direction);
        chart.set_color_mode(VolumeColorMode::Uniform);
        assert_eq!(chart.color_mode(), VolumeColorMode::Uniform);
    }

    /// Both colour-mode spellings round-trip.
    #[test]
    fn colour_mode_names_round_trip() {
        for mode in [VolumeColorMode::Direction, VolumeColorMode::Uniform] {
            let name = mode.as_str();
            assert_eq!(VolumeColorMode::from_name(name), Some(mode));
        }
        assert_eq!(VolumeColorMode::from_name("nonsense"), None);
    }

    /// Headroom is clamped to a usable range.
    ///
    /// The clamp is the contract: a headroom of zero would make every bar zero pixels
    /// tall, and one above 1.0 would draw outside the pane. Neither is a caller mistake
    /// worth refusing outright, so the useful range is what gets applied.
    #[test]
    fn headroom_is_clamped() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 480, 160));
        chart.set_headroom(0.0);
        assert!(chart.headroom() >= 0.1, "zero headroom would hide every bar");
        chart.set_headroom(5.0);
        assert!(chart.headroom() <= 1.0, "headroom above 1.0 would overflow the pane");
        chart.set_headroom(0.75);
        assert!((chart.headroom() - 0.75).abs() < 1e-9);
    }

    /// A non-finite headroom is ignored rather than applied.
    #[test]
    fn a_non_finite_headroom_is_ignored() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 480, 160));
        let before = chart.headroom();
        chart.set_headroom(f64::NAN);
        assert_eq!(chart.headroom(), before, "a NaN headroom must not replace a good one");
    }

    /// An empty series draws without panicking.
    /// A view range is honoured by the drawn bars and by hit testing, so this pane can
    /// share the K-line pane's horizontal range.
    #[test]
    fn a_view_range_restricts_the_pane_and_reports_changes() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 240, 80));
        let mut series = PriceSeries::new();
        for value in [1.0, 2.0, 3.0, 4.0, 5.0] {
            series.push(Bar::flat(0.0, value));
        }
        chart.set_series(series);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(usize, usize)>::new()));
        let sink = std::sync::Arc::clone(&seen);
        chart.view_changed.connect(move |range| sink.lock().unwrap().push(*range));

        chart.set_view_range(Some((2, 4)));
        assert_eq!(chart.view_range(), Some((2, 4)));
        assert_eq!(*seen.lock().unwrap(), vec![(2, 4)]);

        // The left half of the pane now addresses bar 2, not bar 0.
        let area = chart.plot_area();
        let click = area.rect.x + 1;
        assert_eq!(area.index_axis(2).index_at(click).map(|index| 2 + index), Some(2));
        chart.reset_view();
        assert_eq!(*seen.lock().unwrap(), vec![(2, 4), (0, 5)]);
    }

    /// A double-click restores the full-series view, the same state Fit produces.
    #[test]
    fn a_double_click_resets_the_zoomed_view() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 240, 80));
        let mut series = PriceSeries::new();
        for value in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0] {
            series.push(Bar::flat(0.0, value));
        }
        chart.set_series(series);
        chart.set_view_range(Some((2, 4)));

        chart.handle_event(&rust_widgets::event::Event::mouse_double_click(120, 40, 1, 0));
        assert_eq!(chart.view_range(), None, "a double-click restores the full-series view");
    }

    /// Replacing the series with a shorter one re-clamps the window *and* reports it.
    ///
    /// `set_series` assigned the clamped view directly, so a host mirroring `view_changed`
    /// (scrollbar, linked panes) kept showing the old window over bars that no longer existed.
    #[test]
    fn replacing_with_a_shorter_series_reports_the_clamped_view() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 240, 80));
        let mut series = PriceSeries::new();
        for value in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0] {
            series.push(Bar::flat(0.0, value));
        }
        chart.set_series(series);
        chart.set_view_range(Some((8, 10)));
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(usize, usize)>::new()));
        let sink = std::sync::Arc::clone(&seen);
        chart.view_changed.connect(move |range| sink.lock().unwrap().push(*range));

        let mut shorter = PriceSeries::new();
        for value in [1.0, 2.0, 3.0, 4.0, 5.0] {
            shorter.push(Bar::flat(0.0, value));
        }
        chart.set_series(shorter);
        assert_eq!(chart.view_range(), Some((4, 5)));
        assert_eq!(*seen.lock().unwrap(), vec![(4, 5)], "the clamped window is published");

        chart.clear();
        assert_eq!(chart.view_range(), None);
        assert_eq!(
            *seen.lock().unwrap(),
            vec![(4, 5), (0, 0)],
            "clearing reports the empty window"
        );
    }

    #[test]
    fn an_empty_series_draws_without_panicking() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 320, 160));
        let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
            rust_widgets::core::Size::new(320, 160),
            1.0,
        );
        let mut context = RenderContext::new(&mut backend);
        chart.draw(&mut context);
    }

    /// A series whose volumes are all zero draws without dividing by zero.
    ///
    /// This is what a halted instrument's pane looks like, and the maximum volume is the
    /// divisor for every bar height.
    #[test]
    fn an_all_zero_volume_series_draws_without_panicking() {
        let mut series = PriceSeries::new();
        for _ in 0..10 {
            series.push(Bar::new(10.0, 11.0, 9.0, 10.5, 0.0));
        }
        let mut chart = VolumeChart::new(Rect::new(0, 0, 320, 160));
        chart.set_series(series);
        let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
            rust_widgets::core::Size::new(320, 160),
            1.0,
        );
        let mut context = RenderContext::new(&mut backend);
        chart.draw(&mut context);
    }

    /// A malformed series draws without panicking.
    #[test]
    fn a_malformed_series_draws_without_panicking() {
        let mut series = PriceSeries::new();
        series.push(Bar::new(10.0, 11.0, 9.0, 10.5, f64::NAN));
        series.push(Bar::new(10.0, 11.0, 9.0, 9.5, f64::INFINITY));
        series.push(Bar::new(10.0, 11.0, 9.0, 10.0, -5.0));
        let mut chart = VolumeChart::new(Rect::new(0, 0, 320, 160));
        chart.set_series(series);
        let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
            rust_widgets::core::Size::new(320, 160),
            1.0,
        );
        let mut context = RenderContext::new(&mut backend);
        chart.draw(&mut context);
    }

    /// Every colour mode draws.
    #[test]
    fn every_colour_mode_draws() {
        for mode in [VolumeColorMode::Direction, VolumeColorMode::Uniform] {
            let mut chart = VolumeChart::new(Rect::new(0, 0, 320, 160));
            chart.set_series(fixtures::sample_series(40));
            chart.set_color_mode(mode);
            let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
                rust_widgets::core::Size::new(320, 160),
                1.0,
            );
            let mut context = RenderContext::new(&mut backend);
            chart.draw(&mut context);
        }
    }

    /// Clicking a bar emits its index; clicking outside emits nothing.
    #[test]
    fn clicks_report_only_inside_the_plot() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 480, 160));
        chart.set_series(fixtures::sample_series(20));
        let count = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&count);
        chart.bar_clicked.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        chart.handle_event(&rust_widgets::event::Event::MousePress {
            pos: rust_widgets::core::Point { x: 300, y: 80 },
            button: 0,
            modifiers: 0,
        });
        assert_eq!(count.load(Ordering::SeqCst), 1, "a press inside the plot emits once");
        chart.handle_event(&rust_widgets::event::Event::MousePress {
            pos: rust_widgets::core::Point { x: 2, y: 80 },
            button: 0,
            modifiers: 0,
        });
        assert_eq!(count.load(Ordering::SeqCst), 1, "a press on the axis emits nothing");

        // The tick row below the plot is inside the widget but outside the bars.
        chart.handle_event(&rust_widgets::event::Event::MousePress {
            pos: rust_widgets::core::Point { x: 300, y: 159 },
            button: 0,
            modifiers: 0,
        });
        assert_eq!(count.load(Ordering::SeqCst), 1, "the index-axis strip is not a bar");
        chart.handle_event(&rust_widgets::event::Event::MouseMove {
            pos: rust_widgets::core::Point { x: 300, y: 159 },
        });
        assert_eq!(chart.hovered_index(), None, "and it does not hover one either");
    }

    /// A tick label's band is kept inside the pane, even for the last bar.
    ///
    /// Regression: the band was centred on the tick unconditionally, so the final tick's
    /// band ran past the plot's right edge and a long host-supplied label (a date) could be
    /// painted over the control beside the pane.
    #[test]
    fn an_index_tick_band_stays_inside_the_plot() {
        let area = PlotArea::volume_pane(Rect::new(0, 0, 240, 80));
        let count = 40;
        let axis = area.index_axis(count);
        let band_width = (axis.slot_width * 8).max(28) as u32;
        for index in [0, 1, count / 2, count - 1] {
            let band = index_tick_band(&area, &axis, index, 0, band_width);
            assert!(band.x >= area.rect.x, "tick {index} starts left of the plot: {band:?}");
            assert!(
                band.x + band.width as i32 <= area.right(),
                "tick {index} ends past the plot: {band:?}"
            );
        }

        let wide = index_tick_band(&area, &axis, 0, 0, 10_000);
        assert_eq!(
            wide.width as i32, area.rect.width as i32,
            "a band wider than the plot is narrowed rather than allowed to overflow"
        );
        assert_eq!((wide.x, wide.x + wide.width as i32), (area.rect.x, area.right()));
    }

    /// A view cannot outlive the series it was measured against.
    ///
    /// Regression: `clamped_view` kept a `Some` window for an empty series (clamping it to
    /// `(0, 1)`), so the first bar appended afterwards was shown alone instead of starting
    /// from the full view that `clear` promises.
    #[test]
    fn a_view_over_an_emptied_series_is_cleared() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 240, 80));
        chart.set_series(fixtures::sample_series(10));
        chart.set_view_range(Some((2, 5)));

        chart.set_series(PriceSeries::new());
        assert_eq!(chart.view_range(), None, "no window can name bars that do not exist");

        assert_eq!(chart.append_point(Bar::flat(0.0, 1.0)), 0);
        assert_eq!(chart.view_range(), None, "the first new bar is shown in the full view");
    }

    /// Replacing the series drops a hover that no longer points at a bar.
    #[test]
    fn replacing_the_series_drops_a_stale_hover() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 480, 160));
        chart.set_series(fixtures::sample_series(40));
        chart.handle_event(&rust_widgets::event::Event::MouseMove {
            pos: rust_widgets::core::Point { x: 470, y: 80 },
        });
        chart.set_series(fixtures::sample_series(2));
        assert!(
            chart.hovered_index().is_none_or(|index| index < 2),
            "a hover must not survive past its series"
        );
    }

    /// RW-78: a live feed can append, rewrite the newest bar, and clear.
    #[test]
    fn streaming_entry_points_append_update_and_clear() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 480, 160));
        chart.set_series(fixtures::sample_series(2));

        let index = chart.append_point(Bar::flat(110.0, 500.0));
        assert_eq!(index, 2);
        assert_eq!(chart.series().len(), 3);

        assert!(chart.update_last(Bar::flat(120.0, 900.0)));
        assert_eq!(chart.series().bars().last().expect("the appended bar").volume, 900.0);

        chart.clear();
        assert_eq!(chart.series().len(), 0);
        assert_eq!(chart.view_range(), None);
        assert!(!chart.update_last(Bar::flat(1.0, 1.0)), "an empty series has no last bar");
    }

    /// Zooming all the way out restores the unzoomed spelling of the view.
    #[test]
    fn zooming_out_to_the_whole_series_restores_the_unzoomed_view() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 240, 80));
        let mut series = PriceSeries::new();
        for value in 1..=20 {
            series.push(Bar::flat(0.0, f64::from(value)));
        }
        chart.set_series(series);
        chart.set_view_range(Some((5, 15)));

        for _ in 0..12 {
            chart.handle_event(&rust_widgets::event::Event::Wheel {
                delta: rust_widgets::core::Point::new(0, 1),
                modifiers: 0,
            });
        }
        assert_eq!(chart.view_range(), None, "a full zoom-out is `reset_view`'s spelling");
    }

    /// A touch tap emits the bar index inside the plot and ignores the axis.
    #[cfg(feature = "touch")]
    #[test]
    fn touch_tap_clicks_a_volume_bar_inside_the_plot() {
        let mut chart = VolumeChart::new(Rect::new(0, 0, 480, 160));
        chart.set_series(fixtures::sample_series(20));
        let count = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&count);
        chart.bar_clicked.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        chart.handle_event(&rust_widgets::event::Event::tap(300, 80));
        assert_eq!(count.load(Ordering::SeqCst), 1, "a tap inside the plot emits once");
        chart.handle_event(&rust_widgets::event::Event::tap(2, 80));
        assert_eq!(count.load(Ordering::SeqCst), 1, "a tap on the axis emits nothing");
    }
}
