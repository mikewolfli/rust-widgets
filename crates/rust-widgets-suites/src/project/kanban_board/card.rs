// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

use super::*;
use rust_widgets::event::key_codes::{BACKSPACE, ENTER, ESCAPE, F2, SPACE};
use rust_widgets::impl_draw_bridge;

/// Padding inside a card, and the gap between its stacked lines.
const CARD_INSET: i32 = 8;
/// Side of a card's done box.
const CARD_DONE_BOX: i32 = 14;
/// Height of a column header strip and the side of its icon cells.
pub(super) const HEADER_SIDE: i32 = 32;
pub(super) const HEADER_ICON: i32 = 14;

/// The card control of a kanban board.
///
/// # Why this is a control and not the board's row
///
/// [`KanbanBoard`] paints each card as a rectangle from its own model. That is enough to drag a
/// card, and not enough for anything else: there is no child control to hit the done box, root an
/// editor for the title, or carry tags and an assignee that a real board shows. This widget is
/// that card as a control in its own right; the board's [`KanbanCard`] stays the data model.
///
/// The name is deliberately distinct: `KanbanCard` already meant the data (id, title, description,
/// done) and reusing it for the control would have broken every existing caller for a rename that
/// adds no behaviour.
pub struct KanbanCardView {
    base: BaseWidget,
    title: String,
    description: String,
    done: bool,
    tags: Vec<String>,
    assignee: String,
    /// The in-progress title edit, when the card is being renamed.
    edit_buffer: Option<String>,
    /// Reused buffer for the elided labels painted on this card.
    elide_scratch: String,
    /// Emitted when the card body is clicked (not its done box).
    pub card_clicked: GenericSignal,
    /// Emitted with the committed title after an edit.
    pub card_edited: Signal1<String>,
    /// Emitted with the new done flag when it is toggled.
    pub card_done_toggled: Signal1<bool>,
}

impl KanbanCardView {
    /// Creates a card with `title` and no other content.
    pub fn new(geometry: Rect, title: impl Into<String>) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::KanbanCardView, geometry, "KanbanCardView"),
            title: title.into(),
            description: String::new(),
            done: false,
            tags: Vec::new(),
            assignee: String::new(),
            edit_buffer: None,
            elide_scratch: String::new(),
            card_clicked: GenericSignal::new(),
            card_edited: Signal1::new(),
            card_done_toggled: Signal1::new(),
        }
    }

    /// The card title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Sets the title without starting an edit, reporting it as a card edit.
    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = title.into();
        if self.title == title {
            return;
        }
        self.title = title.clone();
        self.card_edited.emit(title);
        self.base.request_redraw();
    }

    /// The description line.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Sets the description line.
    pub fn set_description(&mut self, description: impl Into<String>) {
        let description = description.into();
        if self.description == description {
            return;
        }
        self.description = description;
        self.base.request_redraw();
    }

    /// Whether the card is marked done.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Sets the done flag, emitting `card_done_toggled`.
    pub fn set_done(&mut self, done: bool) {
        if self.done == done {
            return;
        }
        self.done = done;
        self.card_done_toggled.emit(done);
        self.base.request_redraw();
    }

    /// The card's tags, in display order.
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// Replaces the tags.
    pub fn set_tags(&mut self, tags: Vec<String>) {
        self.tags = tags;
        self.base.request_redraw();
    }

    /// The assignee line.
    pub fn assignee(&self) -> &str {
        &self.assignee
    }

    /// Sets the assignee line.
    pub fn set_assignee(&mut self, assignee: impl Into<String>) {
        self.assignee = assignee.into();
        self.base.request_redraw();
    }

    /// Whether the title is being edited.
    pub fn is_editing(&self) -> bool {
        self.edit_buffer.is_some()
    }

    /// Starts editing the title from the current text.
    pub fn begin_title_edit(&mut self) -> bool {
        if self.edit_buffer.is_some() {
            return false;
        }
        self.edit_buffer = Some(self.title.clone());
        self.base.request_redraw();
        true
    }

    /// Commits the in-progress title edit.
    pub fn commit_title_edit(&mut self) -> bool {
        let Some(next) = self.edit_buffer.take() else {
            return false;
        };
        self.base.request_redraw();
        if next == self.title {
            return false;
        }
        self.title = next.clone();
        self.card_edited.emit(next);
        true
    }

    /// Cancels the in-progress title edit, restoring the old title.
    pub fn cancel_title_edit(&mut self) -> bool {
        if self.edit_buffer.take().is_none() {
            return false;
        }
        // Dropping the buffer changes what paints; the sibling paths all request the frame.
        self.base.request_redraw();
        true
    }

    /// The painted box of the done box.
    pub fn done_box_rect(&self) -> Rect {
        let rect = self.base.geometry();
        Rect::new(
            rect.x + CARD_INSET,
            rect.y + CARD_INSET,
            CARD_DONE_BOX as u32,
            CARD_DONE_BOX as u32,
        )
    }
}

