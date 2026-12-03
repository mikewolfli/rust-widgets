// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT
//!
//! Tile addressing, the host-facing load state and the `TileLoader` control.

use super::common::companion_palette;
use rust_widgets::compat::HashMap;
use rust_widgets::core::{Color, HorizontalAlignment, Rect};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::impl_draw_bridge;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::coercion::{expect_string, expect_u32};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::metrics::effective_font;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// The highest zoom level a [`TileLoader`] accepts.
pub const MAX_TILE_ZOOM: u8 = 22;

/// The most tile columns and rows one [`TileLoader::prefetch`] enumerates on one axis.
///
/// A tile is never painted smaller than one logical pixel, so a normal viewport needs far fewer
/// columns. The cap only bites for a source whose minimum level is finer than the camera, where
/// the visible window would otherwise span one tile per pixel across its whole width/height.
const MAX_PREFETCH_TILES_PER_AXIS: i64 = 256;

/// Addresses one tile in the slippy-map pyramid.
///
/// Derives `Ord`/`Hash` because the crate's map alias is a `BTreeMap` in frugal
/// builds and a `HashMap` elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TileKey {
    /// Zoom level the tile belongs to.
    pub zoom: u8,
    /// Column, counted from the west edge of the world.
    pub x: u32,
    /// Row, counted from the north edge of the world.
    pub y: u32,
}

impl TileKey {
    /// Creates a tile address.
    pub fn new(zoom: u8, x: u32, y: u32) -> Self {
        Self { zoom, x, y }
    }

    /// How many tiles fit on one axis at `zoom`; `0` when the level is unaddressable.
    pub fn tiles_per_axis(zoom: u8) -> u32 {
        1u32.checked_shl(u32::from(zoom)).unwrap_or(0)
    }
}

/// Why a tile request could not be produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileLoadError {
    /// The zoom level lies outside the loader's configured range.
    ZoomOutOfRange,
    /// The column or row does not exist at this zoom.
    TileOutOfWorld,
}

impl std::fmt::Display for TileLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TileLoadError::ZoomOutOfRange => {
                write!(f, "tile zoom level is outside the loader's configured range")
            }
            TileLoadError::TileOutOfWorld => {
                write!(f, "tile column or row does not exist at this zoom")
            }
        }
    }
}

impl std::error::Error for TileLoadError {}

/// A tile the host should fetch, or reuse from the cache.
///
/// The loader never performs the transfer: the host resolves the request and
/// reports back through [`TileLoader::deliver_tile`] or [`TileLoader::reject_tile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileRequest {
    /// The tile's address.
    pub key: TileKey,
    /// The URL built from the loader's `url_template`.
    pub url: String,
    /// Whether this tile was already requested.
    pub cached: bool,
}

/// A rectangular window onto the tile grid, in tile units at one zoom level.
///
/// `x`/`y` are fractional tile coordinates of the top-left corner; keeping the
/// unit explicit means `prefetch` never has to guess what a `Rect` measures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileViewport {
    /// Zoom level the window is expressed in.
    pub zoom: u8,
    /// Fractional tile column of the west edge.
    pub x: f64,
    /// Fractional tile row of the north edge.
    pub y: f64,
    /// Viewport width in logical pixels.
    pub width: u32,
    /// Viewport height in logical pixels.
    pub height: u32,
    /// The logical size one tile of this level is actually painted at.
    ///
    /// A tile is painted at `tile_size * painted_zoom / 2^zoom` pixels, which differs from the
    /// loader's `tile_size` whenever the camera is at a fractional zoom or the level is clamped
    /// to the loader's range. `None` keeps the older assumption — one tile per `tile_size`
    /// pixels — for a caller that builds a viewport by hand.
    pub tile_pixels: Option<f64>,
}

impl TileViewport {
    /// Creates a tile window.
    pub fn new(zoom: u8, x: f64, y: f64, width: u32, height: u32) -> Self {
        Self { zoom, x, y, width, height, tile_pixels: None }
    }

