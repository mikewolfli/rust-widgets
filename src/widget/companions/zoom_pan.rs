//! `ZoomPanController` — zoom, pan and ROI state for an image surface.

use crate::compat::{ToString, Vec};
use crate::core::{Point, Rect, Size};
use crate::event::{Event, EventHandler};
use crate::impl_draw_bridge;
use crate::impl_widget_property_hooks;
use crate::property_names_of;
use crate::render::RenderContext;
use crate::signal::{EventSignalRef, Signal1};
use crate::widget::capability::coercion::expect_f32;
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::save_state::SaveState;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};

use super::helpers::{
    accent_color, expect_optional_rect, expect_point, expect_token, optional_rect_value,
    point_value, scaled_extent, surface_ink,
};

// ---------------------------------------------------------------------------
// COMP-10 ZoomPanController
// ---------------------------------------------------------------------------

/// Version tag of the blob produced by [`ZoomPanController::save_state`].
const ZOOM_PAN_STATE_VERSION: u8 = 1;
/// Fixed blob length: version, zoom, mode, ROI flag and one ROI rectangle.
const ZOOM_PAN_STATE_LEN: usize = 23;

/// How a view fits its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ZoomMode {
    /// No automatic fit; `zoom_level` is authoritative.
    #[default]
    Free,
    /// Content width fills the viewport width.
    FitWidth,
    /// Content height fills the viewport height.
    FitHeight,
    /// 1:1 pixels.
    Original,
}

impl ZoomMode {
    /// The published token.
    pub fn as_str(self) -> &'static str {
        match self {
            ZoomMode::Free => "free",
            ZoomMode::FitWidth => "fit_width",
            ZoomMode::FitHeight => "fit_height",
            ZoomMode::Original => "original",
        }
    }
    /// Parses the published token.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "free" => Some(ZoomMode::Free),
            "fit_width" => Some(ZoomMode::FitWidth),
            "fit_height" => Some(ZoomMode::FitHeight),
            "original" => Some(ZoomMode::Original),
            _ => None,
        }
    }
}

/// Zoom/pan/ROI state for an image or drawing surface.
///
/// The controller owns the view transform and converts the gestures a host forwards into it:
/// drag pans, wheel zooms, [`Self::fit_to_width`] fits, and [`Self::set_roi`] marks a region.
/// The host remains responsible for rendering its content through
/// [`Self::zoom_level`]/[`Self::pan_offset`].
pub struct ZoomPanController {
    base: BaseWidget,
    zoom_level: f32,
    /// The multiplicative step used by `zoom_in`, `zoom_out` and the wheel (W10-16).
    zoom_step: f32,
    pan_offset: Point,
    zoom_mode: ZoomMode,
    min_zoom: f32,
    max_zoom: f32,
    roi: Option<Rect>,
    content_size: Size,
    drag_last: Option<Point>,
    /// Emitted with the new zoom level.
    pub zoom_changed: Signal1<f32>,
    /// Emitted with the new pan offset.
    pub pan_changed: Signal1<Point>,
    /// Emitted with the new region of interest (`None` means cleared).
    pub roi_changed: Signal1<Option<Rect>>,
}

