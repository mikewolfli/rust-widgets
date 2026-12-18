// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! TagInput widget — a text input that creates tags/chips on Enter or comma, with removable tags.
//!
//! The TagInput presents a text field where the user types tag text, pressing Enter or comma
//! to create a tag chip. Each tag is displayed as a rounded chip with an X button for removal.
//! It emits `tags_changed` with the current list of tags on every change.

use crate::core::{Color, Font, HorizontalAlignment, Point, Rect};
use crate::event::key_codes;
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::shortcut::Key;
use crate::signal::Signal1;
use crate::undo::{UndoStack, ValueCommand};
use crate::widget::capability::coercion::{
    expect_bool, expect_horizontal_alignment, expect_string, horizontal_alignment_to_str,
};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::input_widgets::input_validator::{ValidationState, Validator};
use crate::widget::input_widgets::shortcut_editor::primary_shortcut_pressed;
use crate::widget::input_widgets::suggestion_popup::{MatchMode, SuggestionPopup};
use crate::widget::metrics::{dimensions, effective_font, estimate_text_width, ControlMetrics};
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
use std::cell::RefCell;
use std::rc::Rc;

/// Horizontal padding between tag chip and container edge, or between chips.
const TAG_PADDING: i32 = 6;
/// Gap between tag chips.
const TAG_GAP: i32 = 4;
/// Line height for the tag row.
const TAG_HEIGHT: i32 = 24;
/// Close button radius inside each tag chip.
const TAG_CLOSE_RADIUS: i32 = 7;
/// Corner radius of each tag chip.
const TAG_CHIP_RADIUS: u32 = 12;
/// Minimum input area width.
const MIN_INPUT_WIDTH: i32 = 60;
/// Height of one suggestion row.
const SUGGESTION_ROW_HEIGHT: i32 = 20;
/// How many suggestion rows the layer paints at once.
const SUGGESTION_MAX_VISIBLE: usize = 6;

/// The undo payload: the tag list plus the in-progress input buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TagInputState {
    /// Copy-on-write tag list. Undo snapshots share one handle until the tags actually change,
    /// so typing (which only edits `input_buffer`) does not clone every tag (I-104).
    tags: Rc<Vec<String>>,
    input_buffer: String,
}

/// One chip's geometry inside the painted field.
#[derive(Clone, Copy, Debug)]
struct ChipBox {
    index: usize,
    x: i32,
    y: i32,
    width: i32,
}

/// The laid-out chip row(s), shared by the painter and the two hit tests (I-P58).
#[derive(Debug)]
struct ChipLayout {
    chips: Vec<ChipBox>,
    /// Chips that did not fit, rendered as a trailing "+N" chip (I-114).
    hidden: usize,
    /// The trailing badge's text, built once per layout (IN2-08).
    ///
    /// The painter, the IME anchor and the hit test all need it, and every one of them used to
    /// `format!` it — and then measure it through a fresh throwaway backend — on every frame.
    /// Empty when nothing is hidden.
    overflow_label: String,
    /// The trailing badge's painted width, including its padding; zero when nothing is hidden.
    overflow_width: i32,
}

struct ChipLayoutCache {
    revision: u64,
    /// The field rectangle the chips were placed in.
    ///
    /// The whole rectangle, not just its width: chip positions are absolute (`x`/`y` come from
    /// the rect), and the multiline branch derives its row limit from the height. Keying on the
    /// width alone kept the old coordinates after the control moved or was resized vertically, so
    /// the painter and both hit tests agreed with each other and disagreed with the field.
    rect: Rect,
    multiline: bool,
    font: Font,
    layout: Rc<ChipLayout>,
}

/// Which of the control's pointer targets is currently under the pointer (W6-20).
///
/// The chips, their close buttons and the `+N` badge are separate targets, so one whole-control
/// hover flag cannot answer them: the fix is a target, not a boolean. `Close` wins over `Chip`
/// because the remove affordance sits inside the chip and must answer first — the same order the
/// press path hit-tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TagHoverTarget {
    /// The pointer is not over any interactive part of the control.
    #[default]
    None,
    /// The remove affordance of the chip at this index.
    Close(usize),
    /// The body of the chip at this index.
    Chip(usize),
    /// The trailing `+N` overflow badge.
    Overflow,
}

/// TagInput widget — a text input that creates tags/chips on Enter or comma.
pub struct TagInput {
    base: BaseWidget,
    tags: Vec<String>,
    input_buffer: String,
    // The input buffer's caret, in bytes, and the other end of a selection.
    input_cursor: usize,
    input_anchor: Option<usize>,
    /// Optional upper bound on the number of tags.
    max_tags: Option<usize>,
    /// Candidate completions for the current input.
    suggestions: Vec<String>,
    /// The tag being dragged, for reordering.
    dragging_tag: Option<usize>,
    placeholder: String,
    focused: bool,
    /// How the field's placeholder and typed text are aligned within the input area.
    ///
    /// Horizontal only: the text is centred vertically in the input band, so a `top`/`bottom`
    /// value would be one this control could never honour —
    /// [`crate::widget::capability::coercion::expect_horizontal_alignment`] refuses those rather
    /// than accepting a write that does nothing. Defaults to left.
    alignment: crate::core::Alignment,
    /// The input caret's blink state, advanced by [`TagInput::tick`].
    cursor_blink: crate::style::CursorBlink,
    /// Bumped whenever the tag list changes, so the chip layout can be cached (I-P58).
    tags_revision: u64,
    /// The chip geometry the painter and both hit tests share (I-P58).
    chip_cache: RefCell<Option<ChipLayoutCache>>,
    /// Whether chips wrap onto multiple rows (I-114).
    multiline: bool,
    /// First multi-row chip row the field paints (I-114).
    chip_scroll: usize,
    /// The x of the drag insertion indicator while a chip is being dragged (I-115).
    drag_indicator: Option<i32>,
    /// The chip, close button or overflow badge the pointer currently rests on (W6-20).
    ///
    /// Cleared on leave, so a repaint never keeps a highlight after the pointer has gone. It is
    /// separate from `BaseWidget`'s hover flag because that flag describes the control as a
    /// whole, while the affordances inside the field are individually clickable.
    hover_target: TagHoverTarget,
    /// Whether the suggestion layer is open (I-113).
    suggestions_open: bool,
    /// The suggestion engine the layer's filtered rows, window, hit test and highlight come from
    /// (I-129).
    ///
    /// The candidate labels stay here, so [`Self::suggestions`] and every public accessor keep
    /// their meaning; the popup is given the labels and the typed prefix, and reports which rows
    /// are painted and which one is marked.
    popup: SuggestionPopup,
    /// The host's available area, used to flip the suggestion layer above the field
    /// when there is no room below it (I-124).
    viewport: Option<Rect>,
    /// The IME pre-edit string rendered inline before it is committed (I-115).
    preedit: String,
    /// Emitted when the tags list changes, providing the full list of tags.
    pub tags_changed: Signal1<Vec<String>>,
    /// Emitted with the text a commit could not add because `max_tags` was reached (I-123).
    pub tag_overflow: Signal1<String>,
    /// Emitted with the text a tag validator refused (I-123).
    pub tag_rejected: Signal1<String>,
    /// Emitted with the new value whenever undo availability changes.
    pub undo_available: Signal1<bool>,
    /// Emitted with the new value whenever redo availability changes.
    pub redo_available: Signal1<bool>,
    /// Optional rule a tag must satisfy before it is added (I-123).
    tag_validator: Option<Box<dyn Validator>>,
    undo_stack: UndoStack,
    history_target: Rc<RefCell<TagInputState>>,
    /// Last undo/redo availability announced, so both signals are edge-triggered.
    undo_available_announced: bool,
    redo_available_announced: bool,
    /// Shared view of [`Self::tags`], keyed by [`Self::tags_revision`].
    ///
    /// Every undo snapshot clones this handle instead of the tag list, so a keystroke that only
    /// edits the input buffer allocates no tag copy (I-104). A tag mutation bumps `tags_revision`,
    /// which is what tells the next snapshot to build a fresh handle.
    shared_tags: RefCell<Option<(u64, Rc<Vec<String>>)>>,
    /// Bumped whenever the input buffer changes, so its advance cache invalidates (IP-008).
    input_revision: u64,
    /// Per-character advances of the input buffer, keyed by its revision and font (IP-008).
    input_advance_cache: RefCell<Option<InputAdvanceCache>>,
}

/// Per-character cumulative advances of the tag field's input buffer (IP-008).
struct InputAdvanceCache {
    revision: u64,
    font: Font,
    cuts: Rc<Vec<(usize, i32)>>,
}