    /// Declares the logical size one tile is painted at.
    ///
    /// [`TileLoader::prefetch`] counts its columns and rows from this size when it is present;
    /// without it a fractional zoom requests too few tiles at the right and bottom edges.
    pub fn with_tile_pixels(mut self, tile_pixels: f64) -> Self {
        if tile_pixels.is_finite() && tile_pixels > 0.0 {
            self.tile_pixels = Some(tile_pixels);
        }
        self
    }
}

/// What the loader remembers about one addressed tile.
struct TileEntry {
    /// Pixels the host supplied, or `None` while the fetch is outstanding.
    payload: Option<Vec<u8>>,
}

/// Builds tile addresses and remembers which of them the host has fetched.
///
/// `load_tile` returns a [`TileRequest`] and `prefetch` a batch of them; only the
/// host's answer makes a tile available. The cache is bounded by `cache_limit`
/// entries (not bytes) and evicts oldest-first.
pub struct TileLoader {
    base: BaseWidget,
    url_template: String,
    min_zoom: u8,
    max_zoom: u8,
    tile_size: u32,
    cache_limit: usize,
    cache: HashMap<TileKey, TileEntry>,
    /// Insertion order, used for oldest-first eviction.
    order: alloc::collections::VecDeque<TileKey>,
    /// Revision of the cache contents, so the status label moves only when the counts can (SP-120).
    cache_revision: u64,
    /// The cached status label and the key it was built for: revision and zoom range.
    pub(super) status_cache: Option<(u64, u8, u8, String)>,
    /// Emitted when the host supplies pixels for a tile.
    pub tile_loaded: Signal1<TileKey>,
    /// Emitted when the host reports that a tile could not be fetched.
    pub tile_failed: Signal1<TileKey>,
}