impl Widget for KanbanCardView {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("kanban_card_view")
    }
    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn size_hint(&self) -> rust_widgets::core::Size {
        rust_widgets::core::Size::new(220, 72)
    }

    /// A card takes keyboard focus so F2/Enter can start a title edit. The kind's stripped build
    /// does not list every companion, so the control states it directly.
    fn is_focusable(&self) -> bool {
        true
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves the card's three events; see `DiffViewer`'s note for why the arms are explicit.
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "card_clicked" => Some(EventSignalRef::unit("card_clicked", &self.card_clicked)),
            "card_edited" => Some(EventSignalRef::mapped("card_edited", &self.card_edited, |v| {
                CapabilityValue::String(v.clone())
            })),
            "card_done_toggled" => {
                Some(EventSignalRef::mapped("card_done_toggled", &self.card_done_toggled, |v| {
                    CapabilityValue::Bool(*v)
                }))
            }
            _ => None,
        }
    }
}

impl WidgetProperties for KanbanCardView {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "title" => Ok(CapabilityValue::String(self.title.clone())),
            "description" => Ok(CapabilityValue::String(self.description.clone())),
            "done" => Ok(CapabilityValue::Bool(self.done)),
            "tags" => Ok(CapabilityValue::Tuple(
                self.tags.iter().map(|tag| CapabilityValue::String(tag.clone())).collect(),
            )),
            "assignee" => Ok(CapabilityValue::String(self.assignee.clone())),
            "editing" => Ok(CapabilityValue::Bool(self.is_editing())),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "title" => {
                self.set_title(expect_string(value)?);
                Ok(())
            }
            "description" => {
                self.set_description(expect_string(value)?);
                Ok(())
            }
            "done" => {
                self.set_done(expect_bool(value)?);
                Ok(())
            }
            "tags" => {
                let tags = expect_string_list(value)?;
                self.set_tags(tags);
                Ok(())
            }
            "assignee" => {
                self.set_assignee(expect_string(value)?);
                Ok(())
            }
            "editing" => Err(CapabilityAccessError::ReadOnlyProperty),
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "title",
            "description",
            "done",
            "tags",
            "assignee",
            "editing",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl KanbanCardView {
    /// Resolves a press or tap at `pos` against the done box and the card body.
    fn press_at(&mut self, pos: Point) {
        if self.done_box_rect().contains_point(pos) {
            self.set_done(!self.done);
        } else if self.base.geometry().contains_point(pos) {
            self.card_clicked.emit();
        }
    }
}

impl EventHandler for KanbanCardView {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        if self.edit_buffer.is_some() {
            match event {
                Event::TextInput { text } | Event::ImeCommit { text } => {
                    if let Some(buffer) = self.edit_buffer.as_mut() {
                        buffer.extend(text.chars().filter(|character| !character.is_control()));
                    }
                    self.base.request_redraw();
                }
                Event::KeyPress { key, .. } => match *key {
                    ENTER => {
                        let _ = self.commit_title_edit();
                    }
                    ESCAPE => {
                        self.cancel_title_edit();
                        self.base.request_redraw();
                    }
                    BACKSPACE => {
                        if let Some(buffer) = self.edit_buffer.as_mut() {
                            buffer.pop();
                        }
                        self.base.request_redraw();
                    }
                    _ => { /* Other keys are not relevant */ }
                },
                _ => {}
            }
            return;
        }
        match event {
            Event::KeyPress { key, .. }
                if self.base.focus_reason().is_some() && matches!(*key, ENTER | F2) =>
            {
                let _ = self.begin_title_edit();
            }
            // Space is the keyboard equivalent of pressing the done box. The box was reachable
            // with the pointer only: a focused card could be edited with F2/Enter but not marked
            // done without a mouse, even though the control is focusable and publishes
            // `card_done_toggled`.
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() && *key == SPACE => {
                self.set_done(!self.done);
            }
            Event::MousePress { pos, button: 1, .. } => self.press_at(*pos),
            #[cfg(feature = "touch")]
            Event::Tap { pos } => self.press_at(*pos),
            Event::MouseDoubleClick { pos, button: 1, .. }
                if self.base.geometry().contains_point(*pos) =>
            {
                let _ = self.begin_title_edit();
            }
            _ => {}
        }
    }
}