impl TagInput {
    /// Creates a new TagInput widget with the given geometry.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::TagInput, geometry, "TagInput"),
            tags: Vec::new(),
            input_buffer: String::new(),
            input_cursor: 0,
            input_anchor: None,
            max_tags: None,
            suggestions: Vec::new(),
            dragging_tag: None,
            placeholder: "Type and press Enter\u{2026}".to_string(),
            focused: false,
            alignment: crate::core::Alignment::Left,
            cursor_blink: crate::style::CursorBlink::new(),
            tags_revision: 0,
            chip_cache: RefCell::new(None),
            multiline: false,
            chip_scroll: 0,
            drag_indicator: None,
            hover_target: TagHoverTarget::None,
            suggestions_open: false,
            popup: SuggestionPopup::new(geometry),
            viewport: None,
            preedit: String::new(),
            tags_changed: Signal1::new(),
            tag_overflow: Signal1::new(),
            tag_rejected: Signal1::new(),
            undo_available: Signal1::new(),
            redo_available: Signal1::new(),
            tag_validator: None,
            undo_stack: UndoStack::new(),
            history_target: Rc::new(RefCell::new(TagInputState {
                tags: Rc::new(Vec::new()),
                input_buffer: String::new(),
            })),
            undo_available_announced: false,
            redo_available_announced: false,
            shared_tags: RefCell::new(None),
            input_revision: 0,
            input_advance_cache: RefCell::new(None),
        }
    }

    /// Adds a tag to the list. Trims the input and ignores empty tags.
    /// Emits `tags_changed` if a tag was actually added.
    pub fn add_tag(&mut self, tag: &str) {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.max_tags.is_some_and(|limit| self.tags.len() >= limit) {
            // A refused tag is reported rather than silently dropped (I-123).
            self.tag_overflow.emit(trimmed.to_string());
            return;
        }
        // Avoid duplicate tags
        if self.tags.iter().any(|t| t == trimmed) {
            return;
        }
        if !self.tag_passes_validator(trimmed) {
            self.tag_rejected.emit(trimmed.to_string());
            return;
        }
        let before = self.snapshot_state();
        self.tags.push(trimmed.to_string());
        self.bump_tags();
        self.record_state_change(before);
        self.tags_changed.emit(self.tags.clone());
        self.base.request_redraw();
    }

    /// Removes a tag at the given index.
    /// Emits `tags_changed` if a tag was actually removed.
    pub fn remove_tag(&mut self, index: usize) {
        if index < self.tags.len() {
            let before = self.snapshot_state();
            self.tags.remove(index);
            self.bump_tags();
            self.record_state_change(before);
            self.tags_changed.emit(self.tags.clone());
            self.base.request_redraw();
        }
    }

    /// Returns a slice of all current tags.
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// The optional upper bound on the number of tags.
    pub fn max_tags(&self) -> Option<usize> {
        self.max_tags
    }

    /// Sets an upper bound on the number of tags.
    ///
    /// A limit that is already exceeded does not remove tags; it only refuses new ones, which
    /// keeps a limit write from destroying data the user can see.
    pub fn set_max_tags(&mut self, max_tags: Option<usize>) {
        if self.max_tags == max_tags {
            return;
        }
        self.max_tags = max_tags;
    }

    /// Installs the rule every committed tag must satisfy, or clears it.
    ///
    /// The rule is the same [`Validator`] vocabulary the text fields use, so a host with a
    /// domain grammar has one place to declare it (I-123). A refused tag is left in the
    /// input buffer rather than dropped.
    pub fn set_tag_validator(&mut self, validator: Option<Box<dyn Validator>>) {
        self.tag_validator = validator;
        self.base.request_redraw();
    }

    /// The installed tag rule, if any.
    pub fn tag_validator(&self) -> Option<&dyn Validator> {
        self.tag_validator.as_deref()
    }

    /// The validation state of `tag`, or `Acceptable` when no rule is installed.
    pub fn tag_validation_state(&self, tag: &str) -> ValidationState {
        self.tag_validator.as_deref().map_or(ValidationState::Acceptable, |rule| rule.state(tag))
    }

    /// Whether `tag` may be committed.
    fn tag_passes_validator(&self, tag: &str) -> bool {
        self.tag_validation_state(tag).is_acceptable()
    }

    /// The input buffer's caret, in bytes.
    pub fn input_cursor_position(&self) -> usize {
        self.input_cursor
    }

    /// Moves the input caret.
    pub fn set_input_cursor_position(&mut self, position: usize) {
        let position = crate::widget::text_utils::floor_char_boundary(
            &self.input_buffer,
            position.min(self.input_buffer.len()),
        );
        if self.input_cursor == position && self.input_anchor.is_none() {
            return;
        }
        self.input_cursor = position;
        self.input_anchor = None;
        self.base.request_redraw();
    }

    /// The input buffer's selected byte range, if any.
    pub fn input_selection(&self) -> Option<(usize, usize)> {
        let anchor = self.input_anchor?;
        let (start, end) = if anchor <= self.input_cursor {
            (anchor, self.input_cursor)
        } else {
            (self.input_cursor, anchor)
        };
        (start != end).then_some((start, end))
    }

    /// Candidate completions for the current input.
    pub fn suggestions(&self) -> &[String] {
        &self.suggestions
    }

    /// Replaces the candidate completions.
    pub fn set_suggestions(&mut self, suggestions: Vec<String>) {
        if self.suggestions == suggestions {
            return;
        }
        self.suggestions = suggestions;
        self.popup.set_items(self.suggestions.clone());
        self.refresh_suggestions();
        self.base.request_redraw();
    }

    /// Completes the input buffer from the first suggestion that starts with it.
    ///
    /// Returns whether a completion was applied. The completed text is selected in full, so
    /// the next keystroke replaces it rather than appending to it.
    pub fn complete_input(&mut self) -> bool {
        let prefix = self.input_buffer.trim().to_lowercase();
        if prefix.is_empty() {
            return false;
        }
        let Some(completion) = self
            .suggestions
            .iter()
            .find(|candidate| candidate.to_lowercase().starts_with(&prefix))
            .cloned()
        else {
            return false;
        };
        let before = self.snapshot_state();
        self.input_buffer = completion;
        self.input_cursor = self.input_buffer.len();
        self.input_anchor = Some(0);
        self.record_state_change(before);
        self.base.request_redraw();
        true
    }

    /// Pastes text, creating one tag per comma- or newline-separated field.
    ///
    /// This is the batch-entry path: a user copying a list from a spreadsheet expects the
    /// paste to become tags, not one long tag containing the separators.
    pub fn paste_text(&mut self, text: &str) {
        // I-P59: one snapshot and one undo entry for the whole paste, not one per tag. The old
        // loop recorded a step for each field it added, so undoing a pasted list took as many
        // presses as the list had rows.
        let before = self.snapshot_state();
        let mut added = false;
        for part in text.split([',', '\n', ';']) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            if self.max_tags.is_some_and(|limit| self.tags.len() >= limit) {
                break;
            }
            if self.tags.iter().any(|tag| tag == trimmed) {
                continue;
            }
            self.tags.push(trimmed.to_string());
            added = true;
        }
        if added {
            self.input_buffer.clear();
            self.input_cursor = 0;
            self.input_anchor = None;
            self.bump_tags();
            self.record_state_change(before);
            self.tags_changed.emit(self.tags.clone());
            self.refresh_suggestions();
            self.base.request_redraw();
        }
    }

    /// Pastes the platform clipboard, creating one tag per separated field.
    ///
    /// This is what the primary+V chord calls. It shares [`Self::paste_text`]'s parsing and
    /// limit handling, so a clipboard paste and a programmatic paste cannot disagree.
    #[cfg(not(alloc_frugal))]
    pub fn paste_from_clipboard(&mut self) {
        let text = crate::get_clipboard_text();
        if !text.is_empty() {
            self.paste_text(&text);
        }
    }

    /// The allocation-frugal build has no clipboard integration.
    #[cfg(alloc_frugal)]
    pub fn paste_from_clipboard(&mut self) {}

    /// Copies the input selection, or the whole input buffer when nothing is selected.
    ///
    /// Returns the copied text, or `None` when the buffer is empty. Tags themselves are not
    /// copied: the input buffer is the field's editable value, and copying a chip would need a
    /// way to decide which chips a partial selection covers.
    #[cfg(not(alloc_frugal))]
    pub fn copy_input_to_clipboard(&self) -> Option<String> {
        let text = match self.input_selection() {
            Some((start, end)) => self.input_buffer.get(start..end)?.to_string(),
            None if !self.input_buffer.is_empty() => self.input_buffer.clone(),
            None => return None,
        };
        crate::set_clipboard_text(&text);
        Some(text)
    }

    /// The allocation-frugal build has no clipboard integration.
    #[cfg(alloc_frugal)]
    pub fn copy_input_to_clipboard(&self) -> Option<String> {
        None
    }

    /// Moves the tag at `from` to `to`, keeping the chips in the order the user dropped them.
    ///
    /// Returns whether the order changed.
    pub fn move_tag(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tags.len() || to >= self.tags.len() || from == to {
            return false;
        }
        let before = self.snapshot_state();
        let tag = self.tags.remove(from);
        self.tags.insert(to, tag);
        self.bump_tags();
        self.record_state_change(before);
        self.tags_changed.emit(self.tags.clone());
        self.base.request_redraw();
        true
    }

    /// Begins editing the tag at `index` by moving it into the input buffer.
    ///
    /// Returns whether the index named a tag. This is the double-click affordance: editing an
    /// existing chip is the only way to correct a tag without deleting and retyping it.
    pub fn begin_edit_tag(&mut self, index: usize) -> bool {
        if index >= self.tags.len() {
            return false;
        }
        let before = self.snapshot_state();
        let tag = self.tags.remove(index);
        self.input_buffer = tag;
        self.input_cursor = self.input_buffer.len();
        self.input_anchor = None;
        self.bump_tags();
        self.record_state_change(before);
        self.tags_changed.emit(self.tags.clone());
        self.base.request_redraw();
        true
    }

    /// Returns the placeholder shown while the input area is empty.
    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// How the field's placeholder and typed text are aligned within the input area.
    pub fn alignment(&self) -> crate::core::Alignment {
        self.alignment
    }

    /// Sets how the field's placeholder and typed text are aligned within the input area.
    ///
    /// Horizontal only. A `top`/`bottom` alignment is **ignored**, because the text is centred
    /// vertically in the input band by the field's own layout — the property route refuses it
    /// through [`crate::widget::capability::coercion::expect_horizontal_alignment`], and this
    /// setter matching that keeps the two entry points from disagreeing.
    pub fn set_alignment(&mut self, alignment: crate::core::Alignment) {
        if alignment.to_horizontal().is_none() || self.alignment == alignment {
            return;
        }
        self.alignment = alignment;
        self.base.request_redraw();
    }

    /// Sets the placeholder shown while the input area is empty.
    pub fn set_placeholder(&mut self, placeholder: &str) {
        if self.placeholder == placeholder {
            return;
        }
        self.placeholder = placeholder.to_string();
        self.base.request_redraw();
    }

    /// Clears all tags. Emits `tags_changed` if the list was non-empty.
    pub fn clear_tags(&mut self) {
        if !self.tags.is_empty() {
            let before = self.snapshot_state();
            self.tags.clear();
            self.input_buffer.clear();
            self.bump_tags();
            self.record_state_change(before);
            self.tags_changed.emit(self.tags.clone());
            self.base.request_redraw();
        }
    }

    /// Returns whether this tag input currently has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Sets the focused state.
    pub fn set_focused(&mut self, focused: bool) {
        if self.focused != focused {
            self.focused = focused;
            // The caret only blinks in a focused field, so the blink follows the same flag the
            // draw pass reads rather than a second notion of "active" that could disagree.
            if focused {
                self.cursor_blink.start();
            } else {
                self.cursor_blink.stop();
            }
            self.base.request_redraw();
            if focused {
                self.base.focus_gained.emit();
            } else {
                self.base.focus_lost.emit();
            }
        }
    }

    /// Advances the input caret's blink by `delta_ms` and reports whether another frame is needed.
    ///
    /// The crate's `tick(delta_ms) -> bool` convention. Before it existed this control drew a solid
    /// caret and advertised a `Cursor blink interval` constant that was not defined anywhere.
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

    /// Commits the current input buffer as a tag and clears the buffer.
    fn commit_input(&mut self) {
        let before = self.snapshot_state();
        let old_tags = self.tags.clone();
        let text = self.input_buffer.trim().to_string();
        if !text.is_empty() && self.max_tags.is_some_and(|limit| self.tags.len() >= limit) {
            // The buffer stays so the input is not lost; the host hears the refusal (I-123).
            self.tag_overflow.emit(text);
            self.base.request_redraw();
            return;
        }
        if !text.is_empty() && !self.tag_passes_validator(&text) {
            self.tag_rejected.emit(text);
            self.base.request_redraw();
            return;
        }
        if !text.is_empty() && !self.tags.iter().any(|tag| tag == &text) {
            self.tags.push(text);
        }
        self.input_buffer.clear();
        self.input_cursor = 0;
        self.input_anchor = None;
        self.bump_tags();
        self.record_state_change(before);
        if self.tags != old_tags {
            self.tags_changed.emit(self.tags.clone());
        }
        // The buffer is empty now, so the suggestion layer's open state follows it rather than
        // staying open over a cleared field.
        self.refresh_suggestions();
        self.base.request_redraw();
    }

    /// Reverts the most recent tag/input-buffer change.
    ///
    /// Returns `false` and changes nothing when there is nothing to undo;
    /// otherwise emits `tags_changed` if the tag list actually differs.
    pub fn undo(&mut self) -> bool {
        if self.undo_stack.undo().is_err() {
            return false;
        }
        self.restore_history_state();
        true
    }

    /// Reapplies the most recently undone tag/input-buffer change.
    ///
    /// Returns `false` and changes nothing when there is nothing to redo;
    /// otherwise emits `tags_changed` if the tag list actually differs.
    pub fn redo(&mut self) -> bool {
        if self.undo_stack.redo().is_err() {
            return false;
        }
        self.restore_history_state();
        true
    }

    /// Returns whether there is a tag/input-buffer change to undo.
    pub fn can_undo(&self) -> bool {
        self.undo_stack.can_undo()
    }

    /// Returns whether there is an undone tag/input-buffer change to reapply.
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

    // ── Private helpers ──

    /// The current tags as a shared, copy-on-write snapshot.
    ///
    /// The handle is reused until `tags_revision` moves, so a run of input-buffer edits shares
    /// one tag allocation across every undo record (I-104).
    fn shared_tags(&self) -> Rc<Vec<String>> {
        if let Some((revision, tags)) = self.shared_tags.borrow().as_ref() {
            if *revision == self.tags_revision {
                return Rc::clone(tags);
            }
        }
        let tags = Rc::new(self.tags.clone());
        *self.shared_tags.borrow_mut() = Some((self.tags_revision, Rc::clone(&tags)));
        tags
    }

    fn snapshot_state(&self) -> TagInputState {
        TagInputState { tags: self.shared_tags(), input_buffer: self.input_buffer.clone() }
    }

    fn record_state_change(&mut self, before: TagInputState) {
        self.input_revision = self.input_revision.wrapping_add(1);
        let after = self.snapshot_state();
        if before == after {
            return;
        }
        *self.history_target.borrow_mut() = after.clone();
        self.undo_stack.push(Box::new(ValueCommand::new(
            self.history_target.clone(),
            before,
            after,
            "Edit tags",
            "tag_input_state",
        )));
        self.refresh_edit_capabilities();
    }

    fn restore_history_state(&mut self) {
        let previous_tags = self.tags.clone();
        let state = self.history_target.borrow().clone();
        // Undo is not the per-keystroke path, so materialising the list here is fine; the point
        // of the shared handle is that the snapshots themselves never copied it (I-104).
        self.tags = state.tags.as_ref().clone();
        self.input_buffer = state.input_buffer;
        self.input_cursor = self.input_buffer.len();
        self.input_anchor = None;
        self.input_revision = self.input_revision.wrapping_add(1);
        self.bump_tags();
        self.refresh_edit_capabilities();
        if self.tags != previous_tags {
            self.tags_changed.emit(self.tags.clone());
        }
        self.base.request_redraw();
    }

    /// Moves the input caret by `delta` characters, extending the selection when asked.
    fn move_input_caret(&mut self, delta: i32, extend: bool) {
        let mut target = self.input_cursor;
        if delta < 0 {
            for _ in 0..delta.unsigned_abs() {
                target =
                    crate::widget::text_utils::previous_char_boundary(&self.input_buffer, target);
            }
        } else {
            for _ in 0..delta.unsigned_abs() {
                target = crate::widget::text_utils::next_char_boundary(&self.input_buffer, target);
            }
        }
        self.move_input_caret_to(target, extend);
    }

    /// Moves the input caret to `position`, extending the selection when asked.
    fn move_input_caret_to(&mut self, position: usize, extend: bool) {
        let position = crate::widget::text_utils::floor_char_boundary(
            &self.input_buffer,
            position.min(self.input_buffer.len()),
        );
        if extend {
            if self.input_anchor.is_none() {
                self.input_anchor = Some(self.input_cursor);
            }
        } else {
            self.input_anchor = None;
        }
        if self.input_cursor != position {
            self.input_cursor = position;
            self.base.request_redraw();
        }
    }

    fn push_input_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let before = self.snapshot_state();
        // Insert at the caret, replacing a selection. Appending unconditionally made the
        // buffer look editable while every key landed at its end.
        let (start, end) = self.input_selection().unwrap_or((self.input_cursor, self.input_cursor));
        self.input_buffer.replace_range(start..end, text);
        self.input_cursor = start + text.len();
        self.input_anchor = None;
        self.record_state_change(before);
        self.base.request_redraw();
    }

    /// The field the control actually paints.
    ///
    /// # Why the field is not the control's rectangle
    ///
    /// A tag input is a text field that happens to hold chips: it is
    /// [`dimensions::TEXT_FIELD_MIN_HEIGHT`] tall, full width, centred in the area the
    /// caller offers, exactly as `lineedit` and the other input controls are. Painting
    /// `geometry()` made a 240x120 census cell a 240x120 box — a panel rather than a field
    /// — and, more visibly, it made the chips and their close buttons sit on a different
    /// row from the text the field shares a form with.
    ///
    /// Everything the control paints **and everything it hit-tests** is placed from this
    /// one box. The close button's hit test used to be derived from the control's
    /// rectangle while its ink was drawn from the chip row, and the two differed by the
    /// band's offset — so a click on the drawn X missed it by the height difference.
    /// Deriving both from `field_rect` is what makes hit and ink the same fact.
    fn field_rect(&self) -> Rect {
        let height = if self.multiline {
            self.multiline_field_height()
        } else {
            dimensions::TEXT_FIELD_MIN_HEIGHT
        };
        ControlMetrics::full_width_band(self.geometry(), height)
    }

    /// The height a multi-line chip layout needs, capped by the offered rectangle (I-114).
    fn multiline_field_height(&self) -> u32 {
        let rows = self.multiline_row_count();
        let needed = TAG_PADDING * 2 + rows as i32 * TAG_HEIGHT + (rows as i32 - 1) * TAG_GAP;
        (needed.max(dimensions::TEXT_FIELD_MIN_HEIGHT as i32) as u32)
            .min(self.geometry().height)
            .max(dimensions::TEXT_FIELD_MIN_HEIGHT)
    }

    /// The number of chip rows the current tags need at the offered width (I-114).
    fn multiline_row_count(&self) -> usize {
        let available = (self.geometry().width as i32 - TAG_PADDING * 2).max(1);
        let mut x = 0i32;
        let mut rows = 1usize;
        for tag in &self.tags {
            let width = self.compute_chip_width(tag);
            if x > 0 && x + width > available {
                rows += 1;
                x = 0;
            }
            x += width + TAG_GAP;
        }
        rows
    }

    /// Whether chips wrap onto multiple rows (I-114).
    pub fn multiline(&self) -> bool {
        self.multiline
    }

    /// Enables or disables multi-row chip layout (I-114).
    ///
    /// Off by default, which keeps the single-row layout and its pixels unchanged.
    pub fn set_multiline(&mut self, multiline: bool) {
        if self.multiline == multiline {
            return;
        }
        self.multiline = multiline;
        if !multiline {
            self.chip_scroll = 0;
        }
        self.chip_cache.borrow_mut().take();
        // The layer hangs from the field, whose height follows the chip rows.
        self.sync_suggestion_popup();
        self.base.request_redraw();
    }

    /// The trailing "+N" chip's rectangle and hidden count, when chips overflow (I-114).
    ///
    /// IN2-08: the label and its measured width come from the shared chip layout, so this path
    /// neither formats a string nor constructs a measurement backend. It is called by the painter,
    /// the IME query and the press path, so that used to be at least two backends per frame.
    fn overflow_rect(&self) -> Option<(Rect, usize)> {
        let layout = self.chip_layout();
        if layout.hidden == 0 {
            return None;
        }
        let (x, y) = layout
            .chips
            .last()
            .map(|chip| (chip.x + chip.width + TAG_GAP, chip.y))
            .unwrap_or((self.field_rect().x + TAG_PADDING, self.chip_row_y()));
        Some((
            Rect::new(x, y, layout.overflow_width.max(0) as u32, TAG_HEIGHT as u32),
            layout.hidden,
        ))
    }

    /// The y of the chip row inside the painted field: the row is centred on the field.
    fn chip_row_y(&self) -> i32 {
        let field = self.field_rect();
        field.y + (field.height as i32 - TAG_HEIGHT) / 2
    }

    /// The input area band after the last chip (or overflow chip).
    ///
    /// The paint path derives this inline; the IME anchor needs the same box, so the derivation
    /// lives here and both callers read it.
    fn input_band_rect(&self) -> Rect {
        let rect = self.field_rect();
        let layout = self.chip_layout();
        let (mut last_x, mut last_y) = layout
            .chips
            .last()
            .map(|chip| (chip.x + chip.width + TAG_GAP, chip.y))
            .unwrap_or((rect.x + TAG_PADDING, self.chip_row_y()));
        if let Some((overflow, _)) = self.overflow_rect() {
            last_x = overflow.x + overflow.width as i32 + TAG_GAP;
            last_y = overflow.y;
        }
        let input_x = last_x.min(rect.x + rect.width as i32 - MIN_INPUT_WIDTH);
        let input_width = (rect.x + rect.width as i32 - TAG_PADDING - input_x).max(0);
        Rect::new(input_x, last_y, input_width as u32, TAG_HEIGHT as u32)
    }

    /// Returns the close button center for a tag chip at the given pixel position.
    fn tag_close_center(&self, chip_x: i32, chip_width: i32, chip_y: i32) -> Point {
        Point::new(chip_x + chip_width - TAG_PADDING - TAG_CLOSE_RADIUS, chip_y + TAG_HEIGHT / 2)
    }

    /// Runs `f` against a throwaway measurement surface.
    fn with_measurement<R>(f: impl FnOnce(&RenderContext) -> R) -> R {
        let mut measurement =
            crate::render::SoftwarePaintBackend::new(crate::core::Size::new(0, 0), 1.0);
        f(&RenderContext::new(&mut measurement))
    }

    /// The cumulative per-character advances of the input buffer for `font` (IP-008).
    ///
    /// Returns the cache's own handle so a hit path borrows the table instead of cloning it
    /// (IN2-08): the painter asks for it three or more times a frame, and every hit used to
    /// allocate a whole `Vec` copy.
    fn input_advance_cuts(&self, font: &Font) -> Rc<Vec<(usize, i32)>> {
        if let Ok(cache) = self.input_advance_cache.try_borrow() {
            if let Some(cache) = cache.as_ref() {
                if cache.revision == self.input_revision && cache.font == *font {
                    return Rc::clone(&cache.cuts);
                }
            }
        }
        let mut cuts = Vec::with_capacity(self.input_buffer.len() + 1);
        cuts.push((0usize, 0i32));
        let mut advance = 0i32;
        for (start, ch) in self.input_buffer.char_indices() {
            advance +=
                estimate_text_width(&self.input_buffer[start..start + ch.len_utf8()], font, 1.0)
                    as i32;
            cuts.push((start + ch.len_utf8(), advance));
        }
        let cuts = Rc::new(cuts);
        if let Ok(mut cache) = self.input_advance_cache.try_borrow_mut() {
            *cache = Some(InputAdvanceCache {
                revision: self.input_revision,
                font: font.clone(),
                cuts: Rc::clone(&cuts),
            });
        }
        cuts
    }

    /// The advance of `input_buffer[..end]`, read from the revision cache (IP-008).
    fn input_prefix_advance(&self, font: &Font, end: usize) -> i32 {
        let end = crate::widget::text_utils::floor_char_boundary(
            &self.input_buffer,
            end.min(self.input_buffer.len()),
        );
        let cuts = self.input_advance_cuts(font);
        cuts.iter()
            .find(|(offset, _)| *offset >= end)
            .map(|(_, advance)| *advance)
            .unwrap_or_else(|| cuts.last().map(|(_, advance)| *advance).unwrap_or(0))
    }

    /// The chip geometry the painter, the close hit test and the chip hit test all read (I-P58).
    ///
    /// One renderer measurement per chip, cached by the tag revision and the field width, so the
    /// painter and the two hit tests cannot disagree about where a chip is or how wide it is.
    fn chip_layout(&self) -> Rc<ChipLayout> {
        let rect = self.field_rect();
        let font = effective_font(self.style()).clone();
        if let Some(cache) = self.chip_cache.borrow().as_ref() {
            if cache.revision == self.tags_revision
                && cache.rect == rect
                && cache.multiline == self.multiline
                && cache.font == font
            {
                return Rc::clone(&cache.layout);
            }
        }
        let max_x = rect.x + rect.width as i32 - TAG_PADDING;
        let mut x = rect.x + TAG_PADDING;
        let mut y = if self.multiline {
            rect.y + TAG_PADDING - (self.chip_scroll * (TAG_HEIGHT + TAG_GAP) as usize) as i32
        } else {
            self.chip_row_y()
        };
        let mut chips = Vec::new();
        let mut hidden = 0usize;
        let mut overflow_label = String::new();
        let mut overflow_width = 0i32;
        Self::with_measurement(|context| {
            for (index, tag) in self.tags.iter().enumerate() {
                let text_width = context.measure_text(tag, &font).width as i32;
                let chip_width = text_width + TAG_PADDING * 2 + TAG_CLOSE_RADIUS * 2 + 4;
                if x + chip_width > max_x {
                    if !self.multiline {
                        hidden = self.tags.len() - index;
                        break;
                    }
                    x = rect.x + TAG_PADDING;
                    y += TAG_HEIGHT + TAG_GAP;
                    if y + TAG_HEIGHT > rect.y + rect.height as i32 - TAG_PADDING {
                        hidden = self.tags.len() - index;
                        break;
                    }
                }
                // I-114: rows scrolled above the field are neither painted nor hit-tested.
                if y + TAG_HEIGHT > rect.y + TAG_PADDING {
                    chips.push(ChipBox { index, x, y, width: chip_width });
                }
                x += chip_width + TAG_GAP;
            }
            // The trailing overflow badge is part of the layout for the same reason a chip is: the
            // painter, the IME anchor and the press path all read the same geometry, and the label
            // and its width are derived once here rather than formatted and measured per call
            // (IN2-08).
            if hidden > 0 {
                overflow_label = format!("+{hidden}");
                overflow_width =
                    context.measure_text(&overflow_label, &font).width as i32 + TAG_PADDING * 2;
            }
        });
        let layout = Rc::new(ChipLayout { chips, hidden, overflow_label, overflow_width });
        *self.chip_cache.borrow_mut() = Some(ChipLayoutCache {
            revision: self.tags_revision,
            rect,
            multiline: self.multiline,
            font,
            layout: Rc::clone(&layout),
        });
        layout
    }

    /// Hit-tests whether a point is within the close button of any tag chip.
    /// Returns the tag index if a close button was hit, or `None`.
    fn hit_tag_close(&self, pos: Point) -> Option<usize> {
        for chip in &self.chip_layout().chips {
            let close_center = self.tag_close_center(chip.x, chip.width, chip.y);
            let dx = (pos.x - close_center.x) as i64;
            let dy = (pos.y - close_center.y) as i64;
            if dx * dx + dy * dy <= (TAG_CLOSE_RADIUS as i64 + 2) * (TAG_CLOSE_RADIUS as i64 + 2) {
                return Some(chip.index);
            }
        }
        None
    }

    /// Hit-tests whether a point is on a tag chip (not only its close button).
    fn hit_tag_index(&self, pos: Point) -> Option<usize> {
        self.chip_layout()
            .chips
            .iter()
            .find(|chip| {
                pos.x >= chip.x
                    && pos.x < chip.x + chip.width
                    && pos.y >= chip.y
                    && pos.y < chip.y + TAG_HEIGHT
            })
            .map(|chip| chip.index)
    }

    /// The affordance a point rests on, in the order the press path resolves targets (W6-20).
    ///
    /// One derivation read by both `MouseEnter` and `MouseMove`, so the hover highlight and the
    /// click that follows can never name different targets: the close disc answers before the
    /// chip body it sits in, and the overflow badge answers before the empty field behind it.
    fn hover_target_at(&self, pos: Point) -> TagHoverTarget {
        if let Some(index) = self.hit_tag_close(pos) {
            return TagHoverTarget::Close(index);
        }
        if let Some((overflow, _)) = self.overflow_rect() {
            if overflow.contains_point(pos) {
                return TagHoverTarget::Overflow;
            }
        }
        if let Some(index) = self.hit_tag_index(pos) {
            return TagHoverTarget::Chip(index);
        }
        TagHoverTarget::None
    }

    /// Records the pointer's current target and asks for a frame when it changed.
    ///
    /// The early return is what keeps a pointer sweep across a chip row from repainting every
    /// pixel on every move event: only a target *transition* changes the picture.
    fn track_hover(&mut self, pos: Point) {
        let target = self.hover_target_at(pos);
        if target != self.hover_target {
            self.hover_target = target;
            self.base.request_redraw();
        }
    }

    /// Computes the width of a tag chip based on its text content.
    ///
    /// Measured, not estimated from the byte count: `tag.len() * 7` under-measured CJK and wide
    /// Latin glyphs, so the label ran under the close disc, and it counted UTF-8 bytes rather than
    /// characters (`"日本"` is 6 bytes and 2 glyphs). The same ruler the painter uses keeps the
    /// chip and its label in agreement.
    fn compute_chip_width(&self, tag: &str) -> i32 {
        // The same renderer measurement `chip_layout` uses, so the row count and the
        // painted/hit-tested layout cannot disagree about a chip's width (I-105).
        let font = effective_font(self.style());
        let text_width =
            Self::with_measurement(|context| context.measure_text(tag, font).width as i32);
        text_width + TAG_PADDING * 2 + TAG_CLOSE_RADIUS * 2 + 4
    }

    /// Marks the tag list as changed so the shared chip layout is rebuilt (I-P58).
    fn bump_tags(&mut self) {
        self.tags_revision = self.tags_revision.wrapping_add(1);
        self.chip_cache.borrow_mut().take();
    }

    /// The suggestions that match the current input as a case-insensitive prefix (I-113).
    ///
    /// The matching itself is the popup's ([`SuggestionPopup`] with [`MatchMode::Prefix`]), so
    /// the painted rows, the hit test and the accepted row all read one filter (I-129). An empty
    /// buffer offers nothing: the layer is an aid to typing, not a way to browse the whole list.
    fn visible_suggestions(&self) -> &[usize] {
        if self.input_buffer.trim().is_empty() {
            return &[];
        }
        self.popup.visible_indices()
    }

    /// Puts the highlighted suggestion into the input buffer (I-113).
    fn accept_highlighted(&mut self) -> bool {
        let Some(row) = self.popup.selected_index() else {
            return false;
        };
        let Some(&index) = self.popup.visible_indices().get(row) else {
            return false;
        };
        let Some(suggestion) = self.suggestions.get(index).cloned() else {
            return false;
        };
        self.input_buffer = suggestion;
        self.input_cursor = self.input_buffer.len();
        // The completed text is selected in full (I-113), matching `complete_input`, so the
        // next keystroke replaces it rather than appending to it.
        self.input_anchor = Some(0);
        self.suggestions_open = false;
        self.popup.set_selected_index(None);
        self.base.request_redraw();
        true
    }

    /// Opens or closes the suggestion layer from the current filter (I-113).
    fn refresh_suggestions(&mut self) {
        // Keep the row the user was on when the new filter still has it; a shortened list clamps
        // it, which is the same rule the layer published before the popup owned the highlight.
        let previous = self.popup.selected_index().unwrap_or(0);
        self.sync_suggestion_popup();
        let count = self.popup.visible_count();
        if count == 0 {
            self.popup.set_selected_index(None);
        } else {
            self.popup.set_selected_index(Some(previous.min(count - 1)));
        }
        self.suggestions_open = count > 0 && self.focused && !self.input_buffer.trim().is_empty();
        // The layer's height follows the painted row count, so its anchor is refreshed here
        // rather than being derived a second time by the paint and the hit test.
        self.sync_suggestion_anchor();
    }

    /// Supplies the host's available area, which makes the suggestion layer's flip
    /// measurable (I-124).
    pub fn set_viewport(&mut self, viewport: Option<Rect>) {
        if self.viewport == viewport {
            return;
        }
        self.viewport = viewport;
        self.sync_suggestion_popup();
        self.base.request_redraw();
    }

    /// The host's available area, if one was supplied.
    pub fn viewport(&self) -> Option<Rect> {
        self.viewport
    }

    /// Brings the popup engine's filter, metrics and anchor up to date.
    ///
    /// Every suggestion read (paint, hit test, acceptance) goes through the engine, so the filter
    /// is applied here rather than three times. The metric setters are guarded by the comparisons
    /// above, which keeps a repaint from requesting another frame through the popup.
    fn sync_suggestion_popup(&mut self) {
        if self.popup.max_visible() != SUGGESTION_MAX_VISIBLE
            || self.popup.row_height() != SUGGESTION_ROW_HEIGHT as u32
        {
            self.popup.set_metrics(SUGGESTION_MAX_VISIBLE, SUGGESTION_ROW_HEIGHT as u32);
        }
        self.popup.set_match_mode(MatchMode::Prefix);
        self.popup.set_flip_allowed(false);
        self.popup.set_viewport(self.viewport);
        self.popup.apply_filter(self.input_buffer.trim());
        self.sync_suggestion_anchor();
    }

    /// Places the popup's anchor so its own popup rectangle is the layer this control paints.
    ///
    /// The popup hangs a list below an anchor and flips it above when the viewport has no room;
    /// this control keeps the historical two-pixel gap, so the anchor carries that gap and the
    /// flip is done here (the popup is told not to flip). The anchor is positioned and sized from
    /// the layer the old derivation produced, so the painted box does not move.
    fn sync_suggestion_anchor(&mut self) {
        let field = self.field_rect();
        let rows = self.popup.window_rows().max(1) as u32;
        let height = rows * SUGGESTION_ROW_HEIGHT as u32;
        let below = field.y + field.height as i32 + 2;
        let fits_below = self
            .viewport
            .is_none_or(|viewport| below + height as i32 <= viewport.y + viewport.height as i32);
        let mut layer = if fits_below {
            Rect::new(field.x, below, field.width, height)
        } else {
            Rect::new(field.x, field.y - height as i32 - 2, field.width, height)
        };
        if let Some(viewport) = self.viewport {
            layer = crate::widget::input_widgets::popup_support::clamp_rect_into(layer, viewport);
        }
        // An anchor whose bottom edge is the layer's top makes `popup_rect` return exactly the
        // layer: the popup adds the anchor height to its y, and the flip is disabled above.
        self.popup.set_anchor(Rect::new(
            layer.x,
            layer.y - layer.height as i32,
            layer.width,
            layer.height,
        ));
    }

    /// The suggestion layer's rectangle and the first painted row, when it is open.
    ///
    /// The paint and the hit test read this one derivation, so a click lands on the row
    /// that was drawn — including after the layer flips above the field (I-124).
    fn suggestion_layer(&self) -> Option<(Rect, usize, usize)> {
        if !self.focused || !self.suggestions_open || self.input_buffer.trim().is_empty() {
            return None;
        }
        let visible = self.popup.window_rows();
        if visible == 0 {
            return None;
        }
        Some((self.popup.popup_rect(), self.popup.scroll_offset(), visible))
    }

    /// The suggestion row under `pos`, when the layer is open and the point is on one.
    fn suggestion_row_at(&self, pos: Point) -> Option<usize> {
        self.suggestion_layer()?;
        self.popup.window_row_at(pos)
    }
}

