// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! BarcodeScanner widget — a scanner viewfinder with an optional host decoder.
//!
//! The control itself draws the viewfinder, the sweeping scan line and the result overlay.
//! It does not open a camera: a host that owns a capture device feeds frames to
//! [`BarcodeScanner::decode_frame`], and the widget asks its configured [`BarcodeDecoder`]
//! for a symbol. Without a decoder — or without a host calling that method — the widget is a
//! display and control surface, and [`BarcodeScanner::detect_barcode`] is the way an
//! externally decoded result enters it.

use crate::core::{Color, HorizontalAlignment, Point, Rect};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::Signal1;
use crate::widget::capability::coercion::expect_bool;
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::metrics::{role_font, ControlMetrics};
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};

/// The height of the scan-result overlay band pinned to the viewfinder's bottom: 50.
///
/// Two 13 px text lines plus the air around them; a fixed band rather than a fraction of the
/// control, so the readout does not stretch with a taller viewfinder.
const BARCODE_OVERLAY_HEIGHT: u32 = 50;

/// The inset of the viewfinder's own chrome (the status dot, the overlay text) from its edges: 10.
const BARCODE_PADDING: i32 = 10;
use crate::{impl_widget_property_hooks, property_names_of};

/// Barcode format types supported by the scanner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarcodeFormat {
    /// QR Code (ISO/IEC 18004).
    QRCode,
    /// Code 128 (ISO/IEC 15417).
    Code128,
    /// Code 39 (ISO/IEC 16388).
    Code39,
    /// EAN-13 (European Article Number, 13 digits).
    EAN13,
    /// EAN-8 (European Article Number, 8 digits).
    EAN8,
    /// UPC-A (Universal Product Code, 12 digits).
    UPCA,
    /// Data Matrix (ISO/IEC 16022).
    DataMatrix,
    /// PDF417 (ISO/IEC 15438).
    PDF417,
}

impl BarcodeFormat {
    /// Returns a human-readable name for the format.
    pub fn name(&self) -> &'static str {
        match self {
            BarcodeFormat::QRCode => "QR Code",
            BarcodeFormat::Code128 => "Code 128",
            BarcodeFormat::Code39 => "Code 39",
            BarcodeFormat::EAN13 => "EAN-13",
            BarcodeFormat::EAN8 => "EAN-8",
            BarcodeFormat::UPCA => "UPC-A",
            BarcodeFormat::DataMatrix => "Data Matrix",
            BarcodeFormat::PDF417 => "PDF417",
        }
    }
}

/// Result of a barcode scan operation.
#[derive(Debug, Clone)]
pub struct BarcodeResult {
    /// Decoded data string from the barcode.
    pub data: String,
    /// Format of the scanned barcode.
    pub format: BarcodeFormat,
    /// Timestamp (ms since epoch) when the barcode was scanned.
    pub timestamp: u64,
}

/// One captured frame handed to a [`BarcodeDecoder`].
///
/// The pixels are 8-bit grayscale in row-major order, which is the format every barcode
/// decoder can consume and the cheapest one a host can produce from a colour frame. The
/// widget does not allocate or copy the frame; the borrow lives only for the decode call.
#[derive(Clone, Copy, Debug)]
pub struct BarcodeFrame<'a> {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// `width * height` grayscale samples, row-major.
    pub gray: &'a [u8],
}

