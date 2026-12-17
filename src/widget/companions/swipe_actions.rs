// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `SwipeActions` — a multi-action background for a swiped row (COMP-A03).
//!
//! `SwipeToDismiss` reveals one label per side. The reference toolkit's swiped rows reveal
//! several actions per side ("delete", "pin", "mark"), each with its own colour and icon,
//! appearing in order as the row travels. This companion owns that arrangement: the host
//! feeds it the row's offset and draws it behind the content, and it reports which action a
//! release landed on.

use crate::compat::{String, ToString, Vec};
use crate::core::{Color, Font, HorizontalAlignment, Point, Rect, Size};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::Signal1;
use crate::widget::capability::coercion::expect_u32;
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::{
    RecordField, RecordList, RecordSchema, RecordValue, WidgetProperties,
};
use crate::widget::metrics::role_font;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_draw_bridge, impl_widget_property_hooks, property_names_of};

use super::helpers::expect_color;
#[cfg(test)]
use crate::widget::input_widgets::input_companions::swipe_kernel::SwipeCommit;
use crate::widget::input_widgets::input_companions::swipe_kernel::SwipeKernel;

/// Which side of the row an action belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwipeSide {
    /// Revealed by swiping toward the trailing edge (a positive offset).
    Leading,
    /// Revealed by swiping toward the leading edge (a negative offset).
    Trailing,
}

impl SwipeSide {
    /// The published token.
    pub fn as_str(self) -> &'static str {
        match self {
            SwipeSide::Leading => "leading",
            SwipeSide::Trailing => "trailing",
        }
    }

    /// Parses the published token.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "leading" => SwipeSide::Leading,
            "trailing" => SwipeSide::Trailing,
            _ => return None,
        })
    }
}

/// One action revealed behind a swiped row.
#[derive(Debug, Clone, PartialEq)]
pub struct SwipeAction {
    /// The action's label.
    pub text: String,
    /// An optional icon token.
    pub icon: Option<String>,
    /// An optional fill, overriding the semantic destructive red.
    pub fill: Option<Color>,
}

impl SwipeAction {
    /// Creates an action with the default (destructive) fill.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), icon: None, fill: None }
    }

    /// Adds an icon token.
    pub fn with_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets the fill colour.
    pub fn with_fill(mut self, fill: Color) -> Self {
        self.fill = Some(fill);
        self
    }
}

/// One row of the `leading_actions` / `trailing_actions` records properties: an action's label,
/// optional icon token and optional fill override.
///
/// The reveal order is the order of the list on its side, so a write that reorders rows moves the
/// activation index with it.
pub const SWIPE_ACTION_SCHEMA: RecordSchema = RecordSchema {
    fields: &[
        RecordField::required("text", crate::widget::capability::PropertyValueKind::String),
        RecordField::optional("icon", crate::widget::capability::PropertyValueKind::String),
        RecordField::optional("fill", crate::widget::capability::PropertyValueKind::Color),
    ],
    // An action has no id of its own: the background addresses actions by side and index, and two
    // actions may carry the same text. `text` is named as the nominal identity so the records
    // validator has a field to read, with uniqueness and non-emptiness explicitly **not** claimed.
    id_field: "text",
    ids_unique: false,
    ids_required: false,
};

/// Horizontal/vertical padding inside one action cell, in logical pixels.
const ACTION_PADDING: u32 = 4;
/// Gap between an action's icon and its label, in logical pixels.
const ACTION_ICON_GAP: u32 = 4;
/// Minimum vertical breathing room for a stacked icon+label block.
const ACTION_STACK_PADDING: u32 = 4;

/// The ink painted over an action cell filled with `fill`.
///
/// Swipe action cells are saturated chips: white is what the action's own glyph reads as on
/// every platform's swipe row, and black is kept only for pale fills where white would wash
/// out below a 3:1 contrast ratio.
pub(crate) fn action_ink(fill: Color) -> Color {
    if fill.contrast_ratio(Color::WHITE) >= 3.0 {
        Color::WHITE
    } else {
        fill.contrast_color()
    }
}

