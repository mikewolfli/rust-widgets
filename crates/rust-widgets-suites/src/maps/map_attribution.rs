// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `MapAttributionOverlay` — the source/licence strip a tile map must display (COMP-A3).
//!
//! # Why this is a separate control
//!
//! Most tile services require the map to show where its data came from ("© OpenStreetMap
//! contributors", a licence link, a data-provider name). `MapView` owns the camera, the markers
//! and the three navigation companions, but attribution is *legal* content: a host with a
//! proprietary tile source shows a different string from one using an open dataset, and an
//! offline application may show none at all. Painting it inside the map would have made every
//! host that did not want the default strip hide it again.
//!
//! The overlay owns no network state. [`MapAttributionOverlay::attach_map_view`] reads the map's
//! [`TileLoader`] template once and derives
//! a source entry from it; everything else is set by the host.

use crate::maps::map_view::MapView;
use alloc::rc::Rc;
use core::cell::RefCell;
use rust_widgets::core::{Color, Font, HorizontalAlignment, Point, Rect, Size};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::impl_draw_bridge;
use rust_widgets::impl_widget_property_hooks;
use rust_widgets::property_names_of;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::{EventSignalRef, Signal1};
use rust_widgets::widget::capability::coercion::{expect_f32, expect_string, expect_u8_saturating};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::metrics::{effective_font, estimate_text_width};
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};

/// Which corner of its rectangle an anchored overlay sits in.
///
/// The crate has no shared corner enum: the two map overlays here need the same four positions,
/// so this type is defined once in this file and reused by
/// [`MapOverviewPanel`](super::map_overview::MapOverviewPanel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Corner {
    /// The top-left corner.
    #[default]
    TopLeft,
    /// The top-right corner.
    TopRight,
    /// The bottom-left corner.
    BottomLeft,
    /// The bottom-right corner.
    BottomRight,
}

impl Corner {
    /// The stable token spelling used by properties and tests.
    pub fn token(self) -> &'static str {
        match self {
            Self::TopLeft => "top_left",
            Self::TopRight => "top_right",
            Self::BottomLeft => "bottom_left",
            Self::BottomRight => "bottom_right",
        }
    }

    /// Parses a token spelling; `None` for an unknown word.
    pub fn from_token(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "top_left" | "topleft" => Some(Self::TopLeft),
            "top_right" | "topright" => Some(Self::TopRight),
            "bottom_left" | "bottomleft" => Some(Self::BottomLeft),
            "bottom_right" | "bottomright" => Some(Self::BottomRight),
            _ => None,
        }
    }

    /// Whether the corner is on the right edge.
    pub(super) fn is_right(self) -> bool {
        matches!(self, Self::TopRight | Self::BottomRight)
    }

    /// Whether the corner is on the bottom edge.
    pub(super) fn is_bottom(self) -> bool {
        matches!(self, Self::BottomLeft | Self::BottomRight)
    }
}

/// Resolves the surface, border and ink a map overlay paints with.
///
/// Shared with [`MapOverviewPanel`](super::map_overview::MapOverviewPanel) so the two overlays
/// cannot drift apart when the theme changes.
pub(super) fn map_overlay_palette(
    style: &rust_widgets::style::WidgetStyle,
    role: &str,
) -> (Color, Color, Color) {
    let theme = rust_widgets::style::resolved_theme_style_shared(role);
    let ink = style
        .text_color
        .or_else(|| theme.as_ref().and_then(|t| t.text_color))
        .unwrap_or(Color::rgb(45, 58, 74));
    let border = style
        .border_color
        .or_else(|| theme.as_ref().and_then(|t| t.border_color))
        .unwrap_or(Color::rgb(168, 184, 201));
    let surface = style
        .background_color
        .or_else(|| theme.as_ref().and_then(|t| t.background_color))
        .unwrap_or(Color::rgb(235, 243, 250));
    (surface, border, ink)
}

/// One line of map attribution.
///
/// `url` is the destination an activation reports. `None` means the line is informational and
/// activation reports its `text` instead, which is what a licence notice with no link needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttributionEntry {
    /// Stable id, used by [`MapAttributionOverlay::remove_entry`].
    pub id: String,
    /// The visible credit text.
    pub text: String,
    /// The link to open, or `None` for a purely informational line.
    pub url: Option<String>,
}