/// A host-supplied barcode decoder.
///
/// Implement this to connect the widget to a real decoding backend (a scanner SDK, a
/// camera pipeline, a test double). The widget stays free of any codec dependency: it
/// owns the interaction and the result display, and the decoder owns the pixels-to-symbol
/// step. `decode` returns `None` when the frame contains no readable symbol, which is the
/// normal case for a live viewfinder and must not be treated as an error.
pub trait BarcodeDecoder: Send {
    /// Decodes one grayscale frame, or returns `None` when no symbol was found.
    fn decode(&mut self, frame: BarcodeFrame<'_>) -> Option<(String, BarcodeFormat)>;
}

/// Barcode/QR code scanner widget.
///
/// The control draws a viewfinder, corner brackets and a sweeping scan line. It is not a
/// camera: call [`BarcodeScanner::decode_frame`] with a captured frame when a host has an
/// image source, or [`BarcodeScanner::detect_barcode`] with an already-decoded result.
///
/// Draws a viewfinder with corner brackets and an animated scan line while
/// scanning. No image decoding or device capture is performed: `last_result`
/// is populated only by `detect_barcode`, so the widget acts as a display and
/// control surface for an external decoding integration.
pub struct BarcodeScanner {
    base: BaseWidget,
    /// Whether the scanner is actively scanning.
    is_scanning: bool,
    /// Last barcode result injected via `detect_barcode`.
    last_result: Option<BarcodeResult>,
    /// Interval in milliseconds between simulated scan-line sweeps; drives the
    /// viewfinder animation speed only (no real scanning is performed).
    scan_interval: u64,
    /// Elapsed animation time in milliseconds, advanced by [`Widget::tick`].
    ///
    /// The sweep used to read `SystemTime::now()` in `draw`, which made the picture a
    /// function of the wall clock, made frames non-deterministic, and paid a syscall per
    /// frame. The phase now belongs to the control.
    scan_phase_ms: u64,
    /// Reused buffer for the result overlay's format line.
    overlay_format_text: String,
    /// Whether to show the viewfinder corner brackets.
    show_viewfinder: bool,
    /// Emitted when a barcode is detected.
    pub barcode_detected: Signal1<BarcodeResult>,
    /// The host's decoder, or `None` while the control is display-only.
    decoder: Option<Box<dyn BarcodeDecoder>>,
    /// The symbologies this scanner accepts, by [`BarcodeFormat::name`] (case-insensitive).
    ///
    /// Empty means "accept every format", which is the behaviour the control had before this
    /// filter existed. A non-empty list is a whitelist: a symbol of any other format is refused
    /// before it is stored or announced, so a caller that only understands one symbology never
    /// sees the ones it cannot use.
    accepted_formats: Vec<String>,
}

impl BarcodeScanner {
    /// Creates a new BarcodeScanner widget with the given geometry.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::BarcodeScanner, geometry, "BarcodeScanner"),
            is_scanning: false,
            last_result: None,
            scan_interval: 100,
            scan_phase_ms: 0,
            overlay_format_text: String::new(),
            show_viewfinder: true,
            barcode_detected: Signal1::new(),
            decoder: None,
            accepted_formats: Vec::new(),
        }
    }

    /// Installs the host's decoder.
    ///
    /// Replacing an installed decoder drops the previous one. Passing `None` returns the
    /// control to display-only mode, where [`Self::decode_frame`] reports `None` without
    /// touching the emitted result.
    pub fn set_decoder(&mut self, decoder: Option<Box<dyn BarcodeDecoder>>) {
        self.decoder = decoder;
        self.base.request_redraw();
    }

    /// Returns whether a decoder is installed.
    pub fn has_decoder(&self) -> bool {
        self.decoder.is_some()
    }

    /// Hands a captured frame to the installed decoder and publishes a found symbol.
    ///
    /// Returns `true` when a symbol was decoded **and accepted by this scanner's format
    /// filter**, which also emits `barcode_detected`. A frame with no symbol returns `false` and
    /// leaves the previous result in place, so a viewfinder that misses for a few frames does not
    /// blank the readout. A symbol whose format `Self::accepts_format` refuses is the same
    /// answer: nothing was stored and no signal fired, so reporting `true` would promise a
    /// result the caller cannot read back. A malformed frame (length not `width * height`) is
    /// refused for the same reason rather than being decoded from whatever bytes happened to be
    /// nearby.
    pub fn decode_frame(&mut self, frame: BarcodeFrame<'_>) -> bool {
        let expected = frame.width as usize * frame.height as usize;
        if expected == 0 || frame.gray.len() < expected {
            return false;
        }
        let Some(decoder) = self.decoder.as_mut() else {
            return false;
        };
        let Some((data, format)) = decoder.decode(frame) else {
            return false;
        };
        self.detect_barcode(data, format)
    }

    /// Starts the simulated scanning animation (local state and redraw only).
    ///
    /// No camera is opened and no decoding begins.
    pub fn start_scanning(&mut self) {
        self.is_scanning = true;
        self.base.request_redraw();
    }

    /// Stops the simulated scanning animation (local state and redraw only).
    pub fn stop_scanning(&mut self) {
        self.is_scanning = false;
        self.base.request_redraw();
    }

    /// Returns whether the scanner is currently scanning.
    pub fn is_scanning(&self) -> bool {
        self.is_scanning
    }

    /// Toggles scanning on/off.
    pub fn toggle_scanning(&mut self) {
        if self.is_scanning {
            self.stop_scanning();
        } else {
            self.start_scanning();
        }
    }

    /// Sets the scan-sweep interval in milliseconds for the animation.
    pub fn set_scan_interval(&mut self, ms: u64) {
        let clamped = ms.max(10);
        if self.scan_interval == clamped {
            return;
        }
        self.scan_interval = clamped;
        // `draw` places the sweep by this interval, so a change moves the ink.
        self.base.request_redraw();
    }

    /// Returns the current scan-sweep interval in milliseconds.
    pub fn scan_interval(&self) -> u64 {
        self.scan_interval
    }

    /// Returns the last injected barcode result, if any.
    ///
    /// This widget performs no real decoding, so this is only ever populated by
    /// [`Self::detect_barcode`].
    pub fn last_result(&self) -> Option<&BarcodeResult> {
        self.last_result.as_ref()
    }

    /// Clears the last barcode result.
    pub fn clear_result(&mut self) {
        self.last_result = None;
        self.base.request_redraw();
    }

    /// Injects a simulated barcode detection with the given data and format.
    ///
    /// This widget cannot decode images on its own; `detect_barcode` is the
    /// only way a result enters the widget (an external decoder/integration is
    /// expected to call it). The result is stored, emitted on
    /// `barcode_detected`, and shown in the overlay.
    ///
    /// Returns `false` when [`Self::accepted_formats`] refuses `format`; in that case nothing is
    /// stored and nothing is emitted. The flag is what lets [`Self::decode_frame`] report the
    /// same fact instead of always answering `true` after the decoder produced a symbol.
    pub fn detect_barcode(&mut self, data: String, format: BarcodeFormat) -> bool {
        if !self.accepts_format(format) {
            return false;
        }
        use std::time::{SystemTime, UNIX_EPOCH};
        let timestamp =
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let result = BarcodeResult { data, format, timestamp };
        self.last_result = Some(result.clone());
        self.barcode_detected.emit(result);
        self.base.request_redraw();
        true
    }

    /// The symbologies this scanner accepts, by [`BarcodeFormat::name`].
    ///
    /// An empty list accepts everything.
    pub fn accepted_formats(&self) -> &[String] {
        &self.accepted_formats
    }

    /// Restricts detection to the named symbologies.
    ///
    /// Each entry is compared against [`BarcodeFormat::name`] case-insensitively (and the
    /// compact spellings `"qr"` / `"qr_code"` / `"qrcode"` map to QR Code), so a caller can
    /// state the whitelist in the vocabulary it already uses. An empty list removes the filter.
    /// A change requests a repaint because the viewfinder's status line follows the filter.
    pub fn set_accepted_formats(&mut self, formats: Vec<String>) {
        if self.accepted_formats == formats {
            return;
        }
        self.accepted_formats = formats;
        self.base.request_redraw();
    }

    /// Whether `format` passes this scanner's whitelist.
    fn accepts_format(&self, format: BarcodeFormat) -> bool {
        if self.accepted_formats.is_empty() {
            return true;
        }
        let name = format.name();
        self.accepted_formats.iter().any(|accepted| {
            let accepted = accepted.trim();
            accepted.eq_ignore_ascii_case(name)
                || (format == BarcodeFormat::QRCode
                    && (accepted.eq_ignore_ascii_case("qr")
                        || accepted.eq_ignore_ascii_case("qr_code")))
        })
    }

    /// Shows or hides the viewfinder overlay.
    pub fn set_show_viewfinder(&mut self, show: bool) {
        if self.show_viewfinder == show {
            return;
        }
        self.show_viewfinder = show;
        self.base.request_redraw();
    }

    /// Returns whether the viewfinder overlay is shown.
    pub fn show_viewfinder(&self) -> bool {
        self.show_viewfinder
    }
}

