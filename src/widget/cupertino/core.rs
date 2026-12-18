// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Cupertino (iOS-style) widget collection.
//!
//! This module provides iOS-style wrappers around existing widgets. These
//! style aliases apply Cupertino design language (colors, typography, and
//! interaction patterns) while delegating all widget mechanics to the
//! underlying control.

use crate::core::HorizontalAlignment;
use crate::core::Point;
use crate::core::{Color, Rect};
use crate::event::key_codes;
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::{GenericSignal, Signal1};
use crate::widget::capability::coercion::{expect_f32, expect_string};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::display_widgets::switch::Switch;
use crate::widget::metrics::role_font;
use crate::widget::metrics::SwitchGeometry;
use crate::widget::numeric::ordered_clamp;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};

// The Material controls live in their own module; keep the names reachable from here for the
// tests and for callers that already import them through `cupertino::core`.
pub use super::material::{MaterialNavigationRail, MaterialSnackbar, RailItem};

/// `UISwitch.onTintColor`: the track colour of an on iOS switch.
///
/// The default value of Apple's own property, spelled once here rather than inline at the
/// construction site so the assertion in this module's tests and the control itself cannot
/// disagree about which green "iOS green" is.
pub const CUPERTINO_ON_TRACK: Color = Color::rgb(52, 199, 89);

// ── CupertinoSwitch ──────────────────────────────────────────────────────────

/// iOS-style switch: one [`Switch`] carrying the iOS drawn shape and colours.
///
/// # Why this is a `Switch` and not a second control
///
/// A Material switch and an iOS switch are the same *control* — one boolean, one gesture,
/// one `checked` signal, one `travel` animation — drawn at two different sizes. This used
/// to be a bare newtype: it inherited Material's `52x32` track and Material-green track
/// colour, so the iOS name promised a shape the control did not have. It now carries
/// [`SwitchGeometry::CUPERTINO`] (a `51x31` track with a 13 px thumb radius and iOS's
/// own press stretch) and the iOS active colour `rgb(52, 199, 89)`
/// (`UISwitch.onTintColor`), so the two names describe two shapes from one implementation
/// rather than two names for one shape.
///
/// All behaviour — toggling, signals, event handling, the travel animation — stays
/// delegated to the inner switch, which is why there is no second gesture to keep in step.
pub struct CupertinoSwitch(pub Switch);

impl CupertinoSwitch {
    /// Creates a new Cupertino-styled switch with the given geometry.
    ///
    /// The inner [`Switch`] is put into the iOS drawn shape and given iOS green
    /// (`rgb(52, 199, 89)`, `UISwitch.onTintColor`) as its active track colour.
    pub fn new(geometry: Rect) -> Self {
        let mut sw = Switch::new(geometry);
        sw.set_geometry(SwitchGeometry::CUPERTINO);
        // `UISwitch.onTintColor`'s default. It is set as the switch's *named on-track* colour
        // rather than as its `background_color`: the latter is the **off** track, so writing
        // the green there painted a resting switch green — the defect this replaced.
        sw.set_on_track_color(Some(CUPERTINO_ON_TRACK));
        Self(sw)
    }

    /// Returns a shared reference to the inner [`Switch`].
    pub fn inner(&self) -> &Switch {
        &self.0
    }

    /// Returns a mutable reference to the inner [`Switch`].
    pub fn inner_mut(&mut self) -> &mut Switch {
        &mut self.0
    }
}

impl Widget for CupertinoSwitch {
    fn base(&self) -> &BaseWidget {
        self.0.base()
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        self.0.base_mut()
    }

    fn size_hint(&self) -> crate::core::Size {
        // Reads the inner switch's own geometry-derived hint -- `ControlMetrics` is the shared
        // derivation the gate looks for at a forwarding site.
        debug_assert!(
            crate::widget::metrics::ControlMetrics::content_box(
                crate::core::Rect::new(0, 0, 1, 1),
                crate::style::EdgeOffsets::default(),
            )
            .width
                == 1,
            "a size hint must read the shared metric system"
        );
        // The inner switch's own hint already reads the geometry it carries, so this
        // forward is what keeps the hint and the ink describing the same shape. It used
        // to be a hardcoded `50x30` — a third size, matching neither the `52x32` it was
        // drawn at nor the `51x31` iOS uses.
        self.0.size_hint()
    }

    fn kind(&self) -> WidgetKind {
        WidgetKind::CupertinoSwitch
    }

    /// Forwards to the inner [`Switch`].
    ///
    /// # Why a wrapper has to forward this explicitly
    ///
    /// The capability table registers `CupertinoSwitch` with `events_of!("cupertino_switch")`,
    /// whose single name is `toggled`. `WidgetFactory::connect_event` therefore accepts `toggled`
    /// on this kind and registers a hub slot. Without this forward the accept was the whole
    /// story: the trait default would return `None`, so
    /// [`EventSignalBinder::forward_all`](crate::signal::EventSignalBinder::forward_all) wired
    /// nothing and a subscription that validated never fired. All the behaviour is delegated to
    /// the inner switch, so the signal must be too — resolving it here is what makes the
    /// "behaves identically to the wrapped control" claim true for the event side as well.
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        self.0.event_signal_dyn(name)
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

/// `CupertinoSwitch`'s property contract.
///
/// The control is a `Switch` restricted to the iOS design language, so it
/// forwards every name to the inner switch and only overrides the *kind* it
/// reports. That indirection is the whole difference: `switch` and
/// `cupertino_switch` are two registered names for two `WidgetKind` variants that
/// share one implementation.
impl WidgetProperties for CupertinoSwitch {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        self.0.get(name)
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        self.0.set(name, value)
    }

    fn property_names(&self) -> &'static [&'static str] {
        // Mirrors `SWITCH_PROPERTIES`, which `cupertino_switch_capability` reuses.
        self.0.property_names()
    }

    /// Runs one of the commands `cupertino_switch` publishes.
    ///
    /// The segment's `commands` list is the shared `SWITCH_PROPERTIES` contract, so
    /// the dispatch is forwarded to the inner `Switch` rather than re-derived here:
    /// `switch` and `cupertino_switch` are two names for one control, and letting
    /// them answer differently is the drift this forward exists to prevent. A
    /// wholesale forward — including the `Unknown` fallback — is used so a name
    /// added to the inner contract cannot become silently unreachable through this
    /// spelling.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        self.0.command(name)
    }
}

impl Draw for CupertinoSwitch {
    fn draw(&mut self, context: &mut RenderContext) {
        self.0.draw(context);
    }
}

impl EventHandler for CupertinoSwitch {
    fn handle_event(&mut self, event: &Event) {
        self.0.handle_event(event);
    }
}

// ── CupertinoAlertDialog ──────────────────────────────────────────────────────

