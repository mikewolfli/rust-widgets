// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

use super::*;

impl KanbanBoard {
    /// Resolves a primary press at `pos` against the chevrons and cards.
    fn press_at(&mut self, pos: Point, modifiers: u32) {
        // The collapse chevron is a header target, checked before any card hit: a press on
        // it must not start a drag or change the selection.
        let collapse = (0..self.columns.len()).find(|index| {
            self.column_collapse_rect(*index).is_some_and(|rect| rect.contains_point(pos))
        });
        if let Some(index) = collapse {
            self.toggle_column_collapsed(index);
            return;
        }
        // The lane chevron sits in the left strip, one level above the columns (SP-001).
        let lane_collapse = self
            .lanes
            .iter()
            .find(|lane| {
                self.lane_collapse_rect(&lane.id).is_some_and(|rect| rect.contains_point(pos))
            })
            .map(|lane| lane.id.clone());
        if let Some(id) = lane_collapse {
            self.toggle_lane_collapsed(&id);
            return;
        }
        if let Some(position) = self.card_at(pos) {
            let card_id = self
                .columns
                .get(position.column)
                .and_then(|column| column.cards.get(position.card))
                .map(|card| card.id.clone());
            let pressed = rust_widgets::shortcut::Modifiers::from_event_bits(modifiers);
            // A modified click extends the selection instead of starting a drag, which is
            // how a batch of cards is gathered for one move. The primary test goes through
            // the shared predicate: on a Desktop host Control is the primary accelerator,
            // and only the Command bit sets `Modifiers::PRIMARY` on its own.
            if rust_widgets::shortcut::event_carries_primary(modifiers)
                || pressed.contains(rust_widgets::shortcut::Modifiers::SHIFT)
            {
                // Routing focus through the setter keeps the "focused row is visible"
                // invariant for a modified press too, which used to bypass it.
                self.set_focused_card(Some(position));
                if let Some(card_id) = card_id {
                    self.toggle_card_selected(&card_id);
                }
                return;
            }
            self.set_focused_card(Some(position));
            if self.selected_cards.len() > 1
                && card_id.as_ref().is_some_and(|id| self.selected_cards.iter().any(|s| s == id))
            {
                // Pressing one member of a group keeps the group: the drop moves all of it.
            } else {
                self.clear_selection();
            }
            self.begin_card_drag(position, pos);
        }
    }

    /// Moves the pointer through the shared drag and hover logic.
    fn move_at(&mut self, pos: Point) {
        if self.drag.is_some() {
            self.hover_position = Some(pos);
            // Edge auto-scroll first: `update_card_drag` then resolves the column and the drop
            // index against the viewport the scroll just produced.
            self.autoscroll_drag(pos);
            self.update_card_drag(pos);
            return;
        }
        self.hover_position = Some(pos);
        let hovered = self.card_at(pos);
        let column = self.column_at(pos);
        let changed = hovered != self.hovered_card || column != self.hovered_column;
        let hover_changed = hovered != self.hovered_card;
        self.hovered_card = hovered;
        self.hovered_column = column;
        if changed {
            self.base.request_redraw();
        }
        if hover_changed {
            let id = hovered.and_then(|position| {
                self.columns
                    .get(position.column)
                    .and_then(|entry| entry.cards.get(position.card))
                    .map(|card| card.id.clone())
            });
            self.card_hovered.emit(id);
        }
    }

    /// Moves the focused card with a Ctrl+arrow key through the same landing calculation and
    /// WIP rule a pointer drop uses.
    fn keyboard_move_card(
        &mut self,
        current: CardPosition,
        key: rust_widgets::shortcut::Key,
    ) -> bool {
        use rust_widgets::shortcut::Key;
        let Some(source) = self.card_rect(current) else {
            return false;
        };
        let mid_y = source.y + source.height as i32 / 2;
        let (column, point) = match key {
            Key::Left => {
                if current.column == 0 {
                    return false;
                }
                let column = current.column - 1;
                let Some(target) = self.column_rect(column) else {
                    return false;
                };
                (column, Point::new(target.x + 1, mid_y))
            }
            Key::Right => {
                let column = current.column + 1;
                if column >= self.columns.len() {
                    return false;
                }
                let Some(target) = self.column_rect(column) else {
                    return false;
                };
                (column, Point::new(target.x + 1, mid_y))
            }
            Key::Up => {
                if current.card == 0 {
                    return false;
                }
                let above = CardPosition { column: current.column, card: current.card - 1 };
                let Some(target) = self.card_rect(above) else {
                    return false;
                };
                (current.column, Point::new(target.x + 1, target.y + 1))
            }
            Key::Down => {
                let below = CardPosition { column: current.column, card: current.card + 1 };
                let Some(target) = self.card_rect(below) else {
                    return false;
                };
                (current.column, Point::new(target.x + 1, target.bottom()))
            }
            _ => return false,
        };
        // The same soft cap the drop path applies: a card already in the column may reorder
        // inside a full one, while an arrival into a full column is refused.
        if column != current.column
            && self.columns.get(column).is_some_and(|target| target.is_at_wip_limit())
        {
            return false;
        }
        let raw_index = self.insert_index_at(column, point);
        // Removing the card already in `current.column` shifts later indices down by one, the
        // exact compensation `finish_card_drag` applies.
        let target_index = if column == current.column && raw_index > current.card {
            raw_index - 1
        } else {
            raw_index
        };
        self.commit_keyboard_move(current, CardPosition { column, card: target_index })
    }

