// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! SearchBox widget — a text input with search icon, placeholder, and clear button.
//!
//! The SearchBox presents a text field with a magnifying glass icon on the left,
//! placeholder text when empty, and a clear (X) button on the right when the
//! text is non-empty. It emits `text_changed` with the current text value on
//! every edit.

use crate::core::{Color, Font, HorizontalAlignment, Point, Rect};
use crate::event::key_codes;
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::shortcut::Key;
use crate::signal::{GenericSignal, Signal1};
use crate::undo::{TextSpliceCommand, UndoStack};
use crate::widget::capability::coercion::{
    expect_horizontal_alignment, expect_string, horizontal_alignment_to_str,
};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::input_widgets::search_bar::find_in;
pub use crate::widget::input_widgets::search_bar::SearchOptions;
use crate::widget::input_widgets::shortcut_editor::primary_shortcut_pressed;
use crate::widget::metrics::{dimensions, effective_font, estimate_text_width, ControlMetrics};
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
use std::cell::RefCell;
use std::rc::Rc;

/// Width of the magnifier glyph drawn in the field's leading slot.
const SEARCH_BOX_ICON_SIZE: u32 = 14;
/// Inset between the field's leading edge and the magnifier.
const SEARCH_BOX_ICON_MARGIN: u32 = 10;
/// Gap between the magnifier and the value's box.
const SEARCH_BOX_ICON_GAP: u32 = 6;
/// Diameter of the clear button's hit circle.
const SEARCH_BOX_CLEAR_BUTTON: u32 = 16;
/// Inset between the clear button and the field's trailing edge.
const SEARCH_BOX_CLEAR_MARGIN: u32 = 8;
/// Narrowest a search field may be, so an empty one is still a field.
const SEARCH_BOX_MIN_WIDTH: u32 = 120;

/// The leading space the magnifier takes out of the field.
///
/// The paint path, the text box and the size hint all read this one sum, so a wider glyph
/// cannot be sized for and painted over the value.
fn leading_slot() -> u32 {
    SEARCH_BOX_ICON_MARGIN + SEARCH_BOX_ICON_SIZE + SEARCH_BOX_ICON_GAP
}

/// The trailing space the value may need when the clear button is present.
///
/// The hint reserves the whole slot even for an empty value, so sizing does not change when
/// the first character is typed and the button appears. The paint path reserves it only while
/// there is text to clear, because there is no button to paint otherwise.
fn trailing_slot() -> u32 {
    SEARCH_BOX_CLEAR_MARGIN + SEARCH_BOX_CLEAR_BUTTON + SEARCH_BOX_CLEAR_MARGIN
}

/// SearchBox widget with search icon, placeholder, and clear button.
pub struct SearchBox {
    base: BaseWidget,
    text: String,
    placeholder: String,
    focused: bool,
    /// How the typed value is aligned within its own box.
    ///
    /// Horizontal only: the value is centred vertically in the field band as a matter of the
    /// field's own layout, so a `top`/`bottom` value would be one this control could never honour —
    /// [`crate::widget::capability::coercion::expect_horizontal_alignment`] refuses those rather
    /// than accepting a write that does nothing. Defaults to left, so a caller that never asks
    /// behaves exactly as it did.
    alignment: crate::core::Alignment,
    /// Emitted when the text changes, providing the new text value.
    pub text_changed: Signal1<String>,
    /// Emitted with the query when Enter is pressed.
    ///
    /// This is the box's *submission*, as distinct from `text_changed`'s every-keystroke
    /// notification: a search host wants to run the query once per Enter, not once per
    /// character. The same name [`crate::widget::SearchBar`] publishes, so a host can treat the
    /// two controls the same way.
    pub search_submitted: Signal1<String>,
    /// Emitted when the user dismisses the box with Escape.
    ///
    /// The same name [`crate::widget::SearchBar`] publishes for the same gesture, so a host can
    /// treat the two search controls the same way: abandoning a search is a distinct event from
    /// submitting it (`search_submitted`) and from a plain focus loss (`FocusLost`).
    pub canceled: GenericSignal,
    /// Emitted with the new value whenever undo availability changes.
    pub undo_available: Signal1<bool>,
    /// Emitted with the new value whenever redo availability changes.
    pub redo_available: Signal1<bool>,
    undo_stack: UndoStack,
    history_target: Rc<RefCell<String>>,
    restoring_history: bool,
    /// Last undo/redo availability announced, so both signals are edge-triggered.
    undo_available_announced: bool,
    redo_available_announced: bool,
    /// The insertion point, in bytes from the start of the value.
    cursor: usize,
    /// The other end of a selection, in bytes. `None` means there is no selection.
    selection_anchor: Option<usize>,
    /// The caret's blink state. Shared with every other caret in the crate so the tempo is one
    /// implementation rather than a per-control constant.
    cursor_blink: crate::style::CursorBlink,
    /// Whether a pointer drag is extending a selection (I-110).
    dragging_selection: bool,
    /// The uncommitted IME composition, painted inline after the value (I-024).
    preedit: String,
    /// Lookup switches for a host that searches a document from this query (I-025).
    search_options: SearchOptions,
    /// Bumped on every value mutation, so the advance cache invalidates (IP-007).
    text_revision: u64,
    /// Per-character advances of the query, keyed by the revision and font (IP-007).
    advance_cache: RefCell<Option<SearchAdvanceCache>>,
}

/// Per-character cumulative advances for the search box's value (IP-007).
///
/// A press used to build a paint backend and shape the whole query to resolve one click. The
/// table is built once per revision and font, and a click or an IME query reads it instead.
struct SearchAdvanceCache {
    revision: u64,
    font: Font,
    cuts: Vec<(usize, i32)>,
}

/// One `(start, end)` range and one advance per character, derived from a cumulative cut table.
fn ranges_and_advances(cuts: &[(usize, i32)]) -> (Vec<(usize, usize)>, Vec<f32>) {
    let count = cuts.len().saturating_sub(1);
    let mut ranges = Vec::with_capacity(count);
    let mut advances = Vec::with_capacity(count);
    for pair in cuts.windows(2) {
        ranges.push((pair[0].0, pair[1].0));
        advances.push((pair[1].1 - pair[0].1) as f32);
    }
    (ranges, advances)
}