impl Widget for TagInput {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// Keeps the suggestion layer's anchor on the field when the control is laid out again.
    fn set_geometry(&mut self, geometry: Rect) {
        self.base.set_geometry(geometry);
        self.sync_suggestion_popup();
    }

    fn size_hint(&self) -> crate::core::Size {
        let height = if self.multiline { self.multiline_field_height().max(28) } else { 28 };
        crate::core::Size::new(200, height)
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    // The caret blink is driven through the trait so the animation bus reaches it.
    fn tick(&mut self, delta_ms: u32) -> bool {
        TagInput::tick(self, delta_ms)
    }

    /// Whether the caret is cycling, i.e. whether a frame is owed.
    ///
    /// `Widget::is_animating` answers `false` unless a control overrides it, and a host consults it to
    /// decide whether a frame is needed **before** paying for a sweep. A focused tag field whose caret
    /// is mid-blink answered `false`, so such a host would stop scheduling frames between two blinks
    /// and the caret would stop cycling — the same unreachable animation the trait `tick` above exists
    /// to end, one layer up. The condition mirrors [`TagInput::tick`]: the caret runs exactly while the
    /// field holds focus.
    fn is_animating(&self) -> bool {
        self.focused
    }

    /// Reports the caret rectangle an IME candidate window anchors to (X-001).
    ///
    /// The field already hand-paints its preedit; this anchor is what places a native candidate
    /// window on the same input band instead of leaving it unattached.
    fn input_method_query(&self) -> Option<crate::widget::widget_trait::InputMethodQuery> {
        let input_rect = self.input_band_rect();
        let font = effective_font(self.style());
        let input_line = Rect::new(
            input_rect.x + 4,
            input_rect.y,
            input_rect.width.saturating_sub(8),
            TAG_HEIGHT as u32,
        );
        let advance = if self.input_buffer.is_empty() {
            0
        } else {
            self.input_prefix_advance(font, self.input_buffer.len())
        };
        let origin = crate::render::fitted_origin(
            input_line,
            advance,
            self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left),
        );
        let caret = crate::widget::text_utils::floor_char_boundary(
            &self.input_buffer,
            self.input_cursor.min(self.input_buffer.len()),
        );
        // A right-to-left buffer paints in visual order, so the logical prefix would place the
        // IME candidate window at the other end of the run (W7-18).
        let caret_advance =
            crate::widget::text_utils::visual_caret_advance(&self.input_buffer, font, caret)
                .unwrap_or_else(|| self.input_prefix_advance(font, caret));
        let x = origin.x + caret_advance;
        Some(crate::widget::widget_trait::InputMethodQuery {
            caret_rect: Rect::new(
                x.min(input_rect.x + input_rect.width as i32 - 1).max(input_rect.x),
                input_line.y,
                1,
                input_line.height.max(1),
            ),
            caret_byte: Some(caret),
        })
    }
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
            "tags_changed" => {
                Some(EventSignalRef::mapped("tags_changed", &self.tags_changed, |v| {
                    // The declared shape is `ListScalar` of `String`, so the payload arrives as the
                    // tag list rather than its `Debug` spelling — a subscriber can read each tag
                    // as its own string.
                    CapabilityValue::Tuple(
                        v.iter().map(|tag| CapabilityValue::String(tag.clone())).collect(),
                    )
                }))
            }
            "tag_overflow" => {
                Some(EventSignalRef::mapped("tag_overflow", &self.tag_overflow, |text| {
                    CapabilityValue::String(text.clone())
                }))
            }
            "tag_rejected" => {
                Some(EventSignalRef::mapped("tag_rejected", &self.tag_rejected, |text| {
                    CapabilityValue::String(text.clone())
                }))
            }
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

/// `TagInput`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_input.in.rs` / `access_write_input.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before. The tag list is published as
/// the comma-joined string the schema declares and is read-only: there is no
/// writer for a collection through a single string, and the legacy write side had
/// no `tags` arm either, so `set` refuses the name rather than inventing a parse.
impl WidgetProperties for TagInput {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "tags" => Ok(CapabilityValue::String(self.tags().join(","))),
            "placeholder" => Ok(CapabilityValue::String(self.placeholder().to_string())),
            "alignment" => Ok(CapabilityValue::String(
                horizontal_alignment_to_str(self.alignment()).to_string(),
            )),
            // I-114: the multi-row layout switch.
            "multiline" => Ok(CapabilityValue::Bool(self.multiline())),
            "input_cursor_position" => Ok(CapabilityValue::UInt(self.input_cursor_position() as u64)),
            "max_tags" => Ok(match self.max_tags() { Some(max) => CapabilityValue::UInt(max as u64), None => CapabilityValue::Null }),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "tags" => Err(CapabilityAccessError::ReadOnlyProperty),
            "placeholder" => {
                self.set_placeholder(&expect_string(value)?);
                Ok(())
            }
            "alignment" => {
                self.set_alignment(expect_horizontal_alignment(value)?);
                Ok(())
            }
            "multiline" => {
                self.set_multiline(expect_bool(value)?);
                Ok(())
            }
            "input_cursor_position" => {
                self.set_input_cursor_position(crate::widget::capability::coercion::expect_usize(value)?);
                Ok(())
            }
            "max_tags" => {
                match value {
                    CapabilityValue::Null => self.set_max_tags(None),
                    other => self.set_max_tags(Some(crate::widget::capability::coercion::expect_usize(other)?)),
                }
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["tags", "placeholder", "alignment", "multiline",  "input_cursor_position", "max_tags",BASE_PROPERTY_NAMES]
    }