impl ZoomPanController {
    /// Creates a 1:1 controller with the given viewport geometry.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::ZoomPanController, geometry, "ZoomPanController"),
            zoom_level: 1.0,
            zoom_step: 1.25,
            pan_offset: Point::new(0, 0),
            zoom_mode: ZoomMode::Free,
            min_zoom: 0.05,
            max_zoom: 32.0,
            roi: None,
            content_size: Size::new(1024, 768),
            drag_last: None,
            zoom_changed: Signal1::new(),
            pan_changed: Signal1::new(),
            roi_changed: Signal1::new(),
        }
    }

    /// Returns the current zoom level.
    pub fn zoom_level(&self) -> f32 {
        self.zoom_level
    }

    /// Sets the zoom level, clamped to the configured range.
    pub fn set_zoom_level(&mut self, zoom_level: f32) {
        if !zoom_level.is_finite() {
            return;
        }
        let zoom_level = zoom_level.clamp(self.min_zoom, self.max_zoom);
        if self.zoom_level != zoom_level {
            self.zoom_level = zoom_level;
            self.base.request_redraw();
            self.zoom_changed.emit(zoom_level);
            self.reclamp_pan();
        }
    }

    /// Returns the pan offset.
    pub fn pan_offset(&self) -> Point {
        self.pan_offset
    }

    /// Sets the pan offset, clamped to the pan range the content and viewport allow.
    pub fn set_pan_offset(&mut self, pan_offset: Point) {
        let pan_offset = self.clamp_pan(pan_offset);
        if self.pan_offset != pan_offset {
            self.pan_offset = pan_offset;
            self.base.request_redraw();
            self.pan_changed.emit(pan_offset);
        }
    }

    /// The pan allowed at the current zoom: half the overflow on each axis, or centre when the
    /// scaled content is smaller than the viewport (W10-11).
    fn clamp_pan(&self, pan: Point) -> Point {
        let viewport = self.geometry();
        let content_width = scaled_extent(self.content_size.width, self.zoom_level);
        let content_height = scaled_extent(self.content_size.height, self.zoom_level);
        let axis = |value: i32, content: u32, view: u32| -> i32 {
            if content <= view {
                return 0;
            }
            let max = i64::from(content - view) / 2;
            (i64::from(value)).clamp(-max, max) as i32
        };
        Point::new(
            axis(pan.x, content_width, viewport.width),
            axis(pan.y, content_height, viewport.height),
        )
    }

    /// Re-clamps the current pan after a zoom change.
    fn reclamp_pan(&mut self) {
        let clamped = self.clamp_pan(self.pan_offset);
        if clamped != self.pan_offset {
            self.pan_offset = clamped;
            self.base.request_redraw();
            self.pan_changed.emit(clamped);
        }
    }

    /// Returns the current zoom mode.
    pub fn zoom_mode(&self) -> ZoomMode {
        self.zoom_mode
    }

    /// Sets the zoom mode; a fit mode does not recompute until its fit method is called.
    pub fn set_zoom_mode(&mut self, zoom_mode: ZoomMode) {
        self.zoom_mode = zoom_mode;
    }

    /// Returns the minimum zoom.
    pub fn min_zoom(&self) -> f32 {
        self.min_zoom
    }

    /// Returns the maximum zoom.
    pub fn max_zoom(&self) -> f32 {
        self.max_zoom
    }

    /// The accepted zoom range as a `(min, max)` pair.
    ///
    /// A host that converts [`Self::zoom_level`] into its own range needs both ends, not one at a
    /// time; this is the pair that [`Self::map_zoom_to_range`] expects as its `source`.
    pub fn zoom_range(&self) -> (f32, f32) {
        (self.min_zoom, self.max_zoom)
    }

    /// Sets the zoom range, swapping an inverted pair rather than producing an empty range.
    pub fn set_zoom_range(&mut self, min_zoom: f32, max_zoom: f32) {
        if !min_zoom.is_finite() || !max_zoom.is_finite() || min_zoom <= 0.0 {
            return;
        }
        let (min_zoom, max_zoom) =
            if min_zoom <= max_zoom { (min_zoom, max_zoom) } else { (max_zoom, min_zoom) };
        self.min_zoom = min_zoom;
        self.max_zoom = max_zoom;
        self.set_zoom_level(self.zoom_level);
    }

    /// Maps `zoom`, expressed in `source`'s range, onto `target`'s range (chapter 3, gap 12).
    ///
    /// Both ranges are zoom *factors* around a `1.0` anchor, so the mapping runs in logarithmic
    /// space, where equal ratios are equal distances, and each side of the anchor is rescaled on
    /// its own. That keeps three promises a plain clamp cannot: `1.0` maps to `1.0` (a host that
    /// can express 1:1 keeps showing 1:1), each source end maps to the matching target end, and a
    /// zoom-in step stays a zoom-in step.
    ///
    /// An input outside `source` is treated as its nearest end, and the result is clamped into
    /// `target`. A non-finite input, or a range that is non-positive or has no span, falls back to
    /// `1.0` clamped into `target` — the only answer when there is no interval to interpolate.
    ///
    /// This is the conversion a host uses when its range conflicts with the controller's. A host
    /// that shares the controller's contract only needs its own setter's clamp instead; see
    /// `ImageView`, whose `0.05 ..= 20.0` narrows the controller's `0.05 ..= 32.0` without
    /// rescaling.
    pub fn map_zoom_to_range(zoom: f32, source: (f32, f32), target: (f32, f32)) -> f32 {
        let Some((t_min, t_max)) = usable_zoom_range(target) else {
            // Nothing to map onto: hand the value back unchanged rather than inventing a range.
            return zoom;
        };
        if !zoom.is_finite() {
            return 1.0_f32.clamp(t_min, t_max);
        }
        let Some((s_min, s_max)) = usable_zoom_range(source) else {
            return zoom.clamp(t_min, t_max);
        };
        let zoom = zoom.clamp(s_min, s_max);
        let mapped = if zoom >= 1.0 {
            rescale_ratio(zoom, s_max, t_max).unwrap_or(1.0)
        } else {
            // Below the anchor the distance is the reciprocal ratio, so `0.5` is as far from
            // `1.0` as `2.0` is, on both sides of the conversion.
            rescale_ratio(1.0 / zoom, 1.0 / s_min, 1.0 / t_min).map_or(1.0, |ratio| 1.0 / ratio)
        };
        mapped.clamp(t_min, t_max)
    }

    /// Returns the region of interest.
    pub fn roi(&self) -> Option<Rect> {
        self.roi
    }

    /// Sets the region of interest.
    pub fn set_roi(&mut self, roi: Rect) {
        if self.roi != Some(roi) {
            self.roi = Some(roi);
            self.base.request_redraw();
            self.roi_changed.emit(self.roi);
        }
    }

    /// Clears the region of interest.
    pub fn clear_roi(&mut self) {
        if self.roi.is_some() {
            self.roi = None;
            self.base.request_redraw();
            self.roi_changed.emit(None);
        }
    }

    /// Sets the unscaled content size used by the fit modes.
    pub fn set_content_size(&mut self, content_size: Size) {
        self.content_size = content_size;
    }

    /// Returns the unscaled content size.
    pub fn content_size(&self) -> Size {
        self.content_size
    }

    /// The multiplicative zoom step (W10-16).
    pub fn step(&self) -> f32 {
        self.zoom_step
    }

    /// The multiplicative zoom step, under the field's own published spelling (W10-16).
    pub fn zoom_step(&self) -> f32 {
        self.zoom_step
    }

    /// Sets the multiplicative zoom step; a non-finite or non-positive value is refused.
    pub fn set_step(&mut self, step: f32) -> bool {
        if !step.is_finite() || step <= 0.0 {
            return false;
        }
        self.zoom_step = step;
        self.base.request_redraw();
        true
    }

    /// Zooms in by one step.
    pub fn zoom_in(&mut self) {
        self.zoom_mode = ZoomMode::Free;
        self.set_zoom_level(self.zoom_level * self.zoom_step);
    }

    /// Zooms out by one step.
    pub fn zoom_out(&mut self) {
        self.zoom_mode = ZoomMode::Free;
        self.set_zoom_level(self.zoom_level / self.zoom_step);
    }

    /// Fits the content width to the viewport width.
    pub fn fit_to_width(&mut self) {
        self.zoom_mode = ZoomMode::FitWidth;
        let viewport = self.geometry().width.max(1) as f32;
        let content = self.content_size.width.max(1) as f32;
        self.set_pan_offset(Point::new(0, 0));
        self.set_zoom_level(viewport / content);
    }

    /// Fits the content height to the viewport height.
    pub fn fit_to_height(&mut self) {
        self.zoom_mode = ZoomMode::FitHeight;
        let viewport = self.geometry().height.max(1) as f32;
        let content = self.content_size.height.max(1) as f32;
        self.set_pan_offset(Point::new(0, 0));
        self.set_zoom_level(viewport / content);
    }

    /// Returns to 1:1 with no pan.
    pub fn reset_view(&mut self) {
        self.zoom_mode = ZoomMode::Original;
        self.set_pan_offset(Point::new(0, 0));
        self.set_zoom_level(1.0);
    }

    /// Serialises the zoom level, zoom mode and ROI for session restore (W14-07).
    pub fn save_state(&self) -> Vec<u8> {
        let mut state = Vec::with_capacity(ZOOM_PAN_STATE_LEN);
        state.push(ZOOM_PAN_STATE_VERSION);
        state.extend_from_slice(&self.zoom_level.to_le_bytes());
        state.push(zoom_mode_to_tag(self.zoom_mode));
        match self.roi {
            Some(roi) => {
                state.push(1);
                state.extend_from_slice(&roi.x.to_le_bytes());
                state.extend_from_slice(&roi.y.to_le_bytes());
                state.extend_from_slice(&roi.width.to_le_bytes());
                state.extend_from_slice(&roi.height.to_le_bytes());
            }
            None => {
                state.push(0);
                state.extend_from_slice(&[0u8; 16]);
            }
        }
        state
    }

    /// Restores a blob produced by [`Self::save_state`].
    ///
    /// Returns `false` without changing the controller when the blob is malformed or has an
    /// unsupported version. The restored zoom is clamped through `set_zoom_level`, so a blob
    /// saved under a wider range still lands inside the live range.
    pub fn restore_state(&mut self, state: &[u8]) -> bool {
        if state.len() != ZOOM_PAN_STATE_LEN || state[0] != ZOOM_PAN_STATE_VERSION {
            return false;
        }
        let zoom_level = f32::from_le_bytes([state[1], state[2], state[3], state[4]]);
        if !zoom_level.is_finite() {
            return false;
        }
        let Some(zoom_mode) = zoom_mode_from_tag(state[5]) else {
            return false;
        };
        let roi = match state[6] {
            0 => None,
            1 => Some(Rect::new(
                i32::from_le_bytes([state[7], state[8], state[9], state[10]]),
                i32::from_le_bytes([state[11], state[12], state[13], state[14]]),
                u32::from_le_bytes([state[15], state[16], state[17], state[18]]),
                u32::from_le_bytes([state[19], state[20], state[21], state[22]]),
            )),
            _ => return false,
        };
        self.set_zoom_mode(zoom_mode);
        self.set_zoom_level(zoom_level);
        match roi {
            Some(roi) => self.set_roi(roi),
            None => self.clear_roi(),
        }
        true
    }

    /// Advances an in-progress drag to `pos` and remembers it as the next delta origin.
    fn drag_to(&mut self, pos: Point) {
        if let Some(last) = self.drag_last.take() {
            let pan = Point::new(
                self.pan_offset.x.saturating_add(pos.x.saturating_sub(last.x)),
                self.pan_offset.y.saturating_add(pos.y.saturating_sub(last.y)),
            );
            self.set_pan_offset(pan);
            self.drag_last = Some(pos);
        }
    }

    /// The transformed content rectangle inside the viewport.
    fn content_rect(&self) -> Rect {
        let viewport = self.geometry();
        let width = scaled_extent(self.content_size.width, self.zoom_level);
        let height = scaled_extent(self.content_size.height, self.zoom_level);
        let x = viewport.x as i64
            + (viewport.width as i64 - i64::from(width)) / 2
            + i64::from(self.pan_offset.x);
        let y = viewport.y as i64
            + (viewport.height as i64 - i64::from(height)) / 2
            + i64::from(self.pan_offset.y);
        Rect::new(
            x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            width,
            height,
        )
    }
}