impl AttributionEntry {
    /// Creates an entry with no link.
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self { id: id.into(), text: text.into(), url: None }
    }

    /// Adds a link; an empty URL is treated as no link at all.
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        let url = url.into();
        self.url = if url.trim().is_empty() { None } else { Some(url) };
        self
    }
}

/// Inset between the overlay and the edge of its own rectangle.
const OVERLAY_INSET: i32 = 8;
/// Padding inside the overlay's background panel.
const OVERLAY_PADDING: i32 = 6;
/// Vertical gap between two attribution rows.
const OVERLAY_ROW_GAP: i32 = 2;
/// The narrowest background panel, so an entry with empty text is still clickable.
const MIN_PANEL_WIDTH: i32 = 48;
/// The smallest and largest accepted font scale.
const MIN_FONT_SCALE: f32 = 0.5;
const MAX_FONT_SCALE: f32 = 3.0;
/// The id [`Self::attach_map_view`] uses for the entry derived from the tile template.
const TILE_SOURCE_ID: &str = "tile_source";

/// A corner-anchored list of map source credits.
///
/// The overlay paints only when it has entries, so a map with no attribution content costs one
/// empty check per frame.
pub struct MapAttributionOverlay {
    base: BaseWidget,
    entries: Vec<AttributionEntry>,
    corner: Corner,
    background_opacity: u8,
    font_scale: f32,
    /// The tile template the last [`Self::attach_map_view`] read.
    tile_source: Option<String>,
    /// The next auto-generated id.
    next_id: u64,
    /// Bumped whenever the entry list changes; keys the layout cache.
    layout_revision: u64,
    /// The visible rows, shared by the paint, the hit test and `entry_rect`.
    layout_cache: RefCell<Option<AttributionLayoutCache>>,
    /// Emitted with the entry's URL, or its text when the entry has no URL.
    pub entry_activated: Signal1<String>,
}

/// The inputs an attribution layout depends on.
#[derive(Debug, Clone, PartialEq)]
struct AttributionLayoutKey {
    /// The entry-list revision, so a changed credit rebuilds the rows.
    revision: u64,
    /// The resolved font (style font times `font_scale`).
    font: Font,
    /// The overlay's own rectangle.
    area: Rect,
    /// The corner the panel is anchored to.
    corner: Corner,
}

/// The rendered rows, shared rather than rebuilt on every paint or hit test.
type AttributionLayout = Rc<Vec<(usize, Rect)>>;

/// A cached layout and the inputs it was built for.
type AttributionLayoutCache = (AttributionLayoutKey, AttributionLayout);