/// The icon and label boxes inside one action cell.
///
/// Returns `(icon_rect, label_rect)`. When an icon is present and the cell is tall enough the
/// icon sits above the label; a short cell falls back to a side-by-side layout. Both boxes are
/// clamped to `rect`, so no content leaves the revealed band.
fn action_content_rects(
    rect: Rect,
    icon_side: Option<u32>,
    line_height: u32,
) -> (Option<Rect>, Rect) {
    let line_height = line_height.max(1);
    let Some(side) = icon_side.filter(|side| *side > 0) else {
        let y = rect.y + (rect.height.saturating_sub(line_height) / 2) as i32;
        let label = Rect::new(
            rect.x + ACTION_PADDING as i32,
            y,
            rect.width.saturating_sub(ACTION_PADDING * 2),
            line_height,
        );
        return (None, label);
    };
    let side = side.min(rect.width).min(rect.height).max(1);
    let stack = side.saturating_add(ACTION_ICON_GAP).saturating_add(line_height);
    if rect.height >= stack.saturating_add(ACTION_STACK_PADDING) {
        let top = rect.y + (rect.height.saturating_sub(stack) / 2) as i32;
        let icon =
            Rect::new(rect.x + (rect.width.saturating_sub(side) / 2) as i32, top, side, side);
        let label = Rect::new(
            rect.x + ACTION_PADDING as i32,
            top + side as i32 + ACTION_ICON_GAP as i32,
            rect.width.saturating_sub(ACTION_PADDING * 2),
            line_height,
        );
        (Some(icon), label)
    } else {
        let icon_x = rect.x + ACTION_PADDING as i32;
        let icon_y = rect.y + (rect.height.saturating_sub(side) / 2) as i32;
        let icon = Rect::new(icon_x, icon_y, side, side);
        let label_x = icon_x + side as i32 + ACTION_ICON_GAP as i32;
        let label_end = rect.x + rect.width as i32 - ACTION_PADDING as i32;
        let label_width = (label_end - label_x).max(0) as u32;
        let label_y = rect.y + (rect.height.saturating_sub(line_height) / 2) as i32;
        (Some(icon), Rect::new(label_x, label_y, label_width, line_height))
    }
}

/// The multi-action background painted behind a swiped row.
pub struct SwipeActions {
    base: BaseWidget,
    leading_actions: Vec<SwipeAction>,
    trailing_actions: Vec<SwipeAction>,
    max_reveal_width: u32,
    icon_side: u32,
    /// The row's current horizontal offset, set by the host.
    offset: f32,
    /// The shared swipe model: its threshold is the span the reveal band covers.
    ///
    /// The band and the gesture are the same measurement. "The whole action set is exposed"
    /// and "the row would dismiss" are both `|offset| >= span`, so this companion runs the
    /// same distance/damping/progress rule `SwipeToDismiss` runs instead of a second copy
    /// (COMP-A03). Geometry is still derived from `max_reveal_width` directly, so the painted
    /// boxes are unchanged.
    gesture: SwipeKernel,
    /// Emitted with the side and index of the action a press landed on.
    pub action_triggered: Signal1<(SwipeSide, usize)>,
}

impl Default for SwipeActions {
    fn default() -> Self {
        Self::new()
    }
}