impl EventHandler for ZoomPanController {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button: 1, .. } => self.drag_last = Some(*pos),
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => self.drag_to(*pos),
            Event::MouseRelease { .. }
            | Event::PointerRelease { .. }
            | Event::MouseLeave { .. } => {
                self.drag_last = None;
            }
            // Touch and mouse share the drag path: tablets and phones report touches while
            // desktops report mouse, and the single-finger pan is identical (W14-03).
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => self.drag_last = Some(*pos),
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, .. } => self.drag_to(*pos),
            #[cfg(feature = "touch")]
            Event::TouchEnd { .. } => self.drag_last = None,
            #[cfg(feature = "touch")]
            event if crate::event::translator::is_touch_cancel(event) => {
                self.drag_last = None;
            }
            Event::MouseDoubleClick { .. } => self.reset_view(),
            Event::Wheel { delta, .. } if delta.y != 0 => {
                let before = self.zoom_level;
                self.zoom_mode = ZoomMode::Free;
                let factor = if delta.y < 0 { self.zoom_step } else { 1.0 / self.zoom_step };
                self.set_zoom_level(self.zoom_level * factor);
                // C2-D0: a controller already clamped at its zoom limit has not consumed the
                // notch, so an enclosing `ScrollArea` still gets to scroll.
                crate::widget::claim_wheel_if_moved(&before, &self.zoom_level);
            }
            // A pinch is the touch-screen equivalent of the wheel, and the gesture carries the
            // midpoint it must zoom around. Without this arm the recogniser's output had no
            // consumer anywhere in the core crate (U2-09).
            #[cfg(feature = "touch")]
            Event::Pinch { scale, center } => {
                if !scale.is_finite() || *scale <= 0.0 {
                    return;
                }
                let before = self.zoom_level;
                let pan_before = self.pan_offset;
                self.zoom_mode = ZoomMode::Free;
                self.set_zoom_level(before * *scale);
                let after = self.zoom_level;
                if after != before {
                    // Keep the content point under the midpoint stationary: pan is in
                    // viewport space, so `pan' = a - (a - pan) * (zoom' / zoom)`.
                    let ratio = after / before;
                    let geometry = self.base.geometry();
                    let ax = (center.x - geometry.x) as f32;
                    let ay = (center.y - geometry.y) as f32;
                    let pan_x = (ax - (ax - pan_before.x as f32) * ratio).round() as i32;
                    let pan_y = (ay - (ay - pan_before.y as f32) * ratio).round() as i32;
                    self.set_pan_offset(Point::new(pan_x, pan_y));
                }
            }
            _ => {}
        }
    }
}