impl MapAttributionOverlay {
    /// Creates an empty overlay in the top-left corner with a `160/255` background.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Canvas, geometry, "MapAttributionOverlay"),
            entries: Vec::new(),
            corner: Corner::TopLeft,
            background_opacity: 160,
            font_scale: 1.0,
            tile_source: None,
            next_id: 1,
            layout_revision: 1,
            layout_cache: RefCell::new(None),
            entry_activated: Signal1::new(),
        }
    }

    /// Replaces every entry.
    pub fn set_entries(&mut self, entries: Vec<AttributionEntry>) {
        if self.entries == entries {
            return;
        }
        self.entries = entries;
        self.layout_revision = self.layout_revision.wrapping_add(1);
        self.base.request_redraw();
    }

    /// Returns the entries, in painting order.
    pub fn entries(&self) -> &[AttributionEntry] {
        &self.entries
    }

    /// Moves the overlay to `corner`.
    pub fn set_corner(&mut self, corner: Corner) {
        if self.corner == corner {
            return;
        }
        self.corner = corner;
        self.base.request_redraw();
    }

    /// Returns the corner the overlay is anchored to.
    pub fn corner(&self) -> Corner {
        self.corner
    }

    /// Sets the alpha applied to the background panel (`0` is invisible, `255` is opaque).
    pub fn set_background_opacity(&mut self, opacity: u8) {
        if self.background_opacity == opacity {
            return;
        }
        self.background_opacity = opacity;
        self.base.request_redraw();
    }

    /// Returns the background panel's alpha.
    pub fn background_opacity(&self) -> u8 {
        self.background_opacity
    }

    /// Scales the entry text, clamped to `0.5 ..= 3.0`.
    ///
    /// A non-finite value is ignored, matching the other scale setters in the crate.
    pub fn set_font_scale(&mut self, scale: f32) {
        if !scale.is_finite() {
            return;
        }
        let scale = scale.clamp(MIN_FONT_SCALE, MAX_FONT_SCALE);
        if (self.font_scale - scale).abs() < f32::EPSILON {
            return;
        }
        self.font_scale = scale;
        self.base.request_redraw();
    }

    /// Returns the font scale.
    pub fn font_scale(&self) -> f32 {
        self.font_scale
    }

    /// Appends an entry and returns the id it was given.
    ///
    /// The id is generated by the overlay, so a host that wants to remove the line later keeps
    /// the return value. Pass `None` for `url` for a purely informational notice.
    pub fn add_entry(&mut self, text: impl Into<String>, url: Option<impl Into<String>>) -> String {
        // `set_entries` can install an id from a saved document in the same `attribution_N`
        // namespace, so the generator skips ids already in use rather than creating a duplicate
        // that `remove_entry` would remove together with the caller's row.
        let mut id = format!("attribution_{}", self.next_id);
        while self.entries.iter().any(|entry| entry.id == id) {
            self.next_id = self.next_id.wrapping_add(1);
            id = format!("attribution_{}", self.next_id);
        }
        self.next_id = self.next_id.wrapping_add(1);
        let url = url.map(Into::into).filter(|url| !url.trim().is_empty());
        self.entries.push(AttributionEntry { id: id.clone(), text: text.into(), url });
        self.layout_revision = self.layout_revision.wrapping_add(1);
        self.base.request_redraw();
        id
    }

    /// Removes the entry with `id`, returning whether it was present.
    pub fn remove_entry(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        let removed = self.entries.len() != before;
        if removed {
            self.layout_revision = self.layout_revision.wrapping_add(1);
            self.base.request_redraw();
        }
        removed
    }

    /// Reads `map`'s tile template and adds a source entry for it.
    ///
    /// The template's authority becomes the credit (`https://tile.example.org/{z}/{x}/{y}.png`
    /// credits `tile.example.org` and links to `https://tile.example.org`). A template with no
    /// scheme is credited verbatim with no link, because there is no origin to open. The entry is
    /// added only when one with the same id is not already present, so re-attaching does not
    /// duplicate the credit.
    ///
    /// The map is not modified: the template is read through
    /// [`MapView::tile_loader`](crate::maps::map_view::MapView::tile_loader).
    pub fn attach_map_view(&mut self, map: &mut MapView) {
        let template = map.tile_loader().url_template().trim().to_string();
        self.tile_source = if template.is_empty() { None } else { Some(template.clone()) };
        if let Some(entry) = attribution_entry_from_template(&template) {
            match self.entries.iter_mut().find(|existing| existing.id == TILE_SOURCE_ID) {
                // A re-attach after the map's template changed must describe the new source:
                // leaving the old line would credit the provider the pixels no longer come from.
                Some(existing) => *existing = entry,
                None => self.entries.push(entry),
            }
            self.layout_revision = self.layout_revision.wrapping_add(1);
        }
        self.base.request_redraw();
    }

    /// Returns the tile template the last attach read, if any.
    pub fn tile_source(&self) -> Option<&str> {
        self.tile_source.as_deref()
    }

    /// The font the entries are painted with.
    fn resolved_font(&self) -> Font {
        let base = effective_font(self.base.style());
        base.with_size((base.size() * self.font_scale).max(1.0))
    }

    /// The height of one entry row.
    fn row_height(&self) -> i32 {
        (self.resolved_font().size().ceil() as i32 + 3).max(12)
    }

    /// The visible rows and their rectangles, in painting order.
    ///
    /// Painting, hit testing and `entry_rect` all read this, so the box a click lands in is by
    /// construction the box that was drawn. The result is cached until the entry revision, the
    /// resolved font, the overlay's rectangle or its corner changes; a still frame reuses the
    /// same `Rc` instead of rebuilding and re-measuring every row.
    fn layout_rows(&self) -> AttributionLayout {
        let key = AttributionLayoutKey {
            revision: self.layout_revision,
            font: self.resolved_font(),
            area: self.geometry(),
            corner: self.corner,
        };
        if let Some((cached, rows)) = self.layout_cache.borrow().as_ref() {
            if *cached == key {
                return Rc::clone(rows);
            }
        }
        let rows = Rc::new(self.compute_layout_rows());
        *self.layout_cache.borrow_mut() = Some((key, Rc::clone(&rows)));
        rows
    }

    /// Builds the visible rows without consulting the cache.
    fn compute_layout_rows(&self) -> Vec<(usize, Rect)> {
        let area = self.geometry();
        if self.entries.is_empty() {
            return Vec::new();
        }
        let available_width = area.width as i32 - OVERLAY_INSET * 2;
        let available_height = area.height as i32 - OVERLAY_INSET * 2;
        if available_width <= OVERLAY_PADDING * 2 || available_height <= OVERLAY_PADDING * 2 {
            return Vec::new();
        }

        let font = self.resolved_font();
        let widest = self
            .entries
            .iter()
            .map(|entry| estimate_text_width(&entry.text, &font, 1.0) as i32)
            .max()
            .unwrap_or(0);
        // The minimum is floored by the space that exists: a strip narrower than
        // `MIN_PANEL_WIDTH` passed the guard above, and `i32::clamp` panics when its minimum is
        // greater than its maximum.
        let panel_width = (widest + OVERLAY_PADDING * 2)
            .clamp(MIN_PANEL_WIDTH.min(available_width), available_width);

        let row_height = self.row_height();
        let step = row_height + OVERLAY_ROW_GAP;
        let rows_that_fit =
            ((available_height - OVERLAY_PADDING * 2 + OVERLAY_ROW_GAP) / step).max(0) as usize;
        let count = self.entries.len().min(rows_that_fit);
        if count == 0 {
            return Vec::new();
        }

        let block_height = count as i32 * step - OVERLAY_ROW_GAP + OVERLAY_PADDING * 2;
        let left = if self.corner.is_right() {
            area.right() - OVERLAY_INSET - panel_width
        } else {
            area.x + OVERLAY_INSET
        };
        let top = if self.corner.is_bottom() {
            area.bottom() - OVERLAY_INSET - block_height
        } else {
            area.y + OVERLAY_INSET
        };
        let inner_x = left + OVERLAY_PADDING;
        let inner_width = (panel_width - OVERLAY_PADDING * 2).max(1) as u32;
        let row_height = row_height.max(1) as u32;

        (0..count)
            .map(|index| {
                (
                    index,
                    Rect::new(
                        inner_x,
                        top + OVERLAY_PADDING + index as i32 * step,
                        inner_width,
                        row_height,
                    ),
                )
            })
            .collect()
    }

    /// The background panel around an already-computed row layout.
    ///
    /// Takes the rows rather than recomputing them: `draw` needs both the panel and the rows, and
    /// calling `layout_rows` twice per frame built and measured the same list twice.
    fn panel_rect(rows: &[(usize, Rect)]) -> Option<Rect> {
        let first = rows.first()?.1;
        let last = rows.last()?.1;
        Some(Rect::new(
            first.x - OVERLAY_PADDING,
            first.y - OVERLAY_PADDING,
            first.width + (OVERLAY_PADDING * 2) as u32,
            // The panel pads the last row exactly as it pads the first: `block_height` in
            // `layout_rows` reserves a padding below the final row, so the paint must too.
            (last.bottom() - first.y + OVERLAY_PADDING * 2) as u32,
        ))
    }

    /// The rectangles of the entries that fit, one per visible row.
    ///
    /// The returned `Vec<Rect>` is the public contract and is rebuilt for each call. Per-frame
    /// lookups use [`Self::entry_at`] or [`Self::entry_rect`], which read the shared layout cache
    /// without allocating.
    pub fn entry_rects(&self) -> Vec<Rect> {
        self.layout_rows().iter().map(|(_, rect)| *rect).collect()
    }

    /// The rectangle of the entry at `index`, when it is visible.
    pub fn entry_rect(&self, index: usize) -> Option<Rect> {
        self.layout_rows().iter().find(|(visible, _)| *visible == index).map(|(_, rect)| *rect)
    }

    /// The index of the entry under `point`, when the point is on a visible row.
    pub fn entry_at(&self, point: Point) -> Option<usize> {
        self.layout_rows()
            .iter()
            .find(|(_, rect)| rect.contains_point(point))
            .map(|(index, _)| *index)
    }
}

