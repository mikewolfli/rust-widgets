// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Color dialog widget.
use crate::compat::Rc;
use crate::core::{Color, HorizontalAlignment, ObjectId, Point, Rect, Size};
use crate::event::key_codes;
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::{GenericSignal, Signal1};

use crate::widget::capability::coercion::{expect_bool, expect_string};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::metrics::{dimensions, effective_font, ControlMetrics};
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
/// A named color-dialog feature that can be switched on independently.
///
/// These are the options that are actually honoured by the control's layout and input
/// handling; keeping them as an enum rather than one boolean per field gives a caller one
/// spelling and one setter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorDialogOption {
    /// Offer an alpha rail below the picker and preserve alpha while picking.
    ShowAlphaChannel,
    /// Hide the OK/Cancel row. Enter and Escape still commit and cancel.
    NoButtons,
    /// Replace the hex readout with an editable hex field.
    ShowHexInput,
    /// Paint the built-in preset swatches in the preview row.
    ShowPresetPalette,
    /// Paint a hue rail beside the saturation/value plane.
    ShowHueRail,
    /// Offer a screen-sampling button. The dialog itself never captures the screen; a host with
    /// that capability starts a pick through [`ColorDialog::pick_from_screen`] and reports the
    /// sampled colour through [`ColorDialog::sample_screen_color`].
    ShowScreenPicker,
}

/// The number of strips the two soft ramps are quantised into.
///
/// The renderer exposes a solid-fill primitive but not a per-context gradient fill, so a
/// multi-colour surface is composed from strips. Thirty-two is finer than the eye resolves
/// on a picker of this size and still cheap enough to repaint with the dialog.
const RAMP_STEPS: u32 = 32;

/// One of `steps` contiguous strips that tile `rect` along one axis.
///
/// The strip **geometry** and the **colour position** are different quantities. The colour has to
/// reach 1.0 on the last strip, so it is indexed by `step / (steps - 1)`; the strips themselves
/// have to cover every pixel, so they are placed by `step / steps`. Using the colour base for the
/// geometry leaves a one-pixel seam between every pair of strips, which the panel behind shows
/// through — the defect that made the picker read as dark vertical stripes.
fn ramp_strip(rect: Rect, step: u32, steps: u32, vertical: bool) -> Rect {
    let steps = steps.max(1);
    let (extent, origin) = if vertical { (rect.height, rect.y) } else { (rect.width, rect.x) };
    let start = origin + (extent as f32 * step as f32 / steps as f32) as i32;
    let end = origin + (extent as f32 * (step + 1) as f32 / steps as f32) as i32;
    let length = (end - start).max(1) as u32;
    if vertical {
        Rect::new(rect.x, start, rect.width, length)
    } else {
        Rect::new(start, rect.y, length, rect.height)
    }
}

/// Paints one saturation/value plane at `hue`.
fn paint_sv_plane(context: &mut RenderContext, rect: Rect, hue: Color) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    let steps = RAMP_STEPS.min(rect.width).max(1);
    for step in 0..steps {
        let t = step as f32 / (steps - 1).max(1) as f32;
        let strip = ramp_strip(rect, step, steps, false);
        context.fill_rect(strip, Color::WHITE.blend(&hue, t));
    }
    let steps = RAMP_STEPS.min(rect.height).max(1);
    for step in 0..steps {
        let t = step as f32 / (steps - 1).max(1) as f32;
        let strip = ramp_strip(rect, step, steps, true);
        context.fill_rect(strip, Color::BLACK.with_alpha((t * 255.0).round() as u8));
    }
}

/// Paints a transparent-to-opaque ramp of `color` for the alpha rail.
fn paint_alpha_rail(context: &mut RenderContext, rect: Rect, color: Color) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    context.fill_rect(rect, Color::WHITE);
    let steps = RAMP_STEPS.min(rect.width).max(1);
    for step in 0..steps {
        let t = step as f32 / (steps - 1).max(1) as f32;
        let strip = ramp_strip(rect, step, steps, false);
        context.fill_rect(strip, color.with_alpha((t * 255.0).round() as u8));
    }
}

/// The saturation and value of a color, each in `0.0..=1.0`.
fn sv_of(color: Color) -> (f32, f32) {
    let r = color.r as f32 / 255.0;
    let g = color.g as f32 / 255.0;
    let b = color.b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let saturation = if max <= f32::EPSILON { 0.0 } else { (max - min) / max };
    (saturation, max)
}

/// The built-in palette applied by [`ColorDialog::apply_preset`].
const PRESET_COLORS: [Color; 8] = [
    Color::rgb(0, 0, 0),
    Color::rgb(255, 255, 255),
    Color::rgb(220, 53, 69),
    Color::rgb(255, 140, 0),
    Color::rgb(255, 193, 7),
    Color::rgb(40, 167, 69),
    Color::rgb(0, 123, 255),
    Color::rgb(111, 66, 193),
];