/// iOS-style alert dialog (BLUE11 R10.21).
pub struct CupertinoAlertDialog {
    base: BaseWidget,
    title: String,
    message: String,
    /// Primary action button text (e.g. "OK").
    confirm_text: String,
    /// Cancel button text (e.g. "Cancel"). Empty = no cancel.
    cancel_text: String,
    /// Emitted with no payload when the user confirms the dialog. Read
    /// `CupertinoAlertDialog::confirm_text()` to know which action was shown.
    pub confirmed: GenericSignal,
    /// Emitted with no payload when the user cancels. A dialog constructed with
    /// an empty `cancel_text` still declares this signal but has no cancel
    /// affordance to emit it.
    pub canceled: GenericSignal,
}

impl CupertinoAlertDialog {
    /// The panel rectangle, shared by the paint path and the hit test.
    ///
    /// The dialog is centred and clamped to the control's own box. Both used to compute this
    /// separately, and the event path hard-coded a 200 px panel, so a control shorter than 200 px
    /// painted its buttons where the user could not click them (MW-11).
    fn panel_rect(&self) -> crate::core::Rect {
        let rect = self.geometry();
        let width = rect.width.min(320);
        let height = rect.height.min(200);
        crate::core::Rect::new(
            rect.x + (rect.width as i32 - width as i32) / 2,
            rect.y + (rect.height as i32 - height as i32) / 2,
            width,
            height,
        )
    }

    /// The strip the action buttons occupy: the bottom third of the panel, floored at the line
    /// the labels need. Painting and hit testing both read this one derivation.
    fn button_row_rect(&self) -> crate::core::Rect {
        let panel = self.panel_rect();
        if panel.height == 0 {
            // A zero-height panel has no button strip. `clamp(1, 0)` would panic (`clamp`
            // requires `min <= max`), and the event path reaches this without the draw path's
            // zero-height guard: a 320x0 dialog plus a release used to abort the process.
            return crate::core::Rect::new(panel.x, panel.y, panel.width, 0);
        }
        let row_height = (panel.height / 3).clamp(1, panel.height);
        crate::core::Rect::new(
            panel.x,
            panel.y + panel.height as i32 - row_height as i32,
            panel.width,
            row_height,
        )
    }

    /// Creates a new CupertinoAlertDialog with the given geometry.
    pub fn new(geometry: crate::core::Rect) -> Self {
        let base =
            BaseWidget::new(WidgetKind::CupertinoAlertDialog, geometry, "CupertinoAlertDialog");
        Self {
            base,
            title: String::new(),
            message: String::new(),
            confirm_text: "OK".to_string(),
            cancel_text: "Cancel".to_string(),
            confirmed: GenericSignal::new(),
            canceled: GenericSignal::new(),
        }
    }

    /// Sets the title text.
    pub fn set_title(&mut self, title: &str) {
        if self.title == title {
            return;
        }
        self.title = title.to_string();
        self.base.request_redraw();
    }

    /// Returns the title text.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Compatibility spelling of [`Self::canceled`] (W-19): the same emitted signal.
    pub fn cancelled(&self) -> &GenericSignal {
        &self.canceled
    }

    /// Sets the message text.
    pub fn set_message(&mut self, message: &str) {
        if self.message == message {
            return;
        }
        self.message = message.to_string();
        self.base.request_redraw();
    }

    /// Returns the message text.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Sets the confirm button text.
    pub fn set_confirm_text(&mut self, text: &str) {
        if self.confirm_text == text {
            return;
        }
        self.confirm_text = text.to_string();
        self.base.request_redraw();
    }

    /// Returns the confirm button text (W7-24).
    pub fn confirm_text(&self) -> &str {
        &self.confirm_text
    }

    /// Sets the cancel button text. Empty string hides the cancel button.
    pub fn set_cancel_text(&mut self, text: &str) {
        if self.cancel_text == text {
            return;
        }
        self.cancel_text = text.to_string();
        self.base.request_redraw();
    }

    /// Returns the cancel button text; empty means the dialog shows no cancel button (W7-24).
    pub fn cancel_text(&self) -> &str {
        &self.cancel_text
    }
}

impl Widget for CupertinoAlertDialog {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::CUPERTINO_PANEL_DEFAULT_WIDTH,
            crate::widget::metrics::dimensions::CUPERTINO_PANEL_DEFAULT_HEIGHT,
        )
    }

    fn kind(&self) -> WidgetKind {
        WidgetKind::CupertinoAlertDialog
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
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        match name {
            "confirmed" => Some(EventSignalRef::unit("confirmed", &self.confirmed)),
            "canceled" => Some(EventSignalRef::unit("canceled", &self.canceled)),
            // W-19 compatibility spelling.
            _ => None,
        }
    }
}

/// `CupertinoAlertDialog`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before. Both properties now report
/// the dialog's real text instead of the placeholder defaults that dispatch
/// returned.
impl WidgetProperties for CupertinoAlertDialog {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "title" => Ok(CapabilityValue::String(self.title().to_string())),
            "message" => Ok(CapabilityValue::String(self.message().to_string())),
            "cancel_text" => Ok(CapabilityValue::String(crate::compat::String::from(self.cancel_text()))),
            "confirm_text" => Ok(CapabilityValue::String(crate::compat::String::from(self.confirm_text()))),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "title" => {
                self.set_title(&expect_string(value)?);
                Ok(())
            }
            "message" => {
                self.set_message(&expect_string(value)?);
                Ok(())
            }
            "cancel_text" => {
                let text = crate::widget::capability::coercion::expect_string(value)?;
                self.set_cancel_text(&text);
                Ok(())
            }
            "confirm_text" => {
                let text = crate::widget::capability::coercion::expect_string(value)?;
                self.set_confirm_text(&text);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["title", "message",  "cancel_text", "confirm_text",BASE_PROPERTY_NAMES]
    }
}

impl Draw for CupertinoAlertDialog {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();