impl TileLoader {
    /// Creates a loader with the default template and a `0 ..= 19` zoom range.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::TileLoader, geometry, "TileLoader"),
            url_template: "tiles/{z}/{x}/{y}.png".to_string(),
            min_zoom: 0,
            max_zoom: 19,
            tile_size: 256,
            cache_limit: 256,
            cache: HashMap::new(),
            order: alloc::collections::VecDeque::new(),
            cache_revision: 0,
            status_cache: None,
            tile_loaded: Signal1::new(),
            tile_failed: Signal1::new(),
        }
    }

    /// Returns the URL template.
    pub fn url_template(&self) -> &str {
        &self.url_template
    }

    /// Sets the URL template; an empty template is ignored.
    ///
    /// Changing the template changes the source every address resolves to, so the remembered
    /// addresses are dropped: keeping them would make `load_tile` report each one as `cached`
    /// and the host would never ask the new source for pixels.
    pub fn set_url_template(&mut self, template: impl Into<String>) {
        let template = template.into();
        if template.trim().is_empty() {
            return;
        }
        if self.url_template == template {
            return;
        }
        self.url_template = template;
        self.clear_cache();
    }

    /// Returns the lowest accepted zoom level.
    pub fn min_zoom(&self) -> u8 {
        self.min_zoom
    }

    /// Returns the highest accepted zoom level.
    pub fn max_zoom(&self) -> u8 {
        self.max_zoom
    }

    /// Sets the accepted zoom range, clamped to `0 ..= MAX_TILE_ZOOM`.
    ///
    /// A range never inverts: `max_zoom < min_zoom` raises the maximum to the
    /// minimum instead of producing an empty range.
    pub fn set_zoom_range(&mut self, min_zoom: u8, max_zoom: u8) {
        let min = min_zoom.min(MAX_TILE_ZOOM);
        let max = max_zoom.clamp(min, MAX_TILE_ZOOM);
        if self.min_zoom == min && self.max_zoom == max {
            return;
        }
        self.min_zoom = min;
        self.max_zoom = max;
        self.base.request_redraw();
    }

    /// Returns the tile edge length in logical pixels.
    pub fn tile_size(&self) -> u32 {
        self.tile_size
    }

    /// Sets the tile edge length, clamped to `16 ..= 1024`.
    ///
    /// The delivered payloads are `tile_size`×`tile_size` pixels, so changing the extent makes
    /// every remembered tile unreadable at the new size; the cache is dropped with the old
    /// extent rather than resampling bytes that no longer describe it.
    pub fn set_tile_size(&mut self, tile_size: u32) {
        let size = tile_size.clamp(16, 1024);
        if self.tile_size == size {
            return;
        }
        self.tile_size = size;
        self.clear_cache();
    }

    /// Returns the maximum number of remembered tiles.
    pub fn cache_limit(&self) -> usize {
        self.cache_limit
    }

    /// Sets the cache ceiling, clamped to `1 ..= 65536`, and trims to it.
    pub fn set_cache_limit(&mut self, cache_limit: usize) {
        self.cache_limit = cache_limit.clamp(1, 65536);
        self.evict_over_limit();
        self.base.request_redraw();
    }

    /// Expands `{z}`, `{x}` and `{y}` in the template for `key`.
    pub fn tile_url(&self, key: TileKey) -> String {
        self.url_template
            .replace("{z}", &key.zoom.to_string())
            .replace("{x}", &key.x.to_string())
            .replace("{y}", &key.y.to_string())
    }

    /// Requests one tile, returning the address and URL to fetch.
    ///
    /// No I/O happens here. A cache miss is recorded as pending so a second call
    /// reports `cached: true` and the host does not issue a duplicate transfer.
    pub fn load_tile(&mut self, zoom: u8, x: u32, y: u32) -> Result<TileRequest, TileLoadError> {
        if zoom < self.min_zoom || zoom > self.max_zoom {
            return Err(TileLoadError::ZoomOutOfRange);
        }
        let per_axis = TileKey::tiles_per_axis(zoom);
        if per_axis == 0 || x >= per_axis || y >= per_axis {
            return Err(TileLoadError::TileOutOfWorld);
        }
        let key = TileKey::new(zoom, x, y);
        let cached = self.cache.contains_key(&key);
        let url = self.tile_url(key);
        if cached {
            // LRU, not insertion order: a tile the camera keeps asking for is the one to keep when
            // the cache is full, and a hot level used to be evicted by a colder one registered
            // later.
            if let Some(position) = self.order.iter().position(|queued| *queued == key) {
                self.order.remove(position);
                self.order.push_back(key);
            }
        } else {
            self.cache.insert(key, TileEntry { payload: None });
            self.order.push_back(key);
            self.evict_over_limit();
            self.cache_revision = self.cache_revision.wrapping_add(1);
            self.base.request_redraw();
        }
        Ok(TileRequest { key, url, cached })
    }

    /// Requests every tile the viewport touches, row-major.
    ///
    /// The batch is capped at `cache_limit` entries so prefetching cannot evict
    /// the tiles it just asked for. The grid itself is also capped at
    /// `MAX_PREFETCH_TILES_PER_AXIS` columns and rows per axis, which bounds a source whose
    /// `min_zoom` is finer than the camera; a normal viewport stays far below that cap.
    /// Tiles outside the world are skipped, and a non-finite or degenerate viewport requests
    /// nothing.
    pub fn prefetch(&mut self, viewport: TileViewport) -> Vec<TileRequest> {
        if !viewport.x.is_finite() || !viewport.y.is_finite() {
            return Vec::new();
        }
        if viewport.width == 0 || viewport.height == 0 {
            return Vec::new();
        }
        let per_axis = TileKey::tiles_per_axis(viewport.zoom) as i64;
        if per_axis <= 0 {
            return Vec::new();
        }
        let tile = viewport
            .tile_pixels
            .filter(|pixels| pixels.is_finite() && *pixels > 0.0)
            .map(|pixels| pixels.round().max(1.0))
            .unwrap_or_else(|| self.tile_size.max(1) as f64);
        let first_col = viewport.x.floor();
        let first_row = viewport.y.floor();
        let cols = ((viewport.width as f64 / tile).ceil().max(1.0) as i64 + 1)
            .min(MAX_PREFETCH_TILES_PER_AXIS);
        let rows = ((viewport.height as f64 / tile).ceil().max(1.0) as i64 + 1)
            .min(MAX_PREFETCH_TILES_PER_AXIS);
        let limit = self.cache_limit.max(1);
        let mut requests = Vec::new();
        for row in 0..rows {
            for col in 0..cols {
                if requests.len() >= limit {
                    return requests;
                }
                let x = first_col as i64 + col;
                let y = first_row as i64 + row;
                if x < 0 || y < 0 || x >= per_axis || y >= per_axis {
                    continue;
                }
                if let Ok(request) = self.load_tile(viewport.zoom, x as u32, y as u32) {
                    requests.push(request);
                }
            }
        }
        requests
    }

    /// Records the pixels a host fetched for `key` and reports success.
    ///
    /// Returns `false` when the address was never requested, so a stray answer is
    /// refused instead of silently growing the cache — and when the payload is not a decoded
    /// `tile_size`×`tile_size` RGBA8 tile. A short buffer used to be stored as if complete:
    /// `is_cached` answered `true` for good, the map skipped the placeholder for a tile it could
    /// not blit, and the host was never asked for it again, leaving a permanently blank cell.
    pub fn deliver_tile(&mut self, key: TileKey, payload: Vec<u8>) -> bool {
        let expected =
            (self.tile_size as usize).saturating_mul(self.tile_size as usize).saturating_mul(4);
        let Some(entry) = self.cache.get_mut(&key) else {
            return false;
        };
        if payload.len() != expected {
            return false;
        }
        entry.payload = Some(payload);
        self.cache_revision = self.cache_revision.wrapping_add(1);
        self.tile_loaded.emit(key);
        self.base.request_redraw();
        true
    }

    /// Drops a requested tile and reports that the host could not fetch it.
    pub fn reject_tile(&mut self, key: TileKey) -> bool {
        if self.cache.remove(&key).is_none() {
            return false;
        }
        self.order.retain(|queued| *queued != key);
        self.cache_revision = self.cache_revision.wrapping_add(1);
        self.tile_failed.emit(key);
        self.base.request_redraw();
        true
    }

    /// Forgets every addressed tile; the host keeps whatever bytes it holds.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.order.clear();
        self.cache_revision = self.cache_revision.wrapping_add(1);
        self.base.request_redraw();
    }

    /// Returns how many tiles the loader remembers, pending or delivered.
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// Whether `key` has pixels supplied by the host.
    pub fn is_cached(&self, key: TileKey) -> bool {
        self.cache.get(&key).is_some_and(|entry| entry.payload.is_some())
    }

    /// The pixels the host supplied for `key`, or `None` while the tile is outstanding.
    ///
    /// The bytes are the host's own decoded RGBA8 tile, `tile_size`×`tile_size`; the map blits
    /// them by reference, so rendering a delivered tile copies nothing. Eviction drops the
    /// payload with the entry, so the memory a delivered tile holds is released with it.
    pub fn tile_pixels(&self, key: TileKey) -> Option<&[u8]> {
        self.cache.get(&key).and_then(|entry| entry.payload.as_deref())
    }

    fn cached_count(&self) -> usize {
        self.cache.values().filter(|entry| entry.payload.is_some()).count()
    }

    /// Trims the cache from the front of the access order until it fits.
    ///
    /// The order is least-recently-used first (see `load_tile`), so eviction drops the tile the
    /// camera has gone longest without asking for — together with its payload, which is what keeps
    /// a long session's memory bounded (SP-P60).
    fn evict_over_limit(&mut self) {
        while self.cache.len() > self.cache_limit {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.cache.remove(&oldest);
            self.cache_revision = self.cache_revision.wrapping_add(1);
        }
    }

    /// The status label, rebuilt only when the cache revision or the zoom range moves (SP-120).
    fn status_text(&mut self) -> &str {
        let key = (self.cache_revision, self.min_zoom, self.max_zoom);
        let stale = self
            .status_cache
            .as_ref()
            .is_none_or(|(revision, min, max, _)| (*revision, *min, *max) != key);
        if stale {
            let status = format!(
                "Tiles {}/{}  z{}-{}",
                self.cached_count(),
                self.cache.len(),
                self.min_zoom,
                self.max_zoom
            );
            self.status_cache = Some((key.0, key.1, key.2, status));
        }
        self.status_cache.as_ref().map(|(_, _, _, text)| text.as_str()).unwrap_or("")
    }
}