/// Builds the credit entry for a tile URL template.
fn attribution_entry_from_template(template: &str) -> Option<AttributionEntry> {
    let template = template.trim();
    if template.is_empty() {
        return None;
    }
    let (text, url) = match template.split_once("://") {
        Some((scheme, rest)) => {
            let authority = rest.split('/').next().unwrap_or(rest).trim();
            if authority.is_empty() {
                (template.to_string(), None)
            } else {
                (authority.to_string(), Some(format!("{scheme}://{authority}")))
            }
        }
        None => (template.to_string(), None),
    };
    Some(AttributionEntry { id: TILE_SOURCE_ID.to_string(), text, url })
}

impl Widget for MapAttributionOverlay {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("map_attribution")
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }

    fn size_hint(&self) -> Size {
        // The floor must fit the chrome one entry row needs. The old 18 px box could not: the
        // overlay's own insets and padding left nothing to draw in, `compute_layout_rows` returned
        // an empty list, and a control the designer sized to this hint painted no data-source
        // credit at all — which is a licence obligation, not decoration.
        let step = self.row_height() + OVERLAY_ROW_GAP;
        let height =
            (OVERLAY_INSET * 2 + OVERLAY_PADDING * 2 + step - OVERLAY_ROW_GAP).max(1) as u32;
        rust_widgets::widget::metrics::ControlMetrics::implicit_size(
            Size::new(0, 0),
            rust_widgets::style::EdgeOffsets::all(0),
            Size::new(220, height),
        )
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();

    fn event_signal_dyn(&self, name: &str) -> Option<EventSignalRef> {
        match name {
            "entry_activated" => {
                Some(EventSignalRef::mapped("entry_activated", &self.entry_activated, |url| {
                    CapabilityValue::String(url.clone())
                }))
            }
            // Legacy spelling (DX-10): the name published before the `on_` prefix was removed.
            "on_entry_activated" => {
                Some(EventSignalRef::mapped("on_entry_activated", &self.entry_activated, |url| {
                    CapabilityValue::String(url.clone())
                }))
            }
            _ => None,
        }
    }
}