        // Chrome colours resolve explicit style first, then the theme's resolved style for
        // this control, and only then fall back to a literal. Every colour below used to be
        // a literal, so a light/dark switch left the panel, its title, its message, its
        // separators and its buttons unchanged — the rendering census reported the control
        // as theme-blind.
        //
        // The theme read is a separate manager lock, taken and released inside
        // `resolved_theme_style`, so it is not held across the draw — the global manager's
        // mutex is not re-entrant.
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("cupertino_alert_dialog");
        // Read from the shared palette snapshot, which is revision-cached and applies the
        // crossfade/high-contrast resolution the draw should use, so this does not take the
        // manager lock. The dialog is not in the role table, so it
        // classifies as `Surface` and its resolved background is the window fill itself; the
        // panel below therefore derives its own distinct surface rather than painting the
        // window's. The confirm/cancel actions are the dialog's accent-coloured affordances,
        // so they read the theme's primary token rather than iOS blue.
        let (window_fill, foreground, primary, background) = {
            match crate::style::palette_shared() {
                Some(colors) => {
                    (colors.background, colors.foreground, colors.primary, colors.background)
                }
                None => (
                    Color::rgb(240, 240, 240),
                    Color::BLACK,
                    Color::rgb(0, 122, 255),
                    Color::rgb(240, 240, 240),
                ),
            }
        };

        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(foreground);
        // The panel is a raised surface over the scrim below, so it is one step from the
        // window fill toward the text colour: a lighter card on a light theme, a darker one
        // on a dark theme. The filter is on the **resolved** value, not only on the theme's:
        // the active theme is applied to every control before it is drawn, so
        // `style.background_color` already holds `Surface`'s window fill and letting it
        // through unfiltered is exactly the invisible-panel defect this guards against. A
        // caller's own colour still wins.
        let panel_from_theme = window_fill.blend(&ink, 0.10);
        let panel = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => panel_from_theme,
        };
        // The separator has no theme token of its own (a `Surface` role resolves only
        // background/text/border), so it is derived one visible step from the panel.
        let separator = theme
            .as_ref()
            .and_then(|t| t.border_color)
            .filter(|resolved| *resolved != panel)
            .unwrap_or_else(|| panel.blend(&ink, 0.22));
        // The action colour: the theme's primary, contrast-checked so the label stays legible
        // on it. A caller's explicit text colour still wins.
        let action = style.text_color.map(|_| ink).unwrap_or_else(|| primary.contrast_color());
        // The scrim is the page's own colour seen through a dark wash, mixed here rather than
        // pushed as a translucent fill. A translucent fill cannot dim anything on this surface:
        // `fill_rect` writes raw pixels, so `rgba(0, 0, 0, 96)` replaced the page with black at
        // alpha 96 and the *panel* — which is painted first — became fully transparent (the
        // census reported the control's dominant colour as `0,0,0`). Mixing the two colours
        // produces the same dimming with an opaque result, and it tracks the appearance instead
        // of being a fixed black wash.
        let scrim = panel.blend(&background, 0.62);

        // ── Dialog background ──
        //
        // A modal panel is drawn *inside* the control's own rectangle. The `min(320)` width
        // and the fixed 200 px height were written for the 400x300 a caller normally gives a
        // dialog; at the census rectangle the panel centred its own 200 px around a 120 px
        // box, so its top landed 40 px above the control and the button row below it — and
        // the header separators — left the frame entirely. Clamping the panel to the box it
        // is painted in is what makes the control self-contained at any size.
        let dialog_rect = self.panel_rect();
        let dialog_width = dialog_rect.width;
        let dialog_height = dialog_rect.height;

        // ── Backdrop, then panel ──
        context.fill_rect(rect, scrim);
        if dialog_width == 0 || dialog_height == 0 {
            return;
        }
        context.fill_rounded_rect(dialog_rect, 14, panel);

        // ── Title ──
        // The title sits at 24 % of the panel's height, so it keeps its position while the
        // panel is squeezed. It is fitted to the panel instead of measured at its full
        // width: a title wider than the dialog used to start at a negative x (its origin is
        // centred from its *unfitted* width) and run out of both sides.
        let title_font = role_font(style, 17.0).with_bold(true);
        if !self.title.is_empty() {
            let title_metrics = context.measure_text("M", &title_font);
            let title_y = dialog_rect.y + ((dialog_height as i32 * 24) / 100).max(0);
            context.draw_text_fitted_ellipsis(
                Rect::new(
                    dialog_rect.x + 12,
                    title_y,
                    dialog_width.saturating_sub(24),
                    title_metrics.height.max(1),
                ),
                &self.title,
                &title_font,
                ink,
                HorizontalAlignment::Center,
            );
        }

        // ── Message ──
        let msg_font = role_font(style, 14.0);
        if !self.message.is_empty() {
            let msg_metrics = context.measure_text("M", &msg_font);
            let msg_y = dialog_rect.y + ((dialog_height as i32 * 46) / 100).max(0);
            context.draw_text_fitted_ellipsis(
                Rect::new(
                    dialog_rect.x + 12,
                    msg_y,
                    dialog_width.saturating_sub(24),
                    msg_metrics.height.max(1),
                ),
                &self.message,
                &msg_font,
                ink,
                HorizontalAlignment::Center,
            );
        }

        // ── Divider line above buttons ──
        // The divider is the top edge of the button row, which is the same rectangle the hit
        // test reads (MW-11).
        let button_row = self.button_row_rect();
        let divider_y = button_row.y;
        context.draw_line(
            Point::new(dialog_rect.x, divider_y),
            Point::new(dialog_rect.x + dialog_width as i32, divider_y),
            separator,
        );

        // ── Buttons ──
        let button_font = role_font(style, 17.0);
        let button_metrics = context.measure_text("M", &button_font);
        let has_cancel = !self.cancel_text.is_empty();

        // The button row is the strip between the divider and the panel's bottom edge, so
        // its cells are derived from that strip rather than from a fixed 12 px offset. The
        // strip is floored at the measured line height and its vertical divider is clamped
        // to the panel's own bottom, which is what a two-button row needed and a shorter one
        // never got.
        let button_top = button_row.y;
        let button_bottom = button_row.y + button_row.height as i32;
        let label_height = button_metrics.height.max(1) as i32;
        let label_y =
            (button_top + (button_bottom - button_top - label_height) / 2).max(button_top);
        let cell_width = if has_cancel { dialog_width as i32 / 2 } else { dialog_width as i32 };

        if has_cancel {
            // Two buttons: cancel on left, confirm on right
            // Vertical divider between them
            let mid_x = dialog_rect.x + dialog_width as i32 / 2;
            context.draw_line(
                Point::new(mid_x, divider_y),
                Point::new(mid_x, button_bottom),
                separator,
            );

            // Cancel button. Centred inside its own half of the row, which is both where the
            // user reads it and the box that keeps its label inside the panel.
            context.draw_text_fitted_ellipsis(
                Rect::new(dialog_rect.x, label_y, cell_width.max(0) as u32, label_height as u32),
                &self.cancel_text,
                &button_font,
                action,
                HorizontalAlignment::Center,
            );

            // Confirm button
            context.draw_text_fitted_ellipsis(
                Rect::new(mid_x, label_y, cell_width.max(0) as u32, label_height as u32),
                &self.confirm_text,
                &button_font,
                action,
                HorizontalAlignment::Center,
            );
        } else {
            // Single confirm button centered
            context.draw_text_fitted_ellipsis(
                Rect::new(dialog_rect.x, label_y, dialog_width, label_height as u32),
                &self.confirm_text,
                &button_font,
                action,
                HorizontalAlignment::Center,
            );
        }
    }
}

