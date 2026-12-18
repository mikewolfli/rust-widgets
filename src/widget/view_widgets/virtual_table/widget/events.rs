// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! VirtualTable pointer/keyboard handling.

use super::*;
use crate::event::key_codes;

impl EventHandler for VirtualTable {
    fn handle_event(&mut self, event: &Event) {
        // A source change may have invalidated the row/column indices an event addresses, so the
        // pending repair runs before the event is interpreted.
        self.drain_data_updates();
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }

        match event {
            // The context menu is a request signal, exactly like the rest of the table family
            // (V-013). Both the right-button press and the platform's own menu event are
            // reported, so a host does not have to guess which one its backend delivers.
            // The context menu is a request signal. Selection happens in
            // `Widget::context_menu_event`, which the runtime calls with the synthesized
            // `Event::ContextMenu`; emitting here as well produced a duplicate request.
            Event::ContextMenu { .. } => {}
            Event::MousePress { pos, button: 1, modifiers } => {
                // A press in the column-title strip cycles that column's sort; only a body press
                // selects a cell (V-013).
                if let Some(column) = self.header_column_at(*pos) {
                    let _ = self.toggle_sort_column(column);
                    return;
                }
                if let Some((row, column)) = self.cell_at(*pos) {
                    let modifiers = crate::shortcut::Modifiers::from_event_bits(*modifiers);
                    self.select_cell_with_modifiers(row, column, modifiers);
                } else {
                    self.clear_selection();
                }
            }
            Event::MouseMove { pos, .. } => {
                // Hover is the absolute row under the pointer, from the same `cell_at`
                // derivation `cell_rect` paints through, so a highlight cannot land on a
                // row a click would not reach. `MouseMove` fires far more often than the
                // highlight changes, so the redraw is requested only on an actual change.
                let hovered = self.cell_at(*pos).map(|(row, _)| row);
                if hovered != self.hovered_row {
                    self.hovered_row = hovered;
                    self.base.request_redraw();
                }
            }
            Event::MouseLeave { .. } => {
                if self.hovered_row.take().is_some() {
                    self.base.request_redraw();
                }
            }
            Event::Wheel { delta, modifiers } => {
                // One shared normalisation for wheel units and modifiers, the same one the rest of
                // the table family uses. The old arm read `delta.y` raw and ignored modifiers, so a
                // model-level delta scrolled hundreds of rows and Shift could not pan sideways.
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                let step = match self.wheel_scroll_mode {
                    WheelScrollMode::PerRow => 1,
                    WheelScrollMode::PerPage => self.visible_grid(self.geometry()).0.max(1),
                };
                let (lines_y, columns_x) = scroll.axis_lines();
                let lines = lines_y.unsigned_abs() as usize * step;
                let before = (self.scroll_row, self.scroll_column);
                if lines_y < 0 {
                    self.set_scroll_row(self.scroll_row.saturating_add(lines));
                } else if lines_y > 0 {
                    self.set_scroll_row(self.scroll_row.saturating_sub(lines));
                }
                let columns = columns_x as isize * step as isize;
                if columns != 0 {
                    let next = self.scroll_column.saturating_add_signed(columns);
                    self.set_scroll_column(next);
                }
                let after = (self.scroll_row, self.scroll_column);
                crate::widget::claim_wheel_if_moved(&before, &after);
            }
            // Drag pans the viewport, the same single-finger gesture the zoom/pan companion
            // implements for touch hosts (W14-03, W25-43).
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => self.drag_last = Some(*pos),
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, .. } => {
                if let Some(last) = self.drag_last.replace(*pos) {
                    let row_height = self.row_height.max(1) as i32;
                    let column_width = self.column_width.max(1) as i32;
                    let rows = -((pos.y - last.y) / row_height);
                    let columns = -((pos.x - last.x) / column_width);
                    if rows != 0 {
                        let next = (self.scroll_row as isize + rows as isize).max(0) as usize;
                        self.set_scroll_row(next);
                    }
                    if columns != 0 {
                        let next = self.scroll_column.saturating_add_signed(columns as isize);
                        self.set_scroll_column(next);
                    }
                }
            }
            #[cfg(feature = "touch")]
            Event::TouchEnd { .. } => self.drag_last = None,
            #[cfg(feature = "touch")]
            event if crate::event::translator::is_touch_cancel(event) => self.drag_last = None,
            Event::KeyPress { key, modifiers } => {
                let (page_rows, _) = self.visible_grid(self.geometry());
                let page = page_rows.max(1) as isize;
                let last = self.row_count().saturating_sub(1) as isize;
                match *key {
                    key_codes::LEFT => self.move_current_cell(0, -1, *modifiers),
                    key_codes::RIGHT => self.move_current_cell(0, 1, *modifiers),
                    key_codes::UP => self.move_current_cell(-1, 0, *modifiers),
                    key_codes::DOWN => self.move_current_cell(1, 0, *modifiers),
                    crate::event::key_codes::PAGE_UP => {
                        self.move_current_cell(-page, 0, *modifiers)
                    }
                    crate::event::key_codes::PAGE_DOWN => {
                        self.move_current_cell(page, 0, *modifiers)
                    }
                    crate::event::key_codes::HOME => {
                        let current = self.selected_cell().map_or(0, |(row, _)| row) as isize;
                        self.move_current_cell(-current, 0, *modifiers);
                    }
                    crate::event::key_codes::END => {
                        let current = self.selected_cell().map_or(0, |(row, _)| row) as isize;
                        self.move_current_cell(last - current, 0, *modifiers);
                    }
                    _ => { /* Other keys are not relevant */ }
                }
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}