    /// Commits a keyboard move and carries a multi-selection with it, matching a pointer drop.
    fn commit_keyboard_move(&mut self, current: CardPosition, target: CardPosition) -> bool {
        if current == target {
            return false;
        }
        let Some(card_id) = self
            .columns
            .get(current.column)
            .and_then(|column| column.cards.get(current.card))
            .map(|card| card.id.clone())
        else {
            return false;
        };
        let Some(actual) = self.move_card(current, target) else {
            return false;
        };
        if self.selected_cards.len() > 1 && self.selected_cards.contains(&card_id) {
            let batch: Vec<String> =
                self.selected_cards.iter().filter(|id| **id != card_id).cloned().collect();
            let already_here = batch
                .iter()
                .filter(|id| {
                    self.position_of(id).is_some_and(|position| position.column == actual.column)
                })
                .count();
            let room = self.columns.get(actual.column).map_or(0, |column| {
                column.wip_limit.map_or(usize::MAX, |limit| {
                    limit.saturating_sub(column.cards.len()).saturating_add(already_here)
                })
            });
            let mut destination = actual.card + 1;
            let mut moved_ids = vec![card_id];
            for id in batch.into_iter().take(room) {
                if let Some(position) = self.position_of(&id) {
                    if self
                        .move_card(
                            position,
                            CardPosition { column: actual.column, card: destination },
                        )
                        .is_some()
                    {
                        moved_ids.push(id);
                        destination += 1;
                    }
                }
            }
            if moved_ids.len() > 1 {
                self.cards_moved.emit(moved_ids);
            }
        }
        true
    }

    /// Flips the focused card's done flag for the Delete key.
    fn toggle_keyboard_done(&mut self, current: CardPosition) -> bool {
        let Some(card) = self
            .columns
            .get_mut(current.column)
            .and_then(|column| column.cards.get_mut(current.card))
        else {
            return false;
        };
        card.done = !card.done;
        let done = card.done;
        self.invalidate_layout();
        self.card_done_toggled.emit(done);
        self.base.request_redraw();
        true
    }
}