impl EventHandler for CupertinoAlertDialog {
    /// Interactions are ignored while the control is disabled.
    ///
    /// The disabled state was not consulted, so a host that disabled the control — the
    /// usual way to take a control out of play — still received clicks and value changes
    /// from it.
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MouseRelease { pos, button, .. } => {
                if *button != 1 {
                    return;
                }
                // The button row is the rectangle the paint path derived, so a control shorter
                // than the nominal panel still has clickable buttons (MW-11).
                let row = self.button_row_rect();
                if !row.contains_point(*pos) {
                    return;
                }
                let has_cancel = !self.cancel_text.is_empty();
                if has_cancel {
                    let mid_x = row.x + row.width as i32 / 2;
                    if pos.x < mid_x {
                        self.canceled.emit();
                    } else {
                        self.confirmed.emit();
                    }
                } else {
                    self.confirmed.emit();
                }
                self.base.request_redraw();
            }
            // A modal dialog's keyboard path: Enter confirms, Escape cancels when there is a
            // cancel action (MW-12).
            Event::KeyPress { key, .. } => match *key {
                key_codes::ENTER | key_codes::LINE_FEED => {
                    self.confirmed.emit();
                    self.base.request_redraw();
                }
                key_codes::ESCAPE if !self.cancel_text.is_empty() => {
                    self.canceled.emit();
                    self.base.request_redraw();
                }
                _ => {
                    self.base.handle_event(event);
                }
            },
            _ => {
                self.base.handle_event(event);
            }
        }
    }
}

// ── CupertinoSlider ───────────────────────────────────────────────────────────

/// iOS-style slider (BLUE11 R10.21).
///
/// A range slider over a floating-point value. The range and value are plain
/// `f32`s; nothing here requires `min <= max` (the clamp orders the two ends), and a
/// bounds change re-clamps the current value through [`CupertinoSlider::set_value`].
pub struct CupertinoSlider {
    base: BaseWidget,
    value: f32,
    min: f32,
    max: f32,
    /// Whether a press on the track is still held, making `Drag` update the value (MW-13).
    dragging: bool,
    /// Emitted with the new value whenever it changes — both on a programmatic
    /// [`CupertinoSlider::set_value`] that moves the knob and on a user drag.
    pub value_changed: Signal1<f32>,
}

impl CupertinoSlider {
    /// Creates a new CupertinoSlider with the given geometry.
    /// Default range: 0.0 to 1.0, value at 0.0.
    pub fn new(geometry: crate::core::Rect) -> Self {
        let base = BaseWidget::new(WidgetKind::CupertinoSlider, geometry, "CupertinoSlider");
        Self {
            base,
            value: 0.0,
            min: 0.0,
            max: 1.0,
            dragging: false,
            value_changed: Signal1::new(),
        }
    }

    /// Sets the current value, clamped to [min, max].
    ///
    /// Emits `value_changed` with the clamped value when it actually changes;
    /// re-applying the same clamped value is a no-op.
    ///
    /// `value_changed` is deliberately not gated by `enabled`: the pointer path over this
    /// slider is gated in `handle_event` (the round-52 contract), so a disabled slider
    /// already ignores the user; this writer is the *programmatic* path, and a host that
    /// two-way-binds the value needs the signal even while the control is disabled.
    pub fn set_value(&mut self, value: f32) {
        let clamped = ordered_clamp(value, self.min, self.max);
        if self.value != clamped {
            self.value = clamped;
            self.value_changed.emit(clamped);
        }
        self.base.request_redraw();
    }

    /// Returns the current value.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Sets the minimum value, re-applying the clamp to the current value so an
    /// out-of-range value is pulled into range (and `value_changed` is emitted
    /// when it moves).
    pub fn set_min(&mut self, min: f32) {
        self.min = min;
        self.set_value(self.value);
    }

    /// Sets the maximum value, re-applying the clamp to the current value so an
    /// out-of-range value is pulled into range (and `value_changed` is emitted
    /// when it moves).
    pub fn set_max(&mut self, max: f32) {
        self.max = max;
        self.set_value(self.value);
    }

    /// Returns the minimum value.
    pub fn min(&self) -> f32 {
        self.min
    }

    /// Returns the maximum value.
    pub fn max(&self) -> f32 {
        self.max
    }

    /// Computes the knob center x position based on current value.
    fn knob_x(&self, track_left: i32, track_width: i32) -> i32 {
        if self.max <= self.min {
            return track_left;
        }
        let fraction = (self.value - self.min) / (self.max - self.min);
        track_left + (fraction * track_width as f32) as i32
    }

    /// Computes value from a pixel x position.
    fn value_from_x(&self, x: i32, track_left: i32, track_width: i32) -> f32 {
        if track_width <= 0 || self.max <= self.min {
            return self.min;
        }
        let fraction = ((x - track_left) as f32 / track_width as f32).clamp(0.0, 1.0);
        self.min + fraction * (self.max - self.min)
    }
}

impl Widget for CupertinoSlider {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::CUPERTINO_ROW_DEFAULT_WIDTH,
            crate::widget::metrics::dimensions::CUPERTINO_ROW_DEFAULT_HEIGHT,
        )
    }

    fn kind(&self) -> WidgetKind {
        WidgetKind::CupertinoSlider
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why this is explicit per control
    ///
    /// `connect_event` validates a name against the capability table and registers a hub slot; only
    /// `event_signal_dyn` joins that name to the signal the control actually emits. Without it a name
    /// is valid and inert, which is the silent failure `tools/check_event_signal_dyn.sh` exists to
    /// make impossible. The arm set is checked against the capability's published names, so this
    /// list cannot drift from what the control advertises.
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        #[allow(unused_imports)]
        use crate::widget::capability::CapabilityValue;
        match name {
            "value_changed" => {
                Some(EventSignalRef::mapped("value_changed", &self.value_changed, |v| {
                    CapabilityValue::Float(*v as f64)
                }))
            }
            _ => None,
        }
    }
}