impl Widget for TileLoader {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("tile_loader")
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }

    fn size_hint(&self) -> rust_widgets::core::Size {
        rust_widgets::core::Size::new(160, 24)
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();

    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "tile_loaded" => {
                Some(EventSignalRef::mapped("tile_loaded", &self.tile_loaded, |key| {
                    tile_key_value(*key)
                }))
            }
            "tile_failed" => {
                Some(EventSignalRef::mapped("tile_failed", &self.tile_failed, |key| {
                    tile_key_value(*key)
                }))
            }
            _ => None,
        }
    }
}

/// The published payload shape for a tile event: `(zoom, x, y)`.
fn tile_key_value(key: TileKey) -> CapabilityValue {
    CapabilityValue::Tuple(alloc::vec![
        CapabilityValue::Int(i64::from(key.zoom)),
        CapabilityValue::Int(i64::from(key.x)),
        CapabilityValue::Int(i64::from(key.y)),
    ])
}

impl WidgetProperties for TileLoader {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "url_template" => Ok(CapabilityValue::String(self.url_template().to_string())),
            "min_zoom" => Ok(CapabilityValue::UInt(u64::from(self.min_zoom))),
            "max_zoom" => Ok(CapabilityValue::UInt(u64::from(self.max_zoom))),
            "tile_size" => Ok(CapabilityValue::UInt(u64::from(self.tile_size))),
            "cache_limit" => Ok(CapabilityValue::UInt(self.cache_limit as u64)),
            "cache_size" => Ok(CapabilityValue::UInt(self.cache_len() as u64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "url_template" => {
                self.set_url_template(expect_string(value)?);
                Ok(())
            }
            "min_zoom" => {
                let min = expect_u32(value)?.min(u32::from(MAX_TILE_ZOOM)) as u8;
                self.set_zoom_range(min, self.max_zoom);
                Ok(())
            }
            "max_zoom" => {
                let max = expect_u32(value)?.min(u32::from(MAX_TILE_ZOOM)) as u8;
                self.set_zoom_range(self.min_zoom, max);
                Ok(())
            }
            "tile_size" => {
                self.set_tile_size(expect_u32(value)?);
                Ok(())
            }
            "cache_limit" => {
                self.set_cache_limit(expect_u32(value)? as usize);
                Ok(())
            }
            "cache_size" => Err(CapabilityAccessError::ReadOnlyProperty),
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "url_template",
            "min_zoom",
            "max_zoom",
            "tile_size",
            "cache_limit",
            "cache_size",
            BASE_PROPERTY_NAMES
        ]
    }

    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear_cache" => {
                self.clear_cache();
                Ok(())
            }
            _ => self.default_command(name),
        }
    }
}