/// Encodes a zoom mode as the one-byte tag stored in a saved-state blob.
fn zoom_mode_to_tag(mode: ZoomMode) -> u8 {
    match mode {
        ZoomMode::Free => 0,
        ZoomMode::FitWidth => 1,
        ZoomMode::FitHeight => 2,
        ZoomMode::Original => 3,
    }
}

/// Decodes a saved-state tag back into a zoom mode.
fn zoom_mode_from_tag(tag: u8) -> Option<ZoomMode> {
    match tag {
        0 => Some(ZoomMode::Free),
        1 => Some(ZoomMode::FitWidth),
        2 => Some(ZoomMode::FitHeight),
        3 => Some(ZoomMode::Original),
        _ => None,
    }
}

/// Normalises a `(min, max)` pair into ascending, positive bounds.
///
/// `None` means there is no interval to interpolate over: a non-finite, non-positive or
/// single-point range cannot describe a zoom span, so callers clamp instead of dividing by zero.
fn usable_zoom_range((a, b): (f32, f32)) -> Option<(f32, f32)> {
    if !a.is_finite() || !b.is_finite() || a <= 0.0 || b <= 0.0 {
        return None;
    }
    let (min, max) = if a <= b { (a, b) } else { (b, a) };
    (max > min).then_some((min, max))
}