/// The hue of a color in degrees, `0.0..360.0`.
fn hue_of(color: Color) -> f32 {
    let r = color.r as f32 / 255.0;
    let g = color.g as f32 / 255.0;
    let b = color.b as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if delta <= f32::EPSILON {
        return 0.0;
    }
    let hue = if max == r {
        60.0 * (((g - b) / delta) % 6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    if hue < 0.0 {
        hue + 360.0
    } else {
        hue
    }
}

/// A color from a hue, saturation and value, each in `0.0..=1.0`.
fn color_from_hsv(hue: f32, saturation: f32, value: f32, alpha: u8) -> Color {
    let h = hue.rem_euclid(360.0) / 60.0;
    let s = saturation.clamp(0.0, 1.0);
    let v = value.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color::rgba(
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
        alpha,
    )
}
/// The inputs [`ColorDialog::preset_rects`] is a pure function of (W5-17).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PresetRectsKey {
    /// The painted frame the swatch x positions are derived from.
    frame: Rect,
    /// The preview band's top edge, or `None` when the dialog is too short to hold one.
    preview_y: Option<i32>,
    /// The number of palette entries offered before the width clamp, or `0` when the swatch
    /// row is switched off.
    palette: u32,
}

/// Color dialog for picking RGBA colors.
///
/// The picker is a saturation/value plane at the current hue: the x axis is saturation and
/// the y axis is value (brightness), with the hue taken from the selected color. That is the
/// surface the dialog paints, so a click's position and the color it produces are the same
/// fact rather than two mappings that happen to disagree.
pub struct ColorDialog {
    base: BaseWidget,
    /// The OK/Cancel labels, keyed by the catalogue generation.
    action_label_cache: crate::compat::RefCell<Option<(u64, crate::compat::Rc<Vec<String>>)>>,
    /// The preset swatch rects and the inputs that produced them (W5-17).
    ///
    /// `draw` and [`ColorDialog::hex_field_rect`] both ask for the swatch row in the same frame,
    /// and both calls used to rebuild the vector. The key covers every input
    /// [`ColorDialog::compute_preset_rects`] reads, so a resize or a palette change rebuilds it
    /// and a steady frame reuses the rectangles the paint and the hit test agree on.
    preset_rect_cache:
        crate::compat::RefCell<Option<(PresetRectsKey, crate::compat::Rc<Vec<Rect>>)>>,
    current_color: Color,
    /// The colour the dialog opened with, restored by [`ColorDialog::reject`].
    initial_color: Color,
    options_alpha: bool,
    /// Whether the action row is hidden.
    no_buttons: bool,
    /// Whether the hex readout is editable.
    show_hex_input: bool,
    /// Whether the preset swatches are painted.
    show_presets: bool,
    /// Whether the hue rail is painted.
    show_hue_rail: bool,
    /// Whether the screen-sampling button is painted and its press starts a pick.
    show_screen_picker: bool,
    /// Whether a host-side screen sampling session is waiting for a colour.
    picking_from_screen: bool,
    /// The hue the picker plane is drawn at, in degrees.
    hue: f32,
    /// The caller's custom colors.
    ///
    /// Stored and published (`custom_colors`/`custom_color_count`) for the host, and painted in
    /// the preset row ahead of the built-ins, most recent first. Before W7-25 the eight slots were
    /// all taken by [`PRESET_COLORS`], so a custom colour could never be seen or picked even
    /// though the API accepted it.
    custom_colors: Vec<Color>,
    /// The typed hex text while the hex field is focused.
    hex_input: String,
    /// The uncommitted IME composition drawn inline after the hex input.
    preedit: String,
    /// Whether the hex field has focus.
    hex_focused: bool,
    modal: bool,
    /// Emitted with the new colour on every live colour change: picker clicks, keyboard
    /// nudges, hex typing, presets and [`ColorDialog::set_current_color`]. This is the
    /// uncommitted stream, separate from the confirmed [`ColorDialog::color_selected`].
    pub current_color_changed: Signal1<Color>,
    /// Emitted by [`ColorDialog::accept`] with the confirmed colour, before `accepted`.
    ///
    /// It used to fire on every live change, which meant a slot could not tell a preview
    /// from the user's answer. Live changes use
    /// [`ColorDialog::current_color_changed`]; this one fires once, on confirmation.
    pub color_selected: Signal1<Color>,
    /// Emitted by [`ColorDialog::accept`], when the user confirms with Enter.
    pub accepted: GenericSignal,
    /// Emitted by [`ColorDialog::reject`], when the user cancels with Escape. The colour has
    /// already been rolled back to [`ColorDialog::initial_color`] when this fires.
    pub rejected: GenericSignal,
    /// Emitted when Tab moves the focus ring; the payload is this dialog's own object id (the
    /// dialog is one `ObjectId`; its self-drawn buttons are not separate objects).
    pub focus_changed: Signal1<ObjectId>,
    /// Emitted by [`ColorDialog::pick_from_screen`] when a sampling session starts.
    ///
    /// The host answers by installing its sampler and, when it has a colour, calling
    /// [`ColorDialog::sample_screen_color`]; the dialog never queries the OS for pixels itself.
    pub screen_pick_started: GenericSignal,
    /// Emitted by [`ColorDialog::cancel_screen_pick`] (and by Escape while a pick is active).
    pub screen_pick_canceled: GenericSignal,
    /// Emitted with the sampled colour after the host reports it.
    pub screen_color_sampled: Signal1<Color>,
    /// The action button the keyboard focus ring is on.
    focus: Option<usize>,
    /// Reused buffer for the labels this dialog translates while drawing.
    ///
    /// The draw pass used to allocate two `String`s per frame (`tr!` returns an owned
    /// string, and the preview line was a `format!`). Appending into one buffer here
    /// keeps a steady-state frame allocation-free.
    draw_text_buf: String,
    /// Reused buffer for the unfocused hex field's readout (W5-17).
    ///
    /// The field used to paint `current_color.to_hex_rgba()`, which allocated a `String` every
    /// frame the dialog was shown. The same canonical bytes are appended here instead, and
    /// `clear()` keeps the capacity between frames.
    hex_readout: String,
}
impl ColorDialog {
    /// Distance from the dialog's top edge to the picker's top edge: the title bar's
    /// 28 px plus the 10 px margin the picker shares with the panel's left inset.
    /// Shared by [`ColorDialog::picker_rect`] and `draw` so hit-testing and painting
    /// cannot disagree about where the picker is.
    const PICKER_TOP_OFFSET: i32 = 38;

    /// Height of the preview swatch band, when the dialog is tall enough to show one.
    const PREVIEW_HEIGHT: i32 = 30;

    /// Height of the button row.
    const BUTTON_HEIGHT: i32 = 28;

    /// Gap between the picker's bottom edge and the rows below it.
    const PICKER_GAP: i32 = 10;

    /// Bottom margin below the button row.
    const BOTTOM_MARGIN: i32 = 12;

    /// Height of the alpha rail, in logical pixels.
    const ALPHA_RAIL_HEIGHT: u32 = 10;
    /// The gap between the picker and the alpha rail.
    const ALPHA_RAIL_GAP: u32 = 4;
    /// The width of the hue rail.
    const HUE_RAIL_WIDTH: u32 = 14;
    /// The gap between the picker plane and the hue rail.
    const HUE_RAIL_GAP: u32 = 6;

    /// The frame the dialog actually paints: at most its intrinsic size, centred in the
    /// area it was given.
    ///
    /// # Why the frame is not the caller's rectangle
    ///
    /// `rect` is the area the dialog is **offered**. Painting it verbatim drew the 240x120
    /// census cell as a 240x120 panel whose picker, preview and buttons were then stacked
    /// against its top and bottom edges with literals written for the 400x300 default size.
    /// [`ControlMetrics::painted_box`] caps each axis at the dialog's own intrinsic size and
    /// centres what is left, and it clamps up to one pixel so a squeezed dialog stays
    /// visible. Every band below — the title strip, the picker, the preview row and the
    /// button row — is derived from this one rect, so they cannot be placed from different
    /// boxes.
    fn frame_rect(&self) -> Rect {
        ControlMetrics::painted_box(
            self.base.geometry(),
            Size::new(dimensions::DIALOG_MIN_WIDTH, dimensions::DIALOG_MIN_HEIGHT),
        )
    }

    /// The y of the button row's top edge — the line the picker's height stops at.
    ///
    /// Derived by stacking the rows below the picker upward from the dialog's bottom
    /// edge, so the reserve is a *sum of the heights actually drawn* rather than a single
    /// literal standing in for them. That is what keeps it in the same units as the
    /// picker's own top offset: the old `rect.height.saturating_sub(120)` measured a bottom
    /// reserve from a top offset, and at the 120 px box the renderer uses, the literal 120
    /// was both the dialog's designed height *and* its current one, so the subtraction was
    /// exactly 0 and the picker collapsed. Tying both edges to the elements that fix them
    /// removes the coincidence of one size.
    fn button_row_top(&self) -> i32 {
        let rect = self.frame_rect();
        rect.y + rect.height as i32 - Self::BOTTOM_MARGIN - Self::BUTTON_HEIGHT
    }

    /// The y of the preview band's top edge, or `None` when the dialog is too short to
    /// hold one between the title bar and the button row.
    ///
    /// Returning an `Option` rather than a clamped coordinate is what lets the picker
    /// take the whole space on a short dialog: a band that does not fit is dropped
    /// instead of being squeezed into a negative height or overlapping the picker.
    fn preview_row_top(&self) -> Option<i32> {
        let rect = self.frame_rect();
        let band_top = self.button_row_top() - Self::PICKER_GAP - Self::PREVIEW_HEIGHT;
        // The band must clear the title bar's bottom and the picker's own minimum.
        if band_top >= rect.y + Self::PICKER_TOP_OFFSET + Self::PICKER_GAP {
            Some(band_top)
        } else {
            None
        }
    }

    /// Creates a dialog with the color `rgb(255, 255, 255)`, alpha options off,
    /// and modality on.
    ///
    /// `geometry` is in parent-relative logical pixels; the size hint is
    /// 400x300, which the picker and button layout assume.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::ColorDialog, geometry, "ColorDialog"),
            action_label_cache: crate::compat::RefCell::new(None),
            preset_rect_cache: crate::compat::RefCell::new(None),
            current_color: Color::rgb(255, 255, 255),
            initial_color: Color::rgb(255, 255, 255),
            options_alpha: false,
            no_buttons: false,
            show_hex_input: false,
            show_presets: false,
            show_hue_rail: false,
            show_screen_picker: false,
            picking_from_screen: false,
            hue: 0.0,
            custom_colors: Vec::new(),
            hex_input: String::new(),
            preedit: String::new(),
            hex_focused: false,
            modal: true,
            current_color_changed: Signal1::new(),
            color_selected: Signal1::new(),
            accepted: GenericSignal::new(),
            rejected: GenericSignal::new(),
            focus_changed: Signal1::new(),
            screen_pick_started: GenericSignal::new(),
            screen_pick_canceled: GenericSignal::new(),
            screen_color_sampled: Signal1::new(),
            focus: None,
            draw_text_buf: String::new(),
            hex_readout: String::new(),
        }
    }
    /// Returns whether the dialog is modal. Defaults to `true`.
    ///
    /// This records the intent; the enforcement is [`crate::widget::runtime::enter_modal`]
    /// / [`crate::widget::runtime::exit_modal`], which push/pop the active modal so
    /// input outside the dialog's subtree is blocked. A caller that shows a modal
    /// dialog through a handle (e.g. `MessageBoxHandle::show_modal`) gets both the
    /// show and the stack push together.
    pub fn is_modal(&self) -> bool {
        self.modal
    }
    /// Sets the modality intent. See [`ColorDialog::is_modal`].
    pub fn set_modal(&mut self, modal: bool) {
        if self.modal == modal {
            return;
        }
        self.modal = modal;
        // `draw` paints the page-dimming layer from this, so a write that did not repaint left the
        // modal/non-modal distinction invisible until something else forced a frame.
        self.base.request_redraw();
    }
    /// Returns the currently selected color.
    pub fn current_color(&self) -> Color {
        self.current_color
    }
    /// Returns whether alpha editing is offered. Defaults to `false`.
    ///
    /// When off, picking a color forces alpha to `255`; when on, the existing
    /// alpha is preserved across picks.
    pub fn options_alpha(&self) -> bool {
        self.options_alpha
    }
    /// Sets the current color and emits `current_color_changed`.
    ///
    /// A write of the value the dialog already holds is a no-op: it neither signals nor
    /// redraws. Signalling on a repeated value made a slot that called back into this setter
    /// recurse without ever making progress; the signal is named `_changed`, so reporting a
    /// write that changed nothing would be false.
    pub fn set_current_color(&mut self, color: Color) {
        if self.current_color == color {
            return;
        }
        // A chromatic write moves the plane's hue, so the next pick starts from the hue the
        // caller just selected. A grey write carries no hue and leaves it alone.
        let (saturation, _) = sv_of(color);
        if saturation > 0.0 {
            self.hue = hue_of(color);
        }
        self.current_color = color;
        self.current_color_changed.emit(color);
        self.base.request_redraw();
    }

    /// The colour [`ColorDialog::reject`] restores.
    pub fn initial_color(&self) -> Color {
        self.initial_color
    }

    /// Sets the rollback colour and selects it.
    ///
    /// This is the "Remember" half of the confirm/cancel pair: `reject` restores exactly this
    /// value, so a caller that opened the dialog on a known colour gets it back on cancel
    /// instead of having to snapshot and restore it itself.
    pub fn set_initial_color(&mut self, color: Color) {
        self.initial_color = color;
        self.set_current_color(color);
    }
    /// Enables or disables alpha handling for picker clicks. See
    /// [`ColorDialog::options_alpha`]. Repaints because the alpha rail appears or disappears.
    pub fn set_options_alpha(&mut self, enabled: bool) {
        if self.options_alpha == enabled {
            return;
        }
        self.options_alpha = enabled;
        self.base.request_redraw();
    }

    /// Whether `option` is enabled.
    pub fn test_option(&self, option: ColorDialogOption) -> bool {
        match option {
            ColorDialogOption::ShowAlphaChannel => self.options_alpha,
            ColorDialogOption::NoButtons => self.no_buttons,
            ColorDialogOption::ShowHexInput => self.show_hex_input,
            ColorDialogOption::ShowPresetPalette => self.show_presets,
            ColorDialogOption::ShowHueRail => self.show_hue_rail,
            ColorDialogOption::ShowScreenPicker => self.show_screen_picker,
        }
    }

    /// Enables or disables `option` and repaints when it changes.
    pub fn set_option(&mut self, option: ColorDialogOption, enabled: bool) {
        match option {
            ColorDialogOption::ShowAlphaChannel => self.set_options_alpha(enabled),
            ColorDialogOption::NoButtons => {
                if self.no_buttons == enabled {
                    return;
                }
                self.no_buttons = enabled;
            }
            ColorDialogOption::ShowHexInput => {
                if self.show_hex_input == enabled {
                    return;
                }
                self.show_hex_input = enabled;
                if !enabled {
                    self.hex_focused = false;
                }
            }
            ColorDialogOption::ShowPresetPalette => {
                if self.show_presets == enabled {
                    return;
                }
                self.show_presets = enabled;
            }
            ColorDialogOption::ShowHueRail => {
                if self.show_hue_rail == enabled {
                    return;
                }
                self.show_hue_rail = enabled;
            }
            ColorDialogOption::ShowScreenPicker => {
                if self.show_screen_picker == enabled {
                    return;
                }
                self.show_screen_picker = enabled;
                if !enabled && self.picking_from_screen {
                    // Turning the feature off ends a session that its button no longer offers,
                    // and says so rather than leaving the host's sampler installed.
                    self.picking_from_screen = false;
                    self.screen_pick_canceled.emit();
                }
            }
        }
        self.base.request_redraw();
    }

    /// Whether the screen-sampling button is offered.
    pub fn show_screen_picker(&self) -> bool {
        self.show_screen_picker
    }

    /// Enables or disables the screen-sampling button.
    pub fn set_show_screen_picker(&mut self, enabled: bool) {
        self.set_option(ColorDialogOption::ShowScreenPicker, enabled);
    }

    /// Whether a screen sampling session is waiting for the host's colour.
    pub fn is_picking_from_screen(&self) -> bool {
        self.picking_from_screen
    }

    /// Starts a screen sampling session, returning whether one started.
    ///
    /// This is the whole of the dialog's side of screen picking: it announces the intent and
    /// waits. Sampling needs a display surface the dialog does not own, so the pixel is reported
    /// back through [`Self::sample_screen_color`] by the host that has it — there is no platform
    /// branch here and nothing is read from the screen. Returns `false` when the option is off
    /// (the button is not offered, so an invisible entry point must not start a session) or when
    /// a session is already active.
    pub fn pick_from_screen(&mut self) -> bool {
        if !self.show_screen_picker || self.picking_from_screen {
            return false;
        }
        self.picking_from_screen = true;
        self.screen_pick_started.emit();
        self.base.request_redraw();
        true
    }

    /// Ends an active sampling session without changing the colour, returning whether one was
    /// active.
    pub fn cancel_screen_pick(&mut self) -> bool {
        if !self.picking_from_screen {
            return false;
        }
        self.picking_from_screen = false;
        self.screen_pick_canceled.emit();
        self.base.request_redraw();
        true
    }

    /// Accepts a colour sampled by the host, returning whether a session was waiting for it.
    ///
    /// The colour takes the same path as a preset or a picker click: it becomes the current
    /// colour, emits `current_color_changed`, and then `screen_color_sampled`. A sample arriving
    /// with no session active is refused — accepting it would silently overwrite the reader's
    /// colour with a value they never asked to sample.
    pub fn sample_screen_color(&mut self, color: Color) -> bool {
        if !self.picking_from_screen {
            return false;
        }
        self.picking_from_screen = false;
        let alpha = if self.options_alpha { color.a } else { 255 };
        let applied = Color::rgba(color.r, color.g, color.b, alpha);
        self.set_current_color(applied);
        // The signal carries the colour the dialog adopted, not the raw sample: with alpha disabled
        // those differ, and a subscriber that repainted from the raw value would show an alpha the
        // dialog does not offer.
        self.screen_color_sampled.emit(applied);
        self.base.request_redraw();
        true
    }

    /// The painted box of the screen-sampling button, when the option is on.
    ///
    /// Draw and the press path both read it, so the visible button and the click target are the
    /// same rectangle.
    pub fn screen_picker_rect(&self) -> Option<Rect> {
        if !self.show_screen_picker {
            return None;
        }
        let rect = self.frame_rect();
        if rect.width < 80 {
            return None;
        }
        Some(Rect::new(rect.x + rect.width as i32 - 46, rect.y + 5, 40, 20))
    }

    /// The built-in palette, in display order.
    pub fn presets(&self) -> &[Color] {
        &PRESET_COLORS
    }

    /// Applies the preset at `index`, reporting whether the index addressed one.
    pub fn apply_preset(&mut self, index: usize) -> bool {
        let Some(color) = PRESET_COLORS.get(index).copied() else {
            return false;
        };
        let alpha = if self.options_alpha { self.current_color.a } else { 255 };
        self.set_current_color(Color::rgba(color.r, color.g, color.b, alpha));
        true
    }

    /// Parses `hex` and selects it, reporting whether the text was a valid color.
    pub fn set_hex(&mut self, hex: &str) -> bool {
        let Some(color) = Color::parse_hex(hex) else {
            return false;
        };
        let alpha = if self.options_alpha { color.a } else { 255 };
        self.set_current_color(Color::rgba(color.r, color.g, color.b, alpha));
        true
    }

    /// The caller's custom colors, in the order they were added.
    pub fn custom_colors(&self) -> &[Color] {
        &self.custom_colors
    }

    /// Replaces the custom palette and repaints.
    ///
    /// The list is recorded for the host; it is not painted (see the field's documentation).
    pub fn set_custom_colors(&mut self, colors: Vec<Color>) {
        if self.custom_colors == colors {
            return;
        }
        self.custom_colors = colors;
        self.base.request_redraw();
    }

    /// Adds a custom color and repaints.
    ///
    /// The list is recorded for the host; it is not painted (see the field's documentation).
    pub fn add_custom_color(&mut self, color: Color) {
        if self.custom_colors.contains(&color) {
            return;
        }
        self.custom_colors.push(color);
        self.base.request_redraw();
    }
    /// Emits `color_selected` with the confirmed colour, then `accepted`, and hides the dialog.
    ///
    /// The confirmed colour is carried by the signal rather than only left on the control, so
    /// a slot does not have to read the dialog back after the fact — and a live preview can no
    /// longer be mistaken for the answer.
    pub fn accept(&mut self) {
        self.color_selected.emit(self.current_color);
        self.accepted.emit();
        self.hide();
    }
    /// Restores [`ColorDialog::initial_color`], emits `rejected`, and hides the dialog.
    ///
    /// The rollback is part of rejecting: a caller that previewed colours and cancelled must
    /// not be left holding the last preview. A rollback that actually changes the value emits
    /// `current_color_changed`, so live listeners see the same transition the pixels do.
    pub fn reject(&mut self) {
        if self.current_color != self.initial_color {
            self.set_current_color(self.initial_color);
        }
        self.rejected.emit();
        self.hide();
    }
    /// Returns the selected color. Identical to
    /// [`ColorDialog::current_color`]; kept for callers using the
    /// `get_color`/`set_current_color` pairing.
    pub fn get_color(&self) -> Color {
        self.current_color
    }

    /// The band the colour picker may occupy, between the title bar's bottom edge
    /// and the button row's top edge.
    ///
    /// The height is *stacked downward from what is already drawn* rather than
    /// subtracted from the dialog's own height. The old
    /// `rect.height.saturating_sub(120)` mixed two different units: it treated the
    /// reserved lower stack as a distance below the picker's top, but the picker
    /// does not start at the dialog's top — the title bar's 38 px sit above it. At
    /// the dialog's designed 300 px the subtraction happened to leave room; at the
    /// 120 px box the renderer actually uses the same literal 120 was both the
    /// designed height and the current one, so the difference was exactly 0 and the
    /// picker collapsed to a zero-height rectangle (`color_dialog.svg` carried two
    /// `<rect ... height="0">`). Deriving the extent from the two edges the rest
    /// of the dialog fixes is what makes the picker's height a consequence of the
    /// layout instead of a coincidence of one size.
    fn picker_rect(&self) -> Rect {
        let rect = self.frame_rect();
        let picker_top = rect.y + Self::PICKER_TOP_OFFSET;
        // The picker stops at the top of whichever row is drawn below it: the preview
        // band when the dialog can hold one, otherwise the button row itself.
        let below_top = self.preview_row_top().unwrap_or_else(|| self.button_row_top());
        let rail = if self.options_alpha {
            (Self::ALPHA_RAIL_HEIGHT + Self::ALPHA_RAIL_GAP) as i32
        } else {
            0
        };
        let height = (below_top - picker_top - Self::PICKER_GAP - rail).max(0) as u32;
        let mut width = rect.width.saturating_sub(20);
        if self.show_hue_rail {
            width = width.saturating_sub(Self::HUE_RAIL_WIDTH + Self::HUE_RAIL_GAP);
        }
        Rect::new(rect.x + 10, picker_top, width, height)
    }

    /// The hue rail beside the picker, present only when the option is on.
    fn hue_rect(&self) -> Option<Rect> {
        if !self.show_hue_rail {
            return None;
        }
        let picker = self.picker_rect();
        (picker.width > 0 && picker.height > 0).then(|| {
            Rect::new(
                picker.x + picker.width as i32 + Self::HUE_RAIL_GAP as i32,
                picker.y,
                Self::HUE_RAIL_WIDTH,
                picker.height,
            )
        })
    }

    /// Maps a point on the hue rail to a hue in degrees.
    fn hue_from_point(&self, pos: Point) -> Option<f32> {
        let rail = self.hue_rect()?;
        if !Self::point_in_rect(pos, rail) {
            return None;
        }
        let fraction = ((pos.y - rail.y) as f32 / rail.height.max(1) as f32).clamp(0.0, 1.0);
        Some(fraction * 360.0)
    }

    /// The alpha rail below the picker, present only when alpha editing is on.
    fn alpha_rect(&self) -> Option<Rect> {
        if !self.options_alpha {
            return None;
        }
        let picker = self.picker_rect();
        Some(Rect::new(
            picker.x,
            picker.y + picker.height as i32 + Self::ALPHA_RAIL_GAP as i32,
            picker.width,
            Self::ALPHA_RAIL_HEIGHT,
        ))
    }

    /// The editable hex field's rect, when the option is on and a preview row exists.
    fn hex_field_rect(&self) -> Option<Rect> {
        if !self.show_hex_input {
            return None;
        }
        let preview_y = self.preview_row_top()?;
        let rect = self.frame_rect();
        let presets = self.preset_rects().len() as u32;
        let presets_width = if presets == 0 { 0 } else { presets * 18 + 4 };
        let x = rect.x + 80 + presets_width as i32;
        let width = (rect.x + rect.width as i32 - 10 - x).max(0) as u32;
        (width > 0).then(|| Rect::new(x, preview_y + 2, width, Self::PREVIEW_HEIGHT as u32 - 4))
    }

    /// The preset swatch rects in the preview row, in palette order.
    ///
    /// Served from a keyed cache: `draw` and [`ColorDialog::hex_field_rect`] both read the row
    /// in one frame, and the rebuild used to happen twice (W5-17).
    fn preset_rects(&self) -> Rc<Vec<Rect>> {
        let key = PresetRectsKey {
            frame: self.frame_rect(),
            preview_y: self.preview_row_top(),
            palette: if self.show_presets {
                (PRESET_COLORS.len() + self.custom_colors.len()).min(8) as u32
            } else {
                0
            },
        };
        if let Some((cached_key, rects)) = self.preset_rect_cache.borrow().as_ref() {
            if *cached_key == key {
                return Rc::clone(rects);
            }
        }
        let rects = Rc::new(self.compute_preset_rects(&key));
        *self.preset_rect_cache.borrow_mut() = Some((key, Rc::clone(&rects)));
        rects
    }

    /// Rebuilds the preset swatch rects; [`Self::preset_rects`] is the cached entry point.
    fn compute_preset_rects(&self, key: &PresetRectsKey) -> Vec<Rect> {
        let Some(preview_y) = key.preview_y else {
            return Vec::new();
        };
        let rect = key.frame;
        let available = (rect.width.saturating_sub(96)) / 18;
        let count = key.palette.min(available);
        (0..count)
            .map(|index| Rect::new(rect.x + 80 + index as i32 * 18, preview_y + 6, 14, 14))
            .collect()
    }

    /// The preset color at a swatch index, including custom colors after the built-ins.
    fn palette_color(&self, index: usize) -> Option<Color> {
        self.palette_entries().get(index).copied()
    }

    /// The palette the preset row paints, in slot order.
    ///
    /// Custom colours come first, most recent first, so a host's own colours are visible even
    /// though the row has eight slots in total; the built-ins fill whatever is left. This is the
    /// one list both the rect count and the colour lookup read, so the two cannot disagree about
    /// how many swatches exist (W7-25).
    fn palette_entries(&self) -> Vec<Color> {
        let mut entries = Vec::with_capacity(PRESET_COLORS.len() + self.custom_colors.len());
        entries.extend(self.custom_colors.iter().rev().copied());
        entries.extend(PRESET_COLORS.iter().copied());
        entries
    }

    /// The action labels this dialog paints, in row order.
    ///
    /// `draw` and [`ColorDialog::button_at`] both call this, so a press can never resolve
    /// against a different label set than the one that was measured and painted.
    fn action_labels(&self) -> Rc<Vec<String>> {
        let generation = crate::i18n::language_generation();
        if let Some((cached_generation, labels)) = self.action_label_cache.borrow().as_ref() {
            if *cached_generation == generation {
                return Rc::clone(labels);
            }
        }
        // One buffer per label, moved into the row: the label is appended by the catalogue
        // instead of being materialised twice by `localized_label` (LYT-X04).
        let mut labels = Vec::with_capacity(2);
        let mut label = crate::compat::String::new();
        super::localized_label_into("common.button.ok", "OK", &mut label);
        labels.push(label);
        let mut label = crate::compat::String::new();
        super::localized_label_into("common.button.cancel", "Cancel", &mut label);
        labels.push(label);
        let labels = Rc::new(labels);
        *self.action_label_cache.borrow_mut() = Some((generation, Rc::clone(&labels)));
        labels
    }

    /// The action button rects, rebuilt from the same bands `draw` uses.
    ///
    /// The press path has no render context of its own, so it borrows the module's measurement-only
    /// one — the pattern `MessageBox::action_button_at` established. The rects themselves are never
    /// cached: a cache is a second copy of the geometry that a resize can leave stale, which is
    /// exactly how a hit region drifts away from the ink it is meant to describe.
    fn action_buttons(&self) -> Rc<Vec<Rect>> {
        let rect = self.frame_rect();
        let band = super::message_box::inset_action_band(
            Rect::new(rect.x, self.button_row_top(), rect.width, Self::BUTTON_HEIGHT as u32),
            rect.y,
        );
        let labels = self.action_labels();
        super::with_measurement_context(|context| {
            super::message_box::action_row_geometry(
                context,
                effective_font(self.base.style()),
                &labels,
                band,
                true,
            )
            .buttons
        })
    }

    /// The index of the action button under `pos`, or `None`.
    fn button_at(&self, pos: Point) -> Option<usize> {
        self.action_buttons().iter().position(|button| button.contains_point(pos))
    }

    /// Moves the focus ring across the action buttons and announces the move.
    fn move_focus(&mut self) {
        let count = self.action_labels().len();
        let next = super::move_focus(self.focus, count, true);
        if next != self.focus {
            self.focus = next;
            self.focus_changed.emit(self.id());
            self.base.request_redraw();
        }
    }

    fn point_in_rect(pos: Point, rect: Rect) -> bool {
        pos.x >= rect.x
            && pos.x < rect.x + rect.width as i32
            && pos.y >= rect.y
            && pos.y < rect.y + rect.height as i32
    }

    fn pick_color_from_point(&self, pos: Point) -> Option<Color> {
        let picker = self.picker_rect();
        if !Self::point_in_rect(pos, picker) {
            return None;
        }
        let w = picker.width.max(1) as f32;
        let h = picker.height.max(1) as f32;
        let saturation = ((pos.x - picker.x) as f32 / w).clamp(0.0, 1.0);
        let value = (1.0 - (pos.y - picker.y) as f32 / h).clamp(0.0, 1.0);
        let a = if self.options_alpha { self.current_color.a } else { 255 };
        Some(color_from_hsv(self.hue, saturation, value, a))
    }

    /// Maps a point on the alpha rail to an alpha value.
    fn alpha_from_point(&self, pos: Point) -> Option<u8> {
        let rail = self.alpha_rect()?;
        if !Self::point_in_rect(pos, rail) {
            return None;
        }
        let fraction = ((pos.x - rail.x) as f32 / rail.width.max(1) as f32).clamp(0.0, 1.0);
        Some((fraction * 255.0).round() as u8)
    }

    fn nudge_rgb(&mut self, dr: i16, dg: i16, db: i16) {
        let next = Color::rgba(
            (self.current_color.r as i16 + dr).clamp(0, 255) as u8,
            (self.current_color.g as i16 + dg).clamp(0, 255) as u8,
            (self.current_color.b as i16 + db).clamp(0, 255) as u8,
            self.current_color.a,
        );
        self.set_current_color(next);
    }
}
impl Widget for ColorDialog {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> Size {
        crate::core::Size::new(400, 300)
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
            "color_selected" => {
                Some(EventSignalRef::mapped("color_selected", &self.color_selected, |v| {
                    // A declared `Color` payload travels as its `#RRGGBBAA` spelling, the same
                    // carrier the property surface uses for a colour.
                    CapabilityValue::String(v.to_hex_rgba())
                }))
            }
            "current_color_changed" => Some(EventSignalRef::mapped(
                "current_color_changed",
                &self.current_color_changed,
                |v| CapabilityValue::String(v.to_hex_rgba()),
            )),
            "focus_changed" => {
                Some(EventSignalRef::mapped("focus_changed", &self.focus_changed, |v| {
                    CapabilityValue::UInt(*v)
                }))
            }
            "accepted" => Some(EventSignalRef::unit("accepted", &self.accepted)),
            "rejected" => Some(EventSignalRef::unit("rejected", &self.rejected)),
            "screen_pick_started" => {
                Some(EventSignalRef::unit("screen_pick_started", &self.screen_pick_started))
            }
            "screen_pick_canceled" => {
                Some(EventSignalRef::unit("screen_pick_canceled", &self.screen_pick_canceled))
            }
            "screen_color_sampled" => Some(EventSignalRef::mapped(
                "screen_color_sampled",
                &self.screen_color_sampled,
                |v| CapabilityValue::String(v.to_hex_rgba()),
            )),
            _ => None,
        }
    }
}