impl Widget for BarcodeScanner {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(200, 100)
    }

    /// Advances the sweep by `delta_ms` while scanning.
    fn tick(&mut self, delta_ms: u32) -> bool {
        if !self.is_scanning {
            return false;
        }
        self.scan_phase_ms = self.scan_phase_ms.wrapping_add(u64::from(delta_ms));
        true
    }

    /// Whether the scan line is still sweeping.
    fn is_animating(&self) -> bool {
        self.is_scanning
    }
    impl_draw_bridge!();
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
    ///
    /// # Payload mapping
    ///
    /// A hub name carries no value, so a `Signal1<T>` needs a conversion. The one used here is the
    /// same spelling the property side uses, so a designer reads one representation per kind: a
    /// number as `Int`, a float as `Float`, a flag as `Bool`, text as `String`, and a structured
    /// payload as its debug spelling. A `None` maps to `Null`, which is the same value an absent
    /// optional property uses — so "no selection" is distinguishable from "selection 0".
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        match name {
            "barcode_detected" => {
                Some(EventSignalRef::mapped("barcode_detected", &self.barcode_detected, |v| {
                    CapabilityValue::String(format!("{v:?}"))
                }))
            }
            _ => None,
        }
    }
}

/// `BarcodeScanner`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch: the bool
/// drives `start_scanning()` / `stop_scanning()` rather than a field write.
impl WidgetProperties for BarcodeScanner {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "is_scanning" => Ok(CapabilityValue::Bool(self.is_scanning())),
            "show_viewfinder" => Ok(CapabilityValue::Bool(self.show_viewfinder())),
            "scan_interval" => Ok(CapabilityValue::UInt(self.scan_interval())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "is_scanning" => {
                if expect_bool(value)? {
                    self.start_scanning();
                } else {
                    self.stop_scanning();
                }
                Ok(())
            }
            "show_viewfinder" => {
                self.set_show_viewfinder(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "scan_interval" => {
                let ms = crate::widget::capability::coercion::expect_usize(value)? as u64;
                self.set_scan_interval(ms);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["is_scanning",  "show_viewfinder", "scan_interval",BASE_PROPERTY_NAMES]
    }
}

impl Draw for BarcodeScanner {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        let w = rect.width as i32;
        let h = rect.height as i32;

        if w <= 0 || h <= 0 {
            return;
        }

        // Every colour below is chrome, not content: this widget is a *simulated*
        // viewfinder that connects to no camera (see the type's own docs), so the
        // dark backdrop, the brackets, the sweep line, the overlay and the status
        // dot are all the control's own decoration. They resolve explicit style
        // first, then the theme's resolved style for this control, and only then a
        // literal. Previously each was hardcoded, so light and dark were identical.
        //
        // `resolved_theme_style` and `semantic_color` each take and release the
        // global manager's lock internally, so no guard is held across the draw (the
        // mutex is not re-entrant).
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("barcode_scanner");
        // The scanner's chrome faces take the **effective font** at their role sizes, so the theme
        // family and the user's text scale reach them (D09-STYLE-01).
        let small_font = role_font(style, 11.0);
        let normal_font = role_font(style, 13.0);
        let text_color = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::WHITE);
        // The viewfinder surface is the control's backdrop. In light it is a light
        // surface and in dark a dark one, so the whole widget moves with the
        // appearance instead of being pinned to one hardcoded near-black.
        let surface = style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(Color::WHITE);
        // The viewfinder well is a recessed area of the surface: the text colour
        // nudged toward it, so it reads as inset in either appearance.
        let viewfinder_fill = surface.blend(&text_color, 0.06);
        // The letterbox around the viewfinder is the surface dimmed, not a fixed
        // black at half opacity.
        let letterbox = surface.blend(&Color::BLACK, 0.45);
        let vf_border = surface.blend(&text_color, 0.35);
        // The brackets read as the scanner's "ready" accent, and the sweep line as
        // the active state, so each reads its own semantic token.
        let bracket_color = crate::style::semantic_color(crate::style::SemanticColor::Success)
            .unwrap_or(Color::GREEN);
        let scan_line_color = crate::style::semantic_color(crate::style::SemanticColor::Success)
            .unwrap_or(Color::GREEN);

        // Background
        context.face_with_gradient_corners(
            rect,
            surface,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );

        // Viewfinder area (centered, 80% of widget size)
        let vf_margin_x = (w as f32 * 0.1) as i32;
        let vf_margin_y = (h as f32 * 0.15) as i32;
        let vf_rect = Rect::new(
            rect.x + vf_margin_x,
            rect.y + vf_margin_y,
            (w - vf_margin_x * 2) as u32,
            (h - vf_margin_y * 2) as u32,
        );

        // Darken area outside viewfinder
        if vf_margin_y > 0 {
            context.fill_rect(Rect::new(rect.x, rect.y, w as u32, vf_margin_y as u32), letterbox);
        }
        let vf_bottom = rect.y + vf_margin_y + vf_rect.height as i32;
        if vf_bottom < rect.y + h {
            context.fill_rect(
                Rect::new(rect.x, vf_bottom, w as u32, (rect.y + h - vf_bottom) as u32),
                letterbox,
            );
        }
        if vf_margin_x > 0 {
            context.fill_rect(
                Rect::new(rect.x, rect.y + vf_margin_y, vf_margin_x as u32, vf_rect.height),
                letterbox,
            );
        }
        let vf_right = rect.x + vf_margin_x + vf_rect.width as i32;
        if vf_right < rect.x + w {
            context.fill_rect(
                Rect::new(
                    vf_right,
                    rect.y + vf_margin_y,
                    (rect.x + w - vf_right) as u32,
                    vf_rect.height,
                ),
                letterbox,
            );
        }

        // Viewfinder inner area
        context.fill_rect(vf_rect, viewfinder_fill);
        context.draw_rect_stroke(vf_rect, vf_border, 1);

        // Corner brackets
        if self.show_viewfinder {
            let bracket_len = 20;

            // Top-left corner
            context.draw_line(
                Point::new(vf_rect.x, vf_rect.y + bracket_len),
                Point::new(vf_rect.x, vf_rect.y),
                bracket_color,
            );
            context.draw_line(
                Point::new(vf_rect.x, vf_rect.y),
                Point::new(vf_rect.x + bracket_len, vf_rect.y),
                bracket_color,
            );

            // Top-right corner
            context.draw_line(
                Point::new(vf_rect.x + vf_rect.width as i32, vf_rect.y),
                Point::new(vf_rect.x + vf_rect.width as i32 - bracket_len, vf_rect.y),
                bracket_color,
            );
            context.draw_line(
                Point::new(vf_rect.x + vf_rect.width as i32, vf_rect.y),
                Point::new(vf_rect.x + vf_rect.width as i32, vf_rect.y + bracket_len),
                bracket_color,
            );

            // Bottom-left corner
            context.draw_line(
                Point::new(vf_rect.x, vf_rect.y + vf_rect.height as i32),
                Point::new(vf_rect.x, vf_rect.y + vf_rect.height as i32 - bracket_len),
                bracket_color,
            );
            context.draw_line(
                Point::new(vf_rect.x, vf_rect.y + vf_rect.height as i32),
                Point::new(vf_rect.x + bracket_len, vf_rect.y + vf_rect.height as i32),
                bracket_color,
            );

            // Bottom-right corner
            context.draw_line(
                Point::new(vf_rect.x + vf_rect.width as i32, vf_rect.y + vf_rect.height as i32),
                Point::new(
                    vf_rect.x + vf_rect.width as i32 - bracket_len,
                    vf_rect.y + vf_rect.height as i32,
                ),
                bracket_color,
            );
            context.draw_line(
                Point::new(vf_rect.x + vf_rect.width as i32, vf_rect.y + vf_rect.height as i32),
                Point::new(
                    vf_rect.x + vf_rect.width as i32,
                    vf_rect.y + vf_rect.height as i32 - bracket_len,
                ),
                bracket_color,
            );
        }

        // Scanning animation line (when active)
        if self.is_scanning {
            // Animation speed is proportional to scan_interval:
            // shorter interval = faster sweep, longer interval = slower sweep.
            // Default scan_interval (100) / 5 = 20, matching the previous hardcoded value.
            let speed_divisor = (self.scan_interval / 5).max(1);
            let sweep_span = (vf_rect.height as u64).saturating_sub(20).max(1);
            let scan_line_y =
                vf_rect.y + 10 + ((self.scan_phase_ms / speed_divisor) % sweep_span) as i32;
            context.draw_line_stroke(
                Point::new(vf_rect.x + 4, scan_line_y),
                Point::new(vf_rect.x + vf_rect.width as i32 - 4, scan_line_y),
                scan_line_color.with_alpha(200),
                2,
            );
        }

        // Draw detected result overlay
        if let Some(ref result) = self.last_result {
            // The result overlay is a fixed-height band pinned to the bottom of the viewfinder,
            // not a fraction of it: its two text lines and their insets are the control's own
            // chrome, so a taller viewfinder does not stretch the readout. The band is clamped
            // to the control, so a very short viewfinder keeps it inside its own rectangle.
            let overlay_height = BARCODE_OVERLAY_HEIGHT.min(h as u32);
            let overlay_rect = ControlMetrics::bottom_band(rect, overlay_height);
            // The overlay is a scrim over whatever is behind it, so it is the
            // surface dimmed rather than a fixed black.
            context.fill_rect(overlay_rect, surface.blend(&Color::BLACK, 0.78));

            self.overlay_format_text.clear();
            let _ = core::fmt::Write::write_fmt(
                &mut self.overlay_format_text,
                format_args!("[{}]", result.format.name()),
            );
            let format_text = &self.overlay_format_text;
            let format_line = context.text_line(overlay_rect, &small_font);
            context.draw_text(
                Point::new(rect.x + BARCODE_PADDING, format_line.y),
                format_text,
                &small_font,
                bracket_color,
                HorizontalAlignment::Left,
            );

            // Borrowing elision: the fitting case used to clone the data string on every
            // paint. The shared primitive also counts characters instead of bytes.
            let display_data: crate::compat::Cow<'_, str> =
                crate::widget::text_utils::elide_end(&result.data, 30);
            // The second line occupies the overlay's lower half, so the two lines cannot
            // overlap whatever the overlay was clamped to.
            let data_band = Rect::new(
                overlay_rect.x,
                overlay_rect.y + (overlay_rect.height / 2) as i32,
                overlay_rect.width,
                overlay_rect.height / 2,
            );
            let data_line = context.text_line(data_band, &normal_font);
            context.draw_text(
                Point::new(rect.x + BARCODE_PADDING, data_line.y),
                &display_data,
                &normal_font,
                text_color,
                HorizontalAlignment::Left,
            );
        }

        // Status indicator: "scanning" is the success state, "idle" the error one,
        // so each reads its own semantic token instead of a fixed green/red.
        let status_color = if self.is_scanning {
            crate::style::semantic_color(crate::style::SemanticColor::Success)
                .unwrap_or(Color::GREEN)
        } else {
            crate::style::semantic_color(crate::style::SemanticColor::Error).unwrap_or(Color::RED)
        };
        let dot_rect = Rect::new(rect.x + 6, rect.y + 6, 8, 8);
        context.fill_rect(dot_rect, status_color);

        // The viewfinder paints its own chrome but no interaction state, so the shared hover layer
        // answers the pointer (W5-04).
        self.base.paint_hover_wash(context, rect);
    }
}

impl EventHandler for BarcodeScanner {
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } => {
                // The press must land on the scanner. Discarding the position meant a
                // click anywhere in the window started or stopped scanning.
                if *button == 1 && self.geometry().contains_point(*pos) {
                    self.toggle_scanning();
                }
            }
            _ => {
                self.base.handle_event(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn barcode_scanner_default_state() {
        let bs = BarcodeScanner::new(Rect::new(0, 0, 300, 200));
        assert!(!bs.is_scanning());
        assert!(bs.last_result().is_none());
        assert_eq!(bs.scan_interval(), 100);
        assert!(bs.show_viewfinder());
        assert_eq!(bs.kind(), WidgetKind::BarcodeScanner);
    }

    #[test]
    fn barcode_scanner_toggle_scanning() {
        let mut bs = BarcodeScanner::new(Rect::new(0, 0, 300, 200));
        assert!(!bs.is_scanning());
        bs.start_scanning();
        assert!(bs.is_scanning());
        bs.stop_scanning();
        assert!(!bs.is_scanning());
        bs.toggle_scanning();
        assert!(bs.is_scanning());
        bs.toggle_scanning();
        assert!(!bs.is_scanning());
    }

    #[test]
    fn barcode_scanner_detect_and_clear() {
        let mut bs = BarcodeScanner::new(Rect::new(0, 0, 300, 200));
        assert!(bs.last_result().is_none());

        bs.detect_barcode("HelloWorld".to_string(), BarcodeFormat::QRCode);
        let result = bs.last_result().unwrap();
        assert_eq!(result.data, "HelloWorld");
        assert_eq!(result.format, BarcodeFormat::QRCode);

        bs.clear_result();
        assert!(bs.last_result().is_none());
    }

    #[test]
    fn barcode_scanner_detect_triggers_signal() {
        let mut bs = BarcodeScanner::new(Rect::new(0, 0, 300, 200));
        let detected = Arc::new(AtomicBool::new(false));
        let d = detected.clone();
        bs.barcode_detected.connect(move |_result| {
            d.store(true, Ordering::SeqCst);
        });

        bs.detect_barcode("TestData".to_string(), BarcodeFormat::Code128);
        assert!(detected.load(Ordering::SeqCst));
    }

    #[test]
    fn barcode_scanner_set_scan_interval() {
        let mut bs = BarcodeScanner::new(Rect::new(0, 0, 300, 200));
        bs.set_scan_interval(500);
        assert_eq!(bs.scan_interval(), 500);
        bs.set_scan_interval(5); // Should clamp to 10
        assert_eq!(bs.scan_interval(), 10);
    }

    #[test]
    fn barcode_scanner_viewfinder_visibility() {
        let mut bs = BarcodeScanner::new(Rect::new(0, 0, 300, 200));
        assert!(bs.show_viewfinder());
        bs.set_show_viewfinder(false);
        assert!(!bs.show_viewfinder());
        bs.set_show_viewfinder(true);
        assert!(bs.show_viewfinder());
    }

    #[test]
    fn barcode_format_names() {
        assert_eq!(BarcodeFormat::QRCode.name(), "QR Code");
        assert_eq!(BarcodeFormat::Code128.name(), "Code 128");
        assert_eq!(BarcodeFormat::Code39.name(), "Code 39");
        assert_eq!(BarcodeFormat::EAN13.name(), "EAN-13");
        assert_eq!(BarcodeFormat::EAN8.name(), "EAN-8");
        assert_eq!(BarcodeFormat::UPCA.name(), "UPC-A");
        assert_eq!(BarcodeFormat::DataMatrix.name(), "Data Matrix");
        assert_eq!(BarcodeFormat::PDF417.name(), "PDF417");
    }

    #[test]
    fn setting_the_scan_interval_repaints() {
        let mut scanner = BarcodeScanner::new(Rect::new(0, 0, 200, 200));
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        scanner.base.redraw_requested.connect({
            let seen = std::sync::Arc::clone(&seen);
            move || {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });

        scanner.set_scan_interval(500);
        assert_eq!(
            seen.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the sweep is placed by this interval"
        );
        scanner.set_scan_interval(500);
        assert_eq!(
            seen.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the same interval is not a change"
        );
    }

    #[test]
    fn barcode_scanner_renders_multibyte_result_safely() {
        use crate::widget::svg::render_to_svg;
        let mut scanner = BarcodeScanner::new(Rect::new(0, 0, 300, 200));
        // Byte index 27 falls inside the multi-byte '€' symbol (U+20AC, 3 bytes at 25..28)
        scanner.detect_barcode(
            "https://example.com/item/€9999_special_edition".to_string(),
            BarcodeFormat::QRCode,
        );
        let svg = render_to_svg(&mut scanner);
        assert!(!svg.is_empty(), "rendering barcode scanner with multibyte data must not panic");
    }

    #[test]
    fn the_scan_sweep_is_driven_by_tick_not_the_wall_clock() {
        use crate::widget::Widget;

        let mut scanner = BarcodeScanner::new(Rect::new(0, 0, 200, 120));
        assert!(!scanner.tick(16), "an idle scanner owes no frames");
        scanner.start_scanning();
        assert!(scanner.is_animating());
        let first = scanner.scan_phase_ms;
        assert!(scanner.tick(16));
        assert_eq!(scanner.scan_phase_ms, first + 16);
        assert!(scanner.tick(16));
        assert_eq!(scanner.scan_phase_ms, first + 32);
    }

    /// A decoder's symbol the format filter refuses is not a successful decode.
    ///
    /// `decode_frame` answered `true` unconditionally after the decoder found a symbol, while
    /// `detect_barcode` returned early for a refused format: the caller was told a result was
    /// stored and announced when `last_result()` was unchanged and no signal fired.
    #[test]
    fn a_refused_format_is_not_reported_as_decoded() {
        struct FixedDecoder;
        impl BarcodeDecoder for FixedDecoder {
            fn decode(&mut self, _frame: BarcodeFrame<'_>) -> Option<(String, BarcodeFormat)> {
                Some(("4006381333931".to_string(), BarcodeFormat::EAN13))
            }
        }

        let mut scanner = BarcodeScanner::new(Rect::new(0, 0, 300, 200));
        let detected = Arc::new(AtomicBool::new(false));
        let d = Arc::clone(&detected);
        scanner.barcode_detected.connect(move |_result| {
            d.store(true, Ordering::SeqCst);
        });
        scanner.set_accepted_formats(vec!["QR Code".to_string()]);
        scanner.set_decoder(Some(Box::new(FixedDecoder)));

        let pixels = [0u8; 16];
        let frame = BarcodeFrame { width: 4, height: 4, gray: &pixels };
        assert!(!scanner.decode_frame(frame), "an EAN-13 is not an accepted QR Code");
        assert!(scanner.last_result().is_none(), "a refused symbol is not stored");
        assert!(!detected.load(Ordering::SeqCst), "and is not announced");

        // The same frame is reported once the whitelist admits its format.
        scanner.set_accepted_formats(vec!["EAN-13".to_string()]);
        assert!(scanner.decode_frame(frame));
        assert_eq!(scanner.last_result().map(|result| result.format), Some(BarcodeFormat::EAN13));
        assert!(detected.load(Ordering::SeqCst));
    }
    /// Element ②+④: a press toggles only on the scanner, and a disabled scanner ignores it.
    #[test]
    fn a_press_on_the_scanner_toggles_and_a_disabled_scanner_ignores_it() {
        let mut scanner = BarcodeScanner::new(Rect::new(10, 10, 200, 120));
        scanner.handle_event(&Event::mouse_press(20, 20, 1));
        assert!(scanner.is_scanning(), "a press on the scanner starts it");

        scanner.handle_event(&Event::mouse_press(500, 500, 1));
        assert!(scanner.is_scanning(), "a press outside the scanner changes nothing");

        scanner.set_enabled(false);
        scanner.handle_event(&Event::mouse_press(20, 20, 1));
        assert!(scanner.is_scanning(), "a disabled scanner is inert");
    }

}