impl Draw for KanbanCardView {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        let style = self.base.style();
        let theme = rust_widgets::style::resolved_theme_style_shared("kanban_board");
        let surface = style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(Color::WHITE);
        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::BLACK);
        let border = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .unwrap_or_else(|| surface.blend(&ink, 0.20));
        let accent = rust_widgets::style::palette_shared()
            .as_ref()
            .map(|colors| colors.primary)
            .unwrap_or(Color::PRIMARY);
        let font = role_font(style, 12.0);
        let small = role_font(style, 10.0);

        context.fill_rounded_rect(rect, 6, surface);
        context.draw_rounded_rect_stroke(rect, 6, border, 1);

        let done_box = self.done_box_rect();
        context.draw_rect(done_box, border);
        if self.done {
            rust_widgets::widget::draw_icon_at(context, done_box, accent, IconName::Check);
        }

        let text_x = done_box.x + done_box.width as i32 + 6;
        let title = match &self.edit_buffer {
            Some(buffer) => buffer.as_str(),
            None => self.title.as_str(),
        };
        let strike = if self.done { ink.blend(&surface, 0.45) } else { ink };
        rust_widgets::widget::text_utils::elide_end_into(
            title,
            ((rect.width as i32 - (text_x - rect.x) - CARD_INSET) / 7).max(1) as usize,
            &mut self.elide_scratch,
        );
        context.draw_text(
            Point::new(text_x, rect.y + CARD_INSET),
            &self.elide_scratch,
            &font,
            strike,
            HorizontalAlignment::Left,
        );
        if self.done {
            let width = context.measure_text(&self.elide_scratch, &font).width as i32;
            context.draw_line(
                Point::new(text_x, rect.y + CARD_INSET + 7),
                Point::new(text_x + width, rect.y + CARD_INSET + 7),
                strike,
            );
        }

        let mut y = rect.y + CARD_INSET + 18;
        if !self.description.is_empty() {
            rust_widgets::widget::text_utils::elide_end_into(
                &self.description,
                ((rect.width as i32 - CARD_INSET * 2) / 6).max(1) as usize,
                &mut self.elide_scratch,
            );
            context.draw_text(
                Point::new(rect.x + CARD_INSET, y),
                &self.elide_scratch,
                &small,
                ink.blend(&surface, 0.30),
                HorizontalAlignment::Left,
            );
            y += 16;
        }
        if !self.tags.is_empty() {
            let mut x = rect.x + CARD_INSET;
            for tag in &self.tags {
                rust_widgets::widget::text_utils::elide_end_into(
                    tag,
                    (rect.width as usize / 7).max(2),
                    &mut self.elide_scratch,
                );
                let width = context.measure_text(&self.elide_scratch, &small).width + 10;
                if x + width as i32 > rect.x + rect.width as i32 - CARD_INSET {
                    break;
                }
                let chip = Rect::new(x, y, width, 14);
                context.fill_rounded_rect(chip, 4, surface.blend(&accent, 0.22));
                context.draw_text(
                    Point::new(x + 4, y + 1),
                    &self.elide_scratch,
                    &small,
                    ink,
                    HorizontalAlignment::Left,
                );
                x += width as i32 + 4;
            }
        }
        if !self.assignee.is_empty() {
            rust_widgets::widget::text_utils::elide_end_into(
                &self.assignee,
                12,
                &mut self.elide_scratch,
            );
            let width = context.measure_text(&self.elide_scratch, &small).width as i32;
            context.draw_text(
                Point::new(
                    rect.x + rect.width as i32 - width - CARD_INSET,
                    rect.y + rect.height as i32 - 18,
                ),
                &self.elide_scratch,
                &small,
                ink.blend(&surface, 0.30),
                HorizontalAlignment::Left,
            );
        }
        self.base.paint_hover_wash(context, rect);
        // A card takes keyboard focus for its title edit, so that focus must be visible (W5-38).
        self.base.draw_focus_ring(context, rect, 0);
        crate::veil_if_disabled(&self.base, context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::compat::{Arc, Mutex};

    #[test]
    fn card_view_cancel_discards_the_edit_buffer() {
        let mut card = KanbanCardView::new(Rect::new(0, 0, 220, 72), "Original");
        let edits = Arc::new(Mutex::new(0usize));
        let sink = Arc::clone(&edits);
        card.card_edited.connect(move |_| {
            *sink.lock().expect("edit sink") += 1;
        });

        assert!(card.begin_title_edit());
        card.handle_event(&Event::text_input(" changed"));
        assert!(card.is_editing());
        assert!(card.cancel_title_edit());
        assert!(!card.is_editing());
        assert_eq!(card.title(), "Original", "a cancelled rename restores the title");
        assert_eq!(*edits.lock().expect("edit sink"), 0, "a cancelled edit is not reported");

        // Re-opening from the restored title and committing it changes nothing.
        assert!(card.begin_title_edit());
        assert!(!card.commit_title_edit());
        assert_eq!(card.title(), "Original");
    }

    /// A tap on the done box toggles it, and a tap on the body reports a click.
    #[cfg(feature = "touch")]
    #[test]
    fn card_view_tap_toggles_done_and_clicks() {
        let mut card = KanbanCardView::new(Rect::new(0, 0, 220, 72), "Write spec");
        let clicked = Arc::new(Mutex::new(0usize));
        let sink = Arc::clone(&clicked);
        card.card_clicked.connect(move || {
            *sink.lock().expect("click sink") += 1;
        });
        let done = card.done_box_rect();
        card.handle_event(&Event::Tap { pos: Point::new(done.x + 2, done.y + 2) });
        assert!(card.is_done());
        card.handle_event(&Event::Tap { pos: Point::new(100, 50) });
        assert_eq!(*clicked.lock().expect("click sink"), 1);
    }

    #[test]
    fn card_view_done_box_is_inset_from_the_card_edge() {
        let card = KanbanCardView::new(Rect::new(30, 40, 220, 72), "Card");
        let done = card.done_box_rect();
        assert_eq!(done.x, 38);
        assert_eq!(done.y, 48);
        assert_eq!(done.width, 14);
        assert_eq!(done.height, 14);
    }

    /// Every elided label on the card reuses one buffer, and repeated paint is identical.
    #[test]
    fn card_view_reuses_one_elide_buffer_across_labels() {
        let mut card = KanbanCardView::new(
            Rect::new(0, 0, 220, 72),
            "A very long title that must be elided on the card",
        );
        card.set_description("A long description that is also elided by the card");
        card.set_tags(vec!["long-tag-one".to_string(), "long-tag-two".to_string()]);
        card.set_assignee("a-long-assignee-name");
        let first = rust_widgets::widget::svg::render_to_svg(&mut card);
        let buffer = card.elide_scratch.as_ptr();
        let capacity = card.elide_scratch.capacity();
        let second = rust_widgets::widget::svg::render_to_svg(&mut card);
        assert_eq!(first, second, "repeated paint produces the same output");
        assert_eq!(card.elide_scratch.as_ptr(), buffer, "the elide buffer is reused");
        assert_eq!(card.elide_scratch.capacity(), capacity, "its capacity is reused");
        assert!(!card.elide_scratch.is_empty());
    }
}