/// `ColorDialog`'s property contract.
///
/// # Why the dialog needed its own
///
/// Until BLUE16 phase E-6 the picker *was* the dialog's implementation, so one
/// contract served both: `color_picker_capability` carried `WidgetKind::ColorDialog`
/// and the dialog itself declared no contract at all. Splitting the kinds made that
/// gap visible — a test caught `color_dialog` as "constructible but exposing no
/// contract" — so the dialog now publishes the properties that describe *it*: the
/// colour it is editing, plus the two flags that are the dialog's own business
/// (modality and the alpha option). The picker keeps the rest.
impl WidgetProperties for ColorDialog {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "current_color" => Ok(CapabilityValue::String(self.current_color.to_hex_rgba())),
            "modal" => Ok(CapabilityValue::Bool(self.modal)),
            "options_alpha" => Ok(CapabilityValue::Bool(self.options_alpha)),
            "hex_rgba" => Ok(CapabilityValue::String(self.current_color.to_hex_rgba())),
            "preset_index" => Ok(
                match self.presets().iter().position(|preset| {
                    Color::rgba(preset.r, preset.g, preset.b, self.current_color.a)
                        == self.current_color
                        || *preset == self.current_color
                }) {
                    Some(index) => CapabilityValue::UInt(index as u64),
                    None => CapabilityValue::Null,
                },
            ),
            "show_hex_input" => Ok(CapabilityValue::Bool(self.show_hex_input)),
            "show_presets" => Ok(CapabilityValue::Bool(self.show_presets)),
            "show_hue_rail" => Ok(CapabilityValue::Bool(self.show_hue_rail)),
            "show_screen_picker" => Ok(CapabilityValue::Bool(self.show_screen_picker)),
            "custom_color_count" => Ok(CapabilityValue::UInt(self.custom_colors.len() as u64)),
            "initial_color" => Ok(CapabilityValue::Color(self.initial_color())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "modal" => {
                self.set_modal(expect_bool(value)?);
                Ok(())
            }
            "options_alpha" => {
                self.set_options_alpha(expect_bool(value)?);
                Ok(())
            }
            "hex_rgba" => {
                if self.set_hex(&expect_string(value)?) {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::TypeMismatch)
                }
            }
            "preset_index" => {
                let index = match value {
                    CapabilityValue::UInt(v) => v as usize,
                    CapabilityValue::Int(v) if v >= 0 => v as usize,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                if self.apply_preset(index) {
                    Ok(())
                } else {
                    Err(CapabilityAccessError::OutOfRange)
                }
            }
            "show_hex_input" => {
                self.set_option(ColorDialogOption::ShowHexInput, expect_bool(value)?);
                Ok(())
            }
            "show_presets" => {
                self.set_option(ColorDialogOption::ShowPresetPalette, expect_bool(value)?);
                Ok(())
            }
            "show_hue_rail" => {
                self.set_option(ColorDialogOption::ShowHueRail, expect_bool(value)?);
                Ok(())
            }
            "show_screen_picker" => {
                self.set_option(ColorDialogOption::ShowScreenPicker, expect_bool(value)?);
                Ok(())
            }
            "custom_color_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            // The edited colour is not writable here: it changes through the picker
            // area and through `set_current_color`, both of which emit
            // `color_selected`. Making it writable through a generic property write
            // would be a second path that skips that signal.
            "current_color" => Err(CapabilityAccessError::ReadOnlyProperty),
            "initial_color" => {
                let color = match value {
                    CapabilityValue::Color(color) => color,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_initial_color(color);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "current_color",
            "modal",
            "options_alpha",
            "hex_rgba",
            "preset_index",
            "show_hex_input",
            "show_presets",
            "show_hue_rail",
            "show_screen_picker",
            "custom_color_count",
            "initial_color",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `color_dialog` publishes.
    ///
    /// `set_hex` takes the hex text and `apply_preset` takes the preset index, so neither can
    /// complete without a payload: they are refused as
    /// [`CapabilityAccessError::OutOfRange`], meaning the name is valid and the argument is
    /// what is missing. The payload-carrying half of the same features is the writable
    /// `hex_rgba` and `preset_index` properties, which is where the value goes.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "set_hex" | "apply_preset" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}
impl EventHandler for ColorDialog {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }

        match event {
            Event::MousePress { pos, button: 1, .. } => {
                // The screen-sampling button sits in the title band and shares it with nothing,
                // but it is checked first so a press on it never reaches the picker plane.
                if self.screen_picker_rect().is_some_and(|rect| Self::point_in_rect(*pos, rect)) {
                    self.pick_from_screen();
                    return;
                }
                // The buttons share the bottom band with nothing else, but the check comes
                // first anyway: a press on a button must never fall through to the picker.
                if !self.no_buttons {
                    if let Some(index) = self.button_at(*pos) {
                        self.focus = Some(index);
                        if index == 0 {
                            self.accept();
                        } else {
                            self.reject();
                        }
                        return;
                    }
                }
                if self.show_presets {
                    if let Some(index) =
                        self.preset_rects().iter().position(|rect| Self::point_in_rect(*pos, *rect))
                    {
                        if let Some(color) = self.palette_color(index) {
                            let alpha = if self.options_alpha { self.current_color.a } else { 255 };
                            self.set_current_color(Color::rgba(color.r, color.g, color.b, alpha));
                        }
                        return;
                    }
                }
                if self.hex_field_rect().is_some_and(|rect| Self::point_in_rect(*pos, rect)) {
                    self.hex_focused = true;
                    // The field starts empty so the first typed character is the first
                    // character of the new value rather than an append to the old one.
                    self.hex_input.clear();
                    self.base.request_redraw();
                    return;
                }
                if let Some(alpha) = self.alpha_from_point(*pos) {
                    let color = self.current_color;
                    self.set_current_color(Color::rgba(color.r, color.g, color.b, alpha));
                    return;
                }
                if let Some(hue) = self.hue_from_point(*pos) {
                    let (saturation, value) = sv_of(self.current_color);
                    let alpha = if self.options_alpha { self.current_color.a } else { 255 };
                    self.hue = hue;
                    self.set_current_color(color_from_hsv(hue, saturation, value, alpha));
                    // A grey selection keeps the same RGB while the plane's hue changes, so the
                    // paint still has to be refreshed even when the colour write was a no-op.
                    self.base.request_redraw();
                    return;
                }
                if let Some(color) = self.pick_color_from_point(*pos) {
                    self.set_current_color(color);
                }
            }
            Event::TextInput { text } | Event::ImeCommit { text } => {
                self.preedit.clear();
                if self.hex_focused {
                    let mut candidate = self.hex_input.clone();
                    candidate.extend(text.chars().filter(|character| !character.is_control()));
                    self.hex_input = candidate.clone();
                    let _ = self.set_hex(&candidate);
                    self.base.request_redraw();
                }
            }
            Event::ImePreedit { text, .. } if self.hex_focused => {
                self.preedit = text.clone();
                self.base.request_redraw();
            }
            Event::KeyPress { key, .. } => {
                if self.picking_from_screen && *key == key_codes::ESCAPE {
                    // Escape ends the sampling session instead of rejecting the dialog: the reader
                    // asked to abandon the pick, not the whole colour choice.
                    self.cancel_screen_pick();
                    return;
                }
                if *key == key_codes::TAB {
                    // Tab leaves a focused hex field before it moves the ring, so one key does
                    // not both commit the field and skip it.
                    self.hex_focused = false;
                    self.move_focus();
                    return;
                }
                if self.hex_focused {
                    if *key == key_codes::BACKSPACE {
                        self.hex_input.pop();
                        let candidate = self.hex_input.clone();
                        let _ = self.set_hex(&candidate);
                        self.base.request_redraw();
                    } else if *key == key_codes::ENTER || *key == key_codes::ESCAPE {
                        self.hex_focused = false;
                        self.base.request_redraw();
                    }
                    return;
                }
                if *key == key_codes::ENTER {
                    if self.focus == Some(1) {
                        self.reject();
                    } else {
                        self.accept();
                    }
                } else if *key == key_codes::ESCAPE {
                    self.reject();
                } else if *key == key_codes::LEFT {
                    self.nudge_rgb(-5, 0, 0);
                } else if *key == key_codes::RIGHT {
                    self.nudge_rgb(5, 0, 0);
                } else if *key == key_codes::UP {
                    self.nudge_rgb(0, 5, 0);
                } else if *key == key_codes::DOWN {
                    self.nudge_rgb(0, -5, 0);
                }
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}
impl Draw for ColorDialog {
    fn draw(&mut self, context: &mut RenderContext) {
        // A modal dialog dims the page behind it: that dimming is the whole visual difference
        // between "this dialog is up and the page is inert" and "a panel was drawn on the page".
        // The `modal` flag was recorded and enforced by the modal stack, and nothing painted it.
        if self.modal {
            super::draw_modal_scrim(context, self.id(), self.geometry(), self.base.parent());
        }
        // The **frame**, not the control's rectangle: see `frame_rect`.
        let rect = self.frame_rect();
        // Chrome colours resolve explicit style first, then the theme's resolved style for
        // this control, and only then a literal. Every colour below used to be a literal,
        // so a light/dark switch left the panel, its title bar and its buttons unchanged —
        // the rendering census reported the control as theme-blind.
        //
        // The theme reads are the cached shared snapshots, so no manager lock is held across
        // the draw (the mutex is not re-entrant).
        let style = self.base.style();
        // The **effective font** — the resolved theme/caller font — for the title, the hex readout
        // and the buttons (D09-STYLE-01).
        let font = effective_font(style);
        let theme = crate::style::resolved_theme_style_shared("color_dialog");
        // One palette-snapshot read supplies the window fill and the accent below; the previous
        // path took the manager lock once for each.
        let palette = crate::style::palette_shared();
        // `color_dialog` is absent from `WidgetRole::for_kind_name`'s table, so it classifies
        // as `Surface` and resolves to `theme.colors.background` — the window's own fill. A
        // panel painted in that colour would be byte-identical to the frame behind it, so a
        // resolved surface equal to the window fill is re-derived a visible step away from
        // it, the same distinction `Colors::input_background` draws for a field.
        let window_fill =
            { palette.as_ref().map(|colors| colors.background).unwrap_or(Color::WHITE) };
        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::rgb(40, 40, 40));
        let surface = match style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
        {
            Some(resolved) if resolved != window_fill => resolved,
            _ => window_fill.blend(&ink, 0.06),
        };
        let border = crate::widget::draw::border_ink(
            style.border_color,
            theme.as_ref().and_then(|t| t.border_color),
            surface,
            ink,
        );
        // The title bar and the buttons are distinct bands on the panel, derived from it so
        // the three stay one visible step apart in either appearance.
        let title_bar = surface.blend(&ink, 0.08);
        // The accept button takes the theme's **accent/primary token**, and the dismiss
        // button takes the panel surface plus the border. Both used to be filled with a
        // single colour — `theme.background_color`, which for this `Surface`-role control is
        // the window fill — so the two buttons were byte-identical and only Cancel's stroke
        // told them apart. The pair is the conventional one: a filled affirmative and an
        // outlined negative. Same shape as `input_dialog.rs`.
        let accent = {
            palette
                .as_ref()
                .map(|colors| colors.primary)
                .unwrap_or_else(|| surface.blend(&ink, 0.12))
        };
        let accent_ink = accent.contrast_color();

        // Rounded by [`dimensions::DIALOG_RADIUS`]; the radius is clamped to the frame so a
        // box smaller than its own corner is not drawn with an inverted one.
        let radius = dimensions::DIALOG_RADIUS.min(rect.width / 2).min(rect.height / 2);
        if radius > 0 {
            context.fill_rounded_rect(rect, radius, surface);
            context.draw_rounded_rect_stroke(rect, radius, border, 1);
        } else {
            context.face_with_gradient_corners(
                rect,
                surface,
                self.style().background_gradient.as_ref(),
                self.style().surface.unwrap_or_default(),
                self.style().resolved_corner_radii().to_array(),
                Color::BLACK,
            );
            context.draw_rect(rect, border);
        }
        // Every label below is fitted to the band it sits in. None of them was bounded, so
        // the two ends of the dialog carried absolute origins written for its 400 px size
        // hint — at the census rectangle the preview label ran to x=379 and the Cancel label
        // to x=360, both past the 240 px frame. The fit makes the label's own rectangle the
        // authority instead of the size the control was designed at.
        let title_bar_band = ControlMetrics::top_band(rect, dimensions::DIALOG_TITLE_BAR_HEIGHT);
        context.fill_rect(title_bar_band, title_bar);
        let title_font = font;
        let title_line = context.text_line(title_bar_band, title_font);
        self.draw_text_buf.clear();
        crate::tr_into!("color_dialog.title", &mut self.draw_text_buf);
        // The screen-picker button shares the title band, so its width is subtracted from the
        // title's fitted line rather than letting a long title run underneath it.
        let title_reserve = if self.show_screen_picker { 48 } else { 0 };
        context.draw_text_fitted_ellipsis(
            Rect::new(
                rect.x + 8,
                title_line.y,
                rect.width.saturating_sub(16 + title_reserve),
                title_line.height.max(1),
            ),
            &self.draw_text_buf,
            title_font,
            ink,
            HorizontalAlignment::Left,
        );
        // The screen-sampling entry point lives in the title band so it is reachable whether or
        // not the dialog is tall enough for a preview row. Its rect is the one the press path
        // reads, so the visible button and the click target cannot differ.
        if let Some(button) = self.screen_picker_rect() {
            let fill = if self.picking_from_screen {
                accent.blend(&surface, 0.45)
            } else {
                title_bar.blend(&ink, 0.10)
            };
            context.fill_rounded_rect(button, 4, fill);
            context.draw_rounded_rect_stroke(button, 4, border, 1);
            context.draw_text_fitted_ellipsis(
                button,
                "PICK",
                title_font,
                if self.picking_from_screen { accent_ink } else { ink },
                HorizontalAlignment::Center,
            );
        }
        // Color picker area (simplified)
        //
        // Both fills are left as literals: the swatch is the colour being edited and the
        // field behind it is the neutral backdrop that makes it readable. Neither is theme
        // chrome, and recolouring either from `style` would misrepresent the picked colour.
        // Drawn only when the band has real extent: a zero-height picker is an element the
        // SVG backend emits while the rasteriser skips it.
        let picker_rect = self.picker_rect();
        if picker_rect.width > 0 && picker_rect.height > 0 {
            // The plane is the one the click maps onto: a saturation/value field at the
            // current hue. The old flat grey fill was a swatch of nothing — the click mapped
            // to an RGB pair the user could not see, so the picker's appearance and its
            // meaning disagreed.
            let hue = color_from_hsv(self.hue, 1.0, 1.0, 255);
            paint_sv_plane(context, picker_rect, hue);
            context.draw_rect(picker_rect, border);
        }
        if let Some(rail) = self.hue_rect() {
            if rail.width > 0 && rail.height > 0 {
                let steps = RAMP_STEPS.min(rail.height).max(1);
                for step in 0..steps {
                    let t = step as f32 / (steps - 1).max(1) as f32;
                    let strip = ramp_strip(rail, step, steps, true);
                    context.fill_rect(strip, color_from_hsv(t * 360.0, 1.0, 1.0, 255));
                }
                context.draw_rect(rail, border);
                let marker_y = rail.y + (rail.height as f32 * (self.hue / 360.0)) as i32;
                context.draw_line(
                    Point::new(rail.x, marker_y),
                    Point::new(rail.x + rail.width as i32, marker_y),
                    ink,
                );
            }
        }
        // The alpha rail is the same value the picker preserves: a transparent-to-opaque
        // ramp of the selected hue, so choosing alpha is a click rather than an unexposed
        // channel.
        if let Some(rail) = self.alpha_rect() {
            if rail.width > 0 && rail.height > 0 {
                let solid = Color::rgba(
                    self.current_color.r,
                    self.current_color.g,
                    self.current_color.b,
                    255,
                );
                paint_alpha_rail(context, rail, solid);
                context.draw_rect(rail, border);
                let marker_x =
                    rail.x + (rail.width as f32 * (self.current_color.a as f32 / 255.0)) as i32;
                context.draw_line(
                    Point::new(marker_x, rail.y),
                    Point::new(marker_x, rail.y + rail.height as i32),
                    ink,
                );
            }
        }
        // Color preview. Drawn only when a band's worth of room is left between the
        // title bar and the button row; on a shorter dialog the picker takes that space
        // instead, which is the trade the fit test in `preview_row_top` makes.
        let preview_font = font;
        // One buffer for both the translated prefix and the hex readout; `write_hex_rgba`
        // appends the colour without allocating its own `String`.
        self.draw_text_buf.clear();
        crate::tr_into!("color_dialog.current_color", &mut self.draw_text_buf);
        self.draw_text_buf.push(' ');
        self.current_color.write_hex_rgba(&mut self.draw_text_buf);
        let preview_text = &self.draw_text_buf;
        if let Some(preview_y) = self.preview_row_top() {
            let preview_rect = Rect::new(rect.x + 10, preview_y, 60, Self::PREVIEW_HEIGHT as u32);
            context.fill_rect(preview_rect, self.current_color);
            context.draw_rect(preview_rect, border);
            // Preset swatches are an opt-in palette: each one is a flat fill of the colour it
            // applies, and a press on it is resolved by the same rects this paints.
            let swatches = self.preset_rects();
            for (index, swatch) in swatches.iter().enumerate() {
                if let Some(color) = self.palette_color(index) {
                    crate::widget::companions::Swatch::paint_cell(context, *swatch, color, border);
                }
            }
            if let Some(field) = self.hex_field_rect() {
                context.fill_rect(field, surface);
                context.draw_rect(field, if self.hex_focused { accent } else { border });
                let text = if self.hex_focused {
                    &self.hex_input
                } else {
                    // The same canonical `#RRGGBBAA` the discarded `to_hex_rgba()` produced, but
                    // appended into the reused buffer: the unfocused field no longer allocates a
                    // `String` per frame.
                    self.hex_readout.clear();
                    self.current_color.write_hex_rgba(&mut self.hex_readout);
                    &self.hex_readout
                };
                let line = context.text_line(field, preview_font);
                context.draw_text_fitted_ellipsis(
                    Rect::new(
                        field.x + 4,
                        line.y,
                        field.width.saturating_sub(8),
                        line.height.max(1),
                    ),
                    text,
                    preview_font,
                    ink,
                    HorizontalAlignment::Left,
                );
                // The uncommitted IME composition is drawn after the input with an underline,
                // so a CJK composition is visible before it is confirmed.
                if self.hex_focused && !self.preedit.is_empty() {
                    let preedit_x = field.x
                        + 4
                        + context.measure_text(&self.hex_input, preview_font).width as i32;
                    context.draw_text(
                        Point::new(preedit_x, line.y),
                        &self.preedit,
                        preview_font,
                        ink,
                        HorizontalAlignment::Left,
                    );
                    let preedit_width =
                        context.measure_text(&self.preedit, preview_font).width as i32;
                    let underline_y = line.y + line.height as i32 - 1;
                    context.draw_line(
                        Point::new(preedit_x, underline_y),
                        Point::new(preedit_x + preedit_width, underline_y),
                        ink,
                    );
                }
            } else {
                // The hex readout sits in the strip between the swatch and the panel's right
                // margin, so a long hex string truncates there rather than running under the
                // buttons. It is centred on the 30 px swatch band through the shared primitive:
                // the glyph origin is the box's top-left, so the old `preview_y + 15` put the
                // line's top edge on the swatch's middle line.
                let text_x = 80 + swatches.len() as i32 * 18;
                let band = Rect::new(
                    rect.x + text_x,
                    preview_y,
                    (rect.x + rect.width as i32 - 10 - (rect.x + text_x)).max(0) as u32,
                    Self::PREVIEW_HEIGHT as u32,
                );
                let line = context.text_line(band, preview_font);
                context.draw_text_fitted_ellipsis(
                    Rect::new(band.x, line.y, band.width.max(1), line.height.max(1)),
                    preview_text,
                    preview_font,
                    ink,
                    HorizontalAlignment::Left,
                );
            }
        }
        // OK/Cancel buttons. The row's y comes from the same stack that fixes the preview
        // band, so the rows cannot drift; its x comes from the shared [`action_row_geometry`]
        // derivation, so this dialog and the five others that draw the same pair cannot
        // disagree about the button width, the gap between them, or where the row's left edge
        // falls. The labels are centred in their buttons and fitted to them.
        if self.no_buttons {
            self.base.paint_disabled_veil(context, rect);
            return;
        }
        let band = super::message_box::inset_action_band(
            Rect::new(rect.x, self.button_row_top(), rect.width, Self::BUTTON_HEIGHT as u32),
            rect.y,
        );
        let labels = self.action_labels();
        let row = super::message_box::action_row_geometry(context, font, &labels, band, true);
        let ok_rect = row.buttons[0];
        context.fill_rect(ok_rect, accent);
        context.draw_text_line_ellipsis(
            ok_rect,
            &labels[0],
            font,
            accent_ink,
            HorizontalAlignment::Center,
        );
        let cancel_rect = row.buttons[1];
        context.fill_rect(cancel_rect, surface);
        context.draw_rect(cancel_rect, border);
        context.draw_text_line_ellipsis(
            cancel_rect,
            &labels[1],
            font,
            ink,
            HorizontalAlignment::Center,
        );
        if let Some(focused) = self.focus.and_then(|index| row.buttons.get(index)) {
            context.draw_rounded_rect_stroke(*focused, 2, accent, 2);
        }
        self.base.paint_disabled_veil(context, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// W7-25: a custom colour is shown (and pickable) even though the row has eight slots.
    ///
    /// Before this, the eight built-in presets consumed every slot, so `set_custom_colors` was an
    /// API that painted nothing.
    #[test]
    fn a_custom_preset_is_painted_ahead_of_the_built_ins() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 320, 300));
        dialog.set_option(ColorDialogOption::ShowPresetPalette, true);
        let custom = Color::rgb(12, 34, 56);
        dialog.set_custom_colors(vec![custom]);
        assert_eq!(dialog.palette_color(0), Some(custom), "the custom colour owns the first slot");
        assert_eq!(
            dialog.palette_color(1),
            Some(PRESET_COLORS[0]),
            "the built-ins fill the remaining slots in order"
        );
        assert_eq!(dialog.preset_rects().len(), 8, "the row still has eight slots");
    }

    #[test]
    fn mouse_pick_updates_color() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        dialog.handle_event(&Event::mouse_press(60, 80, 1));
        assert_ne!(dialog.current_color(), Color::rgb(255, 255, 255));
    }

    /// The screen picker only starts when its option is on, and the host's sample is the only
    /// way a colour arrives.
    #[test]
    fn screen_picker_waits_for_a_host_sample() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        assert!(!dialog.show_screen_picker());
        assert!(!dialog.pick_from_screen(), "the hidden entry point must not start a session");
        assert!(!dialog.sample_screen_color(Color::rgb(1, 2, 3)));

        let started = Arc::new(Mutex::new(0usize));
        let canceled = Arc::new(Mutex::new(0usize));
        let sampled = Arc::new(Mutex::new(Vec::<Color>::new()));
        let s = Arc::clone(&started);
        dialog.screen_pick_started.connect(move || {
            if let Ok(mut n) = s.lock() {
                *n += 1;
            }
        });
        let c = Arc::clone(&canceled);
        dialog.screen_pick_canceled.connect(move || {
            if let Ok(mut n) = c.lock() {
                *n += 1;
            }
        });
        let p = Arc::clone(&sampled);
        dialog.screen_color_sampled.connect(move |color| {
            if let Ok(mut guard) = p.lock() {
                guard.push(*color);
            }
        });

        dialog.set_option(ColorDialogOption::ShowScreenPicker, true);
        assert!(dialog.pick_from_screen());
        assert!(!dialog.pick_from_screen(), "a second pick is not a second session");
        assert!(dialog.is_picking_from_screen());
        assert_eq!(*started.lock().expect("started lock"), 1);

        assert!(dialog.sample_screen_color(Color::rgb(12, 34, 56)));
        assert!(!dialog.is_picking_from_screen());
        assert_eq!(dialog.current_color(), Color::rgb(12, 34, 56));
        assert_eq!(*sampled.lock().expect("sampled lock"), vec![Color::rgb(12, 34, 56)]);
        assert_eq!(*canceled.lock().expect("canceled lock"), 0);
    }

    #[test]
    fn escape_cancels_a_screen_pick_instead_of_rejecting() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        dialog.set_option(ColorDialogOption::ShowScreenPicker, true);
        dialog.show();
        assert!(dialog.pick_from_screen());
        let canceled = Arc::new(Mutex::new(0usize));
        let c = Arc::clone(&canceled);
        dialog.screen_pick_canceled.connect(move || {
            if let Ok(mut n) = c.lock() {
                *n += 1;
            }
        });

        dialog.handle_event(&Event::key_press(crate::event::key_codes::ESCAPE, 0));
        assert_eq!(*canceled.lock().expect("canceled lock"), 1);
        assert!(!dialog.is_picking_from_screen());
        assert!(dialog.is_visible(), "cancelling the pick must not close the dialog");
    }