impl SwipeActions {
    /// Creates an empty background. The host sets its geometry through [`Widget::set_geometry`].
    pub fn new() -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::SwipeActions, Rect::new(0, 0, 0, 0), "SwipeActions"),
            leading_actions: Vec::new(),
            trailing_actions: Vec::new(),
            max_reveal_width: 240,
            icon_side: 18,
            offset: 0.0,
            gesture: SwipeKernel::new(240.0),
            action_triggered: Signal1::new(),
        }
    }

    /// Replaces the leading-side actions.
    pub fn set_leading_actions(&mut self, actions: Vec<SwipeAction>) {
        self.leading_actions = actions;
        self.base.request_redraw();
    }

    /// Returns the leading-side actions.
    pub fn leading_actions(&self) -> &[SwipeAction] {
        &self.leading_actions
    }

    /// Replaces the trailing-side actions.
    pub fn set_trailing_actions(&mut self, actions: Vec<SwipeAction>) {
        self.trailing_actions = actions;
        self.base.request_redraw();
    }

    /// Returns the trailing-side actions.
    pub fn trailing_actions(&self) -> &[SwipeAction] {
        &self.trailing_actions
    }

    /// The furthest either side may be revealed.
    pub fn max_reveal_width(&self) -> u32 {
        self.max_reveal_width
    }

    /// Sets the furthest either side may be revealed.
    pub fn set_max_reveal_width(&mut self, width: u32) {
        if self.max_reveal_width == width {
            return;
        }
        self.max_reveal_width = width;
        self.gesture.set_threshold(width as f32);
        self.base.request_redraw();
    }

    /// The commit decision a release at `offset` with `velocity` makes.
    ///
    /// This is the same rule `SwipeToDismiss` applies, over the same kernel: the reveal span is
    /// this companion's threshold, so a drag that would expose the whole action set reports
    /// [`SwipeCommit::Commit`] here exactly when it would dismiss there. Test-only because the
    /// companion draws a host-owned offset rather than owning a release of its own; the paint
    /// path consumes the kernel's reveal/progress above.
    #[cfg(test)]
    pub(crate) fn gesture_decision(&self, offset: f32, velocity: f32) -> SwipeCommit {
        self.gesture.decision(offset, velocity)
    }

    /// The threshold this companion's gesture commits at, in pixels.
    #[cfg(test)]
    pub(crate) fn gesture_threshold(&self) -> f32 {
        self.gesture.threshold()
    }

    /// The square side of an action's icon.
    pub fn icon_side(&self) -> u32 {
        self.icon_side
    }

    /// Sets the square side of an action's icon.
    pub fn set_icon_side(&mut self, side: u32) {
        if self.icon_side == side {
            return;
        }
        self.icon_side = side;
        self.base.request_redraw();
    }

    /// Reports the row's current offset so the revealed boxes follow the gesture.
    pub fn set_offset(&mut self, offset: f32) {
        if !offset.is_finite() || (self.offset - offset).abs() < f32::EPSILON {
            return;
        }
        self.offset = offset;
        self.base.request_redraw();
    }

    /// The row's current offset.
    pub fn offset(&self) -> f32 {
        self.offset
    }

    /// The revealed box of `index` on `side`, or `None` when the offset has not uncovered it.
    pub fn action_rect(&self, side: SwipeSide, index: usize) -> Option<Rect> {
        self.action_rect_at(side, index, self.offset)
    }

    /// The action under `pos` for a given offset, or `None`.
    ///
    /// Taking the offset as an argument lets a host hit-test the release position against the
    /// same arithmetic a later `set_offset` will draw with.
    pub fn action_at(&self, offset: f32, pos: Point) -> Option<(SwipeSide, usize)> {
        for side in [SwipeSide::Leading, SwipeSide::Trailing] {
            let actions = self.actions_for(side);
            for index in 0..actions.len() {
                if self
                    .action_rect_at(side, index, offset)
                    .is_some_and(|rect| rect.contains_point(pos))
                {
                    return Some((side, index));
                }
            }
        }
        None
    }

    /// The actions for `side`.
    fn actions_for(&self, side: SwipeSide) -> &[SwipeAction] {
        match side {
            SwipeSide::Leading => &self.leading_actions,
            SwipeSide::Trailing => &self.trailing_actions,
        }
    }

    /// The width one action claims on `side`.
    fn action_width(&self, side: SwipeSide) -> u32 {
        let count = self.actions_for(side).len().max(1) as u32;
        (self.max_reveal_width / count).max(1)
    }

    /// The box of `index` at `offset`, clipped to what the offset has revealed.
    fn action_rect_at(&self, side: SwipeSide, index: usize, offset: f32) -> Option<Rect> {
        let actions = self.actions_for(side);
        if index >= actions.len() {
            return None;
        }
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return None;
        }
        let width = self.action_width(side);
        // The reveal band is the shared kernel's clamped travel: the host may report an offset
        // past `max_reveal_width` (an over-drag), and the kernel states that the band stops at
        // its span. The extra `.min` keeps a degenerate span of zero revealing nothing, which is
        // what the pre-kernel arithmetic did (the kernel itself clamps its threshold to 1 px).
        let reveal = match side {
            SwipeSide::Leading => self.gesture.reveal(offset, true),
            SwipeSide::Trailing => self.gesture.reveal(offset, false),
        }
        .min(self.max_reveal_width as f32) as u32;
        let consumed = (index as u32).saturating_mul(width);
        if reveal <= consumed {
            return None;
        }
        let visible = (reveal - consumed).min(width);
        let x = match side {
            SwipeSide::Leading => rect.x + consumed as i32,
            SwipeSide::Trailing => rect.x + rect.width as i32 - (consumed + visible) as i32,
        };
        Some(Rect::new(x, rect.y, visible, rect.height))
    }

    /// The fill an action is painted with, given the side's resolved default.
    fn fill_of(&self, action: &SwipeAction, default_fill: Color) -> Color {
        action.fill.unwrap_or(default_fill)
    }

    /// Paints one action's icon and label inside its revealed cell.
    fn draw_action_content(
        &self,
        context: &mut RenderContext,
        rect: Rect,
        action: &SwipeAction,
        fill: Color,
        font: &Font,
    ) {
        let ink = action_ink(fill);
        let line = context.text_line(rect, font);
        let icon_side = action.icon.as_ref().map(|_| self.icon_side);
        let (icon_rect, label_rect) = action_content_rects(rect, icon_side, line.height);
        if let (Some(icon), Some(icon_rect)) = (action.icon.as_deref(), icon_rect) {
            if icon_rect.width > 0
                && icon_rect.height > 0
                && !crate::widget::draw_icon_named(context, icon_rect, ink, icon)
            {
                let icon_line = context.text_line(icon_rect, font);
                context.draw_text_fitted_ellipsis(
                    Rect::new(icon_rect.x, icon_line.y, icon_rect.width, icon_line.height.max(1)),
                    icon,
                    font,
                    ink,
                    HorizontalAlignment::Center,
                );
            }
        }
        if label_rect.width > 0 && label_rect.height > 0 && !action.text.is_empty() {
            context.draw_text_fitted_ellipsis(
                label_rect,
                &action.text,
                font,
                ink,
                HorizontalAlignment::Center,
            );
        }
    }

    /// Paints one side's revealed actions.
    fn draw_side(&self, context: &mut RenderContext, side: SwipeSide) {
        let actions = self.actions_for(side);
        if actions.is_empty() {
            return;
        }
        // Resolve the destructive default once per side rather than per action field (W10-15).
        let default_fill = crate::style::semantic_color(crate::style::SemanticColor::Error)
            .unwrap_or(Color::rgba(255, 59, 48, 255));
        let style = self.base.style();
        let font = role_font(style, 14.0);
        let corner = style.resolved_corner_radii();
        // The band sits behind the row, so its outer edge shares the row's corner radius while
        // its inner edge stays square where the action cells meet.
        let outer = match side {
            SwipeSide::Leading => [corner.top_left, 0, 0, corner.bottom_left],
            SwipeSide::Trailing => [0, corner.top_right, corner.bottom_right, 0],
        };
        for (index, action) in actions.iter().enumerate() {
            let Some(rect) = self.action_rect(side, index) else {
                continue;
            };
            if rect.width == 0 || rect.height == 0 {
                continue;
            }
            let fill = self.fill_of(action, default_fill);
            context.fill_rounded_rect_corners(rect, if index == 0 { outer } else { [0; 4] }, fill);
            // A hairline between adjacent actions keeps two same-coloured cells apart without a
            // second palette colour.
            if index > 0 && rect.width > 1 {
                let x = match side {
                    SwipeSide::Leading => rect.x,
                    SwipeSide::Trailing => rect.x + rect.width as i32 - 1,
                };
                let inset = (rect.height / 6).max(2);
                let height = rect.height.saturating_sub(inset * 2).max(1);
                context.fill_rect(
                    Rect::new(x, rect.y + inset as i32, 1, height),
                    fill.blend(&Color::BLACK, 0.18),
                );
            }
            self.draw_action_content(context, rect, action, fill, &font);
        }
    }
}