    /// Runs one of the commands `tag_input` publishes.
    ///
    /// `add_tag` and `remove_tag` name a tag, so a bare command has nothing to act on:
    /// there is no "current tag" for either to fall back to, and inventing one would
    /// mean the command silently added or deleted a tag the caller never named. They are
    /// therefore answered through the property route. `set_placeholder` is the same
    /// shape — it assigns the placeholder string, `set` already carries the arm, and the
    /// `placeholder` property is published. A caller reaches all three through `set`.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "add_tag" | "remove_tag" | "set_placeholder" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

impl Draw for TagInput {
    fn draw(&mut self, context: &mut RenderContext) {
        // The suggestion layer is painted from the popup's filtered rows and window, so those
        // are synchronised before the frame reads them (I-129).
        self.sync_suggestion_popup();
        // The **field**, not the control's rectangle: see `field_rect`. Every measurement
        // below — the fill, the border, the chip row and the input area — is taken from this
        // one box, so none of them can drift away from the others.
        let rect = self.field_rect();
        let is_enabled = self.base.is_enabled();

        // ── Background ──
        // Resolved from the style so a theme switch reaches this control; the three-state
        // ladder is *derived* from the resolved colour rather than being three fixed greys, so
        // the states stay distinguishable and the control follows the theme.
        let style = self.style();
        let themed = crate::style::resolved_theme_style_shared("tag_input");
        let themed_bg = themed.as_ref().and_then(|resolved| resolved.background_color);
        let themed_border = themed.as_ref().and_then(|resolved| resolved.border_color);
        let accent = style.border_color.or(themed_border);
        let base_bg =
            style.background_color.or(themed_bg).unwrap_or(Color::rgba(235, 235, 235, 200));
        // The page this field sits in and the selection hue, read once (I-P07). The selection
        // band used to be the literal `rgba(60,140,255,70)`, so a themed accent never reached
        // the one band that shows what a caret action will replace (W6-20).
        let (window_fill, selection_accent) = {
            match crate::style::palette_shared() {
                Some(colors) => (colors.background, colors.primary),
                None => (Color::WHITE, Color::rgba(60, 140, 255, 200)),
            }
        };
        let bg_color = if !is_enabled {
            // A disabled **field** recedes toward the page. It read `base_bg.blend(&Color::WHITE,
            // 0.35)`, and white is not a direction: on a dark field that moves the disabled fill
            // *away* from the window, so the disabled state was the more prominent of the two.
            self.base.disabled_surface_near(base_bg, window_fill)
        } else if self.focused {
            base_bg.blend(&accent.unwrap_or(Color::rgba(60, 140, 255, 200)), 0.18)
        } else {
            base_bg
        };
        // The field's own stadium: the radius is half its height. A literal `6` was written
        // for a 28 px field and becomes an almost-square corner on the 48 px field every
        // other input in the crate shares, so the fill and the border below could not even
        // agree with each other — the two edges crossed at the corners.
        let field_radius = rect.height / 2;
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

        // I-P58: one cached layout, shared with both hit tests, instead of a second estimate in
        // the painter and a third measurement of the same label below.
        let layout = self.chip_layout();
        let chip_y = self.chip_row_y();
        let font = effective_font(style);
        // One hover step for every pointer target: the crate's single weight, so a chip does not
        // answer the pointer by a different amount than any other control (W6-20).
        let hover_weight = crate::style::StateOverlay::from_base(true, false, false).fill_blend();
        let mut last_x = rect.x + TAG_PADDING;
        let mut last_y = chip_y;

        // ── Draw tag chips ──
        for chip in &layout.chips {
            let tag = &self.tags[chip.index];
            let chip_width = chip.width;
            let chip_rect = Rect::new(chip.x, chip.y, chip_width as u32, TAG_HEIGHT as u32);

            // Chip background
            // The chip is this control's own chrome — a filled pill holding a tag — so its
            // fill follows the resolved accent rather than a fixed Material blue. The close
            // button is then the chip's *inverse* (white circle, accent X), which is what a
            // "remove this" affordance looks like on a coloured pill; deriving it keeps the
            // pair legible whatever the theme's accent is.
            // I-115: the dragged chip is highlighted so the gesture has a visible source.
            let chip_bg = if self.dragging_tag == Some(chip.index) {
                accent.unwrap_or(Color::rgb(25, 118, 210)).with_alpha(150)
            } else if is_enabled {
                accent.unwrap_or(Color::rgb(25, 118, 210))
            } else {
                Color::rgba(180, 180, 180, 160)
            };
            // A chip under the pointer lifts one hover step, so the row the next click or drag
            // would act on is visible before anything is pressed (W6-20). The disabled check is
            // the same one the event gate above uses: a disabled field refuses the pointer.
            let chip_bg = if is_enabled
                && matches!(self.hover_target, TagHoverTarget::Chip(index) if index == chip.index)
            {
                chip_bg.blend(&chip_bg.contrast_color(), hover_weight)
            } else {
                chip_bg
            };
            context.fill_rounded_rect(chip_rect, TAG_CHIP_RADIUS, chip_bg);

            // Chip text: the contrasting ink for the fill, so it stays legible when the
            // theme's accent is light.
            let text_color = chip_bg.contrast_color();
            let text_x = chip.x + TAG_PADDING;
            // The origin is the glyph box's top edge, so the row's centre is half the
            // difference of the line boxes — `chip_y + TAG_HEIGHT/2` began the box half a
            // line below the chip's middle.
            let tag_metrics = context.measure_text(tag, font);
            let text_origin =
                Point::new(text_x, chip.y + (TAG_HEIGHT - tag_metrics.height as i32) / 2);
            context.draw_text(text_origin, tag, font, text_color, HorizontalAlignment::Left);

            // Close button circle. It is the chip's *contrast* colour rather than white: on a
            // light-accent theme a white circle on the chip is a low-contrast disc, and the
            // "remove this" affordance has to read on whatever accent the theme supplies.
            let close_center = self.tag_close_center(chip.x, chip_width, chip.y);
            let close_bg = text_color;
            if is_enabled
                && matches!(self.hover_target, TagHoverTarget::Close(index) if index == chip.index)
            {
                // The hover answer is a halo, not a second disc colour: the disc is already the
                // chip's inverse ink, so growing it at the shared hover weight rings the target
                // without changing what the affordance means (W6-20).
                context.fill_circle(
                    close_center,
                    TAG_CLOSE_RADIUS as u32 + 2,
                    close_bg.with_alpha(dimensions::HOVER_VEIL_ALPHA),
                );
            }
            context.fill_circle(close_center, TAG_CLOSE_RADIUS as u32, close_bg);

            // X mark (two diagonal lines). Its ink is the chip fill, which is derived from the
            // theme accent above — it is not a fixed colour, so it follows an appearance switch.
            let x_offset = (TAG_CLOSE_RADIUS as f32 * 0.45) as i32;
            let close_fg = chip_bg;
            context.draw_line(
                Point::new(close_center.x - x_offset, close_center.y - x_offset),
                Point::new(close_center.x + x_offset, close_center.y + x_offset),
                close_fg,
            );
            context.draw_line(
                Point::new(close_center.x + x_offset, close_center.y - x_offset),
                Point::new(close_center.x - x_offset, close_center.y + x_offset),
                close_fg,
            );

            last_x = chip.x + chip_width + TAG_GAP;
            last_y = chip.y;
        }

        // I-115: the insertion line marks where the dragged chip will land.
        if self.dragging_tag.is_some() {
            let x = self.drag_indicator.unwrap_or(last_x);
            context.draw_line(
                Point::new(x, last_y),
                Point::new(x, last_y + TAG_HEIGHT),
                accent.unwrap_or(Color::rgb(25, 118, 210)),
            );
        }

        // I-114: the chips that do not fit are summarised in a trailing "+N" chip instead of
        // silently disappearing. Clicking it expands the field into its multi-row layout.
        if let Some((overflow, hidden)) = self.overflow_rect() {
            let chip_bg = accent.unwrap_or(Color::rgb(120, 120, 120));
            // The badge is a press target that expands the field into its multi-row layout, so it
            // answers the pointer like a chip does (W6-20).
            let chip_bg = if is_enabled && self.hover_target == TagHoverTarget::Overflow {
                chip_bg.blend(&chip_bg.contrast_color(), hover_weight)
            } else {
                chip_bg
            };
            context.fill_rounded_rect(overflow, TAG_CHIP_RADIUS, chip_bg);
            // The label is the one the layout measured, so this frame formats and measures nothing
            // (IN2-08). `hidden` is read from the same layout entry, so the ink and the geometry
            // cannot describe two different counts.
            debug_assert_eq!(layout.hidden, hidden);
            context.draw_text(
                Point::new(overflow.x + TAG_PADDING, overflow.y + 4),
                &layout.overflow_label,
                font,
                chip_bg.contrast_color(),
                HorizontalAlignment::Left,
            );
            last_x = overflow.x + overflow.width as i32 + TAG_GAP;
            last_y = overflow.y;
        }

        // ── Input area ──
        let input_x = last_x.min(rect.x + rect.width as i32 - MIN_INPUT_WIDTH);
        let input_width = (rect.x + rect.width as i32 - TAG_PADDING - input_x).max(0);
        let input_rect = Rect::new(input_x, last_y, input_width as u32, TAG_HEIGHT as u32);

        // Input background (slightly inset).
        //
        // The field is a band *of* the tag box, so it is one step from the resolved background
        // rather than a white wash: the literal `rgba(255,255,255,180)` was a light-theme
        // assumption written as a colour, and on the dark appearance it bleached the box's own
        // panel. The same mistake on the inks made the placeholder — which is the only thing
        // the field shows when it is empty — measure 1.25:1 against the field it sits on.
        let base_ink = self
            .style()
            .text_color
            .or_else(|| themed.as_ref().and_then(|resolved| resolved.text_color))
            .unwrap_or_else(|| bg_color.contrast_color());
        let input_bg = if !is_enabled {
            bg_color.blend(&base_ink, 0.04)
        } else {
            bg_color.blend(&base_ink, 0.08)
        };
        context.fill_rounded_rect(input_rect, 4, input_bg);

        // Input text. The typed text is the field's ink; the placeholder is that same ink
        // dimmed, and both are pushed clear of the field so neither can disappear into it.
        let typed_color = base_ink.legible_on(input_bg, 4.5);
        let hint_color = typed_color.blend(&input_bg, 0.35).legible_on(input_bg, 4.5);
        let input_text_color = if !is_enabled {
            // `legible_on` is applied **last**, once the colour is final. It used to be applied to
            // `typed_color` and then blended away again by 0.6 toward the field, which undid the
            // guarantee: the blend moved the ink most of the way back to the surface the
            // legibility check had just stepped it away from. Applying it after the recede means
            // the disabled placeholder is muted *and* legible, on both appearances.
            typed_color
                .blend(&input_bg, crate::widget::BaseWidget::disabled_ink_weight())
                .legible_on(input_bg, 4.5)
        } else if !self.input_buffer.is_empty() {
            typed_color
        } else {
            hint_color
        };
        let display_text = if self.input_buffer.is_empty() && self.tags.is_empty() {
            self.placeholder.as_str()
        } else if self.input_buffer.is_empty() {
            ""
        } else {
            &self.input_buffer
        };
        // The placeholder and the typed text are fitted to the input area, and the caret is
        // positioned from the **fitted** text's measured width. `input_buffer.len() * 7`
        // was wrong twice: `len()` counts bytes, so a CJK tag moved the caret four times too
        // far, and the advance the renderer uses is the font size, not 7. A caret that
        // disagrees with the glyphs beside it is a visible defect on its own.
        let input_band =
            Rect::new(input_x + 4, last_y, input_rect.width.saturating_sub(8), TAG_HEIGHT as u32);
        // The placeholder/typed text goes in the input band's own line box, not at the band's
        // top edge. `draw_text_fitted` aligns horizontally only — its origin is `bounds.y`
        // unchanged — so handing it the chip-height band pinned the text to the top of the
        // field: `tag_input.svg` put a 14 px line at `y = 4` inside a band running `4..28`.
        // The chip labels in this same file already centred themselves correctly; the field
        // was the one place that had not been brought in line.
        let input_line = context.text_line(input_band, font);
        let value_align = self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left);
        // Selection band behind the buffer's selected range.
        if let Some((start, end)) = self.input_selection() {
            let advance = if self.input_buffer.is_empty() {
                context.measure_text(display_text, font).width as i32
            } else {
                self.input_prefix_advance(font, self.input_buffer.len())
            };
            let origin = crate::render::fitted_origin(input_line, advance, value_align);
            let start_x = origin.x + self.input_prefix_advance(font, start);
            let end_x = origin.x + self.input_prefix_advance(font, end);
            context.fill_rect(
                Rect::new(
                    start_x.min(end_x),
                    input_line.y,
                    (end_x - start_x).unsigned_abs(),
                    input_line.height.max(1),
                ),
                // The band's hue is the theme's accent; only the translucency is a constant, so a
                // selection reads as "this is what a caret action replaces" on any appearance.
                selection_accent.with_alpha(70),
            );
        }
        context.draw_text_fitted_ellipsis(
            input_line,
            display_text,
            font,
            input_text_color,
            value_align,
        );