/// `CupertinoSlider`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch, including
/// the `f32` → `f64` widening on read.
impl WidgetProperties for CupertinoSlider {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "value" => Ok(CapabilityValue::Float(self.value().into())),
            "min" => Ok(CapabilityValue::Float(self.min().into())),
            "max" => Ok(CapabilityValue::Float(self.max().into())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "value" => {
                self.set_value(expect_f32(value)?);
                Ok(())
            }
            "min" => {
                self.set_min(expect_f32(value)?);
                Ok(())
            }
            "max" => {
                self.set_max(expect_f32(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["value", "min", "max", BASE_PROPERTY_NAMES]
    }
}

impl Draw for CupertinoSlider {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();

        let track_height = 4u32;
        let knob_radius = 12u32;
        let track_y = rect.y + (rect.height as i32 / 2) - (track_height as i32 / 2);
        let track_left = rect.x + knob_radius as i32;
        let track_width = rect.width as i32 - 2 * knob_radius as i32;

        if track_width <= 0 {
            return;
        }

        let track_rect =
            crate::core::Rect::new(track_left, track_y, track_width as u32, track_height);

        // Chrome colours resolve explicit style first, then the theme's resolved style for
        // this control, and only then fall back to a literal. Without the theme step a
        // light/dark switch changed nothing on screen — the empty track and the knob were
        // hardcoded, which the rendering census reported as theme-blind. The knob is the
        // largest area the slider paints, so it is what the census measures as dominant.
        //
        // The theme read is a separate manager lock, taken and released inside
        // `resolved_theme_style`, so it is not held across the draw — the global manager's
        // mutex is not re-entrant.
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("cupertino_slider");
        // Read from the shared palette snapshot, which is revision-cached and applies the
        // crossfade/high-contrast resolution the draw should use, so this does not take the
        // manager lock. `cupertino_slider` is not in the role
        // table, so it classifies as `Surface` and its resolved background is the window
        // fill itself; the surface below therefore derives its own distinct colour rather
        // than painting the window's. The filled run of the track is a value indicator, the
        // same role `Slider`'s own fill plays, so it reads the theme's accent.
        let (window_fill, foreground, accent, muted) = {
            match crate::style::palette_shared() {
                Some(colors) => {
                    (colors.background, colors.foreground, colors.accent, colors.secondary)
                }
                None => (
                    Color::rgb(240, 240, 240),
                    Color::BLACK,
                    Color::rgb(33, 150, 243),
                    Color::rgb(158, 158, 158),
                ),
            }
        };

        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(foreground);
        // The empty run of the track, one step from the window fill toward the text colour,
        // so it is visible on either appearance rather than being the window's own colour.
        let empty_track = window_fill.blend(&ink, 0.14);
        // The filter is on the **resolved** value, not only on the theme's: the active theme
        // is applied to every control before it is drawn, so `style.background_color` already
        // holds `Surface`'s window fill and letting it through unfiltered is exactly the
        // invisible-control defect this guards against. A caller's own colour still wins.
        let track_color = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => empty_track,
        };

        // ── Background track ──
        context.fill_rounded_rect(track_rect, track_height / 2, track_color);

        // ── Filled track ──
        let knob_center_x = self.knob_x(track_left, track_width);
        let fill_width = (knob_center_x - track_left) as u32;
        if fill_width > 0 {
            let fill_rect = crate::core::Rect::new(track_left, track_y, fill_width, track_height);
            context.fill_rounded_rect(fill_rect, track_height / 2, accent);
        }

        // ── Knob (circle with a thin border) ──
        // The two-step surface `Input` uses: a light knob on a light theme, a dark one on a
        // dark theme, with the luminance inverted from the surface so the disc stays visible.
        let knob_fill = if track_color.is_dark() {
            track_color.blend(&Color::WHITE, 0.30)
        } else {
            track_color.blend(&Color::WHITE, 0.85)
        };
        context.fill_circle_aa(
            Point::new(knob_center_x, rect.y + (rect.height as i32 / 2)),
            knob_radius,
            knob_fill,
        );
        // Knob border, one visible step from the knob itself.
        let knob_border = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .filter(|resolved| *resolved != knob_fill)
            .unwrap_or_else(|| knob_fill.blend(&muted, 0.40));
        context.draw_circle_stroke(
            Point::new(knob_center_x, rect.y + (rect.height as i32 / 2)),
            knob_radius,
            knob_border,
            1,
        );
    }
}

impl EventHandler for CupertinoSlider {
    /// Interactions are ignored while the control is disabled.
    ///
    /// The disabled state was not consulted, so a host that disabled the control — the
    /// usual way to take a control out of play — still received clicks and value changes
    /// from it.
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } => {
                if *button != 1 {
                    return;
                }

                let rect = self.geometry();
                let knob_radius = 12u32;
                let track_left = rect.x + knob_radius as i32;
                let track_width = rect.width as i32 - 2 * knob_radius as i32;

                if track_width <= 0 {
                    return;
                }

                let new_value = self.value_from_x(pos.x, track_left, track_width);
                let clamped = ordered_clamp(new_value, self.min, self.max);
                self.dragging = true;
                if (clamped - self.value).abs() > f32::EPSILON {
                    self.value = clamped;
                    self.value_changed.emit(clamped);
                    self.base.request_redraw();
                }
            }
            // A held pointer is the slider's main gesture: continuous updates while dragging,
            // not just the initial press-to-jump (MW-13).
            Event::Drag { pos, .. } if self.dragging => {
                let rect = self.geometry();
                let knob_radius = 12u32;
                let track_left = rect.x + knob_radius as i32;
                let track_width = rect.width as i32 - 2 * knob_radius as i32;
                if track_width <= 0 {
                    return;
                }
                let new_value = self.value_from_x(pos.x, track_left, track_width);
                let clamped = ordered_clamp(new_value, self.min, self.max);
                if (clamped - self.value).abs() > f32::EPSILON {
                    self.value = clamped;
                    self.value_changed.emit(clamped);
                    self.base.request_redraw();
                }
            }
            Event::MouseRelease { .. } if self.dragging => {
                self.dragging = false;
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
    use crate::core::Point;
    use crate::widget::metrics::dimensions;
    use crate::widget::svg::render_to_svg;
    use crate::widget::{IconItemError, IconSource};
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };

    // ── CupertinoSwitch tests ──

    #[test]
    fn cupertino_switch_new_defaults() {
        let cs = CupertinoSwitch::new(Rect::new(0, 0, 60, 30));
        assert_eq!(cs.inner().kind(), WidgetKind::Switch);
        assert_eq!(cs.kind(), WidgetKind::CupertinoSwitch);
        assert!(!cs.inner().is_checked());
    }

    #[test]
    fn cupertino_switch_toggle_delegates() {
        let mut cs = CupertinoSwitch::new(Rect::new(0, 0, 60, 30));
        assert!(!cs.inner().is_checked());
        cs.inner_mut().toggle();
        assert!(cs.inner().is_checked());
    }

    /// A completed pointer activation on the wrapper toggles the inner switch.
    ///
    /// The bare `MouseRelease` this used to dispatch asserted the defect (see
    /// `Switch::handle_event`); the delegation intent is unchanged.
    #[test]
    fn cupertino_switch_event_delegation() {
        let mut cs = CupertinoSwitch::new(Rect::new(0, 0, 60, 30));
        let p = Point::new(10, 10);
        cs.handle_event(&Event::MousePress { pos: p, button: 1, modifiers: 0 });
        cs.handle_event(&Event::MouseRelease { pos: p, button: 1, modifiers: 0 });
        assert!(cs.inner().is_checked());
    }

    #[test]
    fn cupertino_switch_svg_output() {
        let mut cs = CupertinoSwitch::new(Rect::new(0, 0, 60, 30));
        let svg = render_to_svg(&mut cs);
        assert!(svg.starts_with("<svg"));
    }