impl EventHandler for SwipeActions {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button: 1, .. } => {
                if let Some((side, index)) = self.action_at(self.offset, *pos) {
                    self.action_triggered.emit((side, index));
                }
            }
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => {
                // Arm the contact only when it lands on an exposed action, mirroring the
                // pressed tracking the touch family keeps in the base interaction state.
                self.base.set_pressed(self.action_at(self.offset, *pos).is_some());
            }
            #[cfg(feature = "touch")]
            Event::TouchEnd { pos, .. } => {
                let armed = self.base.is_pressed();
                self.base.set_pressed(false);
                if armed {
                    if let Some((side, index)) = self.action_at(self.offset, *pos) {
                        self.action_triggered.emit((side, index));
                    }
                }
            }
            #[cfg(feature = "touch")]
            event if crate::event::translator::is_touch_cancel(event) => {
                // A withdrawn contact clears the latch without triggering an action.
                self.base.set_pressed(false);
            }
            _ => {}
        }
    }
}

impl Draw for SwipeActions {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        // The background is chrome: it only occupies the revealed band, so an unswiped row is
        // left untouched (the row's own content paints over the same rectangle).
        if self.offset > 0.0 {
            self.draw_side(context, SwipeSide::Leading);
        } else if self.offset < 0.0 {
            self.draw_side(context, SwipeSide::Trailing);
        }
        // The layer paints action bands but no interaction state of its own, so the shared hover
        // layer answers the pointer (W5-04). It goes over the whole rect because an unswiped row
        // leaves that rect to the row's own content, which this layer sits behind.
        self.base.paint_hover_wash(context, rect);
        // Last, so the veil covers the action bands and the hover wash alike (W10-03).
        self.base.paint_disabled_veil(context, rect);
    }
}