impl SearchBox {
    /// Creates a new SearchBox widget with the given geometry.
    /// Uses "Search…" as the default placeholder text.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::SearchBox, geometry, "SearchBox"),
            text: String::new(),
            placeholder: "Search\u{2026}".to_string(),
            focused: false,
            alignment: crate::core::Alignment::Left,
            text_changed: Signal1::new(),
            search_submitted: Signal1::new(),
            canceled: GenericSignal::new(),
            undo_available: Signal1::new(),
            redo_available: Signal1::new(),
            undo_stack: UndoStack::new(),
            history_target: Rc::new(RefCell::new(String::new())),
            restoring_history: false,
            undo_available_announced: false,
            redo_available_announced: false,
            cursor: 0,
            selection_anchor: None,
            cursor_blink: crate::style::CursorBlink::new(),
            dragging_selection: false,
            preedit: String::new(),
            search_options: SearchOptions::default(),
            text_revision: 0,
            advance_cache: RefCell::new(None),
        }
    }

    /// Marks the value as changed so revision-keyed caches rebuild.
    fn touch_text(&mut self) {
        self.text_revision = self.text_revision.wrapping_add(1);
    }

    /// The lookup switches this box reports to a host (I-025).
    pub fn search_options(&self) -> SearchOptions {
        self.search_options
    }

    /// Replaces the lookup switches (I-025).
    pub fn set_search_options(&mut self, options: SearchOptions) {
        self.search_options = options;
    }

    /// Finds the current query in `haystack` from `from` (I-025).
    pub fn find_in(&self, haystack: &str, from: usize) -> Option<(usize, usize)> {
        find_in(haystack, &self.text, from, self.search_options)
    }

    /// The uncommitted IME composition this field is showing (I-024).
    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    /// Returns the current text content.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// How the typed value is aligned within its own box.
    pub fn alignment(&self) -> crate::core::Alignment {
        self.alignment
    }

    /// Sets how the typed value is aligned within its own box.
    ///
    /// Horizontal only. A `top`/`bottom` alignment is **ignored**, because the value is centred
    /// vertically in the field band by the field's own layout — the property route refuses it
    /// through [`crate::widget::capability::coercion::expect_horizontal_alignment`], and this setter
    /// matching that keeps the two entry points from disagreeing.
    pub fn set_alignment(&mut self, alignment: crate::core::Alignment) {
        if alignment.to_horizontal().is_none() || self.alignment == alignment {
            return;
        }
        self.alignment = alignment;
        self.base.request_redraw();
    }

    /// Returns the current text content (alias for `text()`).
    pub fn get_text(&self) -> &str {
        &self.text
    }

    /// Sets the text content. Emits `text_changed` if the text actually changes.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.text != text {
            let before = self.text.clone();
            self.text = text.clone();
            self.touch_text();
            if !self.restoring_history {
                *self.history_target.borrow_mut() = self.text.clone();
                self.undo_stack.push(Box::new(TextSpliceCommand::new(
                    self.history_target.clone(),
                    &before,
                    &self.text,
                    "Edit text",
                    "search_box_text",
                )));
            }
            // A programmatic write replaces the value, so the caret belongs at its end and any
            // selection is meaningless.
            self.cursor = self.text.len();
            self.selection_anchor = None;
            self.text_changed.emit_lazy(|| text);
            self.refresh_edit_capabilities();
            self.base.request_redraw();
        }
    }

    /// Returns the current placeholder text.
    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// Sets the placeholder text shown when the search box is empty.
    pub fn set_placeholder(&mut self, placeholder: &str) {
        if self.placeholder == placeholder {
            return;
        }
        self.placeholder = placeholder.to_string();
        self.base.request_redraw();
    }

    /// Returns whether this search box currently has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Sets the focused state.
    pub fn set_focused(&mut self, focused: bool) {
        if self.focused != focused {
            self.focused = focused;
            if focused {
                self.cursor_blink.start();
            } else {
                self.cursor_blink.stop();
                self.selection_anchor = None;
            }
            self.base.request_redraw();
            if focused {
                self.base.focus_gained.emit();
            } else {
                self.base.focus_lost.emit();
            }
        }
    }

    /// The caret's byte offset in the value.
    pub fn cursor_position(&self) -> usize {
        self.cursor
    }

    /// Moves the caret, clearing the selection unless `extend` is set.
    ///
    /// The offset is clamped to the value and snapped to a character boundary, so slicing the
    /// value at the caret is always valid.
    pub fn set_cursor_position(&mut self, position: usize) {
        let position = crate::widget::text_utils::floor_char_boundary(
            &self.text,
            position.min(self.text.len()),
        );
        if self.cursor == position && self.selection_anchor.is_none() {
            return;
        }
        self.cursor = position;
        self.selection_anchor = None;
        self.base.request_redraw();
    }

    /// The selected byte range, or `None` when nothing is selected.
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?;
        let (start, end) =
            if anchor <= self.cursor { (anchor, self.cursor) } else { (self.cursor, anchor) };
        (start != end).then_some((start, end))
    }

    /// The selected text, or an empty string when nothing is selected.
    pub fn selected_text(&self) -> String {
        self.selection_range()
            .map_or_else(String::new, |(start, end)| self.text[start..end].to_string())
    }

    /// Selects the whole value.
    pub fn select_all(&mut self) {
        if self.text.is_empty() {
            return;
        }
        self.selection_anchor = Some(0);
        self.cursor = self.text.len();
        self.base.request_redraw();
    }

    /// Clears the selection without moving the caret.
    pub fn clear_selection(&mut self) {
        if self.selection_anchor.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Advances the caret blink. Returns whether it owes another frame.
    pub fn tick(&mut self, delta_ms: u32) -> bool {
        if !self.focused {
            return false;
        }
        let running = self.cursor_blink.tick(delta_ms);
        if running {
            self.base.request_frame_repaint();
        }
        running
    }

    /// Moves the caret by `delta` characters, extending the selection when `extend` is set.
    fn move_caret(&mut self, delta: i32, extend: bool) {
        let mut target = self.cursor;
        if delta < 0 {
            for _ in 0..delta.unsigned_abs() {
                target = crate::widget::text_utils::previous_char_boundary(&self.text, target);
            }
        } else {
            for _ in 0..delta.unsigned_abs() {
                target = crate::widget::text_utils::next_char_boundary(&self.text, target);
            }
        }
        self.move_caret_to(target, extend);
    }

    /// Moves the caret to `position`, extending the selection when `extend` is set.
    fn move_caret_to(&mut self, position: usize, extend: bool) {
        let position = crate::widget::text_utils::floor_char_boundary(
            &self.text,
            position.min(self.text.len()),
        );
        if extend {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
        } else {
            self.selection_anchor = None;
        }
        if self.cursor != position {
            self.cursor = position;
            self.base.request_redraw();
        }
    }

    /// Removes the selection, or the character before the caret when there is none.
    fn backspace(&mut self) {
        let (start, end) = self.selection_range().unwrap_or_else(|| {
            let start = crate::widget::text_utils::previous_char_boundary(&self.text, self.cursor);
            (start, self.cursor)
        });
        if start == end {
            return;
        }
        let removed = self.text[start..end].to_string();
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.selection_anchor = None;
        // Through the undo stack like every other edit (I-022). A bare buffer write left
        // `Ctrl+Z` skipping the backspace and undoing an older edit instead.
        self.record_splice(start, &removed, "");
    }

    /// Removes the selection, or the character after the caret when there is none.
    fn delete_forward(&mut self) {
        let (start, end) = self.selection_range().unwrap_or_else(|| {
            let end = crate::widget::text_utils::next_char_boundary(&self.text, self.cursor);
            (self.cursor, end)
        });
        if start == end {
            return;
        }
        let removed = self.text[start..end].to_string();
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.selection_anchor = None;
        self.record_splice(start, &removed, "");
    }

    /// Clears the text content. Emits `text_changed` if the text was non-empty.
    pub fn clear(&mut self) {
        if !self.text.is_empty() {
            self.set_text(String::new());
        }
    }

    /// Reverts the most recent edit in this search box.
    ///
    /// Returns `false` and changes nothing when there is nothing to undo;
    /// otherwise emits `text_changed` with the restored text.
    pub fn undo(&mut self) -> bool {
        if self.undo_stack.undo().is_err() {
            return false;
        }
        self.restore_history_text();
        true
    }

    /// Reapplies the most recently undone edit.
    ///
    /// Returns `false` and changes nothing when there is nothing to redo;
    /// otherwise emits `text_changed` with the restored text.
    pub fn redo(&mut self) -> bool {
        if self.undo_stack.redo().is_err() {
            return false;
        }
        self.restore_history_text();
        true
    }

    /// Returns whether there is an edit to undo.
    pub fn can_undo(&self) -> bool {
        self.undo_stack.can_undo()
    }
    /// Returns whether there is an undone edit to reapply.
    pub fn can_redo(&self) -> bool {
        self.undo_stack.can_redo()
    }

    /// Emits the undo/redo availability signals when their answers have changed.
    ///
    /// Edge-triggered against the value last announced, the same pattern `TextEdit` uses: a host
    /// menu can enable or disable its Undo/Redo items from the signal, and an edit that leaves the
    /// history unchanged stays quiet.
    fn refresh_edit_capabilities(&mut self) {
        let undo = self.can_undo();
        if undo != self.undo_available_announced {
            self.undo_available_announced = undo;
            self.undo_available.emit(undo);
        }
        let redo = self.can_redo();
        if redo != self.redo_available_announced {
            self.redo_available_announced = redo;
            self.redo_available.emit(redo);
        }
    }

    fn restore_history_text(&mut self) {
        self.restoring_history = true;
        self.text = self.history_target.borrow().clone();
        self.touch_text();
        self.restoring_history = false;
        // Clamp the caret to the restored value; undo used to leave it past the new length, which
        // made the next edit slice out of bounds (I-023).
        self.cursor = crate::widget::text_utils::floor_char_boundary(
            &self.text,
            self.cursor.min(self.text.len()),
        );
        self.selection_anchor = None;
        self.text_changed.emit_lazy(|| self.text.clone());
        self.refresh_edit_capabilities();
        self.base.request_redraw();
    }

    /// Appends platform-committed text to the query (D09-INPUT-01).
    ///
    /// The desktop backends deliver a printable character or an IME commit as
    /// `Event::TextInput`/`Event::ImeCommit`, not as a `KeyPress`. Both that variant and the
    /// `KeyPress` printable arm funnel through here so the append — and the `changed` signal it
    /// emits through `set_text` — has a single implementation. Control characters are dropped so a
    /// stray one cannot replace the query with a non-printing value.
    fn append_committed_text(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
            return;
        }
        // Insert at the caret, replacing any selected range. Insertion used to be
        // end-anchored, so there was no way to correct a typo in the middle of a query.
        let (start, end) = self.selection_range().unwrap_or((self.cursor, self.cursor));
        let removed = self.text[start..end].to_string();
        self.text.replace_range(start..end, &filtered);
        self.cursor = start + filtered.len();
        self.selection_anchor = None;
        // I-110: this entry point now pushes the same undo step `set_text` does, so a query typed
        // through `TextInput` can be undone like one typed through the programmatic route.
        self.record_splice(start, &removed, &filtered);
        self.base.request_redraw();
    }

    /// Records one in-place splice as the undo step and emits `text_changed` (I-001/I-022).
    fn record_splice(&mut self, offset: usize, removed: &str, inserted: &str) {
        if self.restoring_history {
            return;
        }
        self.touch_text();
        {
            let mut target = self.history_target.borrow_mut();
            let start = offset.min(target.len());
            let end = (start + removed.len()).min(target.len());
            target.replace_range(start..end, inserted);
        }
        self.undo_stack.push(Box::new(TextSpliceCommand::from_splice(
            self.history_target.clone(),
            offset,
            removed.to_string(),
            inserted.to_string(),
            "Edit text",
            "search_box_text",
        )));
        self.text_changed.emit_lazy(|| self.text.clone());
        self.refresh_edit_capabilities();
        self.base.request_redraw();
    }

    /// Files `before` as one undo step and emits `text_changed`.
    fn record_edit(&mut self, before: String) {
        if self.restoring_history {
            return;
        }
        self.touch_text();
        *self.history_target.borrow_mut() = self.text.clone();
        self.undo_stack.push(Box::new(TextSpliceCommand::new(
            self.history_target.clone(),
            &before,
            &self.text,
            "Edit text",
            "search_box_text",
        )));
        self.text_changed.emit_lazy(|| self.text.clone());
        self.refresh_edit_capabilities();
    }

    /// Copies the selected text to the platform clipboard (I-110).
    #[cfg(not(alloc_frugal))]
    fn copy_selection_to_clipboard(&self) -> Option<String> {
        let selected = self.selected_text();
        if selected.is_empty() {
            return None;
        }
        crate::set_clipboard_text(&selected);
        Some(selected)
    }

    #[cfg(alloc_frugal)]
    fn copy_selection_to_clipboard(&self) -> Option<String> {
        None
    }

    /// Inserts the platform clipboard's text at the caret (I-110).
    #[cfg(not(alloc_frugal))]
    fn paste_from_clipboard(&mut self) {
        let text = crate::get_clipboard_text();
        if !text.is_empty() {
            self.append_committed_text(&text);
        }
    }

    #[cfg(alloc_frugal)]
    fn paste_from_clipboard(&mut self) {}

    /// The byte offset a horizontal pixel points at, using the same fitted origin the paint uses.
    fn byte_index_at_x(&self, x: i32) -> usize {
        if self.text.is_empty() {
            return 0;
        }
        let font = effective_font(self.style());
        let rect = self.field_rect();
        let icon_margin = 10;
        let icon_size = 14;
        let clear_btn_size = 16;
        let clear_margin = 8;
        let text_x = rect.x + icon_margin + icon_size + 6;
        let text_width = rect.width as i32
            - (icon_margin + icon_size + 6 + clear_margin + clear_btn_size + clear_margin);
        let value_box = Rect::new(text_x, rect.y, text_width.max(1) as u32, rect.height);
        let advance = self.prefix_advance(font, self.text.len());
        let origin = crate::render::fitted_origin(
            value_box,
            advance,
            self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left),
        );
        let dx = (x - origin.x).max(0);
        // A reordered (RTL) value paints its clusters in visual order, so the click is mapped
        // back through the same permutation before the logical boundary search (UX6-02).
        if let Some(byte) = self.visual_byte_at(font, dx) {
            return byte;
        }
        // Read the cached boundaries instead of shaping every glyph on each press (IP-007).
        let cuts = self.advance_cuts(font);
        let mut best = 0usize;
        for window in cuts.windows(2) {
            let (_, previous) = window[0];
            let (offset, cumulative) = window[1];
            let advance = cumulative - previous;
            if dx < previous + advance / 2 {
                break;
            }
            best = offset;
        }
        best
    }

    /// The cumulative per-character advances of the value for `font` (IP-007).
    fn advance_cuts(&self, font: &Font) -> Vec<(usize, i32)> {
        if let Some(cache) = self.advance_cache.borrow().as_ref() {
            if cache.revision == self.text_revision && cache.font == *font {
                return cache.cuts.clone();
            }
        }
        let mut cuts = Vec::with_capacity(self.text.len() + 1);
        cuts.push((0usize, 0i32));
        let mut advance = 0i32;
        for (start, ch) in self.text.char_indices() {
            advance +=
                estimate_text_width(&self.text[start..start + ch.len_utf8()], font, 1.0) as i32;
            cuts.push((start + ch.len_utf8(), advance));
        }
        *self.advance_cache.borrow_mut() = Some(SearchAdvanceCache {
            revision: self.text_revision,
            font: font.clone(),
            cuts: cuts.clone(),
        });
        cuts
    }

    /// The advance of `text[..end]`, read from the revision cache (IP-007).
    fn prefix_advance(&self, font: &Font, end: usize) -> i32 {
        let end =
            crate::widget::text_utils::floor_char_boundary(&self.text, end.min(self.text.len()));
        let cuts = self.advance_cuts(font);
        cuts.iter()
            .find(|(offset, _)| *offset >= end)
            .map(|(_, advance)| *advance)
            .unwrap_or_else(|| cuts.last().map(|(_, advance)| *advance).unwrap_or(0))
    }

    /// The caret's advance, routed through the **visual** order when the value reorders.
    ///
    /// The renderer paints a right-to-left value in visual order, so the logical prefix advance
    /// puts the caret at the opposite end of the run (UX6-02). An all-LTR value keeps the cached
    /// logical prefix untouched, which is the zero-allocation steady state.
    fn caret_advance(&self, font: &Font, byte: usize) -> i32 {
        self.visual_prefix_advance(font, byte).unwrap_or_else(|| self.prefix_advance(font, byte))
    }

    /// The **visual** advance of the caret at `byte`, or `None` for a value that paints in
    /// logical order.
    fn visual_prefix_advance(&self, font: &Font, byte: usize) -> Option<i32> {
        if !crate::render::text::bidi::has_rtl_char(&self.text) {
            return None;
        }
        let cuts = self.advance_cuts(font);
        if cuts.len() < 2 {
            return None;
        }
        let (ranges, advances) = ranges_and_advances(&cuts);
        let levels = crate::render::text::line::line_bidi_levels(&self.text, &ranges, font, 1.0);
        crate::render::text::bidi::caret_visual_advance_from_levels(
            levels.as_ref(),
            &ranges,
            &advances,
            byte,
        )
        .map(|x| x.round() as i32)
    }

    /// The logical byte boundary nearest a **visual** `x`, or `None` for a left-to-right value.
    fn visual_byte_at(&self, font: &Font, x: i32) -> Option<usize> {
        if !crate::render::text::bidi::has_rtl_char(&self.text) {
            return None;
        }
        let cuts = self.advance_cuts(font);
        if cuts.len() < 2 {
            return None;
        }
        let (ranges, advances) = ranges_and_advances(&cuts);
        let levels = crate::render::text::line::line_bidi_levels(&self.text, &ranges, font, 1.0);
        let boundary = crate::render::text::bidi::caret_boundary_from_visual_advance(
            levels.as_ref(),
            &ranges,
            &advances,
            x as f32,
        )?;
        Some(cuts.get(boundary).map_or_else(|| self.text.len(), |&(offset, _)| offset))
    }
}