/// Maps the ratio `ratio` in `[1.0, source_extent]` onto `[1.0, target_extent]` logarithmically.
///
/// `None` means the source has no room above `1.0`, in which case there is no ratio to rescale.
fn rescale_ratio(ratio: f32, source_extent: f32, target_extent: f32) -> Option<f32> {
    if source_extent <= 1.0 || target_extent <= 0.0 || !target_extent.is_finite() {
        return None;
    }
    Some(target_extent.powf(ratio.log2() / source_extent.log2()))
}

/// The overlap of two rectangles, or an empty rectangle when they do not meet.
fn intersect_rect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = (a.x + a.width as i32).min(b.x + b.width as i32);
    let bottom = (a.y + a.height as i32).min(b.y + b.height as i32);
    Rect::new(x, y, right.saturating_sub(x).max(0) as u32, bottom.saturating_sub(y).max(0) as u32)
}

impl Draw for ZoomPanController {
    fn draw(&mut self, context: &mut RenderContext) {
        let viewport = self.geometry();
        let style = self.style();
        let (surface, ink) = surface_ink(style);
        let accent = accent_color();
        context.fill_rect(viewport, surface);
        context.draw_rect(viewport, surface.blend(&ink, 0.20));

        let content = intersect_rect(self.content_rect(), viewport);
        if content.width == 0 || content.height == 0 {
            return;
        }
        context.push_clip(viewport.x, viewport.y, viewport.width, viewport.height);
        context.fill_rect(content, surface.blend(&ink, 0.06));
        context.draw_rect(content, surface.blend(&ink, 0.35));
        // A coarse grid makes pan and zoom observable without image pixels.
        for step in 1..4 {
            let x = content.x + (content.width as i64 * i64::from(step) / 4) as i32;
            let y = content.y + (content.height as i64 * i64::from(step) / 4) as i32;
            context.draw_line(
                Point::new(x, content.y),
                Point::new(x, content.y + content.height as i32),
                surface.blend(&ink, 0.12),
            );
            context.draw_line(
                Point::new(content.x, y),
                Point::new(content.x + content.width as i32, y),
                surface.blend(&ink, 0.12),
            );
        }

        if let Some(roi) = self.roi {
            let x = content.x as i64 + (roi.x as f32 * self.zoom_level).round() as i64;
            let y = content.y as i64 + (roi.y as f32 * self.zoom_level).round() as i64;
            let width = scaled_extent(roi.width, self.zoom_level);
            let height = scaled_extent(roi.height, self.zoom_level);
            let rect = Rect::new(
                x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                width,
                height,
            );
            let rect = intersect_rect(rect, viewport);
            if rect.width > 0 && rect.height > 0 {
                context.fill_rect(rect, accent.with_alpha(40));
                context.draw_rect(rect, accent);
            }
        }
        context.pop_clip();
    }
}