impl Widget for SwipeActions {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn set_state_theme_hook(&mut self) {
        crate::style::reapply_active_theme_state(self);
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn size_hint(&self) -> Size {
        Size::new(self.max_reveal_width, 48)
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        match name {
            "action_triggered" => {
                Some(EventSignalRef::mapped("action_triggered", &self.action_triggered, |value| {
                    CapabilityValue::Tuple(Vec::from([
                        CapabilityValue::String(value.0.as_str().to_string()),
                        CapabilityValue::UInt(value.1 as u64),
                    ]))
                }))
            }
            _ => None,
        }
    }
}

/// One row of [`SWIPE_ACTION_SCHEMA`].
fn swipe_action_record(action: &SwipeAction) -> RecordValue {
    let mut record = RecordValue::new().with("text", CapabilityValue::String(action.text.clone()));
    if let Some(icon) = action.icon.as_deref() {
        record = record.with("icon", CapabilityValue::String(icon.to_string()));
    }
    if let Some(fill) = action.fill {
        record = record.with("fill", CapabilityValue::Color(fill));
    }
    record
}

/// Decodes one action list write into rows.
///
/// The whole list is decoded before the setter runs, so a refused row leaves the background
/// unchanged.
fn swipe_actions_from_records(
    list: &RecordList,
) -> Result<Vec<SwipeAction>, CapabilityAccessError> {
    let mut actions = Vec::with_capacity(list.items().len());
    for record in list.items() {
        let text = match record.get("text") {
            Some(CapabilityValue::String(text)) => text.clone(),
            _ => return Err(CapabilityAccessError::TypeMismatch),
        };
        let icon = match record.get("icon") {
            None | Some(CapabilityValue::Null) => None,
            Some(CapabilityValue::String(icon)) => Some(icon.clone()),
            Some(_) => return Err(CapabilityAccessError::TypeMismatch),
        };
        // An omitted fill keeps the default destructive red `SwipeAction::new` uses.
        let fill = match record.get("fill") {
            None | Some(CapabilityValue::Null) => None,
            Some(other) => Some(expect_color(other.clone())?),
        };
        actions.push(SwipeAction { text, icon, fill });
    }
    Ok(actions)
}

impl WidgetProperties for SwipeActions {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "leading_actions" => Ok(CapabilityValue::Records(RecordList::from_items(
                &SWIPE_ACTION_SCHEMA,
                self.leading_actions.iter().map(swipe_action_record).collect(),
            ))),
            "trailing_actions" => Ok(CapabilityValue::Records(RecordList::from_items(
                &SWIPE_ACTION_SCHEMA,
                self.trailing_actions.iter().map(swipe_action_record).collect(),
            ))),
            "max_reveal_width" => Ok(CapabilityValue::UInt(self.max_reveal_width as u64)),
            "icon_side" => Ok(CapabilityValue::UInt(self.icon_side as u64)),
            "offset" => Ok(CapabilityValue::Float(f64::from(self.offset))),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "max_reveal_width" => {
                self.set_max_reveal_width(expect_u32(value)?);
                Ok(())
            }
            "icon_side" => {
                self.set_icon_side(expect_u32(value)?);
                Ok(())
            }
            "leading_actions" => {
                let CapabilityValue::Records(list) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                list.validate_against(&SWIPE_ACTION_SCHEMA).map_err(|violation| {
                    log::warn!("swipe_actions.leading_actions refused: {violation}");
                    CapabilityAccessError::ConstraintViolation {
                        property: crate::compat::String::from("leading_actions"),
                        reason: crate::compat::format!("{violation}"),
                    }
                })?;
                self.set_leading_actions(swipe_actions_from_records(&list)?);
                Ok(())
            }
            "trailing_actions" => {
                let CapabilityValue::Records(list) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                list.validate_against(&SWIPE_ACTION_SCHEMA).map_err(|violation| {
                    log::warn!("swipe_actions.trailing_actions refused: {violation}");
                    CapabilityAccessError::ConstraintViolation {
                        property: crate::compat::String::from("trailing_actions"),
                        reason: crate::compat::format!("{violation}"),
                    }
                })?;
                self.set_trailing_actions(swipe_actions_from_records(&list)?);
                Ok(())
            }
            "offset" => {
                let CapabilityValue::Float(offset) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_offset(offset as f32);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "leading_actions",
            "trailing_actions",
            "max_reveal_width",
            "icon_side",
            "offset",
            BASE_PROPERTY_NAMES
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn actions() -> SwipeActions {
        let mut actions = SwipeActions::new();
        actions.set_geometry(Rect::new(0, 0, 300, 60));
        actions.set_max_reveal_width(200);
        actions.set_trailing_actions(vec![SwipeAction::new("Delete"), SwipeAction::new("Pin")]);
        actions.set_leading_actions(vec![SwipeAction::new("Archive")]);
        actions
    }

    #[test]
    fn the_offset_reveals_actions_in_order() {
        let mut actions = actions();
        actions.set_offset(-50.0);
        assert!(actions.action_rect(SwipeSide::Trailing, 0).is_some());
        assert!(actions.action_rect(SwipeSide::Trailing, 1).is_none());
        actions.set_offset(-200.0);
        assert!(actions.action_rect(SwipeSide::Trailing, 1).is_some());
        assert!(actions.action_rect(SwipeSide::Leading, 0).is_none());
        actions.set_offset(20.0);
        assert!(actions.action_rect(SwipeSide::Leading, 0).is_some());
    }

    #[test]
    fn a_press_reports_the_action_under_it() {
        let mut actions = actions();
        actions.set_offset(-200.0);
        let rect = actions.action_rect(SwipeSide::Trailing, 1).expect("second action");
        let pos = Point::new(rect.x + rect.width as i32 / 2, rect.y + 4);
        assert_eq!(actions.action_at(-200.0, pos), Some((SwipeSide::Trailing, 1)));
        let fired = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&fired);
        actions.action_triggered.connect(move |value| sink.lock().unwrap().push(*value));
        actions.handle_event(&Event::MousePress { pos, button: 1, modifiers: 0 });
        assert_eq!(*fired.lock().unwrap(), vec![(SwipeSide::Trailing, 1)]);
    }