    #[test]
    fn the_screen_picker_button_is_the_click_target() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        dialog.set_option(ColorDialogOption::ShowScreenPicker, true);
        let button = dialog.screen_picker_rect().expect("the button is offered");
        dialog.handle_event(&Event::mouse_press(button.x + 2, button.y + 2, 1));
        assert!(dialog.is_picking_from_screen());
        assert_eq!(dialog.get("show_screen_picker"), Ok(CapabilityValue::Bool(true)));
    }

    #[test]
    fn arrow_keys_nudge_channels() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        dialog.set_current_color(Color::rgb(100, 100, 100));
        dialog.handle_event(&Event::key_press(39, 0));
        assert_eq!(dialog.current_color().r, 105);
        dialog.handle_event(&Event::key_press(38, 0));
        assert_eq!(dialog.current_color().g, 105);
    }

    #[test]
    fn clicking_ok_accepts_and_clicking_cancel_rejects() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        let accepted = Arc::new(Mutex::new(0usize));
        let rejected = Arc::new(Mutex::new(0usize));

        let a = Arc::clone(&accepted);
        dialog.accepted.connect(move || {
            if let Ok(mut n) = a.lock() {
                *n += 1;
            }
        });
        let r = Arc::clone(&rejected);
        dialog.rejected.connect(move || {
            if let Ok(mut n) = r.lock() {
                *n += 1;
            }
        });

        dialog.show();
        let ok = dialog.action_buttons()[0].center();
        dialog.handle_event(&Event::mouse_press(ok.x, ok.y, 1));
        assert_eq!(*accepted.lock().expect("accepted lock"), 1);
        assert!(!dialog.is_visible());

        dialog.show();
        let cancel = dialog.action_buttons()[1].center();
        dialog.handle_event(&Event::mouse_press(cancel.x, cancel.y, 1));
        assert_eq!(*rejected.lock().expect("rejected lock"), 1);
        assert!(!dialog.is_visible());
    }

    #[test]
    fn set_current_color_emits_the_live_signal() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        let emitted = Arc::new(Mutex::new(Vec::<Color>::new()));
        let sink = emitted.clone();
        dialog.current_color_changed.connect(move |color| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*color);
            }
        });

        dialog.set_current_color(Color::rgb(1, 2, 3));

        let got = emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default();
        assert_eq!(got, vec![Color::rgb(1, 2, 3)]);
    }

    #[test]
    fn setting_the_same_color_again_is_a_no_op() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        dialog.set_current_color(Color::rgb(10, 20, 30));
        let emitted = Arc::new(Mutex::new(0usize));
        let sink = emitted.clone();
        dialog.current_color_changed.connect(move |_| {
            if let Ok(mut count) = sink.lock() {
                *count += 1;
            }
        });
        dialog.set_current_color(Color::rgb(10, 20, 30));
        assert_eq!(*emitted.lock().expect("lock"), 0, "a repeated write must not signal");
    }

    #[test]
    fn accept_reports_the_confirmed_color_and_reject_rolls_back() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        dialog.set_initial_color(Color::rgb(4, 5, 6));
        let confirmed = Arc::new(Mutex::new(Vec::<Color>::new()));
        let sink = Arc::clone(&confirmed);
        dialog.color_selected.connect(move |color| {
            sink.lock().expect("lock").push(*color);
        });
        dialog.current_color_changed.connect(|_| {});
        dialog.set_current_color(Color::rgb(7, 8, 9));
        assert!(confirmed.lock().expect("lock").is_empty(), "a live change is not a confirmation");
        dialog.accept();
        assert_eq!(*confirmed.lock().expect("lock"), vec![Color::rgb(7, 8, 9)]);

        dialog.set_current_color(Color::rgb(11, 12, 13));
        dialog.reject();
        assert_eq!(dialog.current_color(), Color::rgb(4, 5, 6), "cancel must roll back");
    }

    #[test]
    fn the_picker_maps_position_to_the_saturation_value_plane() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        let picker = dialog.picker_rect();
        // Top-left is white (saturation 0, value 1).
        dialog.handle_event(&Event::mouse_press(picker.x + 1, picker.y + 1, 1));
        let top_left = dialog.current_color();
        assert!(top_left.r > 240 && top_left.g > 240 && top_left.b > 240, "{top_left:?}");
        // Bottom-right is black (value 0).
        dialog.handle_event(&Event::mouse_press(
            picker.x + picker.width as i32 - 1,
            picker.y + picker.height as i32 - 1,
            1,
        ));
        let bottom_right = dialog.current_color();
        assert!(
            bottom_right.r < 10 && bottom_right.g < 10 && bottom_right.b < 10,
            "{bottom_right:?}"
        );
    }

    #[test]
    fn the_alpha_rail_changes_the_alpha_channel() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        dialog.set_options_alpha(true);
        let rail = dialog.alpha_rect().expect("alpha on exposes the rail");
        dialog.handle_event(&Event::mouse_press(rail.x + rail.width as i32 / 2, rail.y + 2, 1));
        let alpha = dialog.current_color().a;
        assert!((120..=135).contains(&alpha), "the midpoint is half alpha, got {alpha}");
    }

    #[test]
    fn hex_and_presets_are_published_properties() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 300, 260));
        dialog
            .set("hex_rgba", CapabilityValue::String("#11223344".to_string()))
            .expect("hex is writable");
        assert_eq!(dialog.current_color(), Color::rgba(0x11, 0x22, 0x33, 0xFF));
        assert_eq!(dialog.get("hex_rgba"), Ok(CapabilityValue::String("#112233FF".to_string())));

        dialog.set("preset_index", CapabilityValue::UInt(6)).expect("preset is writable");
        assert_eq!(dialog.current_color(), PRESET_COLORS[6]);
        assert_eq!(
            dialog.set("preset_index", CapabilityValue::UInt(99)),
            Err(CapabilityAccessError::OutOfRange)
        );
        assert!(!dialog.set_hex("not a color"));
    }

    #[test]
    fn typing_into_the_hex_field_applies_the_color() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 400, 300));
        dialog.set_option(ColorDialogOption::ShowHexInput, true);
        let field = dialog.hex_field_rect().expect("a preview row carries the field");
        dialog.handle_event(&Event::mouse_press(field.x + 2, field.y + 2, 1));
        assert!(dialog.hex_focused);
        dialog.handle_event(&Event::TextInput { text: "#00FF00".to_string() });
        assert_eq!(dialog.current_color(), Color::rgb(0, 255, 0));
    }

    #[test]
    fn the_unfocused_hex_field_paints_the_canonical_readout() {
        // The field used to paint `current_color.to_hex_rgba()`, a fresh `String` per frame. It now
        // paints the reused buffer, so the bytes have to stay exactly the ones that allocation
        // produced -- including for a colour with alpha, where the RGBA form and the RGB form
        // differ. The SVG backend paints glyph outlines rather than `<text>`, so the assertion is
        // on the string `draw` hands it.
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 400, 300));
        dialog.set_option(ColorDialogOption::ShowHexInput, true);
        dialog.set_current_color(Color::rgba(0x11, 0x22, 0x33, 0x44));
        assert!(dialog.hex_field_rect().is_some(), "the preview row carries the field");
        let _ = crate::widget::svg::render_to_svg(&mut dialog);
        assert_eq!(
            dialog.hex_readout,
            dialog.current_color().to_hex_rgba(),
            "the field must paint the canonical RGBA hex"
        );
        assert_eq!(dialog.hex_readout, "#11223344");
    }

    #[test]
    fn the_preset_row_is_reused_while_its_inputs_hold() {
        // `draw` and `hex_field_rect` both read the swatch row in one frame. One rebuild is the
        // contract; a resize or a palette change is what is allowed to invalidate it (W5-17).
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 400, 300));
        dialog.set_option(ColorDialogOption::ShowPresetPalette, true);
        let first = dialog.preset_rects();
        let second = dialog.preset_rects();
        assert!(Rc::ptr_eq(&first, &second), "a steady frame must reuse the cached swatch rects");
        assert_eq!(&*first, &*second);

        dialog.set_geometry(Rect::new(0, 0, 160, 300));
        let resized = dialog.preset_rects();
        assert!(
            resized.len() < first.len(),
            "a narrower frame offers fewer swatches: {} vs {}",
            resized.len(),
            first.len()
        );
        assert!(!Rc::ptr_eq(&first, &resized), "a resize must rebuild the swatch rects");
    }

    #[test]
    fn switching_options_off_restores_the_plain_row() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 400, 300));
        dialog.set_option(ColorDialogOption::ShowPresetPalette, true);
        assert!(!dialog.preset_rects().is_empty());
        dialog.set_option(ColorDialogOption::NoButtons, true);
        assert!(dialog.no_buttons);
        dialog.set_option(ColorDialogOption::ShowPresetPalette, false);
        assert!(dialog.preset_rects().is_empty());
    }

    #[test]
    fn the_ramp_strips_tile_their_rect_without_seams() {
        // The picker's own size at the census rect: 220 x 32, ramped in 32 strips.
        let rect = Rect::new(10, 38, 220, 32);
        for steps in [1u32, 2, 7, 32] {
            let mut next_x = rect.x;
            let mut covered = 0u32;
            for step in 0..steps {
                let strip = ramp_strip(rect, step, steps, false);
                assert_eq!(strip.x, next_x, "step {step}/{steps} starts where the previous ended");
                assert!(strip.width > 0);
                covered += strip.width;
                next_x += strip.width as i32;
            }
            assert_eq!(covered, rect.width, "the strips cover the whole width once");
            assert_eq!(next_x, rect.x + rect.width as i32);

            let mut next_y = rect.y;
            let mut covered = 0u32;
            for step in 0..steps {
                let strip = ramp_strip(rect, step, steps, true);
                assert_eq!(strip.y, next_y);
                assert!(strip.height > 0);
                covered += strip.height;
                next_y += strip.height as i32;
            }
            assert_eq!(covered, rect.height);
            assert_eq!(next_y, rect.y + rect.height as i32);
        }
    }

    #[test]
    fn the_hue_rail_moves_the_picker_hue() {
        let mut dialog = ColorDialog::new(Rect::new(0, 0, 400, 300));
        dialog.set_current_color(Color::rgb(255, 0, 0));
        dialog.set_option(ColorDialogOption::ShowHueRail, true);
        let rail = dialog.hue_rect().expect("the option exposes the rail");
        // Two thirds of the way down is roughly 240 degrees: blue.
        dialog.handle_event(&Event::mouse_press(
            rail.x + 2,
            rail.y + (rail.height as i32 * 2) / 3,
            1,
        ));
        let color = dialog.current_color();
        assert!(
            color.b > color.r && color.b > color.g,
            "the rail must select a blue hue, got {color:?}"
        );
    }
}