impl Widget for SearchBox {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// Reports the caret rectangle an IME candidate window anchors to (X-001).
    ///
    /// The x is the fitted origin plus the cached prefix advance, the same model the paint and
    /// the press hit test use; the vertical band is the field's content inset.
    fn input_method_query(&self) -> Option<crate::widget::widget_trait::InputMethodQuery> {
        let rect = self.field_rect();
        let font = effective_font(self.style());
        let text_x = rect.x + leading_slot() as i32;
        let text_width = rect.width.saturating_sub(leading_slot() + trailing_slot()) as i32;
        let value_box = Rect::new(text_x, rect.y, text_width.max(1) as u32, rect.height);
        let advance = self.prefix_advance(font, self.text.len());
        let origin = crate::render::fitted_origin(
            value_box,
            advance,
            self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left),
        );
        let caret = crate::widget::text_utils::floor_char_boundary(&self.text, self.cursor);
        let x = origin.x + self.caret_advance(font, caret);
        Some(crate::widget::widget_trait::InputMethodQuery {
            caret_rect: Rect::new(
                x.min(rect.x + rect.width as i32 - 1).max(rect.x),
                rect.y + 2,
                1,
                rect.height.saturating_sub(4).max(1),
            ),
            caret_byte: Some(caret),
        })
    }

    fn size_hint(&self) -> crate::core::Size {
        // A search box is a text field with a magnifier in it, so it reports the field's
        // own minimum height — the same 48 a `lineedit` reports, which is what stops the
        // two entry controls in one form being different sizes.
        //
        // The width is measured rather than fixed at 200: a hint that ignored the placeholder
        // clipped a localised "Search…" longer than the default, and one that ignored the
        // current value made a query wider than the field the layout had already chosen. Both
        // strings are measured and the wider one wins, so the hint cannot shrink when the
        // caller types a longer query than the placeholder it replaced.
        let font = effective_font(self.style());
        let placeholder_width = estimate_text_width(&self.placeholder, font, 1.0);
        let text_width = estimate_text_width(&self.text, font, 1.0);
        let content = placeholder_width.max(text_width);
        let width = (leading_slot() + content + trailing_slot()).max(SEARCH_BOX_MIN_WIDTH);
        crate::core::Size::new(width, dimensions::SEARCH_BOX_FIELD_HEIGHT)
    }

    /// A focused field owes frames for as long as its caret blinks.
    fn is_animating(&self) -> bool {
        self.focused && self.cursor_blink.is_running()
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
            "text_changed" => {
                Some(EventSignalRef::mapped("text_changed", &self.text_changed, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "search_submitted" => {
                Some(EventSignalRef::mapped("search_submitted", &self.search_submitted, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "canceled" => Some(EventSignalRef::unit("canceled", &self.canceled)),
            "undo_available" => {
                Some(EventSignalRef::mapped("undo_available", &self.undo_available, |v| {
                    CapabilityValue::Bool(*v)
                }))
            }
            "redo_available" => {
                Some(EventSignalRef::mapped("redo_available", &self.redo_available, |v| {
                    CapabilityValue::Bool(*v)
                }))
            }
            _ => None,
        }
    }
}

/// `SearchBox`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_input.in.rs` / `access_write_input.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before.
impl WidgetProperties for SearchBox {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "text" => Ok(CapabilityValue::String(self.text().to_string())),
            "placeholder" => Ok(CapabilityValue::String(self.placeholder().to_string())),
            "alignment" => Ok(CapabilityValue::String(
                horizontal_alignment_to_str(self.alignment()).to_string(),
            )),
            "cursor_position" => Ok(CapabilityValue::UInt(self.cursor_position() as u64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "text" => {
                self.set_text(expect_string(value)?);
                Ok(())
            }
            "placeholder" => {
                self.set_placeholder(&expect_string(value)?);
                Ok(())
            }
            "alignment" => {
                self.set_alignment(expect_horizontal_alignment(value)?);
                Ok(())
            }
            "cursor_position" => {
                self.set_cursor_position(crate::widget::capability::coercion::expect_usize(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["text", "placeholder", "alignment",  "cursor_position",BASE_PROPERTY_NAMES]
    }

    /// Runs one of the commands `search_box` publishes.
    ///
    /// `clear` is the zero-argument action and goes through the control's own method, so
    /// the `text_changed` signal and the empty-text short circuit stay in one place.
    /// `set_text` and `set_placeholder` assign state and need a payload, so they are
    /// answered through the property route.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear" => {
                self.clear();
                Ok(())
            }
            "set_text" | "set_placeholder" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

impl SearchBox {
    /// The field the control actually paints.
    ///
    /// # Why the field is not the control's rectangle
    ///
    /// A search box is a text field, and every other field in this crate
    /// ([`crate::widget::LineEdit`]) is [`dimensions::TEXT_FIELD_MIN_HEIGHT`] tall, full
    /// width, centred in the area it is given. This control painted a **240x120**
    /// stadium (`rx=6`) in the census cell — a pill four times the height of the input it
    /// shares a form with — so a search box and a text field side by side did not even
    /// look like the same kind of control. [`ControlMetrics::full_width_band`] is the
    /// shared derivation: full width, the field's own height, centred. Everything the
    /// control paints — the fill, the border, the magnifier, the value and the clear
    /// button — and everything it hit-tests is placed from this one box, so the ink and
    /// the clickable area cannot drift apart.
    fn field_rect(&self) -> Rect {
        ControlMetrics::full_width_band(self.geometry(), dimensions::SEARCH_BOX_FIELD_HEIGHT)
    }

    /// What a primary press at `pos` does: the clear button erases the query, and anywhere else on
    /// the field focuses it and places the caret / anchors a selection.
    ///
    /// Shared by the mouse arm and the touch arms, so a finger and a pointer enter the same state.
    fn press_with_pointer(&mut self, pos: Point) {
        // Check if clear button was clicked. The circle is placed from the **drawn
        // field**, not from the control's rectangle: the two used to be the same
        // box, so the hit test silently agreed with the ink by accident, and once
        // the field became a centred band they would have diverged — the X would
        // have been painted in the field but clickable where the rectangle was.
        if !self.text.is_empty() {
            let rect = self.field_rect();
            let clear_margin = SEARCH_BOX_CLEAR_MARGIN as i32;
            let clear_btn_size = SEARCH_BOX_CLEAR_BUTTON as i32;
            let center_y = rect.y + rect.height as i32 / 2;
            let clear_cx = rect.x + rect.width as i32 - clear_margin - clear_btn_size / 2;
            let clear_cy = center_y;
            let dx = pos.x - clear_cx;
            let dy = pos.y - clear_cy;
            let clear_radius = clear_btn_size as u32 / 2;
            // Hit-test within the clear button circle
            if dx * dx + dy * dy <= (clear_radius as i32 * clear_radius as i32) {
                self.clear();
                return;
            }
        }
        // Click on the search box → gain focus and place the caret where it landed.
        self.set_focused(true);
        let position = self.byte_index_at_x(pos.x);
        self.cursor = position;
        // I-110: a press anchors a selection a drag can extend.
        self.selection_anchor = Some(position);
        self.dragging_selection = true;
        self.base.request_redraw();
    }
}

impl Draw for SearchBox {
    fn draw(&mut self, context: &mut RenderContext) {
        let is_enabled = self.base.is_enabled();
        // The field's own box: every child measurement below is taken from it rather
        // than from the control's rectangle, so the magnifier, the value and the clear
        // button stay on the field's middle line in any layout.
        let rect = self.field_rect();
        // A field with no height left to paint is not a field: the guard keeps the
        // magnifier and the clear button from being emitted as zero-extent elements, and
        // it is why the geometry queries below can assume a non-empty box.
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let icon_size = SEARCH_BOX_ICON_SIZE as i32;
        let icon_margin = SEARCH_BOX_ICON_MARGIN as i32;
        let clear_btn_size = SEARCH_BOX_CLEAR_BUTTON as i32;
        let clear_margin = SEARCH_BOX_CLEAR_MARGIN as i32;
        let text_x = rect.x + leading_slot() as i32;
        // The clear button only paints when there is text, but its margin is reserved either
        // way so the value's box does not jump when the first character arrives.
        let trailing = if self.text.is_empty() {
            SEARCH_BOX_CLEAR_MARGIN as i32
        } else {
            clear_margin + clear_btn_size + clear_margin
        };
        let text_width = rect.width as i32 - leading_slot() as i32 - trailing;
        let text_rect = Rect::new(text_x, rect.y, text_width.max(1) as u32, rect.height);
        let center_y = rect.y + rect.height as i32 / 2;

        // — Background —
        //
        // A stadium on the field's own box, so the radius is half the field's height
        // rather than a literal 6 written for a 28 px field: at 48 the two disagree, and
        // the border below must follow the same curve or the two edges cross.
        let field_radius = rect.height / 2;
        // From the style, not a literal. This painted a fixed light grey in every state and
        // so stayed light in a dark theme: the theme resolved a search box's colour, handed
        // it to the widget, and the widget ignored it. The three-state ladder is kept, but
        // it is now *derived* from the resolved colour — a focused box is the resolved
        // colour blended toward the accent, a disabled one is faded — so the states stay
        // distinguishable *and* follow the theme.
        let style = self.style();
        // Resolved once, because the three branches below all need it and re-resolving would
        // take the theme lock three times inside one draw.
        let themed = crate::style::resolved_theme_style_shared("search_box");
        let themed_bg = themed.as_ref().and_then(|resolved| resolved.background_color);
        let themed_border = themed.as_ref().and_then(|resolved| resolved.border_color);
        // Precedence: an explicit style wins, then the theme, then the original literal as a
        // last resort so an inactive theme still gives the widget a defined appearance.
        let accent = style.border_color.or(themed_border);
        let base_bg =
            style.background_color.or(themed_bg).unwrap_or(Color::rgba(235, 235, 235, 200));
        // The page this field sits in, read once: a disabled fill recedes toward it.
        let window_fill =
            crate::style::palette_shared().map(|colors| colors.background).unwrap_or(Color::WHITE);
        let bg_color = if !is_enabled {
            // A disabled field recedes toward the page it sits in. The comment here claimed that
            // "blending toward white expresses energy taken out", but white is not a direction: on
            // a dark field the disabled fill moves *away* from the window, and the disabled state
            // ends up the more prominent of the two.
            self.base.disabled_surface_near(base_bg, window_fill)
        } else if self.focused {
            base_bg.blend(&accent.unwrap_or(Color::rgba(60, 140, 255, 200)), 0.18)
        } else if self.base.is_hovered() || self.base.is_pressed() {
            // # Why hover comes last
            //
            // Focus is a stronger claim than hover — a focused field is the one keystrokes go
            // to — so a field that is both keeps the focus tint. This arm is what a *pointer*
            // over an unfocused field gets, and without it the one state a user most often
            // produces (pointing at the box before clicking it) painted the resting fill.
            // The weight is `StateOverlay::fill_blend`, so it matches the theme's own
            // `"<kind>:hover"` key rather than a private constant.
            let overlay = crate::style::StateOverlay::from_base(
                self.base.is_hovered(),
                self.base.is_pressed(),
                false,
            );
            base_bg.blend(&base_bg.contrast_color(), overlay.fill_blend())
        } else {
            base_bg
        };
        context.fill_rounded_rect(rect, field_radius, bg_color);

        // — Focus border —
        if self.focused && is_enabled {
            context.draw_rounded_rect_stroke(
                rect,
                field_radius,
                accent.unwrap_or(Color::rgba(60, 140, 255, 200)),
                2,
            );
        } else {
            context.draw_rounded_rect_stroke(
                rect,
                field_radius,
                style.border_color.unwrap_or(Color::rgba(200, 200, 200, 160)),
                1,
            );
        }

        // — Search icon (magnifying glass) —
        let icon_cx = rect.x + icon_margin + icon_size / 2;
        let icon_cy = center_y;
        let icon_color = if is_enabled {
            Color::rgba(140, 140, 140, 220)
        } else {
            Color::rgba(180, 180, 180, 120)
        };

        // Draw circle part of magnifying glass
        let circle_radius = icon_size as u32 * 5 / 14; // ~5 pixel radius
        context.draw_circle(Point::new(icon_cx - 1, icon_cy - 1), circle_radius, icon_color);
        // Draw handle (angled line)
        let handle_start_x = icon_cx - 1 + circle_radius as i32;
        let handle_start_y = icon_cy - 1 + circle_radius as i32;
        let handle_end_x = handle_start_x + 4;
        let handle_end_y = handle_start_y + 4;
        context.draw_line(
            Point::new(handle_start_x, handle_start_y),
            Point::new(handle_end_x, handle_end_y),
            icon_color,
        );

        // — Text / Placeholder —
        // The **effective font** — the resolved theme/caller font, via the shared accessor — so the
        // value/placeholder honours the theme body font and the user's text scale (D09-STYLE-01).
        let font = effective_font(self.style());
        // The typed text is the control's ink, so it follows the theme; the previous literal
        // `30,30,30` was written for a light field and rendered at 1.7:1 once the field's own
        // background resolved to a dark surface. The placeholder stays dimmer than the ink on
        // purpose (it is a hint, not a value), but it is derived from the ink now rather than
        // being a second fixed grey that could not match either appearance.
        let ink = crate::style::palette_shared()
            .map(|colors| colors.foreground)
            .unwrap_or(Color::rgba(30, 30, 30, 230));
        let text_color = if !is_enabled {
            // Derived from the field the text sits on, not blended toward a fixed white: a text
            // colour moved toward `Color::WHITE` goes *up* in contrast on the dark appearance
            // (where the field is dark) and *down* on the light one, so one appearance got a
            // "disabled" label that was more prominent than the enabled one.
            self.base.disabled_ink_on(ink, bg_color)
        } else if !self.text.is_empty() {
            ink
        } else {
            ink.blend(&Color::WHITE, 0.55)
        };
        let display_text = if self.text.is_empty() { &self.placeholder } else { &self.text };
        // I-024: the uncommitted composition is painted after the value, at the caret's side. It
        // is an owned string only while a session is active, so the ordinary frame pays nothing.
        let mut composed = String::new();
        let display_text: &str = if self.preedit.is_empty() {
            display_text
        } else {
            composed.push_str(display_text);
            composed.push_str(&self.preedit);
            &composed
        };
        let value_align = self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left);
        // The origin the value is laid out from. Both the selection band and the caret use it,
        // so a centred or right-aligned query keeps its decorations on the glyphs instead of at
        // the field's leading edge.
        let value_advance = context.measure_text(display_text, font).width as i32;
        let value_origin = crate::render::fitted_origin(text_rect, value_advance, value_align);
        let text_line = context.text_line(text_rect, font);

        // — Selection band —
        if !self.text.is_empty() {
            if let Some((start, end)) = self.selection_range() {
                let start_x = value_origin.x + self.caret_advance(font, start);
                let end_x = value_origin.x + self.caret_advance(font, end);
                // The two logical offsets can swap visual sides in an RTL run, so order them
                // before building the band (UX6-02).
                let (start_x, end_x) =
                    if start_x <= end_x { (start_x, end_x) } else { (end_x, start_x) };
                let right =
                    (value_origin.x + value_advance).min(text_rect.x + text_rect.width as i32);
                let left = start_x.min(right);
                let right = end_x.min(right).max(left);
                context.fill_rect(
                    Rect::new(
                        left,
                        text_line.y,
                        (right - left).max(0) as u32,
                        text_line.height.max(1),
                    ),
                    accent.unwrap_or(Color::rgba(60, 140, 255, 200)).with_alpha(90),
                );
            }
        }

        // The field's own line box. A glyph origin is the box's top-left edge, so the old
        // `text_rect.y + text_rect.height / 2 + 4` put that edge on the field's middle line and
        // drew the text half a line low. The value is drawn only when there is one: the
        // placeholder is *text the caller supplied*, so an empty placeholder with no value is
        // nothing to paint rather than a blank row.
        if !display_text.is_empty() {
            // The value (and the placeholder, which shares this run) is fitted into the field's
            // text box so a centred or right-aligned value is positioned against the box it is
            // aligned within rather than against a fixed inset.
            context.draw_text_fitted_ellipsis(
                Rect::new(text_rect.x, text_line.y, text_rect.width, text_line.height),
                display_text,
                font,
                text_color,
                value_align,
            );
        }

        // — Caret —
        // Drawn from the same origin and prefix measurement as the band, and clipped to the
        // field's text box. A focused field used to show no insertion point at all, so after a
        // click or a Tab there was nothing saying where typing would land.
        if self.focused && is_enabled && self.cursor_blink.is_visible() {
            let caret_byte =
                crate::widget::text_utils::floor_char_boundary(&self.text, self.cursor);
            let caret_x = value_origin.x + self.caret_advance(font, caret_byte);
            let caret_x = caret_x.min(text_rect.x + text_rect.width as i32 - 1).max(text_rect.x);
            context.draw_line(
                Point::new(caret_x, text_line.y),
                Point::new(caret_x, text_line.y + text_line.height as i32),
                text_color,
            );
        }

        // — Clear button (X circle) —
        if !self.text.is_empty() && is_enabled {
            let clear_cx = rect.x + rect.width as i32 - clear_margin - clear_btn_size / 2;
            let clear_cy = center_y;
            let clear_radius = clear_btn_size as u32 / 2;
            // Circle background
            context.fill_circle(
                Point::new(clear_cx, clear_cy),
                clear_radius,
                Color::rgba(180, 180, 180, 200),
            );
            // X mark (two diagonal lines)
            let offset = 3;
            context.draw_line(
                Point::new(clear_cx - offset, clear_cy - offset),
                Point::new(clear_cx + offset, clear_cy + offset),
                Color::WHITE,
            );
            context.draw_line(
                Point::new(clear_cx + offset, clear_cy - offset),
                Point::new(clear_cx - offset, clear_cy + offset),
                Color::WHITE,
            );
        }

        // ── Focus ring ──
        //
        // Only a keyboard focus draws it: a pointer (or touch) press focuses the box without
        // claiming visual focus, so no ring appears under the cursor. It follows the field's own
        // stadium radius, not a rounded-box radius the fill does not use.
        if self.base.draws_focus_ring() {
            let ring = crate::widget::metrics::FocusRing::for_control(rect, field_radius);
            if ring.is_drawable() {
                context.draw_rounded_rect_stroke(
                    ring.rect,
                    ring.radius,
                    crate::widget::metrics::focus_ring_color(bg_color.contrast_color()),
                    crate::widget::metrics::FOCUS_RING_WIDTH,
                );
            }
        }
    }
}

impl EventHandler for SearchBox {
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                self.press_with_pointer(*pos);
            }
            // UX6-09: a double-click selects the word under the pointer, the same rule the
            // `LineEdit` family applies. Without this arm the gesture did nothing at all, while
            // the identical gesture selected a word one control over.
            Event::MouseDoubleClick { pos, button, .. }
                if *button == 1 && self.field_rect().contains_point(*pos) =>
            {
                let index = self.byte_index_at_x(pos.x);
                let (start, end) = crate::widget::text_utils::word_range_at(&self.text, index);
                self.selection_anchor = Some(start);
                self.cursor = end;
                self.dragging_selection = false;
                self.base.request_redraw();
            }
            Event::MouseMove { pos } => {
                // I-110: a pointer drag extends the selection the press began.
                if self.dragging_selection {
                    self.cursor = self.byte_index_at_x(pos.x);
                    self.base.request_redraw();
                }
            }
            Event::MouseRelease { pos: _, button, .. } if *button == 1 => {
                self.dragging_selection = false;
            }
            // ── Touch ──
            //
            // A finger takes the same route the pointer does: the contact focuses the box and
            // places the caret (or clears the query when it lands on the X), the lift ends the
            // selection drag, and a withdrawn contact clears the same latch. Without these arms
            // the control was unreachable on a touch-only host.
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => {
                self.press_with_pointer(*pos);
            }
            #[cfg(feature = "touch")]
            Event::TouchEnd { .. } => {
                self.dragging_selection = false;
            }
            #[cfg(feature = "touch")]
            event if crate::event::translator::is_touch_cancel(event) => {
                self.dragging_selection = false;
            }
            // A resolved tap is the click itself, so a host that reports taps rather than the raw
            // contact stream still focuses the box and lands the caret where the finger went. The
            // selection-drag latch is dropped again because a tap is a *completed* gesture: no
            // lift follows it.
            #[cfg(feature = "touch")]
            Event::Tap { pos } => {
                self.press_with_pointer(*pos);
                self.dragging_selection = false;
            }
            Event::FocusGained { .. } => {
                self.set_focused(true);
            }
            Event::FocusLost => {
                self.set_focused(false);
            }
            Event::KeyPress { key, modifiers } => {
                if !self.focused {
                    return;
                }
                // Undo and redo are the platform primary chord: Control+Z/Y on
                // Windows and Linux, Command+Z/Y on macOS. A shifted chord is a
                // different binding and stays unbound here.
                if primary_shortcut_pressed(*key, *modifiers, Key::Z) {
                    let _ = self.undo();
                    return;
                }
                if primary_shortcut_pressed(*key, *modifiers, Key::Y) {
                    let _ = self.redo();
                    return;
                }
                let mods = crate::shortcut::Modifiers::from_event_bits(*modifiers);
                let shift = mods.contains(crate::shortcut::Modifiers::SHIFT);
                // Primary+A selects the whole query, matching the text fields around it.
                if mods.contains(crate::shortcut::Modifiers::CTRL) && (*key == 65 || *key == 97) {
                    self.select_all();
                    return;
                }
                // I-110: the clipboard chords the other text fields publish.
                if primary_shortcut_pressed(*key, *modifiers, Key::C) {
                    let _ = self.copy_selection_to_clipboard();
                    return;
                }
                if primary_shortcut_pressed(*key, *modifiers, Key::X) {
                    let _ = self.copy_selection_to_clipboard();
                    if let Some((start, end)) = self.selection_range() {
                        let before = self.text.clone();
                        self.text.replace_range(start..end, "");
                        self.cursor = start;
                        self.selection_anchor = None;
                        self.record_edit(before);
                        self.base.request_redraw();
                    }
                    return;
                }
                if primary_shortcut_pressed(*key, *modifiers, Key::V) {
                    self.paste_from_clipboard();
                    return;
                }
                match *key {
                    key_codes::BACKSPACE => self.backspace(),
                    key_codes::DELETE_ASCII => self.delete_forward(),
                    key_codes::LEFT => self.move_caret(-1, shift),
                    key_codes::RIGHT => self.move_caret(1, shift),
                    key_codes::HOME => self.move_caret_to(0, shift),
                    key_codes::END => self.move_caret_to(self.text.len(), shift),
                    key_codes::ENTER => {
                        // Enter submits the query, then the field gives up focus. Escape only
                        // gives up focus: abandoning a search is not submitting it.
                        self.search_submitted.emit(self.text.clone());
                        self.set_focused(false);
                    }
                    27 => {
                        // Escape cancels: the field gives up focus and tells the host, the same
                        // `canceled` signal `SearchBar` publishes for the same gesture. Abandoning
                        // a search is not submitting it.
                        self.set_focused(false);
                        self.canceled.emit();
                    }
                    _ => {
                        // Printable content arrives as `Event::TextInput`/`ImeCommit` (W4-01)
                        // and the committed arm appends it. Taking the raw key as well typed
                        // every character twice on Windows.
                    }
                }
            }
            // Platform-committed text (D09-INPUT-01). This is where a printable character or an
            // IME commit actually arrives from the desktop backends, so without this branch the
            // search box received `TextInput` and dropped it — typing only worked because the
            // `KeyPress` path happened to be fed by the same producers. An unfocused box ignores it,
            // matching the key path above.
            Event::TextInput { text } | Event::ImeCommit { text } => {
                if self.focused {
                    self.preedit.clear();
                    self.append_committed_text(text);
                }
            }
            Event::ImePreedit { text, .. } => {
                // I-024: the composition is shown inline and never enters the value, so a host's
                // search runs on committed text only (the same contract as `SearchBar`).
                if self.focused {
                    self.preedit = text.clone();
                    self.base.request_redraw();
                }
            }
            _ => {
                self.base.handle_event(event);
            }
        }
    }
}

#[cfg(all(test, full_widgets))]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn search_box_default_creation() {
        let sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        assert_eq!(sb.text(), "");
        assert_eq!(sb.get_text(), "");
        assert_eq!(sb.placeholder(), "Search\u{2026}");
        assert!(!sb.is_focused());
        assert_eq!(sb.kind(), WidgetKind::SearchBox);
        assert!(sb.is_enabled());
    }

    #[test]
    fn search_box_set_text_get_text() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_text("hello");
        assert_eq!(sb.text(), "hello");
        assert_eq!(sb.get_text(), "hello");
    }

    #[test]
    fn search_box_set_text_emits_signal() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        let captured = Arc::new(Mutex::new(None::<String>));
        sb.text_changed.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<String>| {
                *captured.lock().unwrap() = Some(val.to_string());
            }
        });

        sb.set_text("world");
        assert_eq!(*captured.lock().unwrap(), Some("world".to_string()));
    }

    /// W6-47: Escape must report the cancellation, not only drop focus.
    ///
    /// The box used to call `set_focused(false)` alone, so a host had no way to tell an
    /// abandoned search from any other focus loss. The emitted signal is the same name and
    /// payload-free shape `SearchBar` publishes (`search_bar.rs`, Escape arm).
    #[test]
    fn escape_emits_canceled_signal() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_focused(true);
        assert!(sb.is_focused());

        let canceled = Arc::new(Mutex::new(false));
        sb.canceled.connect({
            let canceled = Arc::clone(&canceled);
            move || {
                *canceled.lock().unwrap() = true;
            }
        });

        sb.handle_event(&Event::KeyPress { key: 27, modifiers: 0 });

        assert!(!sb.is_focused(), "Escape still gives up focus");
        assert!(*canceled.lock().unwrap(), "Escape must emit the canceled signal");
    }

    // ─── D09-INPUT-01: platform-committed text reaches the query ───

    /// A `TextInput` from the platform must be appended to the query.
    ///
    /// # The defect this pins (D09-INPUT-01)
    ///
    /// The desktop backends deliver a printable character or an IME commit as `Event::TextInput`,
    /// not as a `KeyPress`; the handler only matched `KeyPress`, so committed text was dropped. The
    /// test feeds `TextInput` to prove that path itself is wired.
    #[test]
    fn text_input_is_appended_to_the_query() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_focused(true);
        sb.handle_event(&Event::TextInput { text: "hé".to_string() });
        assert_eq!(sb.text(), "hé");
    }

    /// An IME commit is appended the same way.
    #[test]
    fn ime_commit_is_appended_to_the_query() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_focused(true);
        sb.handle_event(&Event::ime_commit("你好"));
        assert_eq!(sb.text(), "你好");
    }

    /// Committed text emits `text_changed` once with the new value.
    #[test]
    fn text_input_emits_text_changed() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_focused(true);
        let last = Arc::new(Mutex::new(String::new()));
        sb.text_changed.connect({
            let last = Arc::clone(&last);
            move |val: Arc<String>| *last.lock().unwrap() = val.to_string()
        });
        sb.handle_event(&Event::TextInput { text: "abc".to_string() });
        assert_eq!(sb.text(), "abc");
        assert_eq!(*last.lock().unwrap(), "abc");
    }

    /// An unfocused box ignores committed text, matching the key gate.
    #[test]
    fn unfocused_ignores_text_input() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.handle_event(&Event::TextInput { text: "X".to_string() });
        assert_eq!(sb.text(), "");
    }

    /// A disabled box ignores committed text.
    #[test]
    fn disabled_ignores_text_input() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_enabled(false);
        sb.set_focused(true);
        sb.handle_event(&Event::TextInput { text: "X".to_string() });
        assert_eq!(sb.text(), "");
    }

    #[test]
    fn search_box_text_changed_signal_on_type() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        let last = Arc::new(Mutex::new(String::new()));
        sb.text_changed.connect({
            let last = Arc::clone(&last);
            move |val: Arc<String>| {
                *last.lock().unwrap() = val.to_string();
            }
        });

        // Simulate typing 'a', 'b', 'c'
        sb.set_focused(true);
        sb.handle_event(&Event::text_input("a")); // 'a'
        sb.handle_event(&Event::text_input("b")); // 'b'
        sb.handle_event(&Event::text_input("c")); // 'c'
        assert_eq!(sb.text(), "abc");
        assert_eq!(*last.lock().unwrap(), "abc");
    }

    #[test]
    fn search_box_placeholder_display() {
        let sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        // Default placeholder
        assert_eq!(sb.placeholder(), "Search\u{2026}");

        // Custom placeholder
        let mut sb_custom = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb_custom.set_placeholder("Find...");
        assert_eq!(sb_custom.placeholder(), "Find...");
    }

    #[test]
    fn search_box_clear_button_click() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_text("test text");
        assert_eq!(sb.text(), "test text");

        // Calculate clear button center position
        let clear_margin = 8;
        let clear_btn_size = 16;
        let rect = sb.geometry();
        let center_y = rect.y + rect.height as i32 / 2;
        let clear_cx = rect.x + rect.width as i32 - clear_margin - clear_btn_size / 2;
        let clear_cy = center_y;

        // Click the clear button
        sb.handle_event(&Event::MousePress {
            pos: Point::new(clear_cx, clear_cy),
            button: 1,
            modifiers: 0,
        });

        assert_eq!(sb.text(), "");
    }

    /// UX6-09: a double-click selects the word under the pointer, as `LineEdit` does.
    ///
    /// The gesture used to do nothing at all in this control, so the same action selected a word
    /// in the field next to it and was inert here.
    #[test]
    fn a_double_click_selects_the_word_under_the_pointer() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_text("alpha beta");
        sb.handle_event(&Event::MouseDoubleClick {
            pos: Point::new(2, 16),
            button: 1,
            modifiers: 0,
        });
        let (start, end) = sb.selection_range().expect("a double-click must select a word");
        assert_eq!(&sb.text()[start..end], "alpha");
    }

    #[test]
    fn search_box_clear_button_emits_signal() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        let captured = Arc::new(Mutex::new(None::<String>));
        sb.text_changed.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<String>| {
                *captured.lock().unwrap() = Some(val.to_string());
            }
        });

        sb.set_text("hello");

        // Clear via method
        sb.clear();
        assert_eq!(sb.text(), "");
        assert_eq!(*captured.lock().unwrap(), Some("".to_string()));
    }

    #[test]
    fn search_box_backspace() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_text("hello");
        sb.set_focused(true);

        sb.handle_event(&Event::KeyPress { key: 8, modifiers: 0 }); // Backspace
        assert_eq!(sb.text(), "hell");

        sb.handle_event(&Event::KeyPress { key: 8, modifiers: 0 }); // Backspace
        assert_eq!(sb.text(), "hel");
    }

    /// Delete removes the character after the caret, and does nothing at the end of the value.
    #[test]
    fn search_box_delete_removes_forward_from_the_caret() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_text("hello");
        sb.set_focused(true);

        // A click or an arrow can put the caret inside the value, and Delete then removes the
        // character in front of it rather than being a no-op everywhere.
        sb.set_cursor_position(2);
        sb.handle_event(&Event::KeyPress { key: 127, modifiers: 0 }); // Delete
        assert_eq!(sb.text(), "helo");

        // At the end there is nothing forward to remove.
        sb.set_cursor_position(sb.text().len());
        sb.handle_event(&Event::KeyPress { key: 127, modifiers: 0 }); // Delete
        assert_eq!(sb.text(), "helo");

        // Backspace still edits.
        sb.handle_event(&Event::KeyPress { key: 8, modifiers: 0 }); // Backspace
        assert_eq!(sb.text(), "hel");
    }

    #[test]
    fn search_box_set_placeholder_text() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_placeholder("Type to search...");
        assert_eq!(sb.placeholder(), "Type to search...");
    }

    #[test]
    fn search_box_focus_on_click() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        assert!(!sb.is_focused());

        sb.handle_event(&Event::MousePress { pos: Point::new(50, 16), button: 1, modifiers: 0 });
        assert!(sb.is_focused());
    }

    #[test]
    fn search_box_focus_lost_on_escape() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_focused(true);
        assert!(sb.is_focused());

        sb.handle_event(&Event::KeyPress { key: 27, modifiers: 0 }); // Escape
        assert!(!sb.is_focused());
    }

    #[test]
    fn search_box_disabled_blocks_events() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_enabled(false);

        sb.handle_event(&Event::MousePress { pos: Point::new(50, 16), button: 1, modifiers: 0 });
        assert!(!sb.is_focused());
        assert_eq!(sb.text(), "");
    }

    #[test]
    fn search_box_disabled_blocks_keyboard() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_enabled(false);
        sb.set_focused(true);

        sb.handle_event(&Event::KeyPress { key: 97, modifiers: 0 }); // 'a'
        assert_eq!(sb.text(), "");
    }

    #[test]
    fn search_box_svg_output() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        let svg = crate::widget::svg::render_to_svg(&mut sb);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("width=\"200\""));
        assert!(svg.contains("height=\"32\""));
    }

    #[test]
    fn search_box_svg_with_text() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        sb.set_text("testing");
        let svg = crate::widget::svg::render_to_svg(&mut sb);
        assert!(svg.starts_with("<svg"));
    }

    #[test]
    fn search_box_clear_non_empty_only() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        let captured = Arc::new(Mutex::new(0));
        let c = captured.clone();
        sb.text_changed.connect(move |_: Arc<String>| {
            *c.lock().unwrap() += 1;
        });

        // Clear when already empty — should not emit
        sb.clear();
        assert_eq!(*captured.lock().unwrap(), 0);

        // Set text and clear
        sb.set_text("data");
        assert_eq!(*captured.lock().unwrap(), 1);
        sb.clear();
        assert_eq!(*captured.lock().unwrap(), 2);
        assert_eq!(sb.text(), "");
    }

    #[test]
    fn search_box_no_duplicate_emit_on_set_same_text() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        let count = Arc::new(Mutex::new(0));
        let c = count.clone();
        sb.text_changed.connect(move |_: Arc<String>| {
            *c.lock().unwrap() += 1;
        });

        sb.set_text("hello");
        sb.set_text("hello"); // same text — should not emit
        assert_eq!(*count.lock().unwrap(), 1);
    }

    /// A search box is a text field, so it is the same height as one in any rectangle.
    ///
    /// This pins the defect the fix removes: the field was painted across the control's
    /// whole `rect`, so the 240x120 census cell drew a **240x120 stadium** (`rx=6`) while
    /// `lineedit` drew a 48 px band — two entry controls in one form that did not even
    /// look like the same kind of control. The field is now
    /// [`dimensions::TEXT_FIELD_MIN_HEIGHT`] tall, full width, centred, exactly as
    /// `lineedit` is.
    #[test]
    fn the_field_is_a_text_field_height_in_any_rectangle() {
        for height in [48u32, 120, 300] {
            let sb = SearchBox::new(Rect::new(0, 0, 240, height));
            let field = sb.field_rect();
            assert_eq!(
                field.height,
                dimensions::TEXT_FIELD_MIN_HEIGHT,
                "at control height {height}"
            );
            assert_eq!(field.width, 240, "the field spans the control's width");
            assert_eq!(field.y, (height - field.height) as i32 / 2, "at control height {height}");
        }
        // A control shorter than a field clamps it rather than painting outside.
        let short = SearchBox::new(Rect::new(0, 0, 240, 20));
        assert_eq!(short.field_rect().height, 20);
    }

    /// The emitted stadium is the field's own box, and its radius follows that box.
    ///
    /// The fill used to be `fill_rounded_rect(rect, 6, ..)` over a 240x120 rectangle, so
    /// the snapshot carried a near-rectangular slab; the radius is now half the field's
    /// height, which is what makes the two-entry-control shapes match.
    #[test]
    fn the_search_box_paints_a_field_rather_than_a_panel() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = crate::style::theme_test_guard();
        let mut sb = SearchBox::new(crate::widget::census::CENSUS_RECT);
        let svg = crate::widget::svg::render_to_svg(&mut sb);
        let field = sb.field_rect();
        assert_eq!(field.height, dimensions::TEXT_FIELD_MIN_HEIGHT);
        assert_eq!(field.y, 36, "a 48 px field centred in the 120 px cell");
        let radius = field.height / 2;
        assert!(
            svg.contains(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" ry=\"{}\"",
                field.x, field.y, field.width, field.height, radius, radius
            )),
            "the field's own box is what is painted: {svg}"
        );
        // The defect's signature: a fill the control's own height.
        assert!(
            !svg.contains(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"120\"",
                field.x, field.y, field.width
            )),
            "the control's own height would mean a panel fill: {svg}"
        );
    }

    /// An empty value with an empty placeholder paints no text at all.
    ///
    /// The value line is emitted only when there is something to draw, so a caller that
    /// cleared the placeholder gets a bare field rather than a blank text element.
    #[test]
    fn an_empty_value_and_placeholder_paint_no_text() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 240, 48));
        sb.clear();
        sb.set_placeholder("");
        let svg = crate::widget::svg::render_to_svg(&mut sb);
        assert!(!svg.contains("<text"), "nothing to write means nothing drawn: {svg}");
    }

    /// The clear button's hit circle is the one that was painted.
    ///
    /// The hit test used to read the control's rectangle, which happened to be the same
    /// box the X was drawn in; once the field became a centred band the two would have
    /// diverged, so this pins that a click lands on the X and a click on the field's
    /// empty row does not clear.
    #[test]
    fn the_clear_button_hit_circle_follows_the_drawn_field() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 240, 120));
        sb.set_text("query");
        let field = sb.field_rect();
        let clear_cx = field.x + field.width as i32 - 8 - 16 / 2;
        let clear_cy = field.y + field.height as i32 / 2;
        // A press on the X clears the value.
        sb.handle_event(&Event::MousePress {
            pos: Point::new(clear_cx, clear_cy),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(sb.text(), "", "a press on the drawn X clears");

        // A press above the field, inside the control's rectangle, does not clear.
        sb.set_text("query");
        sb.handle_event(&Event::MousePress {
            pos: Point::new(clear_cx, field.y - 10),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(sb.text(), "query", "a press outside the field must not clear");
    }

    /// Typing lands at the caret, and the editing keys act around it.
    ///
    /// The field used to be append-only, so a typo in the middle of a query could only be
    /// fixed by clearing everything after it.
    #[test]
    fn the_caret_drives_insertion_and_deletion() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 300, 40));
        sb.set_text("helo");
        sb.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });

        // Move the caret before the `o` and insert the missing letter.
        sb.handle_event(&Event::KeyPress { key: 37, modifiers: 0 });
        sb.handle_event(&Event::text_input("l")); // 'l'
        assert_eq!(sb.text(), "hello");
        assert_eq!(sb.cursor_position(), 4);

        // Delete removes the character after the caret.
        sb.handle_event(&Event::KeyPress { key: 36, modifiers: 0 }); // Home
        sb.handle_event(&Event::KeyPress { key: 127, modifiers: 0 }); // Delete
        assert_eq!(sb.text(), "ello");
        assert_eq!(sb.cursor_position(), 0);

        // Backspace with no selection at the start is a no-op.
        sb.handle_event(&Event::KeyPress { key: 8, modifiers: 0 });
        assert_eq!(sb.text(), "ello");

        // End returns the caret to the end.
        sb.handle_event(&Event::KeyPress { key: 35, modifiers: 0 });
        assert_eq!(sb.cursor_position(), 4);
    }

    /// Shift+arrows select a range and typing replaces it; the selection is painted.
    #[test]
    fn shift_selects_and_the_selection_is_painted() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 300, 40));
        sb.set_text("alpha");
        sb.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        let before = crate::widget::svg::render_to_svg(&mut sb);

        sb.handle_event(&Event::KeyPress { key: 37, modifiers: 1 });
        sb.handle_event(&Event::KeyPress { key: 37, modifiers: 1 });
        assert_eq!(sb.selection_range(), Some((3, 5)));
        assert_eq!(sb.selected_text(), "ha");
        let selected = crate::widget::svg::render_to_svg(&mut sb);
        assert_ne!(selected, before, "a selection must be visible");

        sb.handle_event(&Event::text_input("ha!"));
        assert_eq!(sb.text(), "alpha!");
        assert_eq!(sb.selection_range(), None);

        sb.select_all();
        assert_eq!(sb.selected_text(), "alpha!");
        sb.clear_selection();
        assert_eq!(sb.selection_range(), None);
    }

    /// Backspace and forward delete go through the undo stack (I-022).
    #[test]
    fn deletions_are_undoable() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 240, 30));
        sb.set_text("abc");
        sb.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        sb.handle_event(&Event::KeyPress { key: 8, modifiers: 0 });
        assert_eq!(sb.text(), "ab");
        assert!(sb.undo(), "the backspace is on the stack");
        assert_eq!(sb.text(), "abc");
        assert!(sb.undo(), "the programmatic write is the earlier step");
        assert_eq!(sb.text(), "");
    }

    /// The caret is clamped to the restored value, so a later edit cannot slice past the end (I-023).
    #[test]
    fn undo_clamps_the_caret() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 240, 30));
        sb.set_text("abcd");
        sb.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        assert!(sb.undo());
        assert_eq!(sb.text(), "");
        assert_eq!(sb.cursor_position(), 0, "the caret follows the shorter value");
        // Typing after the undo must not panic or land out of bounds.
        sb.handle_event(&Event::text_input("a"));
        assert_eq!(sb.text(), "a");
    }

    /// UX6-02 for the search field: caret and click follow the value's **visual** order.
    ///
    /// # What this pins
    ///
    /// The caret was measured on the logical byte prefix, which is the on-screen position only
    /// while the renderer paints the value left to right. A right-to-left query is reordered, so
    /// logical offset 0 belongs at the row's right end; before the mapping it sat at the left.
    #[cfg(feature = "text-bidi")]
    #[test]
    fn an_rtl_query_places_the_caret_and_a_click_through_the_visual_order() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 240, 48));
        // The leading Hebrew run makes the paragraph right-to-left; the Latin run is painted
        // to its left and has real measured advances in the default face.
        sb.set_text("\u{05d0}\u{05d1}\u{05d2} abc");

        sb.set_cursor_position(0);
        let at_start = sb
            .input_method_query()
            .expect("an editable field reports an insertion point")
            .caret_rect
            .x;
        let len = sb.text().len();
        sb.set_cursor_position(len);
        let at_end = sb
            .input_method_query()
            .expect("an editable field reports an insertion point")
            .caret_rect
            .x;
        assert!(
            at_start > at_end,
            "logical start is the visual right end of an RTL value: {at_start} vs {at_end}"
        );

        // A click past the logical end of the run is at the RTL row's visual left edge, which is
        // its logical end; clicking the visual *right* edge therefore lands on offset 0.
        let field = sb.field_rect();
        let line = sb.text().to_string();
        let font = effective_font(sb.style());
        let total: i32 = line
            .char_indices()
            .map(|(start, ch)| {
                estimate_text_width(&line[start..start + ch.len_utf8()], font, 1.0) as i32
            })
            .sum();
        let x = field.x + leading_slot() as i32 + total + 20;
        sb.handle_event(&Event::mouse_press(x, field.y + field.height as i32 / 2, 1));
        assert_eq!(
            sb.cursor_position(),
            0,
            "the visual right edge of a right-to-left value is its logical start"
        );
    }

    /// A preedit is accepted and shown without entering the value (I-024).
    #[test]
    fn ime_preedit_stays_out_of_the_value() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 240, 30));
        sb.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        sb.handle_event(&Event::ImePreedit { text: "に".to_string(), cursor: Some(1) });
        assert_eq!(sb.preedit(), "に");
        assert_eq!(sb.text(), "", "an uncommitted composition is not the query");
        sb.handle_event(&Event::ImeCommit { text: "に".to_string() });
        assert_eq!(sb.preedit(), "", "the commit clears the composition");
        assert_eq!(sb.text(), "に");
    }

    /// W6-19b: the availability signals are edge-triggered, not per keystroke.
    #[test]
    fn undo_available_fires_only_when_availability_changes() {
        let mut sb = SearchBox::new(Rect::new(0, 0, 200, 32));
        let undo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&undo);
        sb.undo_available.connect(move |value: Arc<bool>| sink.lock().unwrap().push(*value));
        let redo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&redo);
        sb.redo_available.connect(move |value: Arc<bool>| sink.lock().unwrap().push(*value));

        assert!(!sb.undo());
        assert_eq!(*undo.lock().unwrap(), Vec::<bool>::new(), "nothing to report before an edit");

        sb.set_text("a");
        assert!(sb.undo());
        assert!(!sb.undo(), "the history is exhausted after one undo");
        assert_eq!(*undo.lock().unwrap(), vec![true, false], "only changes are announced");
        assert_eq!(*redo.lock().unwrap(), vec![true], "redo becomes available once");
    }
}