impl Widget for ZoomPanController {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn size_hint(&self) -> Size {
        Size::new(320, 240)
    }
    fn save_state_dyn(&self) -> Option<&dyn SaveState> {
        Some(self)
    }
    fn save_state_dyn_mut(&mut self) -> Option<&mut dyn SaveState> {
        Some(self)
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    fn event_signal_dyn(&self, name: &str) -> Option<EventSignalRef> {
        match name {
            "zoom_changed" => {
                Some(EventSignalRef::mapped("zoom_changed", &self.zoom_changed, |value| {
                    CapabilityValue::Float(f64::from(*value))
                }))
            }
            "pan_changed" => {
                Some(EventSignalRef::mapped("pan_changed", &self.pan_changed, |value| {
                    point_value(*value)
                }))
            }
            "roi_changed" => {
                Some(EventSignalRef::mapped("roi_changed", &self.roi_changed, |value| {
                    optional_rect_value(*value)
                }))
            }
            _ => None,
        }
    }
}

impl WidgetProperties for ZoomPanController {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "zoom_level" => Ok(CapabilityValue::Float(f64::from(self.zoom_level))),
            "pan_offset" => Ok(point_value(self.pan_offset)),
            "zoom_mode" => Ok(CapabilityValue::String(self.zoom_mode.as_str().to_string())),
            "min_zoom" => Ok(CapabilityValue::Float(f64::from(self.min_zoom))),
            "max_zoom" => Ok(CapabilityValue::Float(f64::from(self.max_zoom))),
            "roi" => Ok(optional_rect_value(self.roi)),
            // The content extent is one `Size`; the property vocabulary has no size kind, so it is
            // published as the two scalars every pair-shaped value in this crate uses.
            "content_width" => Ok(CapabilityValue::UInt(u64::from(self.content_size.width))),
            "content_height" => Ok(CapabilityValue::UInt(u64::from(self.content_size.height))),
            "step" => Ok(CapabilityValue::Float(self.step() as f64)),
            _ => base_property_get(self, name),
        }
    }
    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "zoom_level" => {
                self.set_zoom_level(expect_f32(value)?);
                Ok(())
            }
            "pan_offset" => {
                self.set_pan_offset(expect_point(value)?);
                Ok(())
            }
            "zoom_mode" => {
                self.set_zoom_mode(expect_token(value, ZoomMode::from_name)?);
                Ok(())
            }
            "min_zoom" => {
                let min = expect_f32(value)?;
                self.set_zoom_range(min, self.max_zoom);
                Ok(())
            }
            "max_zoom" => {
                let max = expect_f32(value)?;
                self.set_zoom_range(self.min_zoom, max);
                Ok(())
            }
            "roi" => {
                match expect_optional_rect(value)? {
                    Some(roi) => self.set_roi(roi),
                    None => self.clear_roi(),
                }
                Ok(())
            }
            // Each half takes the live value of the other, exactly like the viewport pair on
            // `gantt_widget`; the content extent the fit modes read is the one set here.
            "content_width" => {
                let width = match value {
                    CapabilityValue::UInt(width) => {
                        u32::try_from(width).map_err(|_| CapabilityAccessError::TypeMismatch)?
                    }
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_content_size(Size::new(width, self.content_size.height));
                Ok(())
            }
            "content_height" => {
                let height = match value {
                    CapabilityValue::UInt(height) => {
                        u32::try_from(height).map_err(|_| CapabilityAccessError::TypeMismatch)?
                    }
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_content_size(Size::new(self.content_size.width, height));
                Ok(())
            }
            "step" => {
                let step = crate::widget::capability::coercion::expect_f32(value)?;
                if self.set_step(step) { Ok(()) } else { Err(CapabilityAccessError::OutOfRange) }
            }
            _ => base_property_set(self, name, value),
        }
    }
    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "zoom_level",
            "pan_offset",
            "zoom_mode",
            "min_zoom",
            "max_zoom",
            "roi",
            "content_width",
            "content_height",
            "step",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl SaveState for ZoomPanController {
    fn state_version(&self) -> u16 {
        u16::from(ZOOM_PAN_STATE_VERSION)
    }

    fn save_state(&self) -> Vec<u8> {
        ZoomPanController::save_state(self)
    }

    fn restore_state(&mut self, state: &[u8]) -> bool {
        ZoomPanController::restore_state(self, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_is_clamped_to_the_configured_range() {
        let mut controller = ZoomPanController::new(Rect::new(0, 0, 320, 240));
        controller.set_zoom_range(0.5, 4.0);
        controller.set_zoom_level(100.0);
        assert_eq!(controller.zoom_level(), 4.0);
        // A non-finite write is ignored rather than stored.
        controller.set_zoom_level(f32::NEG_INFINITY);
        assert_eq!(controller.zoom_level(), 4.0);
        // An inverted range is swapped instead of becoming empty.
        controller.set_zoom_range(8.0, 2.0);
        assert_eq!(controller.min_zoom(), 2.0);
        assert_eq!(controller.max_zoom(), 8.0);
        assert_eq!(controller.zoom_level(), 4.0);
    }

    /// The content extent is writable through its two published scalars, each taking the live
    /// value of the other axis.
    #[test]
    fn content_size_round_trips_through_its_scalar_pair() {
        let mut controller = ZoomPanController::new(Rect::new(0, 0, 320, 240));
        assert_eq!(controller.get("content_width").unwrap(), CapabilityValue::UInt(1024));
        assert_eq!(controller.get("content_height").unwrap(), CapabilityValue::UInt(768));
        controller
            .set("content_width", CapabilityValue::UInt(640))
            .expect("content_width writable");
        controller
            .set("content_height", CapabilityValue::UInt(480))
            .expect("content_height writable");
        assert_eq!(controller.content_size(), Size::new(640, 480));
        assert!(controller.set("content_width", CapabilityValue::Float(1.0)).is_err());
    }

    /// The range conversion keeps the `1:1` anchor, sends both ends to the matching end and
    /// stays monotone (chapter 3, gap 12).
    #[test]
    fn the_zoom_range_conversion_keeps_the_anchor_and_the_ends() {
        let source = (0.05, 32.0);
        let target = (0.25, 8.0);
        let map = |zoom: f32| ZoomPanController::map_zoom_to_range(zoom, source, target);

        assert!((map(1.0) - 1.0).abs() < 1e-6, "1:1 must stay 1:1");
        assert!((map(source.0) - target.0).abs() < 1e-5, "the low end maps onto the low end");
        assert!((map(source.1) - target.1).abs() < 1e-5, "the high end maps onto the high end");

        let zoomed_in = map(2.0);
        let zoomed_out = map(0.5);
        assert!(zoomed_in > 1.0, "a zoom-in stays a zoom-in");
        assert!(zoomed_out < 1.0, "a zoom-out stays a zoom-out");

        // Out-of-range input lands on the target's ends rather than escaping the host's range.
        assert!((map(1000.0) - target.1).abs() < 1e-5);
        assert!((map(0.0001) - target.0).abs() < 1e-5);

        // A degenerate or invalid range cannot be interpolated; the fallback still answers inside
        // the target rather than producing NaN.
        let flat = ZoomPanController::map_zoom_to_range(2.0, (0.0, 0.0), target);
        assert!((flat - 2.0).abs() < 1e-6, "an invalid source falls back to a plain clamp");
        let nan = ZoomPanController::map_zoom_to_range(f32::NAN, source, target);
        assert!((nan - 1.0).abs() < 1e-6);
    }

    /// A pinch scales the zoom and keeps the content point under the gesture midpoint fixed
    /// (U2-09). The arithmetic is `pan' = a - (a - pan) * ratio` in viewport space.
    #[cfg(feature = "touch")]
    #[test]
    fn a_pinch_zooms_around_its_midpoint() {
        let mut controller = ZoomPanController::new(Rect::new(10, 20, 320, 240));
        controller.set_pan_offset(Point::new(30, 40));
        // Window-space midpoint = geometry origin + viewport centre.
        controller.handle_event(&Event::pinch_at(2.0, 10 + 160, 20 + 120));
        assert!((controller.zoom_level() - 2.0).abs() < 1e-5);
        // Content point before: ((160,120) - (30,40)) / 1 = (130,80).
        // After: ((160,120) - pan') / 2 = (130,80)  =>  pan' = (-100,-40).
        assert_eq!(controller.pan_offset(), Point::new(-100, -40));
    }

    /// A malformed scale must not divide by zero or move the pan.
    #[cfg(feature = "touch")]
    #[test]
    fn a_pinch_with_a_bad_scale_is_ignored() {
        let mut controller = ZoomPanController::new(Rect::new(0, 0, 320, 240));
        controller.set_pan_offset(Point::new(5, 6));
        controller.handle_event(&Event::pinch_at(0.0, 100, 100));
        controller.handle_event(&Event::pinch_at(f32::NAN, 100, 100));
        assert_eq!(controller.zoom_level(), 1.0);
        assert_eq!(controller.pan_offset(), Point::new(5, 6));
    }

    #[test]
    fn pan_is_clamped_and_centered_when_negative_space_fits() {
        let mut controller = ZoomPanController::new(Rect::new(0, 0, 200, 100));
        controller.set_content_size(Size::new(400, 200));
        controller.set_pan_offset(Point::new(500, -500));
        assert_eq!(controller.pan_offset(), Point::new(100, -50));

        controller.set_zoom_level(0.25);
        assert_eq!(controller.pan_offset(), Point::new(0, 0), "negative space centres pan");

        controller.set_zoom_level(2.0);
        controller.handle_event(&Event::MousePress {
            pos: Point::new(10, 10),
            button: 1,
            modifiers: 0,
        });
        controller.handle_event(&Event::MouseMove { pos: Point::new(5_000, 5_000) });
        assert_eq!(controller.pan_offset(), Point::new(300, 150), "the drag path reclamps too");
    }

    #[test]
    fn double_click_resets_the_view() {
        let mut controller = ZoomPanController::new(Rect::new(0, 0, 200, 100));
        controller.set_content_size(Size::new(400, 200));
        controller.set_zoom_level(2.0);
        controller.set_pan_offset(Point::new(80, 40));
        controller.handle_event(&Event::MouseDoubleClick {
            pos: Point::new(20, 20),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(controller.zoom_level(), 1.0);
        assert_eq!(controller.pan_offset(), Point::new(0, 0));
        assert_eq!(controller.zoom_mode(), ZoomMode::Original);
    }

    #[test]
    fn the_zoom_step_is_configurable_and_shared_by_every_step_path() {
        let mut controller = ZoomPanController::new(Rect::new(0, 0, 200, 100));
        assert_eq!(controller.step(), 1.25);
        assert!(!controller.set_step(0.0));
        assert!(!controller.set_step(-2.0));
        assert!(!controller.set_step(f32::NAN));
        assert!(controller.set_step(2.0));
        controller.zoom_in();
        assert_eq!(controller.zoom_level(), 2.0);
        controller.zoom_out();
        assert_eq!(controller.zoom_level(), 1.0);
        controller.handle_event(&Event::Wheel { delta: Point::new(0, -1), modifiers: 0 });
        assert_eq!(controller.zoom_level(), 2.0);
    }

    /// A single-finger touch drag pans the view and stops on release or cancellation (W14-03).
    #[cfg(feature = "touch")]
    #[test]
    fn a_single_finger_drag_pans_the_view() {
        let mut controller = ZoomPanController::new(Rect::new(0, 0, 200, 100));
        controller.set_content_size(Size::new(400, 200));
        controller.set_zoom_level(2.0);
        controller.handle_event(&Event::TouchBegin { pos: Point::new(10, 10), touch_id: 0 });
        controller.handle_event(&Event::TouchMove { pos: Point::new(30, 40), touch_id: 0 });
        assert_eq!(controller.pan_offset(), Point::new(20, 30));
        controller.handle_event(&Event::TouchEnd { pos: Point::new(30, 40), touch_id: 0 });
        controller.handle_event(&Event::TouchMove { pos: Point::new(80, 90), touch_id: 0 });
        assert_eq!(controller.pan_offset(), Point::new(20, 30), "a finished touch stops panning");

        // A cancelled contact ends the drag too and must not pan on later moves.
        controller.handle_event(&Event::TouchBegin { pos: Point::new(80, 90), touch_id: 1 });
        let cancel = crate::event::translator::touch_cancel(Point::new(80, 90), 1);
        controller.handle_event(&cancel);
        controller.handle_event(&Event::TouchMove { pos: Point::new(120, 130), touch_id: 1 });
        assert_eq!(controller.pan_offset(), Point::new(20, 30), "a cancelled touch stops panning");
    }

    /// The saved state round-trips the zoom level, zoom mode and ROI (W14-07).
    #[test]
    fn save_state_round_trips_zoom_mode_and_roi() {
        let mut controller = ZoomPanController::new(Rect::new(0, 0, 320, 240));
        controller.set_zoom_range(0.5, 4.0);
        controller.set_zoom_level(2.5);
        controller.set_zoom_mode(ZoomMode::FitWidth);
        let roi = Rect::new(10, 20, 100, 50);
        controller.set_roi(roi);
        assert!(controller.save_state_dyn().is_some());

        let saved = SaveState::save_state(&controller);
        assert_eq!(SaveState::state_version(&controller), 1);

        let mut restored = ZoomPanController::new(Rect::new(0, 0, 320, 240));
        restored.set_zoom_range(0.5, 4.0);
        assert!(SaveState::restore_state(&mut restored, &saved));
        assert_eq!(restored.zoom_level(), 2.5);
        assert_eq!(restored.zoom_mode(), ZoomMode::FitWidth);
        assert_eq!(restored.roi(), Some(roi));

        // A malformed blob leaves the control unchanged.
        assert!(!SaveState::restore_state(&mut restored, &saved[..saved.len() - 1]));
        assert_eq!(restored.zoom_level(), 2.5);
        assert_eq!(restored.roi(), Some(roi));

        // Clearing the ROI round-trips as `None` too.
        controller.clear_roi();
        let saved = SaveState::save_state(&controller);
        let mut cleared = ZoomPanController::new(Rect::new(0, 0, 320, 240));
        assert!(SaveState::restore_state(&mut cleared, &saved));
        assert_eq!(cleared.roi(), None);
    }
}