impl WidgetProperties for MapAttributionOverlay {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "entry_count" => Ok(CapabilityValue::UInt(self.entries().len() as u64)),
            "corner" => Ok(CapabilityValue::String(self.corner().token().to_string())),
            "background_opacity" => Ok(CapabilityValue::UInt(self.background_opacity() as u64)),
            "font_scale" => Ok(CapabilityValue::Float(self.font_scale() as f64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "entry_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            "corner" => {
                let token = expect_string(value)?;
                let corner = Corner::from_token(&token).ok_or(CapabilityAccessError::OutOfRange)?;
                self.set_corner(corner);
                Ok(())
            }
            "background_opacity" => {
                self.set_background_opacity(expect_u8_saturating(value)?);
                Ok(())
            }
            "font_scale" => {
                self.set_font_scale(expect_f32(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "entry_count",
            "corner",
            "background_opacity",
            "font_scale",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl MapAttributionOverlay {
    /// Activates the entry under `pos`, shared by the mouse press and touch tap paths.
    fn activate_at(&mut self, pos: Point) {
        let Some(index) = self.entry_at(pos) else {
            return;
        };
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        let payload = entry.url.clone().unwrap_or_else(|| entry.text.clone());
        if !payload.is_empty() {
            self.entry_activated.emit(payload);
        }
    }
}

impl EventHandler for MapAttributionOverlay {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button: 1, .. } => self.activate_at(*pos),
            #[cfg(feature = "touch")]
            Event::Tap { pos } => self.activate_at(*pos),
            _ => {}
        }
    }
}

impl Draw for MapAttributionOverlay {
    fn draw(&mut self, context: &mut RenderContext) {
        let rows = self.layout_rows();
        let Some(panel) = Self::panel_rect(rows.as_slice()) else {
            return;
        };
        let style = self.base.style();
        let (surface, border, ink) = map_overlay_palette(style, "map_attribution");
        let accent = rust_widgets::style::palette_shared()
            .as_ref()
            .map(|colors| colors.primary)
            .unwrap_or(Color::PRIMARY);
        let font = self.resolved_font();
        let opacity = self.background_opacity;

        context.fill_rounded_rect(panel, 3, surface.with_alpha(opacity));
        rust_widgets::widget::draw::stroke_surface_border(
            context,
            panel,
            [3, 3, 3, 3],
            border.with_alpha(opacity),
            1,
        );

        for &(index, rect) in rows.iter() {
            let Some(entry) = self.entries.get(index) else {
                continue;
            };
            // A linked entry is painted in the accent so the one actionable line is distinguishable
            // from a plain licence notice.
            let color = if entry.url.is_some() { accent } else { ink };
            context.draw_text_line_ellipsis(
                rect,
                &entry.text,
                &font,
                color,
                HorizontalAlignment::Left,
            );
        }
        // The attribution strip is the clickable credit line; the shared wash answers the
        // pointer (W5-04).
        self.base.paint_hover_wash(context, panel);
        crate::veil_if_disabled(&self.base, context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn click(overlay: &mut MapAttributionOverlay, at: Point) -> Vec<String> {
        let emitted = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = emitted.clone();
        overlay.entry_activated.connect(move |payload| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(payload.as_ref().clone());
            }
        });
        overlay.handle_event(&Event::mouse_press(at.x, at.y, 1));
        let out = emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        out
    }

    /// A control sized to its own `size_hint` can paint one credit row.
    ///
    /// The hint was a fixed 220×18 — shorter than the overlay's own insets and padding — so the
    /// layout produced no rows at all and the overlay painted nothing. The data-source credit is a
    /// licence obligation, and the designer path sizes a control from exactly this hint.
    #[test]
    fn the_size_hint_fits_one_credit_row() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 1, 1));
        overlay.add_entry("OpenStreetMap", None::<String>);
        let hint = overlay.size_hint();
        assert_eq!(hint.width, 220);