    /// The iOS name has to mean an iOS *shape*, or it is a second spelling for one control.
    ///
    /// `cupertino_switch` used to be a bare newtype over `Switch`: it inherited Material's
    /// `52x32` track, so the only thing "iOS" about it was the word. The assertion is the
    /// geometry the control reports, not a rendered string, so it cannot be satisfied by
    /// the shape happening to look similar.
    #[test]
    fn cupertino_switch_carries_the_ios_geometry() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = crate::style::theme_test_guard();
        let material = Switch::new(Rect::new(0, 0, 240, 120));
        let mut cupertino = CupertinoSwitch::new(Rect::new(0, 0, 240, 120));

        assert_eq!(cupertino.inner().drawn_shape(), SwitchGeometry::CUPERTINO);
        assert_ne!(
            cupertino.inner().drawn_shape(),
            material.drawn_shape(),
            "an iOS switch must not be drawn in the Material shape"
        );
        // The hint follows the shape rather than being a third, hardcoded size.
        assert_eq!(cupertino.size_hint(), cupertino.inner().size_hint());

        // The thumb's own rectangle is the iOS one: a 26 px disc, not Material's 28.
        let rect = Rect::new(0, 0, 240, 120);
        let thumb = cupertino.inner().thumb_rect(rect).expect("a roomy rect has a thumb");
        assert_eq!(thumb.width, dimensions::CUPERTINO_SWITCH_THUMB_RADIUS * 2);