impl EventHandler for TileLoader {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
    }
}

impl Draw for TileLoader {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        // The label is resolved before the style borrow so the cached string can be read
        // immutably while the style is borrowed (SP-120).
        self.status_text();
        let style = self.base.style();
        let (surface, border, ink) = companion_palette(style, "tile_loader");
        context.face_with_gradient(rect, surface, None, Default::default(), 0, Color::BLACK);
        rust_widgets::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            border,
            1,
        );
        let status = self.status_cache.as_ref().map(|(_, _, _, text)| text.as_str()).unwrap_or("");
        context.draw_text_fitted_ellipsis(
            Rect::new(rect.x + 4, rect.y + 2, rect.width.saturating_sub(8), 14),
            status,
            effective_font(style),
            ink,
            HorizontalAlignment::Left,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn payload(loader: &TileLoader) -> Vec<u8> {
        let edge = loader.tile_size() as usize;
        vec![7u8; edge * edge * 4]
    }

    #[test]
    fn tile_addressing_matches_the_slippy_map_pyramid() {
        assert_eq!(TileKey::tiles_per_axis(0), 1);
        assert_eq!(TileKey::tiles_per_axis(1), 2);
        assert_eq!(TileKey::tiles_per_axis(MAX_TILE_ZOOM), 1 << MAX_TILE_ZOOM);
        assert_eq!(TileKey::tiles_per_axis(32), 0);
    }

    #[test]
    fn the_default_template_expands_every_placeholder() {
        let mut loader = TileLoader::new(Rect::new(0, 0, 512, 512));
        assert_eq!(loader.url_template(), "tiles/{z}/{x}/{y}.png");
        assert_eq!(loader.tile_url(TileKey::new(3, 4, 5)), "tiles/3/4/5.png");
        loader.set_url_template("https://host/{x}/{y}/{z}.jpg");
        assert_eq!(loader.tile_url(TileKey::new(2, 1, 0)), "https://host/1/0/2.jpg");
        // An empty template is ignored rather than producing an unusable source.
        loader.set_url_template("   ");
        assert_eq!(loader.url_template(), "https://host/{x}/{y}/{z}.jpg");
    }

    #[test]
    fn the_zoom_range_never_inverts_and_is_clamped() {
        let mut loader = TileLoader::new(Rect::new(0, 0, 64, 64));
        loader.set_zoom_range(5, 2);
        assert_eq!((loader.min_zoom(), loader.max_zoom()), (5, 5));
        loader.set_zoom_range(200, 255);
        assert_eq!((loader.min_zoom(), loader.max_zoom()), (MAX_TILE_ZOOM, MAX_TILE_ZOOM));
    }

    #[test]
    fn load_tile_rejects_levels_and_addresses_outside_the_world() {
        let mut loader = TileLoader::new(Rect::new(0, 0, 64, 64));
        assert_eq!(loader.load_tile(20, 0, 0), Err(TileLoadError::ZoomOutOfRange));
        // At zoom 0 the world is one tile: (1, 0) does not exist.
        assert_eq!(loader.load_tile(0, 1, 0), Err(TileLoadError::TileOutOfWorld));
        assert_eq!(loader.load_tile(0, 0, 1), Err(TileLoadError::TileOutOfWorld));
        assert!(loader.load_tile(0, 0, 0).is_ok());
        assert_eq!(loader.cache_len(), 1);
    }

    #[test]
    fn a_repeated_request_reports_cached_without_growing_the_cache() {
        let mut loader = TileLoader::new(Rect::new(0, 0, 64, 64));
        let first = loader.load_tile(2, 1, 1).unwrap();
        assert!(!first.cached);
        let second = loader.load_tile(2, 1, 1).unwrap();
        assert!(second.cached);
        assert_eq!(loader.cache_len(), 1);
    }

    #[test]
    fn deliver_tile_requires_a_requested_address_and_a_full_rgba_payload() {
        let mut loader = TileLoader::new(Rect::new(0, 0, 64, 64));
        let key = loader.load_tile(1, 0, 0).unwrap().key;
        let good = payload(&loader);
        assert!(!loader.deliver_tile(TileKey::new(1, 1, 1), good.clone()));
        assert!(!loader.deliver_tile(key, good[..good.len() - 1].to_vec()));
        assert!(!loader.is_cached(key));
        assert!(loader.deliver_tile(key, good.clone()));
        assert!(loader.is_cached(key));
        assert_eq!(loader.tile_pixels(key), Some(good.as_slice()));
    }

    #[test]
    fn both_load_and_failure_signals_reach_their_subscribers() {
        let mut loader = TileLoader::new(Rect::new(0, 0, 64, 64));
        let loaded = Arc::new(Mutex::new(Vec::<TileKey>::new()));
        let failed = Arc::new(Mutex::new(Vec::<TileKey>::new()));
        let loaded_sink = loaded.clone();
        let failed_sink = failed.clone();
        loader.tile_loaded.connect(move |key| {
            if let Ok(mut guard) = loaded_sink.lock() {
                guard.push(*key);
            }
        });
        loader.tile_failed.connect(move |key| {
            if let Ok(mut guard) = failed_sink.lock() {
                guard.push(*key);
            }
        });

        let first = loader.load_tile(1, 0, 0).unwrap().key;
        let second = loader.load_tile(1, 0, 1).unwrap().key;
        let bytes = payload(&loader);
        assert!(loader.deliver_tile(first, bytes));
        assert!(loader.reject_tile(second));
        assert_eq!(*loaded.lock().unwrap(), vec![first]);
        assert_eq!(*failed.lock().unwrap(), vec![second]);
        assert!(!loader.is_cached(second));
    }

    #[test]
    fn the_cache_is_lru_and_bounded() {
        let mut loader = TileLoader::new(Rect::new(0, 0, 64, 64));
        loader.set_cache_limit(2);
        let a = loader.load_tile(2, 0, 0).unwrap().key;
        let b = loader.load_tile(2, 1, 0).unwrap().key;
        // Touch `a` so `b` is the oldest entry, then add `c` to force one eviction.
        assert!(loader.load_tile(2, a.x, a.y).unwrap().cached);
        let c = loader.load_tile(2, 2, 0).unwrap().key;
        assert_eq!(loader.cache_len(), 2);
        assert!(!loader.cache.contains_key(&b));
        assert!(loader.cache.contains_key(&a));
        assert!(loader.cache.contains_key(&c));

        loader.set_cache_limit(1);
        assert_eq!(loader.cache_len(), 1);
        // The most recently requested entry survives the trim.
        assert!(loader.cache.contains_key(&c));
    }

    #[test]
    fn changing_the_source_or_the_tile_extent_drops_the_cache() {
        let mut loader = TileLoader::new(Rect::new(0, 0, 64, 64));
        loader.load_tile(1, 0, 0).unwrap();
        loader.set_url_template("other/{z}/{x}/{y}.png");
        assert_eq!(loader.cache_len(), 0);

        loader.load_tile(1, 0, 0).unwrap();
        loader.set_tile_size(512);
        assert_eq!(loader.cache_len(), 0);
        assert_eq!(loader.tile_size(), 512);
        // The extent is clamped, never zero.
        loader.set_tile_size(0);
        assert_eq!(loader.tile_size(), 16);
    }

    #[test]
    fn prefetch_walks_the_visible_grid_and_skips_degenerate_viewports() {
        let mut loader = TileLoader::new(Rect::new(0, 0, 512, 512));
        loader.set_cache_limit(64);

        assert!(loader.prefetch(TileViewport::new(2, 0.0, 0.0, 0, 100)).is_empty());
        assert!(loader.prefetch(TileViewport::new(2, f64::NAN, 0.0, 100, 100)).is_empty());

        let requests = loader.prefetch(TileViewport::new(2, 0.0, 0.0, 512, 512));
        // 512 px / 256 px tiles = 2 columns + 1 edge column, the same on the row axis.
        assert_eq!(requests.len(), 9);
        assert!(requests.iter().all(|request| request.key.zoom == 2));

        loader.set_cache_limit(4);
        let capped = loader.prefetch(TileViewport::new(2, 1.0, 1.0, 512, 512));
        assert_eq!(capped.len(), 4, "prefetch must not evict the tiles it just requested");
    }
}