        overlay.base_mut().set_geometry(Rect::new(0, 0, hint.width, hint.height));
        assert_eq!(
            overlay.entry_rects().len(),
            1,
            "a {} px tall overlay must fit one row",
            hint.height
        );
    }

    /// A click reports the URL when the entry has one and the text otherwise.
    #[test]
    fn entries_are_clickable_and_report_url_or_text() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        overlay.add_entry("OpenStreetMap", Some("https://www.openstreetmap.org/copyright"));
        overlay.add_entry("Local data", None::<String>);

        let rects = overlay.entry_rects();
        assert_eq!(rects.len(), 2);
        assert_eq!(
            click(&mut overlay, Point::new(rects[0].x + 1, rects[0].y + 1)),
            vec!["https://www.openstreetmap.org/copyright".to_string()]
        );
        assert_eq!(
            click(&mut overlay, Point::new(rects[1].x + 1, rects[1].y + 1)),
            vec!["Local data".to_string()]
        );
    }

    /// A tap activates the entry under the finger, matching the mouse press path.
    #[cfg(feature = "touch")]
    #[test]
    fn a_tap_activates_the_entry_under_the_finger() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        overlay.add_entry("OpenStreetMap", Some("https://www.openstreetmap.org/copyright"));
        let returned = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = returned.clone();
        overlay.entry_activated.connect(move |payload| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(payload.as_ref().clone());
            }
        });
        let rect = overlay.entry_rect(0).expect("a visible row");
        overlay.handle_event(&Event::tap(rect.x + 1, rect.y + 1));
        assert_eq!(
            returned.lock().map(|guard| guard.clone()).unwrap_or_default(),
            vec!["https://www.openstreetmap.org/copyright".to_string()]
        );
    }

    /// The corner decides which side of the rectangle the panel occupies.
    #[test]
    fn a_corner_places_the_panel_on_the_requested_side() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        overlay.add_entry("Credit", None::<String>);

        overlay.set_corner(Corner::BottomRight);
        let bottom_right = overlay.entry_rect(0).expect("a visible row");
        assert!(bottom_right.x > 150, "the panel sits on the right half");
        assert!(bottom_right.y > 60, "the panel sits on the bottom half");

        overlay.set_corner(Corner::TopLeft);
        let top_left = overlay.entry_rect(0).expect("a visible row");
        assert!(top_left.x < 150);
        assert!(top_left.y < 60);
    }

    /// An overlay with nothing to credit paints nothing and reports nothing.
    #[test]
    fn empty_entries_have_no_hit_target() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        assert!(overlay.entry_rects().is_empty());
        assert!(overlay.entry_at(Point::new(10, 10)).is_none());
        assert!(click(&mut overlay, Point::new(10, 10)).is_empty());
    }

    /// A zero-sized or too-small overlay cannot host a row, so it must not emit from a press.
    #[test]
    fn degenerate_geometry_has_no_hit_target() {
        let mut zero = MapAttributionOverlay::new(Rect::new(0, 0, 0, 0));
        zero.add_entry("Credit", None::<String>);
        assert!(zero.entry_rects().is_empty());
        assert!(click(&mut zero, Point::new(0, 0)).is_empty());

        let mut tiny = MapAttributionOverlay::new(Rect::new(0, 0, 12, 12));
        tiny.add_entry("Credit", None::<String>);
        assert!(tiny.entry_rects().is_empty());
        assert!(click(&mut tiny, Point::new(5, 5)).is_empty());
    }

    /// Removing by id is a reported boolean and takes the row out of the layout.
    #[test]
    fn remove_entry_reports_whether_the_id_existed() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        let first = overlay.add_entry("One", None::<String>);
        let second = overlay.add_entry("Two", None::<String>);
        assert_ne!(first, second);

        assert!(overlay.remove_entry(&first));
        assert_eq!(overlay.entries().len(), 1);
        assert_eq!(overlay.entries()[0].id, second);
        assert!(!overlay.remove_entry(&first));
    }

    /// Attaching derives a source credit from the map's own tile template.
    #[test]
    fn attaching_reads_the_tile_template() {
        let mut map = MapView::new(Rect::new(0, 0, 300, 200));
        map.tile_loader_mut().set_url_template("https://tile.example.org/{z}/{x}/{y}.png");

        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        overlay.attach_map_view(&mut map);

        let source = overlay
            .entries()
            .iter()
            .find(|entry| entry.id == TILE_SOURCE_ID)
            .expect("the tile source is credited");
        assert_eq!(source.text, "tile.example.org");
        assert_eq!(source.url.as_deref(), Some("https://tile.example.org"));
        assert_eq!(overlay.tile_source(), Some("https://tile.example.org/{z}/{x}/{y}.png"));

        let rect = overlay.entry_rect(0).expect("a visible row");
        assert_eq!(
            click(&mut overlay, Point::new(rect.x + 1, rect.y + 1)),
            vec!["https://tile.example.org".to_string()]
        );

        // Re-attaching does not duplicate the derived entry.
        overlay.attach_map_view(&mut map);
        assert_eq!(overlay.entries().iter().filter(|entry| entry.id == TILE_SOURCE_ID).count(), 1);

        // A changed template updates the credit rather than leaving the old provider named.
        map.tile_loader_mut().set_url_template("https://other.example.net/{z}/{x}/{y}.png");
        overlay.attach_map_view(&mut map);
        let updated: Vec<_> =
            overlay.entries().iter().filter(|entry| entry.id == TILE_SOURCE_ID).collect();
        assert_eq!(updated.len(), 1, "re-attaching updates rather than duplicates");
        assert_eq!(updated[0].text, "other.example.net");
        assert_eq!(updated[0].url.as_deref(), Some("https://other.example.net"));
    }

    /// A scheme-less template has no origin to open, so it is credited verbatim.
    #[test]
    fn a_scheme_less_template_is_credited_without_a_link() {
        let mut map = MapView::new(Rect::new(0, 0, 300, 200));
        map.tile_loader_mut().set_url_template("tiles/{z}/{x}/{y}.png");

        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        overlay.attach_map_view(&mut map);
        let source = overlay
            .entries()
            .iter()
            .find(|entry| entry.id == TILE_SOURCE_ID)
            .expect("the tile source is credited");
        assert_eq!(source.text, "tiles/{z}/{x}/{y}.png");
        assert_eq!(source.url, None);
    }

    /// Opacity is taken as given and the font scale is validated.
    #[test]
    fn opacity_and_font_scale_are_validated() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        overlay.set_background_opacity(0);
        assert_eq!(overlay.background_opacity(), 0);

        overlay.set_font_scale(9.0);
        assert_eq!(overlay.font_scale(), MAX_FONT_SCALE);
        overlay.set_font_scale(f32::NAN);
        assert_eq!(overlay.font_scale(), MAX_FONT_SCALE);
        overlay.set_font_scale(0.0);
        assert_eq!(overlay.font_scale(), MIN_FONT_SCALE);
    }

    /// The corner tokens round trip like the crate's other enumerated properties.
    #[test]
    fn corner_tokens_round_trip() {
        for corner in [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight] {
            assert_eq!(Corner::from_token(corner.token()), Some(corner));
        }
        assert_eq!(Corner::from_token("nowhere"), None);
    }

    /// The background panel pads the last row exactly as it pads the first.
    #[test]
    fn the_panel_pads_the_last_row_like_the_first() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        overlay.add_entry("One", None::<String>);
        overlay.add_entry("Two", None::<String>);

        let rows = overlay.layout_rows();
        let first = rows.first().expect("a first row").1;
        let last = rows.last().expect("a last row").1;
        let panel = MapAttributionOverlay::panel_rect(rows.as_slice()).expect("a panel");

        assert_eq!(panel.x, first.x - OVERLAY_PADDING);
        assert_eq!(panel.y, first.y - OVERLAY_PADDING);
        assert_eq!(panel.right(), first.right() + OVERLAY_PADDING);
        assert_eq!(panel.bottom(), last.bottom() + OVERLAY_PADDING);
    }

    /// A generated id never reuses one a host installed through `set_entries`.
    #[test]
    fn generated_ids_do_not_collide_with_host_supplied_entries() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        overlay.set_entries(vec![AttributionEntry::new("attribution_1", "Host")]);

        let generated = overlay.add_entry("Added", None::<String>);
        assert_ne!(generated, "attribution_1");
        assert_eq!(overlay.entries().len(), 2);
        assert!(overlay.remove_entry(&generated));
        assert_eq!(overlay.entries().len(), 1, "the host's row survives removing ours");
    }

    /// A still overlay reuses its row layout instead of rebuilding and re-measuring it.
    #[test]
    fn the_layout_is_reused_until_an_input_moves() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 300, 120));
        overlay.add_entry("One", None::<String>);

        let first = overlay.layout_rows();
        let second = overlay.layout_rows();
        assert!(Rc::ptr_eq(&first, &second), "a still frame rebuilt the layout");

        overlay.add_entry("Two", None::<String>);
        let after_entry = overlay.layout_rows();
        assert!(!Rc::ptr_eq(&first, &after_entry), "a changed entry rebuilds the layout");

        overlay.set_corner(Corner::BottomRight);
        let after_corner = overlay.layout_rows();
        assert!(!Rc::ptr_eq(&after_entry, &after_corner), "a corner move rebuilds the layout");

        overlay.set_font_scale(2.0);
        let after_font = overlay.layout_rows();
        assert!(!Rc::ptr_eq(&after_corner, &after_font), "a font change rebuilds the layout");
    }

    /// An overlay narrower than the minimum panel width still lays its rows out.
    ///
    /// The clamp's minimum was larger than its maximum in that band, and `i32::clamp` panics when
    /// the bounds are inverted — every paint and every hit test of a narrow strip crashed.
    #[test]
    fn a_narrow_overlay_lays_out_without_panicking() {
        let mut overlay = MapAttributionOverlay::new(Rect::new(0, 0, 40, 100));
        overlay.add_entry("© OpenStreetMap contributors", None::<String>);

        let rects = overlay.entry_rects();
        assert_eq!(rects.len(), 1, "the single visible row is laid out");
        let row = rects[0];
        assert_eq!(overlay.entry_at(Point::new(row.x + 1, row.y + 1)), Some(0));
    }
}