    #[cfg(feature = "touch")]
    #[test]
    fn a_touch_tap_reports_the_action_under_it() {
        let mut actions = actions();
        actions.set_offset(-200.0);
        let rect = actions.action_rect(SwipeSide::Trailing, 1).expect("second action");
        let pos = Point::new(rect.x + rect.width as i32 / 2, rect.y + 4);
        let fired = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&fired);
        actions.action_triggered.connect(move |value| sink.lock().unwrap().push(*value));
        actions.handle_event(&Event::TouchBegin { pos, touch_id: 0 });
        assert!(fired.lock().unwrap().is_empty(), "a touch reports on release, not press");
        actions.handle_event(&Event::TouchEnd { pos, touch_id: 0 });
        assert_eq!(*fired.lock().unwrap(), vec![(SwipeSide::Trailing, 1)]);
        actions.handle_event(&Event::TouchEnd { pos, touch_id: 0 });
        assert_eq!(fired.lock().unwrap().len(), 1, "a repeated end without a begin is ignored");
    }

    #[cfg(feature = "touch")]
    #[test]
    fn a_cancelled_touch_does_not_report_an_action() {
        let mut actions = actions();
        actions.set_offset(-200.0);
        let rect = actions.action_rect(SwipeSide::Trailing, 0).expect("first action");
        let pos = Point::new(rect.x + rect.width as i32 / 2, rect.y + 4);
        let fired = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&fired);
        actions.action_triggered.connect(move |value| sink.lock().unwrap().push(*value));
        actions.handle_event(&Event::TouchBegin { pos, touch_id: 0 });
        let cancel = crate::event::translator::touch_cancel(pos, 0);
        actions.handle_event(&cancel);
        actions.handle_event(&Event::TouchEnd { pos, touch_id: 0 });
        assert!(fired.lock().unwrap().is_empty(), "a cancelled touch must not trigger an action");
    }

    #[test]
    fn action_layout_stacks_the_icon_above_the_label_when_the_cell_is_tall_enough() {
        let rect = Rect::new(10, 20, 80, 48);
        let (icon, label) = action_content_rects(rect, Some(18), 14);
        let icon = icon.expect("an action with an icon has an icon box");
        assert!(icon.y + icon.height as i32 <= label.y, "the icon sits above the label");
        assert!(label.x >= rect.x);
        assert!(label.x + label.width as i32 <= rect.x + rect.width as i32);
        assert!(icon.x >= rect.x && icon.x + icon.width as i32 <= rect.x + rect.width as i32);
    }

    #[test]
    fn action_layout_falls_back_to_a_row_in_a_short_cell() {
        let rect = Rect::new(0, 0, 90, 24);
        let (icon, label) = action_content_rects(rect, Some(18), 14);
        let icon = icon.expect("an action with an icon has an icon box");
        assert!(icon.x + icon.width as i32 <= label.x, "the icon sits left of the label");
        assert!(label.x + label.width as i32 <= rect.x + rect.width as i32);
        assert!(label.y >= rect.y && label.y + label.height as i32 <= rect.y + rect.height as i32);
    }

    #[test]
    fn action_layout_without_an_icon_uses_the_whole_cell() {
        let rect = Rect::new(4, 6, 70, 40);
        let (icon, label) = action_content_rects(rect, None, 14);
        assert!(icon.is_none());
        assert_eq!(label.x, rect.x + ACTION_PADDING as i32);
        assert_eq!(label.width, rect.width - ACTION_PADDING * 2);
    }

    #[test]
    fn action_ink_is_white_on_saturated_action_fills() {
        let error = crate::style::semantic_color(crate::style::SemanticColor::Error)
            .unwrap_or(Color::rgb(234, 57, 67));
        assert_eq!(action_ink(error), Color::WHITE);
        assert_eq!(action_ink(Color::rgb(250, 250, 220)), Color::BLACK);
    }

    #[test]
    fn a_disabled_background_veils_the_action_band() {
        let _guard = crate::style::theme_test_guard();
        let mut actions = actions();
        actions.set_offset(-200.0);
        let enabled = crate::widget::svg::render_to_svg(&mut actions);
        crate::widget::Widget::set_enabled(&mut actions, false);
        let disabled = crate::widget::svg::render_to_svg(&mut actions);
        assert_ne!(enabled, disabled, "a disabled action background recedes under the veil");
    }
}