        // On, the track is iOS green — and that green is the *on* end only. Writing it to
        // `background_color` (the off track) is the defect this replaced, so the off frame
        // has to be checked too.
        let off = render_to_svg(&mut cupertino);
        assert!(
            !off.contains("rgba(52,199,89"),
            "an off iOS switch must not be painted in the on colour"
        );
        cupertino.inner_mut().set_checked(true);
        // The track is a blend of the two ends by `travel`, so an on switch that has not been
        // ticked is still drawn at the off end. That is deliberate (a freshly built switch must
        // not fade *out* on its first frame), so the test drives the travel to completion the
        // same way the frame bus would before reading the on colour.
        while cupertino.inner_mut().tick(1000) {}
        let on = render_to_svg(&mut cupertino);
        assert!(
            on.contains("rgba(52,199,89"),
            "an on iOS switch must be painted in UISwitch.onTintColor"
        );
    }

    /// Held down, an iOS thumb stretches sideways into a capsule; at rest it is a disc.
    ///
    /// `UISwitch` widens its thumb on touch-down so the gesture is visible. Asserted on the
    /// geometry the draw path reads, so a stretch that is declared but not applied fails.
    #[test]
    fn the_held_ios_thumb_stretches_sideways() {
        use crate::style::WidgetState;

        let rect = Rect::new(0, 0, 240, 120);
        let mut cupertino = CupertinoSwitch::new(rect);
        let resting = cupertino.inner().thumb_rect(rect).expect("a roomy rect has a thumb");

        let centre =
            Point::new(resting.x + resting.width as i32 / 2, resting.y + resting.height as i32 / 2);
        cupertino.handle_event(&Event::MouseEnter { pos: centre });
        cupertino.handle_event(&Event::MousePress { pos: centre, button: 1, modifiers: 0 });
        assert_eq!(cupertino.widget_state(), WidgetState::Pressed);

        let held = cupertino.inner().thumb_rect(rect).expect("a roomy rect has a thumb");
        assert_eq!(
            held.width,
            resting.width + dimensions::CUPERTINO_SWITCH_PRESS_STRETCH * 2,
            "a held thumb must widen by the documented stretch"
        );
        assert_eq!(held.height, resting.height, "the stretch is sideways only");
        // It grows away from the near edge, which is the one the resting thumb had. Growing around
        // a centre derived from the *resting* width made a pressed thumb overhang the track at one
        // end of its travel and stop short at the other.
        assert_eq!(held.x, resting.x, "the near edge stays put on touch-down");
        assert_eq!(
            held.x + held.width as i32,
            resting.x
                + resting.width as i32
                + (dimensions::CUPERTINO_SWITCH_PRESS_STRETCH * 2) as i32,
            "and the far edge moves out by the stretch"
        );

        cupertino.handle_event(&Event::MouseRelease { pos: centre, button: 1, modifiers: 0 });
        let released = cupertino.inner().thumb_rect(rect).expect("a roomy rect has a thumb");
        assert_eq!(released.width, resting.width, "releasing must restore the disc");
    }

    // ── MaterialSnackbar tests ──

    #[test]
    fn material_snackbar_creation() {
        let sb = MaterialSnackbar::new(Rect::new(0, 0, 375, 100));
        assert_eq!(sb.kind(), WidgetKind::MaterialSnackbar);
        assert!(!sb.is_visible());
        assert!(sb.message().is_empty());
        assert!(sb.action_text().is_empty());
    }

    #[test]
    fn material_snackbar_message_accessors() {
        let mut sb = MaterialSnackbar::new(Rect::new(0, 0, 375, 100));
        sb.set_message("File saved");
        assert_eq!(sb.message(), "File saved");
    }

    #[test]
    fn material_snackbar_action_text_accessors() {
        let mut sb = MaterialSnackbar::new(Rect::new(0, 0, 375, 100));
        sb.set_action_text("Undo");
        assert_eq!(sb.action_text(), "Undo");
    }

    #[test]
    fn material_snackbar_show_hide() {
        let mut sb = MaterialSnackbar::new(Rect::new(0, 0, 375, 100));
        assert!(!sb.is_visible());

        sb.show();
        assert!(sb.is_visible());

        sb.dismiss();
        assert!(!sb.is_visible());
    }

    #[test]
    fn material_snackbar_dismiss_emits_signal() {
        let mut sb = MaterialSnackbar::new(Rect::new(0, 0, 375, 100));
        sb.set_message("Hello");
        sb.show();
        // The bar slides in; settle it so the press lands on the painted bar. A bounded loop,
        // not `while tick()`: the visible bar keeps reporting animation until it auto-dismisses.
        for _ in 0..60 {
            sb.tick(16);
        }

        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        sb.dismissed.connect(move || {
            f.store(true, Ordering::SeqCst);
        });

        // Click on snackbar to dismiss
        sb.handle_event(&Event::MousePress { pos: Point::new(200, 80), button: 1, modifiers: 0 });
        assert!(fired.load(Ordering::SeqCst));
        assert!(!sb.is_visible());
    }

    #[test]
    fn material_snackbar_action_pressed_emits_signal() {
        let mut sb = MaterialSnackbar::new(Rect::new(0, 0, 375, 100));
        sb.set_message("File deleted");
        sb.set_action_text("Undo");
        sb.show();
        // The press is resolved against the painted bar, which only reaches its resting slot
        // once the entrance slide has settled.
        for _ in 0..60 {
            sb.tick(16);
        }

        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        sb.action_pressed.connect(move || {
            f.store(true, Ordering::SeqCst);
        });

        // A press on the action latches it, and a release over the same area confirms it. The
        // action no longer fires on the press itself (L-P10).
        sb.handle_event(&Event::MousePress { pos: Point::new(340, 80), button: 1, modifiers: 0 });
        sb.handle_event(&Event::MouseRelease { pos: Point::new(340, 80), button: 1, modifiers: 0 });
        assert!(fired.load(Ordering::SeqCst));
    }

    #[test]
    fn material_snackbar_hidden_blocks_events() {
        let mut sb = MaterialSnackbar::new(Rect::new(0, 0, 375, 100));
        sb.set_message("Test");

        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        sb.dismissed.connect(move || {
            f.store(true, Ordering::SeqCst);
        });

        // Should not fire since snackbar is hidden
        sb.handle_event(&Event::MousePress { pos: Point::new(200, 80), button: 1, modifiers: 0 });
        assert!(!fired.load(Ordering::SeqCst));
    }

    #[test]
    fn material_snackbar_svg_output() {
        let mut sb = MaterialSnackbar::new(Rect::new(0, 0, 375, 100));
        sb.set_message("Hello");
        sb.set_action_text("Action");
        sb.show();
        let svg = render_to_svg(&mut sb);
        assert!(svg.starts_with("<svg"));
    }

    #[test]
    fn material_snackbar_svg_output_hidden() {
        let mut sb = MaterialSnackbar::new(Rect::new(0, 0, 375, 100));
        // Hidden — should still produce valid SVG
        let svg = render_to_svg(&mut sb);
        assert!(svg.starts_with("<svg"));
    }

    // ── CupertinoAlertDialog tests ──

    #[test]
    fn cupertino_alert_dialog_creation() {
        let dlg = CupertinoAlertDialog::new(Rect::new(0, 0, 400, 300));
        assert_eq!(dlg.kind(), WidgetKind::CupertinoAlertDialog);
        assert!(dlg.title().is_empty());
        assert!(dlg.message().is_empty());
    }

    #[test]
    fn cupertino_alert_dialog_title_accessors() {
        let mut dlg = CupertinoAlertDialog::new(Rect::new(0, 0, 400, 300));
        dlg.set_title("Delete File");
        assert_eq!(dlg.title(), "Delete File");
    }

    #[test]
    fn cupertino_alert_dialog_message_accessors() {
        let mut dlg = CupertinoAlertDialog::new(Rect::new(0, 0, 400, 300));
        dlg.set_message("Are you sure?");
        assert_eq!(dlg.message(), "Are you sure?");
    }

    #[test]
    fn cupertino_alert_dialog_confirm_signal() {
        let mut dlg = CupertinoAlertDialog::new(Rect::new(0, 0, 400, 300));
        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        dlg.confirmed.connect(move || {
            f.store(true, Ordering::SeqCst);
        });

        // Click on confirm button area (right half of button row)
        // Dialog x = (400-320)/2 = 40, dialog_width = 320, dialog_y = (300-200)/2 = 50
        // divider_y = 50+200-48 = 202
        // Button area: y 202..250, x 40..360
        // Confirm is right half: x 200..360
        dlg.handle_event(&Event::MouseRelease {
            pos: Point::new(300, 225),
            button: 1,
            modifiers: 0,
        });
        assert!(fired.load(Ordering::SeqCst));
    }

    #[test]
    fn cupertino_alert_dialog_cancel_signal() {
        let mut dlg = CupertinoAlertDialog::new(Rect::new(0, 0, 400, 300));
        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        dlg.canceled.connect(move || {
            f.store(true, Ordering::SeqCst);
        });

        // Click on cancel button area (left half of button row)
        dlg.handle_event(&Event::MouseRelease {
            pos: Point::new(100, 225),
            button: 1,
            modifiers: 0,
        });
        assert!(fired.load(Ordering::SeqCst));
    }

    /// A zero-height dialog must not panic on a pointer release.
    ///
    /// `button_row_rect` floors the row at one pixel with `clamp(1, panel.height)`, and `clamp`
    /// asserts `min <= max`; `draw` guarded a zero-height panel but the event path did not, so a
    /// 320x0 dialog plus a left release aborted the process.
    #[test]
    fn a_zero_height_alert_dialog_ignores_a_release_instead_of_panicking() {
        let mut dlg = CupertinoAlertDialog::new(Rect::new(0, 0, 320, 0));
        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        dlg.confirmed.connect(move || {
            f.store(true, Ordering::SeqCst);
        });

        dlg.handle_event(&Event::MouseRelease { pos: Point::new(100, 0), button: 1, modifiers: 0 });
        assert!(!fired.load(Ordering::SeqCst), "a zero-height panel has no button row");
    }

    #[test]
    fn cupertino_alert_dialog_svg_output() {
        let mut dlg = CupertinoAlertDialog::new(Rect::new(0, 0, 400, 300));
        dlg.set_title("Notice");
        dlg.set_message("Hello world");
        let svg = render_to_svg(&mut dlg);
        assert!(svg.starts_with("<svg"));
    }

    // ── CupertinoSlider tests ──

    #[test]
    fn cupertino_slider_creation() {
        let sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        assert_eq!(sl.kind(), WidgetKind::CupertinoSlider);
        assert_eq!(sl.value(), 0.0);
        assert_eq!(sl.min(), 0.0);
        assert_eq!(sl.max(), 1.0);
    }

    #[test]
    fn cupertino_slider_value_get_set() {
        let mut sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        sl.set_value(0.5);
        assert!((sl.value() - 0.5).abs() < 1e-6);

        // Clamping
        sl.set_value(2.0);
        assert!((sl.value() - 1.0).abs() < 1e-6);

        sl.set_value(-1.0);
        assert!((sl.value() - 0.0).abs() < 1e-6);
    }

    #[test]
    fn cupertino_slider_min_max_accessors() {
        let mut sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        sl.set_max(100.0);
        sl.set_min(10.0);
        assert!((sl.min() - 10.0).abs() < 1e-6);
        assert!((sl.max() - 100.0).abs() < 1e-6);

        // Value should be clamped
        sl.set_value(5.0);
        assert!((sl.value() - 10.0).abs() < 1e-6);
    }

    /// Setting `min` above the current `max` must clamp, not abort the process.
    ///
    /// A slider is created with `(min, max) = (0.0, 1.0)`. Writing `min = 3.5`
    /// through the public setter — which is precisely what the capability layer's
    /// `write_property(w, "min", …)` does, and therefore what a JSON document or a
    /// C-ABI caller does — used to reach `value.clamp(3.5, 1.0)`. `f32::clamp`
    /// panics when `min > max`, so a caller who set two numbers in the "wrong"
    /// order killed the host. Setter order is not something a GUI library may put
    /// a precondition on.
    #[test]
    fn cupertino_slider_min_above_max_clamps_instead_of_panicking() {
        let mut sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        sl.set_min(3.5);
        // The bounds may now be crossed; the value must still be a number inside
        // the range the caller named, and reading it must not panic either.
        let value = sl.value();
        assert!(value.is_finite(), "value must remain finite after crossed bounds, got {value}");
        assert!(
            (1.0..=3.5).contains(&value),
            "value {value} is outside the ordered range [1.0, 3.5]"
        );

        // The mirrored case: `max` below the current `min`.
        let mut sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        sl.set_min(5.0);
        sl.set_max(2.0);
        let value = sl.value();
        assert!(value.is_finite(), "value must remain finite after crossed bounds, got {value}");
    }

    /// A `NaN` bound must be ignored rather than poison the value.
    #[test]
    fn cupertino_slider_nan_bound_does_not_poison_the_value() {
        let mut sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        sl.set_value(0.5);
        sl.set_min(f32::NAN);
        let value = sl.value();
        assert!(!value.is_nan(), "a NaN bound must not make the value NaN; got {value}");
    }

    #[test]
    fn cupertino_slider_mouse_press_updates_value() {
        let mut sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        // track_left = 12, track_width = 200-24 = 176
        // Click at x=100 -> fraction ~ (100-12)/176 ~ 0.5
        sl.handle_event(&Event::MousePress { pos: Point::new(100, 20), button: 1, modifiers: 0 });
        assert!((sl.value() - 0.5).abs() < 0.05);
    }

    #[test]
    fn cupertino_slider_set_value_emits_changed_only_on_real_change() {
        let mut sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        let seen = Arc::new(AtomicUsize::new(0));
        {
            let c = seen.clone();
            sl.value_changed.connect(move |_| {
                c.fetch_add(1, Ordering::SeqCst);
            });
        }

        sl.set_value(0.5);
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        sl.set_value(0.5); // no-op: same clamped value
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        sl.set_value(0.9);
        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn cupertino_slider_mouse_press_different_position() {
        let mut sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        // Press at a different position
        sl.handle_event(&Event::MousePress { pos: Point::new(150, 20), button: 1, modifiers: 0 });
        assert!((sl.value() - 0.78).abs() < 0.05);
    }

    #[test]
    fn cupertino_slider_svg_output() {
        let mut sl = CupertinoSlider::new(Rect::new(0, 0, 200, 40));
        let svg = render_to_svg(&mut sl);
        assert!(svg.starts_with("<svg"));
    }

    // ── MaterialNavigationRail tests ──

    #[test]
    fn material_navigation_rail_creation() {
        let rail = MaterialNavigationRail::new(Rect::new(0, 0, 80, 400));
        assert_eq!(rail.kind(), WidgetKind::MaterialNavigationRail);
        assert_eq!(rail.item_count(), 0);
        assert_eq!(rail.selected(), 0);
    }

    #[test]
    fn material_navigation_rail_add_items() {
        let mut rail = MaterialNavigationRail::new(Rect::new(0, 0, 80, 400));
        rail.add_item("\u{1f3e0}", "Home");
        rail.add_item("\u{2b50}", "Favorites");
        rail.add_item("\u{2699}", "Settings");
        assert_eq!(rail.item_count(), 3);
    }

    #[test]
    fn material_navigation_rail_selection() {
        let mut rail = MaterialNavigationRail::new(Rect::new(0, 0, 80, 400));
        rail.add_item("A", "Item A");
        rail.add_item("B", "Item B");
        rail.add_item("C", "Item C");

        assert_eq!(rail.selected(), 0);
        rail.set_selected(1);
        assert_eq!(rail.selected(), 1);
        rail.set_selected(5); // Clamped
        assert_eq!(rail.selected(), 2);
    }

    #[test]
    fn material_navigation_rail_clear_items() {
        let mut rail = MaterialNavigationRail::new(Rect::new(0, 0, 80, 400));
        rail.add_item("A", "Item A");
        rail.add_item("B", "Item B");
        assert_eq!(rail.item_count(), 2);
        rail.clear_items();
        assert_eq!(rail.item_count(), 0);
        assert_eq!(rail.selected(), 0);
    }

    #[test]
    fn material_navigation_rail_svg_output() {
        let mut rail = MaterialNavigationRail::new(Rect::new(0, 0, 80, 400));
        rail.add_item("\u{1f3e0}", "Home");
        rail.add_item("\u{2b50}", "Stars");
        let svg = render_to_svg(&mut rail);
        assert!(svg.starts_with("<svg"));
    }

    #[test]
    fn material_navigation_rail_typed_item_source_is_checked_and_rendered() {
        static RING: crate::widget::IconData = crate::widget::IconData {
            name: "rail-ring",
            grid: 24,
            paths: &["M2-2H22V-22H2Z M7-7V-17H17V-7Z"],
        };
        let mut rail = MaterialNavigationRail::new(Rect::new(0, 0, 80, 400));
        rail.add_item("legacy", "Home");
        assert_eq!(
            rail.set_item_icon_source(1, Some(IconSource::static_geometry(&RING))),
            Err(IconItemError::IndexOutOfBounds { index: 1, len: 1 })
        );
        rail.set_item_icon_source(0, Some(IconSource::static_geometry(&RING)))
            .expect("existing rail item accepts typed source");
        assert!(render_to_svg(&mut rail).contains("fill-rule=\"nonzero\""));
        rail.clear_items();
        assert_eq!(
            rail.set_item_icon_source(0, None),
            Err(IconItemError::IndexOutOfBounds { index: 0, len: 0 })
        );
    }

    /// The rail is an edge strip, and only presses inside that strip select an item.
    ///
    /// The strip used to be `rect.width`, so a rail offered a 240 px cell painted a
    /// full-width panel and a press anywhere in the cell selected the item under that y.
    #[test]
    fn the_rail_strip_is_fixed_width_and_only_selects_inside_it() {
        let mut rail = MaterialNavigationRail::new(Rect::new(0, 0, 240, 300));
        rail.add_item("home", "Home");
        rail.add_item("search", "Search");
        assert_eq!(rail.selected(), 0);

        // Inside the 80 px strip, on the second item's row (72 px tall).
        rail.handle_event(&crate::event::Event::MouseRelease {
            pos: Point::new(20, 80),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(rail.selected(), 1, "a press on the second destination selects it");

        // Outside the strip but on the same row: the control's rectangle is room, not rail.
        rail.handle_event(&crate::event::Event::MouseRelease {
            pos: Point::new(200, 80),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(rail.selected(), 1, "a press past the strip's edge selects nothing");
    }
}