        // ── Cursor (when focused and input is active) ──
        if self.focused && is_enabled && self.cursor_blink.is_visible() {
            // The caret follows the buffer's own caret, measured from the fitted origin so a
            // centred buffer keeps its caret on the glyphs it belongs to. The prefix comes from
            // the revision cache rather than a fresh shape every frame (IP-008).
            let advance = if self.input_buffer.is_empty() {
                context.measure_text(display_text, font).width as i32
            } else {
                self.input_prefix_advance(font, self.input_buffer.len())
            };
            let origin = crate::render::fitted_origin(input_line, advance, value_align);
            let cursor_x = if self.input_buffer.is_empty() {
                origin.x
            } else {
                let caret = crate::widget::text_utils::floor_char_boundary(
                    &self.input_buffer,
                    self.input_cursor,
                );
                // Visual order for an RTL buffer; the logical prefix puts the caret at the
                // opposite end (W7-18).
                origin.x
                    + crate::widget::text_utils::visual_caret_advance(
                        &self.input_buffer,
                        font,
                        caret,
                    )
                    .unwrap_or_else(|| self.input_prefix_advance(font, caret))
            };
            let cursor_y1 = input_line.y;
            let cursor_y2 = input_line.y + input_line.height as i32;
            // Clamped to the input box: a caret at the far right of a full buffer belongs on
            // the last pixel of the field, not past its edge.
            let cursor_x = cursor_x.min(input_rect.x + input_rect.width as i32 - 1);
            context.draw_line(
                Point::new(cursor_x, cursor_y1),
                Point::new(cursor_x, cursor_y2),
                Color::rgba(60, 140, 255, 200),
            );
            // I-115: the IME composition string is painted inline with an underline until it is
            // committed, so an East-Asian user can see what is being composed.
            if !self.preedit.is_empty() {
                let preedit_x = cursor_x + 2;
                context.draw_text(
                    Point::new(preedit_x, cursor_y1),
                    &self.preedit,
                    font,
                    input_text_color,
                    HorizontalAlignment::Left,
                );
                context.draw_line(
                    Point::new(preedit_x, cursor_y2 - 1),
                    Point::new(
                        preedit_x + context.measure_text(&self.preedit, font).width as i32,
                        cursor_y2 - 1,
                    ),
                    input_text_color,
                );
            }
        }