impl EventHandler for KanbanBoard {
    fn handle_event(&mut self, event: &Event) {
        // The proxy follows the board's own drag session, so it is drained before routing: the
        // frame that follows the gesture already shows the updated proxy.
        let _ = self.poll_drag_ghost_layer();
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        // The board is focusable; an unfocused board must not consume navigation keys.
        if matches!(event, Event::KeyPress { .. }) && self.base.focus_reason().is_none() {
            return;
        }
        match event {
            Event::MousePress { pos, button, modifiers } if *button == 1 => {
                self.press_at(*pos, *modifiers);
            }
            Event::MouseMove { pos } => self.move_at(*pos),
            Event::MouseRelease { pos, button, .. } if *button == 1 && self.drag.is_some() => {
                let _ = self.finish_card_drag(*pos);
            }
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => self.press_at(*pos, 0),
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, .. } => self.move_at(*pos),
            #[cfg(feature = "touch")]
            Event::TouchEnd { pos, .. } => {
                if self.drag.is_some() {
                    let _ = self.finish_card_drag(*pos);
                }
            }
            // A completed tap is a press-and-release on the same target with no travel.
            #[cfg(feature = "touch")]
            Event::Tap { pos } => {
                self.press_at(*pos, 0);
                if self.drag.is_some() {
                    let _ = self.finish_card_drag(*pos);
                }
            }
            // A withdrawn contact drops the drag without dropping the card on the board.
            #[cfg(feature = "touch")]
            event if rust_widgets::event::translator::is_touch_cancel(event) => {
                self.cancel_drag();
                self.hover_position = None;
            }
            Event::Wheel { delta, modifiers } => {
                let modifiers = rust_widgets::shortcut::Modifiers::from_event_bits(*modifiers);
                // Shift, or a horizontal wheel, scrolls the board itself. Without this a board
                // wider than its viewport could only be scrolled by its container.
                if modifiers.contains(rust_widgets::shortcut::Modifiers::SHIFT) || delta.x != 0 {
                    let step = if delta.x != 0 {
                        delta.x.signum() * HORIZONTAL_SCROLL_STEP
                    } else if delta.y > 0 {
                        -HORIZONTAL_SCROLL_STEP
                    } else if delta.y < 0 {
                        HORIZONTAL_SCROLL_STEP
                    } else {
                        0
                    };
                    self.scroll_horizontally_by(step);
                    return;
                }
                if delta.y != 0 {
                    // Scroll the column under the pointer when one is known, otherwise the
                    // first column: a board with several columns scrolls them independently.
                    // Positive delta means the content moves down, so the visible row moves back.
                    let column = self.hovered_column.unwrap_or(0);
                    self.scroll_column(column, if delta.y > 0 { -1 } else { 1 });
                }
            }
            Event::KeyPress { key, modifiers } => {
                let key = rust_widgets::shortcut::Key::from_key_code(*key);
                let pressed = rust_widgets::shortcut::Modifiers::from_event_bits(*modifiers);
                let move_card = pressed.contains(rust_widgets::shortcut::Modifiers::CTRL)
                    || rust_widgets::shortcut::event_carries_primary(*modifiers);
                // A focus that names a removed row is cleared rather than trusted: indexing the
                // column list with it used to panic on the navigation keys below.
                let focused = self.focused_card.filter(|position| {
                    self.columns
                        .get(position.column)
                        .is_some_and(|column| position.card < column.cards.len())
                });
                if focused.is_none() && self.focused_card.is_some() {
                    self.focused_card = None;
                    self.base.request_redraw();
                }
                let current = focused.or_else(|| {
                    self.columns
                        .iter()
                        .position(|column| !column.cards.is_empty())
                        .map(|column| CardPosition { column, card: 0 })
                });
                let Some(current) = current else {
                    return;
                };
                match key {
                    Some(rust_widgets::shortcut::Key::Left) if move_card => {
                        self.keyboard_move_card(current, rust_widgets::shortcut::Key::Left);
                    }
                    Some(rust_widgets::shortcut::Key::Right) if move_card => {
                        self.keyboard_move_card(current, rust_widgets::shortcut::Key::Right);
                    }
                    Some(rust_widgets::shortcut::Key::Up) if move_card => {
                        self.keyboard_move_card(current, rust_widgets::shortcut::Key::Up);
                    }
                    Some(rust_widgets::shortcut::Key::Down) if move_card => {
                        self.keyboard_move_card(current, rust_widgets::shortcut::Key::Down);
                    }
                    Some(rust_widgets::shortcut::Key::Delete) => {
                        self.toggle_keyboard_done(current);
                    }
                    Some(rust_widgets::shortcut::Key::Left) => {
                        let mut column = current.column;
                        while column > 0 {
                            column -= 1;
                            if !self.columns[column].cards.is_empty() {
                                let card = current.card.min(self.columns[column].cards.len() - 1);
                                self.set_focused_card(Some(CardPosition { column, card }));
                                break;
                            }
                        }
                    }
                    Some(rust_widgets::shortcut::Key::Right) => {
                        let mut column = current.column;
                        while column + 1 < self.columns.len() {
                            column += 1;
                            if !self.columns[column].cards.is_empty() {
                                let card = current.card.min(self.columns[column].cards.len() - 1);
                                self.set_focused_card(Some(CardPosition { column, card }));
                                break;
                            }
                        }
                    }
                    Some(rust_widgets::shortcut::Key::Up) => {
                        if current.card > 0 {
                            self.set_focused_card(Some(CardPosition {
                                column: current.column,
                                card: current.card - 1,
                            }));
                        }
                    }
                    Some(rust_widgets::shortcut::Key::Down) => {
                        if current.card + 1 < self.columns[current.column].cards.len() {
                            self.set_focused_card(Some(CardPosition {
                                column: current.column,
                                card: current.card + 1,
                            }));
                        }
                    }
                    Some(rust_widgets::shortcut::Key::PageUp) => {
                        self.scroll_column(current.column, -1)
                    }
                    Some(rust_widgets::shortcut::Key::PageDown) => {
                        self.scroll_column(current.column, 1)
                    }
                    Some(rust_widgets::shortcut::Key::Enter)
                    | Some(rust_widgets::shortcut::Key::Space) => {
                        if let Some(card) = self
                            .columns
                            .get(current.column)
                            .and_then(|column| column.cards.get(current.card))
                        {
                            let id = card.id.clone();
                            self.card_activated.emit(id);
                        }
                    }
                    _ => {}
                }
            }
            // A drag that loses the pointer (the window lost focus, the pointer left
            // the surface) must not leave a card half-attached to the cursor.
            Event::MouseLeave { .. } => {
                self.cancel_drag();
                let hover_changed = self.hovered_card.take().is_some();
                // The column half of the hover state leaves with the pointer too; otherwise the
                // read-only `hovered_column` kept naming a column the pointer had left and the
                // wheel kept scrolling it.
                let column_hover_changed = self.hovered_column.take().is_some();
                if hover_changed || column_hover_changed {
                    if hover_changed {
                        self.card_hovered.emit(None);
                    }
                    self.base.request_redraw();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::compat::{Arc, Mutex};
    use rust_widgets::event::{key_codes, FocusReason};

    /// A single-finger touch drag moves a card across columns.
    #[cfg(feature = "touch")]
    #[test]
    fn touch_drag_moves_a_card_across_columns() {
        let mut board = KanbanBoard::new(Rect::new(0, 0, 800, 400));
        board.add_column(KanbanColumn::new("todo", "To Do"));
        board.add_column(KanbanColumn::new("doing", "Doing"));
        board.add_card(0, KanbanCard::new("a", "A"));
        let rect = board.card_rect(CardPosition { column: 0, card: 0 }).expect("card laid out");
        let start = Point::new(rect.x + rect.width as i32 / 2, rect.y + rect.height as i32 / 2);
        let target_column = board.column_rect(1).expect("column 1");
        let target = Point::new(target_column.x + 100, target_column.y + 60);

        board.handle_event(&Event::TouchBegin { pos: start, touch_id: 1 });
        board.handle_event(&Event::TouchMove {
            pos: Point::new(start.x + 40, start.y + 10),
            touch_id: 1,
        });
        assert!(board.is_dragging_card(), "the drag is active under touch");
        board.handle_event(&Event::TouchMove { pos: target, touch_id: 1 });
        board.handle_event(&Event::TouchEnd { pos: target, touch_id: 1 });

        assert_eq!(board.position_of("a"), Some(CardPosition { column: 1, card: 0 }));
    }

    /// A touch tap on a card selects it and activates it without moving it.
    #[cfg(feature = "touch")]
    #[test]
    fn touch_tap_activates_a_card() {
        let mut board = KanbanBoard::new(Rect::new(0, 0, 800, 400));
        board.add_column(KanbanColumn::new("todo", "To Do"));
        board.add_card(0, KanbanCard::new("a", "A"));
        let activated = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&activated);
        board.card_activated.connect(move |id| {
            sink.lock().expect("activation sink").push(id.as_str().to_string());
        });
        let rect = board.card_rect(CardPosition { column: 0, card: 0 }).expect("card laid out");
        let centre = Point::new(rect.x + rect.width as i32 / 2, rect.y + rect.height as i32 / 2);
        board.handle_event(&Event::Tap { pos: centre });
        assert_eq!(*activated.lock().expect("activation sink"), ["a".to_string()]);
        assert_eq!(board.position_of("a"), Some(CardPosition { column: 0, card: 0 }));
    }

    #[test]
    fn space_activates_the_focused_card() {
        let mut board = KanbanBoard::new(Rect::new(0, 0, 800, 400));
        board.add_column(KanbanColumn::new("todo", "To Do"));
        board.add_card(0, KanbanCard::new("a", "A"));
        board.set_focused_card(Some(CardPosition { column: 0, card: 0 }));

        let activated = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&activated);
        board.card_activated.connect(move |id| {
            sink.lock().expect("activation sink").push(id.as_str().to_string());
        });

        // An unfocused board does not consume navigation keys.
        board.handle_event(&Event::key_press(key_codes::SPACE, 0));
        assert!(activated.lock().expect("activation sink").is_empty());

        board.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        board.handle_event(&Event::key_press(key_codes::SPACE, 0));
        assert_eq!(*activated.lock().expect("activation sink"), ["a".to_string()]);
    }

    /// Ctrl+arrow moves the focused card like a drag, including the WIP limit on arrivals.
    #[test]
    fn ctrl_arrows_move_the_focused_card_and_honour_wip() {
        let mut board = KanbanBoard::new(Rect::new(0, 0, 800, 400));
        board.add_column(KanbanColumn::new("todo", "To Do"));
        board.add_column(KanbanColumn::new("doing", "Doing").with_wip_limit(1));
        board.add_column(KanbanColumn::new("done", "Done"));
        board.add_card(0, KanbanCard::new("a", "A"));
        board.add_card(0, KanbanCard::new("b", "B"));
        board.add_card(1, KanbanCard::new("x", "X"));
        board.set_focused_card(Some(CardPosition { column: 0, card: 0 }));
        board.handle_event(&Event::FocusGained { reason: FocusReason::Tab });

        // Ctrl is event bit 2.
        board.handle_event(&Event::key_press(key_codes::DOWN, 2));
        assert_eq!(board.position_of("a"), Some(CardPosition { column: 0, card: 1 }));
        assert_eq!(board.focused_card(), Some(CardPosition { column: 0, card: 1 }));
        board.handle_event(&Event::key_press(key_codes::UP, 2));
        assert_eq!(board.position_of("a"), Some(CardPosition { column: 0, card: 0 }));

        // The destination column is already at its WIP limit, so arrival is refused.
        board.handle_event(&Event::key_press(key_codes::RIGHT, 2));
        assert_eq!(
            board.position_of("a"),
            Some(CardPosition { column: 0, card: 0 }),
            "a full column refuses an arrival"
        );

        // With the blocking card gone the next column accepts, and an in-column move stays legal.
        board.remove_card("x");
        board.handle_event(&Event::key_press(key_codes::RIGHT, 2));
        assert_eq!(board.position_of("a"), Some(CardPosition { column: 1, card: 0 }));
        board.handle_event(&Event::key_press(key_codes::RIGHT, 2));
        assert_eq!(board.position_of("a"), Some(CardPosition { column: 2, card: 0 }));
        board.handle_event(&Event::key_press(key_codes::LEFT, 2));
        assert_eq!(board.position_of("a"), Some(CardPosition { column: 1, card: 0 }));
    }

    /// A keyboard move reports the same single-card and batch signals a drop does.
    #[test]
    fn ctrl_arrow_move_reports_like_a_drop() {
        let mut board = KanbanBoard::new(Rect::new(0, 0, 800, 400));
        board.add_column(KanbanColumn::new("todo", "To Do"));
        board.add_column(KanbanColumn::new("done", "Done"));
        board.add_card(0, KanbanCard::new("a", "A"));
        board.add_card(0, KanbanCard::new("b", "B"));
        board.add_card(0, KanbanCard::new("c", "C"));
        board.set_focused_card(Some(CardPosition { column: 0, card: 0 }));
        board.handle_event(&Event::FocusGained { reason: FocusReason::Tab });

        let moved = Arc::new(Mutex::new(Vec::<(String, CardPosition)>::new()));
        let sink = Arc::clone(&moved);
        board.card_moved.connect(move |value: Arc<(String, CardPosition)>| {
            sink.lock().expect("move sink").push((value.0.clone(), value.1));
        });
        let batch = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
        let sink = Arc::clone(&batch);
        board.cards_moved.connect(move |ids: Arc<Vec<String>>| {
            sink.lock().expect("batch sink").push(ids.as_ref().clone());
        });

        board.handle_event(&Event::key_press(key_codes::DOWN, 2));
        assert_eq!(
            moved.lock().expect("move sink").as_slice(),
            &[(String::from("a"), CardPosition { column: 0, card: 1 })]
        );
        assert!(batch.lock().expect("batch sink").is_empty());
    }

    /// Delete toggles the focused card's done flag through the board model.
    #[test]
    fn delete_key_toggles_the_focused_cards_done_flag() {
        let mut board = KanbanBoard::new(Rect::new(0, 0, 800, 400));
        board.add_column(KanbanColumn::new("todo", "To Do"));
        board.add_card(0, KanbanCard::new("a", "A"));
        board.set_focused_card(Some(CardPosition { column: 0, card: 0 }));
        board.handle_event(&Event::FocusGained { reason: FocusReason::Tab });

        let toggled = Arc::new(Mutex::new(Vec::<bool>::new()));
        let sink = Arc::clone(&toggled);
        board.card_done_toggled.connect(move |done| {
            sink.lock().expect("done sink").push(*done);
        });

        board.handle_event(&Event::key_press(key_codes::DELETE, 0));
        assert!(board.columns()[0].cards[0].done);
        board.handle_event(&Event::key_press(key_codes::DELETE_ASCII, 0));
        assert!(!board.columns()[0].cards[0].done);
        assert_eq!(*toggled.lock().expect("done sink"), [true, false]);
    }
}