        // ── Suggestion layer (I-113) ──
        if let Some((layer, start, visible)) = self.suggestion_layer() {
            let matches = self.visible_suggestions();
            let highlight = self.popup.selected_index();
            context.fill_rect(layer, base_bg);
            context.draw_rect(layer, accent.unwrap_or(Color::rgb(180, 180, 180)));
            for (row, index) in matches.iter().skip(start).take(visible).enumerate() {
                let y = layer.y + row as i32 * SUGGESTION_ROW_HEIGHT;
                let selected = highlight == Some(start + row);
                if selected {
                    context.fill_rect(
                        Rect::new(
                            layer.x + 1,
                            y,
                            layer.width.saturating_sub(2),
                            SUGGESTION_ROW_HEIGHT as u32,
                        ),
                        input_bg.blend(&accent.unwrap_or(Color::rgb(60, 140, 255)), 0.25),
                    );
                }
                context.draw_text(
                    Point::new(layer.x + 6, y + 2),
                    &self.suggestions[*index],
                    font,
                    base_ink,
                    HorizontalAlignment::Left,
                );
            }
        }

        // Tab and Shortcut focus must be visible here as on every other control (U3-04).
        let ring_rect = self.base.geometry();
        let ring_radius = self.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring(context, ring_rect, ring_radius);
    }
}

impl EventHandler for TagInput {
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }
        // The layer's hit test and key navigation read the popup's window and highlight, so
        // they are synchronised before this event consults them.
        self.sync_suggestion_popup();
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                // The suggestion layer is painted over the field, so its rows are hit first
                // (I-124). A click takes the row the same way Enter does.
                if let Some(row) = self.suggestion_row_at(*pos) {
                    self.popup.set_selected_index(Some(row));
                    if self.accept_highlighted() {
                        self.commit_input();
                    }
                    return;
                }
                // I-114: the "+N" summary expands the field into its multi-row layout.
                if let Some((overflow, _)) = self.overflow_rect() {
                    if overflow.contains_point(*pos) {
                        self.set_multiline(true);
                        return;
                    }
                }
                // Check if the click is on a tag's close button
                if let Some(tag_index) = self.hit_tag_close(*pos) {
                    self.remove_tag(tag_index);
                    return;
                }
                // A press on a chip begins a reorder drag; releasing on another chip moves it.
                if let Some(tag_index) = self.hit_tag_index(*pos) {
                    self.dragging_tag = Some(tag_index);
                }
                // Focus is gained only from a press on the **painted field**. Testing the
                // control's rectangle instead would let a click on the empty space below a
                // 48 px field in a 120 px cell focus the control, and the field the user
                // was told they had focused is the one they can see.
                if self.field_rect().contains_point(*pos) {
                    self.set_focused(true);
                }
            }
            Event::MouseDoubleClick { pos, button, .. } if *button == 1 => {
                // Double-clicking a chip edits it: its text returns to the input buffer.
                if let Some(index) = self.hit_tag_index(*pos) {
                    self.begin_edit_tag(index);
                }
            }
            Event::MouseEnter { pos } => {
                // The base still records the control-level hover fact; the per-target state is
                // what the chips, their close discs and the overflow badge paint (W6-20).
                self.base.handle_event(event);
                self.track_hover(*pos);
            }
            Event::MouseMove { pos } => {
                // Which affordance is under the pointer is a fact about this event, so it is
                // re-derived here rather than cached from the last frame (W6-20).
                self.track_hover(*pos);
                // I-115: while a chip is dragged, the insertion line follows the pointer.
                if self.dragging_tag.is_some() {
                    self.drag_indicator = Some(pos.x);
                    self.base.request_redraw();
                }
            }
            Event::Wheel { delta, modifiers, .. } => {
                // I-114: a multi-row chip area scrolls by whole rows.
                if self.multiline {
                    let scroll =
                        crate::event::wheel::WheelScroll::from_event(*delta, *modifiers, 1);
                    let rows = self.multiline_row_count();
                    let visible = ((self.field_rect().height - TAG_PADDING as u32 * 2
                        + TAG_GAP as u32)
                        / (TAG_HEIGHT + TAG_GAP) as u32)
                        .max(1) as usize;
                    let max_scroll = rows.saturating_sub(visible);
                    let next = (self.chip_scroll as i64 - scroll.lines_y as i64)
                        .clamp(0, max_scroll as i64) as usize;
                    if next != self.chip_scroll {
                        self.chip_scroll = next;
                        self.chip_cache.borrow_mut().take();
                        self.base.request_redraw();
                    }
                }
            }
            Event::MouseRelease { pos, button, .. } if *button == 1 => {
                self.drag_indicator = None;
                if let Some(from) = self.dragging_tag.take() {
                    if let Some(to) = self.hit_tag_index(*pos) {
                        self.move_tag(from, to);
                    }
                }
                self.base.request_redraw();
            }
            Event::MouseLeave { .. } => {
                self.dragging_tag = None;
                self.drag_indicator = None;
                // A highlight that outlived the pointer would keep painting a target the user is
                // no longer on, so leaving clears it and repaints once (W6-20).
                if self.hover_target != TagHoverTarget::None {
                    self.hover_target = TagHoverTarget::None;
                    self.base.request_redraw();
                }
            }
            Event::FocusGained { .. } => {
                self.set_focused(true);
            }
            Event::FocusLost => {
                // Commit any pending input on focus loss
                if !self.input_buffer.is_empty() {
                    self.commit_input();
                }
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
                // Clipboard: paste turns a separated list into tags in one gesture, and copy
                // puts the input buffer (or its selection) back on the clipboard.
                if primary_shortcut_pressed(*key, *modifiers, Key::V) {
                    self.paste_from_clipboard();
                    return;
                }
                if primary_shortcut_pressed(*key, *modifiers, Key::C) {
                    let _ = self.copy_input_to_clipboard();
                    return;
                }
                // I-115: Primary+A selects the input buffer (the chips are not text).
                if primary_shortcut_pressed(*key, *modifiers, Key::A) {
                    self.input_anchor = Some(0);
                    self.input_cursor = self.input_buffer.len();
                    self.base.request_redraw();
                    return;
                }
                let mods = crate::shortcut::Modifiers::from_event_bits(*modifiers);
                let shift = mods.contains(crate::shortcut::Modifiers::SHIFT);
                // I-113: the open suggestion layer owns Up/Down/Enter/Tab/Escape.
                if self.suggestions_open && !self.input_buffer.trim().is_empty() {
                    match *key {
                        key_codes::UP => {
                            if self.popup.move_highlight(-1) {
                                self.base.request_redraw();
                            }
                            return;
                        }
                        key_codes::DOWN => {
                            if self.popup.move_highlight(1) {
                                self.base.request_redraw();
                            }
                            return;
                        }
                        13 => {
                            if self.accept_highlighted() {
                                self.commit_input();
                            }
                            return;
                        }
                        9 => {
                            let _ = self.accept_highlighted();
                            return;
                        }
                        27 => {
                            self.suggestions_open = false;
                            self.base.request_redraw();
                            return;
                        }
                        _ => {}
                    }
                }
                match *key {
                    key_codes::BACKSPACE => {
                        // Backspace removes the selection or the character before the caret;
                        // at the start of the buffer it removes the last tag.
                        let range = self.input_selection().or_else(|| {
                            (self.input_cursor > 0).then(|| {
                                (
                                    crate::widget::text_utils::previous_char_boundary(
                                        &self.input_buffer,
                                        self.input_cursor,
                                    ),
                                    self.input_cursor,
                                )
                            })
                        });
                        if let Some((start, end)) = range {
                            let before = self.snapshot_state();
                            self.input_buffer.replace_range(start..end, "");
                            self.input_cursor = start;
                            self.input_anchor = None;
                            self.record_state_change(before);
                            self.base.request_redraw();
                        } else if !self.tags.is_empty() {
                            let before = self.snapshot_state();
                            self.tags.pop();
                            // The tag list changed, so the shared snapshot and the chip layout
                            // must both be invalidated (I-104).
                            self.bump_tags();
                            self.record_state_change(before);
                            self.tags_changed.emit(self.tags.clone());
                            self.base.request_redraw();
                        }
                    }
                    127 => {
                        // Delete removes the selection or the character after the caret.
                        if let Some((start, end)) = self.input_selection() {
                            let before = self.snapshot_state();
                            self.input_buffer.replace_range(start..end, "");
                            self.input_cursor = start;
                            self.input_anchor = None;
                            self.record_state_change(before);
                            self.base.request_redraw();
                        } else if self.input_cursor < self.input_buffer.len() {
                            let before = self.snapshot_state();
                            let end = crate::widget::text_utils::next_char_boundary(
                                &self.input_buffer,
                                self.input_cursor,
                            );
                            self.input_buffer.replace_range(self.input_cursor..end, "");
                            self.record_state_change(before);
                            self.base.request_redraw();
                        }
                    }
                    37 => self.move_input_caret(-1, shift),
                    39 => self.move_input_caret(1, shift),
                    36 => self.move_input_caret_to(0, shift),
                    35 => self.move_input_caret_to(self.input_buffer.len(), shift),
                    13 => {
                        // Enter — commit the current input as a tag
                        self.commit_input();
                    }
                    44 => {
                        // Comma — commit the current input as a tag
                        self.commit_input();
                    }
                    9 => {
                        // Tab accepts the first matching suggestion.
                        self.complete_input();
                        self.refresh_suggestions();
                    }
                    38 | 40 => {
                        // Vertical movement belongs to the suggestion layer; with no layer open
                        // these keys are not text and must not become `&`/`(`.
                    }
                    27 => {
                        // Escape — lose focus
                        self.set_focused(false);
                    }
                    _ => {
                        // Printable content arrives as `Event::TextInput` (W4-01), which the
                        // committed-text arm below pushes into the input. Taking the printable key
                        // here as well inserted it twice on Windows, the one backend that also
                        // forwards `WM_KEYDOWN` for printable virtual keys.
                    }
                }
            }
            Event::TextInput { text } | Event::ImeCommit { text } => {
                if self.focused {
                    self.preedit.clear();
                    // A comma is a tag separator on every delivery path. The key arm above
                    // handles the key code, and a platform that reports the character as
                    // `TextInput` must create the same tag rather than typing a literal comma
                    // into the buffer (W4-01).
                    if text.contains(',') {
                        for (index, part) in text.split(',').enumerate() {
                            if index > 0 {
                                self.commit_input();
                            }
                            if !part.is_empty() {
                                self.push_input_text(part);
                            }
                        }
                    } else {
                        self.push_input_text(text);
                    }
                    self.refresh_suggestions();
                }
            }
            Event::ImePreedit { text, .. } => {
                // I-115: composition text is shown but not committed to the buffer.
                self.preedit = text.clone();
                self.base.request_redraw();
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
    use crate::widget::input_widgets::shortcut_editor::primary_modifier_event_bits;
    use std::sync::{Arc, Mutex};

    #[test]
    fn tag_input_default_creation() {
        let ti = TagInput::new(Rect::new(0, 0, 300, 36));
        assert!(ti.tags().is_empty());
        assert!(!ti.is_focused());
        assert_eq!(ti.kind(), WidgetKind::TagInput);
        assert!(ti.is_enabled());
    }

    /// `is_animating` agrees with `tick`: a tag field owes a frame exactly while it holds focus.
    ///
    /// # The defect this pins
    ///
    /// `Widget::is_animating` answers `false` unless a control overrides it, and a host consults the
    /// answer to decide whether a frame is needed **before** paying for a sweep. A focused tag field
    /// whose caret was mid-blink answered `false`, so such a host would stop scheduling frames between
    /// two blinks and the caret would stop cycling — the same unreachable animation the trait `tick`
    /// was lifted for, one layer up.
    ///
    /// # Why it is asserted against `tick`
    ///
    /// The two answers describe one animation, so a version that disagreed with `tick` in either
    /// direction would be wrong whichever value it picked: `false` while ticking freezes the caret,
    /// `true` while settled pins the host at frame rate. Comparing them makes a drift impossible.
    #[test]
    fn is_animating_agrees_with_tick() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        assert!(!ti.is_animating(), "an unfocused field owes no frames");

        ti.set_focused(true);
        assert!(ti.is_animating(), "a focused field animates its caret");

        ti.set_focused(false);
        assert!(!ti.is_animating(), "blurring settles the caret");
        assert_eq!(ti.is_animating(), ti.tick(0));
    }

    #[test]
    fn tag_input_add_tag() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("rust");
        assert_eq!(ti.tags(), &["rust"]);
    }

    #[test]
    fn tag_input_add_tag_trims_whitespace() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("  hello  ");
        assert_eq!(ti.tags(), &["hello"]);
    }

    #[test]
    fn tag_input_ignores_empty_tags() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("");
        ti.add_tag("  ");
        assert!(ti.tags().is_empty());
    }

    #[test]
    fn tag_input_add_tag_emits_signal() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        let captured = Arc::new(Mutex::new(None::<Vec<String>>));
        ti.tags_changed.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<Vec<String>>| {
                *captured.lock().unwrap() = Some(val.to_vec());
            }
        });

        ti.add_tag("rust");
        assert_eq!(*captured.lock().unwrap(), Some(vec!["rust".to_string()]));
    }

    #[test]
    fn tag_input_remove_tag() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("alpha");
        ti.add_tag("beta");
        ti.add_tag("gamma");
        assert_eq!(ti.tags().len(), 3);

        ti.remove_tag(1); // remove "beta"
        assert_eq!(ti.tags(), &["alpha", "gamma"]);
    }

    #[test]
    fn tag_input_remove_tag_emits_signal() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("alpha");
        ti.add_tag("beta");

        let count = Arc::new(Mutex::new(0));
        ti.tags_changed.connect({
            let count = Arc::clone(&count);
            move |_: Arc<Vec<String>>| {
                *count.lock().unwrap() += 1;
            }
        });

        ti.remove_tag(0);
        assert_eq!(*count.lock().unwrap(), 1);
        assert_eq!(ti.tags(), &["beta"]);
    }

    #[test]
    fn tag_input_remove_tag_out_of_bounds() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("only");
        ti.remove_tag(5); // out of bounds — no-op
        assert_eq!(ti.tags().len(), 1);
    }

    #[test]
    fn tag_input_clear_tags() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("a");
        ti.add_tag("b");
        ti.clear_tags();
        assert!(ti.tags().is_empty());
    }

    #[test]
    fn tag_input_clear_tags_emits_signal() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("data");

        let count = Arc::new(Mutex::new(0));
        ti.tags_changed.connect({
            let count = Arc::clone(&count);
            move |_: Arc<Vec<String>>| {
                *count.lock().unwrap() += 1;
            }
        });

        ti.clear_tags();
        assert_eq!(*count.lock().unwrap(), 1);
    }

    #[test]
    fn tag_input_clear_empty_does_not_emit() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        let count = Arc::new(Mutex::new(0));
        ti.tags_changed.connect({
            let count = Arc::clone(&count);
            move |_: Arc<Vec<String>>| {
                *count.lock().unwrap() += 1;
            }
        });

        ti.clear_tags();
        assert_eq!(*count.lock().unwrap(), 0);
    }

    #[test]
    fn tag_input_keyboard_typing() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);

        ti.handle_event(&Event::text_input("h")); // 'h'
        ti.handle_event(&Event::text_input("i")); // 'i'
        assert_eq!(ti.input_buffer, "hi");
    }

    #[test]
    fn tag_input_enter_creates_tag() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);

        ti.handle_event(&Event::text_input("r")); // 'r'
        ti.handle_event(&Event::text_input("u")); // 'u'
        ti.handle_event(&Event::text_input("s")); // 's'
        ti.handle_event(&Event::text_input("t")); // 't'
        ti.handle_event(&Event::KeyPress { key: 13, modifiers: 0 }); // Enter

        assert_eq!(ti.tags(), &["rust"]);
        assert!(ti.input_buffer.is_empty());
    }

    #[test]
    fn tag_input_comma_creates_tag() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);

        ti.handle_event(&Event::text_input("g")); // 'g'
        ti.handle_event(&Event::text_input("o")); // 'o'
        ti.handle_event(&Event::text_input(",")); // Comma

        assert_eq!(ti.tags(), &["go"]);
        assert!(ti.input_buffer.is_empty());
    }

    #[test]
    fn tag_input_backspace_removes_last_char_or_tag() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);

        // Type "ab" then backspace removes 'b'
        ti.handle_event(&Event::text_input("a")); // 'a'
        ti.handle_event(&Event::text_input("b")); // 'b'
        ti.handle_event(&Event::KeyPress { key: 8, modifiers: 0 }); // Backspace
        assert_eq!(ti.input_buffer, "a");

        // Commit and test backspace removes last tag
        ti.handle_event(&Event::KeyPress { key: 13, modifiers: 0 }); // Enter
        assert_eq!(ti.tags(), &["a"]);

        // Backspace when buffer empty — removes last tag
        ti.handle_event(&Event::KeyPress { key: 8, modifiers: 0 }); // Backspace
        assert!(ti.tags().is_empty());
    }

    #[test]
    fn tag_input_undo_redo_restores_tags() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("alpha");
        ti.add_tag("beta");

        assert!(ti.can_undo());
        assert!(ti.undo());
        assert_eq!(ti.tags(), &["alpha"]);
        assert!(ti.can_redo());
        assert!(ti.redo());
        assert_eq!(ti.tags(), &["alpha", "beta"]);
    }

    #[test]
    fn tag_input_undo_redo_restores_input_buffer() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);
        ti.handle_event(&Event::text_input("你好"));
        assert_eq!(ti.input_buffer, "你好");

        let primary = primary_modifier_event_bits();
        ti.handle_event(&Event::KeyPress { key: 90, modifiers: primary });
        assert_eq!(ti.input_buffer, "");
        ti.handle_event(&Event::KeyPress { key: 89, modifiers: primary });
        assert_eq!(ti.input_buffer, "你好");
    }

    #[test]
    fn tag_input_commit_history_restores_complete_state() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);
        ti.handle_event(&Event::text_input("rust"));
        ti.handle_event(&Event::KeyPress { key: 13, modifiers: 0 });
        assert_eq!(ti.tags(), &["rust"]);
        assert_eq!(ti.input_buffer, "");

        assert!(ti.undo());
        assert!(ti.tags().is_empty());
        assert_eq!(ti.input_buffer, "rust");
    }

    #[test]
    fn tag_input_focus_on_click() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        assert!(!ti.is_focused());

        ti.handle_event(&Event::MousePress { pos: Point::new(50, 18), button: 1, modifiers: 0 });
        assert!(ti.is_focused());
    }

    #[test]
    fn tag_input_focus_lost_on_escape() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);
        assert!(ti.is_focused());

        ti.handle_event(&Event::KeyPress { key: 27, modifiers: 0 }); // Escape
        assert!(!ti.is_focused());
    }

    #[test]
    fn tag_input_disabled_blocks_events() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_enabled(false);

        ti.handle_event(&Event::MousePress { pos: Point::new(50, 18), button: 1, modifiers: 0 });
        assert!(!ti.is_focused());
        assert!(ti.tags().is_empty());
    }

    #[test]
    fn tag_input_avoid_duplicate_tags() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("rust");
        ti.add_tag("rust"); // duplicate — should be ignored
        assert_eq!(ti.tags().len(), 1);
    }

    #[test]
    fn tag_input_multiple_tags() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("alpha");
        ti.add_tag("beta");
        ti.add_tag("gamma");
        assert_eq!(ti.tags(), &["alpha", "beta", "gamma"]);
    }

    #[test]
    fn tag_input_svg_output() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("rust");
        ti.add_tag("gui");

        let svg = crate::widget::svg::render_to_svg(&mut ti);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("width=\"300\""));
        assert!(svg.contains("height=\"36\""));
    }

    #[test]
    fn tag_input_svg_empty() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        let svg = crate::widget::svg::render_to_svg(&mut ti);
        assert!(svg.starts_with("<svg"));
    }

    #[test]
    fn tag_input_close_click_removes_tag() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("removable");

        // The expected close-button position is derived from the **painted field**, which is
        // where the ink is. This used to be computed from `ti.geometry()` plus a second
        // vertical padding literal, so the test agreed with the old hit test by construction
        // — and both were wrong together: the circle was drawn on the chip row while the hit
        // test guessed at the control's top edge, so a click on the drawn X could miss it.
        // Pinning the painted geometry is what makes this test able to catch that.
        let field = ti.field_rect();
        let chip_x = field.x + TAG_PADDING;
        let chip_y = ti.chip_row_y();
        let chip_width =
            ti.compute_chip_width("removable").min(field.width as i32 - TAG_PADDING * 2);
        let close_center = ti.tag_close_center(chip_x, chip_width, chip_y);

        // Click on the close button
        ti.handle_event(&Event::MousePress { pos: close_center, button: 1, modifiers: 0 });
        assert!(ti.tags().is_empty());
    }

    /// The chip row and its close buttons are placed from the **painted field**.
    ///
    /// The close button's hit test was derived from the control's rectangle while its ink
    /// came from the chip row, so the two sat 36 px apart in a 120 px cell: the circle a user
    /// saw was not the one that answered. Both now come from `chip_row_y()`, and this pins
    /// the drawn circle against the same derivation the hit test uses.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn the_close_circle_is_hit_where_it_is_drawn() {
        let mut ti = TagInput::new(Rect::new(0, 0, 240, 120));
        ti.add_tag("removable");

        let field = ti.field_rect();
        let chip_x = field.x + TAG_PADDING;
        let chip_width =
            ti.compute_chip_width("removable").min(field.width as i32 - TAG_PADDING * 2);
        let close_center = ti.tag_close_center(chip_x, chip_width, ti.chip_row_y());

        // The centre of the drawn circle is inside the field, not above or below it.
        assert!(
            field.contains_point(close_center),
            "the close circle is painted inside the field: {close_center:?}, field={field:?}"
        );
        // And clicking exactly there removes the tag.
        ti.handle_event(&Event::MousePress { pos: close_center, button: 1, modifiers: 0 });
        assert!(ti.tags().is_empty(), "the drawn close circle answers a click");
    }

    /// The field is a full-width band one text-field height tall, centred in the control.
    ///
    /// The control painted its whole rectangle, so a 240x120 census cell drew a 240x120 box
    /// — a panel rather than a field — and its chips sat on a row unrelated to the fields it
    /// shares a form with.
    #[test]
    fn the_field_is_a_text_field_height_in_any_rectangle() {
        for height in [48u32, 120, 300] {
            let ti = TagInput::new(Rect::new(0, 0, 240, height));
            let field = ti.field_rect();
            assert_eq!(
                field.height,
                dimensions::TEXT_FIELD_MIN_HEIGHT,
                "at control height {height}"
            );
            assert_eq!(field.width, 240, "the field spans the control's width");
            assert_eq!(field.y, (height - field.height) as i32 / 2, "at control height {height}");
        }

        let short = TagInput::new(Rect::new(0, 0, 240, 20));
        assert_eq!(short.field_rect().height, 20, "a short control clamps the field");
    }

    #[test]
    fn tag_input_keyboard_input_emits_signal_on_enter() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);

        let captured = Arc::new(Mutex::new(None::<Vec<String>>));
        ti.tags_changed.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<Vec<String>>| {
                *captured.lock().unwrap() = Some(val.to_vec());
            }
        });

        ti.handle_event(&Event::text_input("c")); // 'c'
        ti.handle_event(&Event::text_input("o")); // 'o'
        ti.handle_event(&Event::text_input("d")); // 'd'
        ti.handle_event(&Event::text_input("e")); // 'e'
        ti.handle_event(&Event::KeyPress { key: 13, modifiers: 0 }); // Enter

        assert_eq!(*captured.lock().unwrap(), Some(vec!["code".to_string()]));
    }

    #[test]
    fn tag_input_focus_lost_commits_input() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);

        ti.handle_event(&Event::text_input("p")); // 'p'
        ti.handle_event(&Event::text_input("e")); // 'e'
        ti.handle_event(&Event::text_input("n")); // 'n'

        // Focus lost — should commit pending input
        ti.handle_event(&Event::FocusLost);
        assert_eq!(ti.tags(), &["pen"]);
        assert!(!ti.is_focused());
    }

    /// The input buffer has a caret, so text can be inserted in the middle.
    #[test]
    fn the_input_caret_edits_inside_the_buffer() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        for ch in ["r", "s"] {
            ti.handle_event(&Event::text_input(ch));
        }
        assert_eq!(ti.input_cursor_position(), 2);
        ti.handle_event(&Event::KeyPress { key: 37, modifiers: 0 });
        ti.handle_event(&Event::text_input("u")); // 'u'
        ti.handle_event(&Event::KeyPress { key: 13, modifiers: 0 });
        assert_eq!(ti.tags(), &["rus"]);
    }

    /// Pasting a separated list creates one tag per field, bounded by `max_tags`.
    #[test]
    fn paste_creates_multiple_tags_and_respects_the_limit() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_max_tags(Some(3));
        assert_eq!(ti.max_tags(), Some(3));
        ti.paste_text("red, green; blue\nyellow");
        assert_eq!(ti.tags(), &["red", "green", "blue"]);
        ti.add_tag("black");
        assert_eq!(ti.tags().len(), 3, "the limit refuses a fourth tag");
    }

    /// Suggestions complete the buffer, and a suggestion is selected in full.
    #[test]
    fn tab_accepts_the_first_matching_suggestion() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_suggestions(vec!["rust".to_string(), "ruby".to_string()]);
        ti.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        ti.handle_event(&Event::text_input("r"));
        ti.handle_event(&Event::KeyPress { key: 9, modifiers: 0 });
        assert_eq!(ti.suggestions().len(), 2);
        assert_eq!(ti.input_selection(), Some((0, 4)));
        ti.handle_event(&Event::KeyPress { key: 13, modifiers: 0 });
        assert_eq!(ti.tags(), &["rust"]);
    }

    /// Dragging a chip reorders the list, and double-clicking edits it.
    #[test]
    fn tags_can_be_reordered_and_edited() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("one");
        ti.add_tag("two");
        ti.add_tag("three");
        assert!(ti.move_tag(0, 2));
        assert_eq!(ti.tags(), &["two", "three", "one"]);

        assert!(ti.begin_edit_tag(1));
        assert_eq!(ti.tags(), &["two", "one"]);
        assert_eq!(ti.input_buffer, "three");
        ti.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        ti.handle_event(&Event::KeyPress { key: 13, modifiers: 0 });
        assert_eq!(ti.tags(), &["two", "one", "three"]);
    }

    /// Primary+V turns a comma-separated clipboard into tags, and Primary+C copies the buffer.
    #[test]
    fn clipboard_chords_paste_a_list_and_copy_the_buffer() {
        let _clipboard = crate::clipboard::clipboard_test_guard();
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);

        crate::set_clipboard_text("alpha, beta; gamma");
        // Primary is the host's accelerator chord, not a hard-coded Control bit.
        ti.handle_event(&Event::KeyPress { key: 86, modifiers: primary_modifier_event_bits() });
        assert_eq!(ti.tags(), &["alpha", "beta", "gamma"]);

        ti.handle_event(&Event::text_input("x"));
        assert_eq!(ti.input_buffer, "x");
        ti.handle_event(&Event::KeyPress { key: 67, modifiers: primary_modifier_event_bits() });
        assert_eq!(crate::get_clipboard_text(), "x");
    }

    #[derive(Debug)]
    struct NoZebra;

    impl Validator for NoZebra {
        fn state(&self, text: &str) -> ValidationState {
            if text.contains("zebra") {
                ValidationState::Invalid
            } else {
                ValidationState::Acceptable
            }
        }

        fn message(&self) -> &'static str {
            "zebras are not tags"
        }
    }

    #[test]
    fn a_tag_validator_refuses_the_commit_without_losing_the_input() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_tag_validator(Some(Box::new(NoZebra)));
        ti.input_buffer = "zebra".to_string();
        ti.commit_input();
        assert!(ti.tags().is_empty());
        assert_eq!(ti.input_buffer, "zebra", "a refused tag stays editable");
        assert_eq!(ti.tag_validation_state("zebra"), ValidationState::Invalid);
    }

    #[test]
    fn exceeding_the_limit_reports_overflow_instead_of_dropping_the_input() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_max_tags(Some(1));
        ti.add_tag("one");
        let overflow = Arc::new(Mutex::new(None));
        ti.tag_overflow.connect({
            let overflow = Arc::clone(&overflow);
            move |text: Arc<String>| {
                *overflow.lock().expect("overflow") = Some((*text).clone());
            }
        });
        ti.input_buffer = "two".to_string();
        ti.commit_input();
        assert_eq!(ti.tags(), &["one"]);
        assert_eq!(ti.input_buffer, "two", "the refused input is not thrown away");
        assert_eq!(overflow.lock().expect("overflow").as_deref(), Some("two"));
    }

    #[test]
    fn the_row_count_and_the_chip_layout_use_one_measurement() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("日本語");
        ti.set_multiline(true);
        let layout = ti.chip_layout();
        assert_eq!(layout.chips.len(), 1);
        assert_eq!(layout.chips[0].width, ti.compute_chip_width("日本語"));
    }

    #[test]
    fn a_suggestion_row_is_a_mouse_target() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);
        ti.set_suggestions(vec!["alpha".to_string(), "alpine".to_string()]);
        ti.input_buffer = "al".to_string();
        ti.refresh_suggestions();
        let (layer, _, _) = ti.suggestion_layer().expect("the layer is open");
        ti.handle_event(&Event::MousePress {
            pos: Point::new(layer.x + 4, layer.y + 4),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(ti.tags(), &["alpha"]);
    }

    /// Typing shares the tag list between snapshots instead of cloning it per key (I-104).
    #[test]
    fn typing_shares_the_tag_list_instead_of_cloning_it() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);
        ti.add_tag("alpha");
        ti.add_tag("beta");
        let before = ti.snapshot_state();

        ti.handle_event(&Event::text_input("x"));

        let after = ti.snapshot_state();
        assert!(Rc::ptr_eq(&before.tags, &after.tags), "typing must share the tag list");
        assert_eq!(before.tags, after.tags);
        assert_eq!(after.tags.as_ref(), &["alpha".to_string(), "beta".to_string()]);

        ti.add_tag("gamma");
        let changed = ti.snapshot_state();
        assert!(!Rc::ptr_eq(&after.tags, &changed.tags), "a tag write publishes a new list");
        assert_eq!(
            changed.tags.as_ref(),
            &["alpha".to_string(), "beta".to_string(), "gamma".to_string()]
        );
    }

    /// Removing a tag with Backspace also advances the shared snapshot revision.
    #[test]
    fn backspace_tag_removal_publishes_a_new_shared_list() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.set_focused(true);
        ti.add_tag("alpha");
        let before = ti.snapshot_state();
        ti.handle_event(&Event::KeyPress { key: 8, modifiers: 0 });
        let after = ti.snapshot_state();
        assert!(ti.tags().is_empty());
        assert!(!Rc::ptr_eq(&before.tags, &after.tags));
        assert!(ti.undo());
        assert_eq!(ti.tags(), &["alpha"]);
    }

    /// IN2-08: the overflow badge and the input advance table are cached, so a frame derives
    /// neither a `"+N"` label nor a measurement backend per call.
    #[test]
    fn the_overflow_badge_and_the_advance_table_are_cached() {
        let mut ti = TagInput::new(Rect::new(0, 0, 160, 48));
        for tag in ["aaaaaa", "bbbbbb", "cccccc", "dddddd"] {
            ti.add_tag(tag);
        }
        let layout = ti.chip_layout();
        assert!(layout.hidden > 0, "the field is narrow enough to hide chips");
        assert_eq!(layout.overflow_label, format!("+{}", layout.hidden));
        assert!(layout.overflow_width > 0, "the badge's width was measured with the layout");

        let first = ti.overflow_rect().expect("an overflow badge");
        let second = ti.overflow_rect().expect("the same badge");
        assert_eq!(first, second, "the badge geometry is read from the layout");
        assert!(Rc::ptr_eq(&layout, &ti.chip_layout()), "the layout is the cached one");

        // The advance table is handed out by handle, so a hit path borrows it instead of cloning.
        ti.set_focused(true);
        ti.handle_event(&Event::TextInput { text: "abc".to_string() });
        let font = effective_font(ti.style()).clone();
        let cuts_a = ti.input_advance_cuts(&font);
        let cuts_b = ti.input_advance_cuts(&font);
        assert!(Rc::ptr_eq(&cuts_a, &cuts_b), "the cached table is borrowed, not copied");
        assert_eq!(
            ti.input_prefix_advance(&font, 3),
            cuts_a.last().map(|(_, advance)| *advance).unwrap_or(0)
        );
    }

    /// Every clickable chip affordance answers the pointer (W6-20).
    ///
    /// # What this pins
    ///
    /// The control tracked no per-target hover at all: the close disc, the chip body and the
    /// overflow badge were all pressable and all painted identically whether the pointer was on
    /// them or a metre away. The target is derived by the same order the press path uses, so the
    /// highlight and the click can never name different affordances, and enter/leave repaint.
    #[test]
    fn the_pointer_highlights_the_chip_affordances_and_leaving_clears_them() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        ti.add_tag("alpha");
        let chip = *ti.chip_layout().chips.first().expect("the tag has a chip");

        let redraws = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&redraws);
        ti.base.redraw_requested.connect(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });

        // Entering over the remove affordance resolves the innermost target first.
        let close = ti.tag_close_center(chip.x, chip.width, chip.y);
        ti.handle_event(&Event::MouseEnter { pos: close });
        assert_eq!(ti.hover_target, TagHoverTarget::Close(chip.index));
        assert!(redraws.load(Ordering::SeqCst) > 0, "entering must repaint the highlight");

        // Off the disc, the chip body is the target.
        ti.handle_event(&Event::MouseMove { pos: Point::new(chip.x + 2, chip.y + TAG_HEIGHT / 2) });
        assert_eq!(ti.hover_target, TagHoverTarget::Chip(chip.index));

        let before_leave = redraws.load(Ordering::SeqCst);
        ti.handle_event(&Event::MouseLeave { pos: Point::new(0, 0) });
        assert_eq!(ti.hover_target, TagHoverTarget::None, "leaving must drop the highlight");
        assert!(
            redraws.load(Ordering::SeqCst) > before_leave,
            "leaving must repaint, or the highlight would outlive the pointer"
        );
    }

    /// The `+N` badge is a press target, so it answers the pointer too (W6-20).
    #[test]
    fn the_pointer_highlights_the_overflow_badge() {
        let mut ti = TagInput::new(Rect::new(0, 0, 160, 48));
        for tag in ["aaaaaa", "bbbbbb", "cccccc", "dddddd"] {
            ti.add_tag(tag);
        }
        let (badge, hidden) = ti.overflow_rect().expect("a narrow field hides chips");
        assert!(hidden > 0);
        ti.handle_event(&Event::MouseMove { pos: Point::new(badge.x + 2, badge.y + 2) });
        assert_eq!(ti.hover_target, TagHoverTarget::Overflow);
    }

    /// W6-19b: the availability signals are edge-triggered, not per change.
    #[test]
    fn undo_available_fires_only_when_availability_changes() {
        let mut ti = TagInput::new(Rect::new(0, 0, 300, 36));
        let undo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&undo);
        ti.undo_available.connect(move |value: Arc<bool>| sink.lock().unwrap().push(*value));
        let redo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&redo);
        ti.redo_available.connect(move |value: Arc<bool>| sink.lock().unwrap().push(*value));

        assert!(!ti.undo());
        assert_eq!(*undo.lock().unwrap(), Vec::<bool>::new(), "nothing to report before an edit");

        ti.add_tag("a");
        assert!(ti.undo());
        assert!(!ti.undo(), "the history is exhausted after one undo");
        assert_eq!(*undo.lock().unwrap(), vec![true, false], "only changes are announced");
        assert_eq!(*redo.lock().unwrap(), vec![true], "redo becomes available once");
    }
}
