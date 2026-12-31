// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! AutoCompleteEdit widget — a text input with an auto-completion dropdown.
//!
//! The AutoCompleteEdit widget provides a text entry field that filters and
//! displays a dropdown list of suggestions as the user types. The user can
//! select a suggestion with the keyboard (Enter) or by clicking.

use crate::core::{Color, Font, HorizontalAlignment, Point, Rect};
use crate::event::key_codes;
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::shortcut::Key;
use crate::signal::Signal1;
use crate::undo::{UndoStack, ValueCommand};
use crate::widget::capability::coercion::{
    expect_bool, expect_horizontal_alignment, expect_string, expect_usize,
    horizontal_alignment_to_str,
};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::input_widgets::shortcut_editor::primary_shortcut_pressed;
use crate::widget::metrics::effective_font;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
use std::cell::RefCell;
use std::rc::Rc;

/// A text input field with auto-completion dropdown support.
///
/// As the user types, the widget filters its suggestions list and shows
/// matching entries in a dropdown below the text field. The user can select
/// a highlighted suggestion via Enter key or by clicking.
/// How the typed text is matched against a suggestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompletionMatchMode {
    /// The suggestion contains the typed text anywhere. The historical behaviour.
    #[default]
    Contains,
    /// The suggestion starts with the typed text.
    StartsWith,
    /// The suggestion ends with the typed text.
    EndsWith,
    /// The suggestion contains the typed text only as a whole word.
    FixedString,
    /// The typed text is a pattern, using the same grammar as
    /// [`PatternValidator`](crate::widget::input_widgets::input_validator::PatternValidator).
    ///
    /// # Supported syntax
    ///
    /// The engine is the crate's own subset (there is no regex dependency): literals and `\`
    /// escapes, `.`, classes `[abc]` / ranges `[a-z]` / negation `[^abc]`, groups `(...)`,
    /// alternation `a|b`, the quantifiers `*`, `+`, `?`, and the top-level anchors `^` and `$`.
    /// Back-references and look-around are not supported. Grouping and alternation are what
    /// make the commonest candidate filter — `"png|jpg|webp"` — expressible at all (I-05).
    RegExp,
}

/// What selecting a suggestion does to the drop-down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompletionClosePolicy {
    /// The list closes as soon as a suggestion is accepted.
    #[default]
    Always,
    /// The list stays open; the host decides when to dismiss it.
    Never,
    /// The list stays open after an inline completion (Tab, [`AutoCompleteEdit::accept_highlighted`])
    /// and closes on an explicit commit (Enter, or a press on a row).
    OnCommit,
}

/// The published token naming a [`CompletionMatchMode`].
fn match_mode_token(mode: CompletionMatchMode) -> &'static str {
    match mode {
        CompletionMatchMode::Contains => "contains",
        CompletionMatchMode::StartsWith => "starts_with",
        CompletionMatchMode::EndsWith => "ends_with",
        CompletionMatchMode::FixedString => "fixed_string",
        CompletionMatchMode::RegExp => "regexp",
    }
}

/// The match mode a published token names, or `None` for an unknown token.
fn match_mode_from_token(token: &str) -> Option<CompletionMatchMode> {
    match token {
        "contains" => Some(CompletionMatchMode::Contains),
        "starts_with" => Some(CompletionMatchMode::StartsWith),
        "ends_with" => Some(CompletionMatchMode::EndsWith),
        "fixed_string" => Some(CompletionMatchMode::FixedString),
        "regexp" => Some(CompletionMatchMode::RegExp),
        _ => None,
    }
}

/// The published token naming a [`CompletionClosePolicy`].
fn close_policy_token(policy: CompletionClosePolicy) -> &'static str {
    match policy {
        CompletionClosePolicy::Always => "always",
        CompletionClosePolicy::Never => "never",
        CompletionClosePolicy::OnCommit => "on_commit",
    }
}

/// The close policy a published token names, or `None` for an unknown token.
fn close_policy_from_token(token: &str) -> Option<CompletionClosePolicy> {
    match token {
        "always" => Some(CompletionClosePolicy::Always),
        "never" => Some(CompletionClosePolicy::Never),
        "on_commit" => Some(CompletionClosePolicy::OnCommit),
        _ => None,
    }
}

/// What accepting a candidate appends in a multi-value field (I-019).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompletionSeparator {
    /// The separator inserted after the accepted value.
    pub separator: char,
    /// Whether a space follows the separator.
    pub trailing_space: bool,
}

impl CompletionSeparator {
    /// A comma-separated list entry, the common tag/token form.
    pub fn comma() -> Self {
        Self { separator: ',', trailing_space: true }
    }
}

/// A text field that filters a suggestion list as the user types.
pub struct AutoCompleteEdit {
    base: BaseWidget,
    text: String,
    suggestions: Vec<String>,
    filtered_suggestions: Vec<String>,
    show_dropdown: bool,
    selected_suggestion: Option<usize>,
    max_visible: usize,
    /// The insertion point, in bytes from the start of the value.
    cursor: usize,
    /// The other end of a selection, in bytes. `None` means no selection.
    selection_anchor: Option<usize>,
    /// How the typed text is matched against the suggestion list.
    match_mode: CompletionMatchMode,
    /// Whether matching distinguishes case.
    case_sensitive: bool,
    /// When true, the completion is shown inline after the caret instead of only in the list.
    inline_completion: bool,
    /// What accepting a suggestion does to the list.
    close_policy: CompletionClosePolicy,
    /// The separator appended after an accepted candidate, or `None` for the bare value (I-019).
    completion_separator: Option<CompletionSeparator>,
    /// The suffix an inline completion would add, derived from the selection and the text.
    inline_suffix: String,
    /// How the field's text is aligned within its own box.
    ///
    /// Horizontal only: the text is centred vertically in the field, so a `top`/`bottom` value
    /// would be one this control could never honour —
    /// [`crate::widget::capability::coercion::expect_horizontal_alignment`] refuses those rather
    /// than accepting a write that does nothing. Defaults to left.
    alignment: crate::core::Alignment,
    /// Emitted when the text content changes.
    pub text_changed: Signal1<String>,
    /// Emitted when a suggestion is selected from the dropdown.
    pub suggestion_selected: Signal1<String>,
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
    /// The hint painted while the field is empty, or `""` for no hint (I-04).
    ///
    /// Defaults to empty: the field used to hardcode "Type to search...", which a host could
    /// neither replace nor switch off.
    placeholder: String,
    /// Whether the field owns keyboard focus, which drives the caret blink (X-003).
    focused: bool,
    /// The uncommitted IME composition drawn inline at the caret (WC6-03).
    ///
    /// Held apart from `text` for the same reason every other field holds it apart: a composition
    /// is a preview, so `text_changed`, the suggestion filter and the undo stack must not see
    /// characters the user has not confirmed.
    preedit: String,
    /// The caret's blink state, advanced by [`AutoCompleteEdit::tick`].
    cursor_blink: crate::style::CursorBlink,
    /// The host's available area, which makes the drop-down flip measurable (I-009).
    ///
    /// `None` keeps the historical "always below the field" placement. With a viewport, the list
    /// flips above when there is no room below and is clamped into the supplied rectangle.
    viewport: Option<Rect>,
    /// Bumped whenever the value's bytes change, so the memoised measurement below is keyed on
    /// something that cannot go stale (I-P03).
    text_revision: u64,
    /// `(revision, font, cumulative advances)` for the current value.
    ///
    /// The pointer hit test used to construct a zero-sized paint backend and shape the whole
    /// value on every press (I-P03), then locate the caret by a uniform-advance ratio (I-004).
    /// The table holds a measured advance at every character boundary, so a press is a binary
    /// search over real numbers rather than a proportional guess.
    measure_cache: RefCell<(u64, Option<Font>, Vec<(usize, i32)>)>,
}

impl AutoCompleteEdit {
    /// Creates a new AutoCompleteEdit widget with the given geometry.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::AutoCompleteEdit, geometry, "AutoCompleteEdit"),
            text: String::new(),
            suggestions: Vec::new(),
            filtered_suggestions: Vec::new(),
            show_dropdown: false,
            selected_suggestion: None,
            max_visible: 5,
            cursor: 0,
            selection_anchor: None,
            match_mode: CompletionMatchMode::Contains,
            case_sensitive: false,
            inline_completion: false,
            close_policy: CompletionClosePolicy::Always,
            completion_separator: None,
            inline_suffix: String::new(),
            alignment: crate::core::Alignment::Left,
            text_changed: Signal1::new(),
            suggestion_selected: Signal1::new(),
            undo_available: Signal1::new(),
            redo_available: Signal1::new(),
            undo_stack: UndoStack::new(),
            history_target: Rc::new(RefCell::new(String::new())),
            restoring_history: false,
            undo_available_announced: false,
            redo_available_announced: false,
            placeholder: String::new(),
            focused: false,
            preedit: String::new(),
            cursor_blink: crate::style::CursorBlink::new(),
            viewport: None,
            text_revision: 0,
            measure_cache: RefCell::new((0, None, Vec::new())),
        }
    }

    /// Returns the current text content.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// How the field's text is aligned within its own box.
    pub fn alignment(&self) -> crate::core::Alignment {
        self.alignment
    }

    /// Sets how the field's text is aligned within its own box.
    ///
    /// Horizontal only. A `top`/`bottom` alignment is **ignored**, because the text is centred
    /// vertically in the field by the field's own layout — the property route refuses it through
    /// [`crate::widget::capability::coercion::expect_horizontal_alignment`], and this setter
    /// matching that keeps the two entry points from disagreeing.
    pub fn set_alignment(&mut self, alignment: crate::core::Alignment) {
        if alignment.to_horizontal().is_none() || self.alignment == alignment {
            return;
        }
        self.alignment = alignment;
        self.base.request_redraw();
    }

    /// Sets the text content, updates the filtered suggestions list,
    /// and emits the `text_changed` signal when the value actually moved.
    ///
    /// The new value is moved in rather than cloned three times, and the signal is a single
    /// clone emitted only on a real change (I-P02).
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        let before = core::mem::replace(&mut self.text, text);
        self.publish_text_change(before);
        self.cursor = self.text.len();
        self.selection_anchor = None;
    }

    /// Publishes a mutation the caller already applied to `self.text`.
    ///
    /// `before` is the pre-edit value, moved in so the undo record does not need another copy
    /// of the string (I-P02). Re-filtering and redrawing happen here because every edit path
    /// owes them.
    fn publish_text_change(&mut self, before: String) {
        let changed = before != self.text;
        self.text_revision = self.text_revision.wrapping_add(1);
        if !self.restoring_history {
            *self.history_target.borrow_mut() = self.text.clone();
            self.undo_stack.push(Box::new(ValueCommand::new(
                self.history_target.clone(),
                before,
                self.text.clone(),
                "Edit text",
                "auto_complete_text",
            )));
        }
        self.filter_suggestions();
        if changed {
            self.text_changed.emit_lazy(|| self.text.clone());
        }
        self.refresh_edit_capabilities();
        self.base.request_redraw();
    }

    /// The hint painted while the field is empty, or `""` for none (I-04).
    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    /// Sets the hint painted while the field is empty.
    ///
    /// An empty string paints nothing, which is what makes the hint optional rather than a
    /// hardcoded sentence (I-04).
    pub fn set_placeholder(&mut self, placeholder: &str) {
        if self.placeholder == placeholder {
            return;
        }
        self.placeholder.clear();
        self.placeholder.push_str(placeholder);
        self.base.request_redraw();
    }

    /// The caret's byte offset in the value.
    pub fn cursor_position(&self) -> usize {
        self.cursor
    }

    /// Moves the caret, clearing the selection.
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

    /// How the typed text is matched against suggestions.
    pub fn match_mode(&self) -> CompletionMatchMode {
        self.match_mode
    }

    /// Sets the match mode and re-filters the list.
    pub fn set_match_mode(&mut self, mode: CompletionMatchMode) {
        if self.match_mode == mode {
            return;
        }
        self.match_mode = mode;
        self.filter_suggestions();
        self.base.request_redraw();
    }

    /// Whether matching distinguishes case.
    pub fn is_case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    /// Sets case sensitivity and re-filters the list.
    pub fn set_case_sensitive(&mut self, case_sensitive: bool) {
        if self.case_sensitive == case_sensitive {
            return;
        }
        self.case_sensitive = case_sensitive;
        self.filter_suggestions();
        self.base.request_redraw();
    }

    /// Whether completions are offered inline at the caret.
    pub fn is_inline_completion(&self) -> bool {
        self.inline_completion
    }

    /// Sets whether completions are offered inline at the caret.
    pub fn set_inline_completion(&mut self, inline: bool) {
        if self.inline_completion == inline {
            return;
        }
        self.inline_completion = inline;
        self.filter_suggestions();
        self.base.request_redraw();
    }

    /// What accepting a suggestion does to the list.
    pub fn close_policy(&self) -> CompletionClosePolicy {
        self.close_policy
    }

    /// Sets what accepting a suggestion does to the list.
    pub fn set_close_policy(&mut self, policy: CompletionClosePolicy) {
        if self.close_policy == policy {
            return;
        }
        self.close_policy = policy;
    }

    /// The suffix an inline completion would add, empty when none is offered.
    pub fn inline_suffix(&self) -> &str {
        &self.inline_suffix
    }

    /// Appends committed text to the field and re-runs completion (D09-INPUT-01).
    ///
    /// The single append entry point shared by the `KeyPress` printable arm and the
    /// `TextInput`/`ImeCommit` branch: control characters are filtered, and the result drives
    /// `set_text` so the filtered suggestions, the undo push and the `text_changed` signal all
    /// behave exactly as they do for a typed character.
    fn append_committed_text(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
            return;
        }
        let (start, end) = self.selection_anchor.map_or((self.cursor, self.cursor), |anchor| {
            if anchor <= self.cursor {
                (anchor, self.cursor)
            } else {
                (self.cursor, anchor)
            }
        });
        // Edited in place: the value is not cloned into a scratch buffer for every key (I-P02).
        let before = self.text.clone();
        self.text.replace_range(start..end, &filtered);
        self.cursor = start + filtered.len();
        self.selection_anchor = None;
        self.publish_text_change(before);
    }

    /// Adds a single suggestion to the suggestion list.
    pub fn add_suggestion(&mut self, suggestion: String) {
        self.suggestions.push(suggestion);
        // Re-filtered like every other list mutation: a suggestion added while the field already
        // holds text was otherwise absent from the dropdown (and from the inline hint) until some
        // other edit happened to re-run the filter.
        self.filter_suggestions();
        self.base.request_redraw();
    }

    /// Removes a suggestion by value. Returns true if the suggestion was found and removed.
    pub fn remove_suggestion(&mut self, suggestion: &str) -> bool {
        let idx = self.suggestions.iter().position(|s| s == suggestion);
        if let Some(pos) = idx {
            self.suggestions.remove(pos);
            self.filter_suggestions();
            self.base.request_redraw();
            true
        } else {
            false
        }
    }

    /// Replaces the entire suggestion list with the given vector.
    pub fn set_suggestions(&mut self, suggestions: Vec<String>) {
        self.suggestions = suggestions;
        self.filter_suggestions();
        self.base.request_redraw();
    }

    /// Returns a reference to the full suggestion list.
    pub fn suggestions(&self) -> &[String] {
        &self.suggestions
    }

    /// Removes all suggestions and hides the dropdown.
    pub fn clear_suggestions(&mut self) {
        self.suggestions.clear();
        // Routed through the filter so the inline ghost suffix goes with the list; clearing only
        // the dropdown left `draw` painting a completion for a suggestion that no longer exists.
        self.filter_suggestions();
        self.base.request_redraw();
    }

    /// Steps back one text edit and returns `true`, or `false` when there is
    /// nothing to undo.
    ///
    /// Replaying history emits `text_changed` but deliberately does not push a
    /// new undo entry. The undo stack is **not** cleared, so a redo of the
    /// undone change remains available.
    pub fn undo(&mut self) -> bool {
        if self.undo_stack.undo().is_err() {
            return false;
        }
        self.restore_history_text();
        true
    }

    /// Steps forward one undone edit and returns `true`, or `false` when there is
    /// nothing to redo. Signal behaviour matches
    /// [`AutoCompleteEdit::undo`].
    pub fn redo(&mut self) -> bool {
        if self.undo_stack.redo().is_err() {
            return false;
        }
        self.restore_history_text();
        true
    }

    /// Returns `true` if [`AutoCompleteEdit::undo`] would change the text.
    pub fn can_undo(&self) -> bool {
        self.undo_stack.can_undo()
    }
    /// Returns `true` if [`AutoCompleteEdit::redo`] would change the text.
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
        self.restoring_history = false;
        self.text_revision = self.text_revision.wrapping_add(1);
        // The restored value may be shorter than the one it replaced, and every other edit path
        // clamps; a caret left past the end made the next `append_committed_text` splice panic in
        // `String::replace_range`.
        self.cursor = self.text.len();
        self.selection_anchor = None;
        self.filter_suggestions();
        self.text_changed.emit_lazy(|| self.text.clone());
        self.refresh_edit_capabilities();
        self.base.request_redraw();
    }

    /// Returns whether the dropdown is currently visible.
    pub fn is_showing_dropdown(&self) -> bool {
        self.show_dropdown
    }

    /// Returns the number of suggestions currently offered for the typed text.
    ///
    /// Counts the filtered list the dropdown draws, not the full suggestion set,
    /// so the number matches what the user can actually pick right now.
    pub fn suggestion_count(&self) -> usize {
        self.filtered_suggestions.len()
    }

    /// Shows the dropdown (if there are filtered suggestions).
    pub fn show_dropdown(&mut self) {
        if !self.filtered_suggestions.is_empty() {
            self.show_dropdown = true;
            self.selected_suggestion = Some(0);
            self.base.request_redraw();
        }
    }

    /// Hides the dropdown.
    pub fn hide_dropdown(&mut self) {
        self.show_dropdown = false;
        self.selected_suggestion = None;
        self.base.request_redraw();
    }

    /// Toggles the dropdown visibility.
    pub fn toggle_dropdown(&mut self) {
        if self.show_dropdown {
            self.hide_dropdown();
        } else {
            self.show_dropdown();
        }
    }

    /// Filters the suggestion list based on the current text.
    ///
    /// # Cost
    ///
    /// The query is folded **once** per keystroke and every candidate is compared byte-wise
    /// (`text_match`), so a pass allocates no per-candidate string (I-P05). The pattern mode
    /// compiles its pattern once and reuses it for the whole pass, instead of re-parsing it per
    /// candidate.
    fn filter_suggestions(&mut self) {
        self.inline_suffix.clear();
        if self.text.is_empty() {
            self.filtered_suggestions.clear();
            self.show_dropdown = false;
            self.selected_suggestion = None;
            return;
        }
        // Completion works on the word at the caret: a sentence's earlier words are context,
        // not part of what is being completed.
        let prefix = completion_prefix(&self.text);
        let needle = if self.case_sensitive {
            crate::compat::String::from(prefix)
        } else {
            crate::widget::input_widgets::text_match::fold(prefix)
        };
        // One compile for the whole pass; a malformed pattern matches nothing, exactly as the
        // per-candidate call it replaces did.
        let compiled = match self.match_mode {
            CompletionMatchMode::RegExp => {
                crate::widget::input_widgets::input_validator::CompiledPattern::compile(&needle)
            }
            _ => None,
        };
        // Reuse the result buffer in place: a matching run keeps its previous `String`s (and their
        // capacity) and only rewrites the ones that changed, so a keystroke that narrows the list
        // allocates nothing at all (I-010). The unused tail is truncated rather than cleared.
        let case_sensitive = self.case_sensitive;
        let match_mode = self.match_mode;
        let Self { suggestions, filtered_suggestions, .. } = self;
        let mut kept = 0usize;
        // The pattern engine matches on characters. One buffer for the whole pass means a
        // candidate is copied into it rather than a fresh `Vec` being collected per suggestion.
        let mut pattern_chars: crate::compat::Vec<char> = crate::compat::Vec::new();
        for suggestion in suggestions.iter() {
            let candidate: &str = suggestion;
            let matched = if case_sensitive {
                match match_mode {
                    CompletionMatchMode::Contains => candidate.contains(prefix),
                    CompletionMatchMode::StartsWith => candidate.starts_with(prefix),
                    CompletionMatchMode::EndsWith => candidate.ends_with(prefix),
                    CompletionMatchMode::FixedString => {
                        candidate.split(|ch: char| !ch.is_alphanumeric()).any(|word| word == prefix)
                    }
                    // The suggestion is the subject and the typed prefix is the pattern.
                    CompletionMatchMode::RegExp => {
                        pattern_chars.clear();
                        pattern_chars.extend(candidate.chars());
                        compiled.as_ref().is_some_and(|pattern| pattern.is_match(&pattern_chars))
                    }
                }
            } else {
                use crate::widget::input_widgets::text_match as fold;
                match match_mode {
                    CompletionMatchMode::Contains => fold::contains(candidate, &needle),
                    CompletionMatchMode::StartsWith => fold::starts_with(candidate, &needle),
                    CompletionMatchMode::EndsWith => fold::ends_with(candidate, &needle),
                    CompletionMatchMode::FixedString => fold::contains_word(candidate, &needle),
                    CompletionMatchMode::RegExp => {
                        pattern_chars.clear();
                        pattern_chars.extend(candidate.chars());
                        compiled.as_ref().is_some_and(|pattern| pattern.is_match(&pattern_chars))
                    }
                }
            };
            if matched {
                if let Some(slot) = filtered_suggestions.get_mut(kept) {
                    if slot.as_str() != candidate {
                        slot.clear();
                        slot.push_str(candidate);
                    }
                } else {
                    filtered_suggestions.push(suggestion.clone());
                }
                kept += 1;
            }
        }
        filtered_suggestions.truncate(kept);
        if let (true, Some(first)) = (self.inline_completion, self.filtered_suggestions.first()) {
            // The inline hint is only the part the user has not typed, and only when the
            // suggestion actually extends the prefix at the caret.
            if let Some(rest) = first.strip_prefix(prefix) {
                self.inline_suffix.push_str(rest);
            }
        }
        if self.filtered_suggestions.is_empty() {
            self.show_dropdown = false;
            self.selected_suggestion = None;
        } else {
            self.show_dropdown = true;
            self.selected_suggestion = Some(0);
        }
    }

    /// Accepts the highlighted suggestion.
    pub fn accept_highlighted(&mut self) -> bool {
        if self.selected_suggestion.is_none() {
            return false;
        }
        // An inline acceptance, not an explicit commit: `CompletionClosePolicy::OnCommit` keeps the
        // list open for this one and closes on Enter or a row press.
        self.select_highlighted(false);
        true
    }

    /// The selected byte range, or `None` when nothing is selected.
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?;
        let (start, end) =
            if anchor <= self.cursor { (anchor, self.cursor) } else { (self.cursor, anchor) };
        (start != end).then_some((start, end))
    }

    /// A primary press at `pos`: a press on the field focuses it and places the caret, and a press
    /// on an open suggestion row takes that suggestion.
    ///
    /// Shared by the mouse and touch press arms, so a finger enters exactly the state machine a
    /// pointer does instead of a second copy of it.
    fn press_with_pointer(&mut self, pos: Point) {
        let rect = self.geometry();
        // A press on the field focuses it and places the caret; the caret blink follows
        // the same flag the paint reads (X-003).
        if rect.contains_point(pos) {
            self.set_focused(true);
            self.cursor = self.byte_index_at_x(pos.x);
            self.selection_anchor = None;
            self.show_dropdown();
        }
        // Check if click is on a dropdown item. The box comes from the shared placement
        // rule, so the row the pointer hits is the row the paint drew (I-009).
        if self.show_dropdown {
            let drop_rect = self.dropdown_rect();
            let item_height = self.dropdown_row_height() as i32;

            if drop_rect.contains_point(pos) {
                let rel_y = pos.y - drop_rect.y;
                let idx = (rel_y / item_height).max(0) as usize;
                if idx < self.filtered_suggestions.len() {
                    self.selected_suggestion = Some(idx);
                    // A press on a row is an explicit commit.
                    self.select_highlighted(true);
                }
            }
        }
    }

    /// Paints the keyboard-focus ring around the field box.
    ///
    /// Only a keyboard focus draws it: a pointer (or touch) press focuses the field without
    /// claiming visual focus, so no ring appears under the cursor. `fill` is the field's painted
    /// face, whose contrast colour stands in when the theme declares no `outline` token.
    fn draw_focus_ring(&self, context: &mut RenderContext, field: Rect, fill: Color) {
        if !self.base.draws_focus_ring() {
            return;
        }
        let ring = crate::widget::metrics::FocusRing::for_control(field, 4);
        if ring.is_drawable() {
            context.draw_rounded_rect_stroke(
                ring.rect,
                ring.radius,
                crate::widget::metrics::focus_ring_color(fill.contrast_color()),
                crate::widget::metrics::FOCUS_RING_WIDTH,
            );
        }
    }

    /// The left edge of the value run, honouring the field's alignment.
    ///
    /// The draw pass, the caret, the inline hint and the press mapping all start from this one
    /// origin. The old paint passed the alignment to `draw_text` with `rect.x + 6` as the *anchor*,
    /// which centred/right-anchored the run on the field's left padding, while the hit test assumed
    /// a left origin — so under `Center`/`Right` the glyphs and the click target were up to a box
    /// width apart.
    fn value_origin_x(&self, run_width: i32) -> i32 {
        let rect = self.geometry();
        const PADDING: i32 = 6;
        let inner = (rect.width as i32 - PADDING * 2).max(0);
        let spare = (inner - run_width).max(0);
        rect.x
            + PADDING
            + match self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left) {
                HorizontalAlignment::Left => 0,
                HorizontalAlignment::Center => spare / 2,
                HorizontalAlignment::Right => spare,
            }
    }

    /// The byte offset a horizontal pixel points at.
    ///
    /// Reads the memoised advance table for the current value instead of building a zero-sized
    /// paint backend and shaping the whole string on every press (I-P03), and picks the nearest
    /// **measured** boundary rather than a uniform-advance ratio (I-004).
    fn byte_index_at_x(&self, x: i32) -> usize {
        if self.text.is_empty() {
            return 0;
        }
        let font = effective_font(self.style()).clone();
        // The same origin the glyphs are painted from: the alignment moves the run inside the field
        // box, so a press has to address the moved run.
        let origin = self.value_origin_x(self.cached_prefix_advance(&font, self.text.len()));
        let dx = x - origin;
        // A right-to-left value paints in visual order, so the pointer's x names a different
        // logical byte than the left-to-right prefix would (W7-18).
        if let Some(byte) = crate::widget::text_utils::visual_byte_at(&self.text, &font, dx) {
            return crate::widget::text_utils::floor_char_boundary(&self.text, byte)
                .min(self.text.len());
        }
        let mut cache = self.measure_cache.borrow_mut();
        if cache.0 != self.text_revision || cache.1.as_ref() != Some(&font) {
            let mut cuts = Vec::with_capacity(self.text.len() + 1);
            cuts.push((0usize, 0i32));
            let mut advance = 0i32;
            for (start, ch) in self.text.char_indices() {
                let end = start + ch.len_utf8();
                advance = advance.saturating_add(crate::widget::metrics::estimate_text_width(
                    &self.text[start..end],
                    &font,
                    1.0,
                ) as i32);
                cuts.push((end, advance));
            }
            cache.0 = self.text_revision;
            cache.1 = Some(font);
            cache.2 = cuts;
        }
        let cuts = &cache.2;
        let total = cuts.last().map(|(_, advance)| *advance).unwrap_or(0);
        let dx = dx.clamp(0, total);
        let index = cuts.partition_point(|(_, advance)| *advance < dx);
        let index = if index == 0 {
            0
        } else if index >= cuts.len() {
            cuts.len() - 1
        } else if (dx - cuts[index - 1].1).abs() <= (cuts[index].1 - dx).abs() {
            index - 1
        } else {
            index
        };
        cuts.get(index).map(|(offset, _)| *offset).unwrap_or(self.text.len())
    }

    /// Moves the caret by `delta` characters, extending the selection when asked.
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
        target = crate::widget::text_utils::floor_char_boundary(&self.text, target);
        if extend {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
        } else {
            self.selection_anchor = None;
        }
        self.cursor = target;
        self.base.request_redraw();
    }

    /// What accepting a candidate appends, or `None` for the bare value (I-019).
    pub fn completion_separator(&self) -> Option<CompletionSeparator> {
        self.completion_separator
    }

    /// Configures a separator appended after an accepted candidate (I-019).
    ///
    /// Unset is the original behaviour: the field becomes exactly the candidate. Set it for a
    /// multi-value field, where the next token must start on a fresh entry.
    pub fn set_completion_separator(&mut self, separator: Option<CompletionSeparator>) {
        self.completion_separator = separator;
    }

    /// Selects the highlighted suggestion and commits it as the current text.
    /// Applies the highlighted suggestion.
    ///
    /// `explicit` distinguishes the two acceptance kinds the close policy talks about: a commit
    /// (Enter, a press on a row) from an inline acceptance (Tab).
    fn select_highlighted(&mut self, explicit: bool) {
        if let Some(idx) = self.selected_suggestion {
            if let Some(suggestion) = self.filtered_suggestions.get(idx) {
                let mut selected = suggestion.clone();
                if let Some(separator) = self.completion_separator {
                    selected.push(separator.separator);
                    if separator.trailing_space {
                        selected.push(' ');
                    }
                }
                self.set_text(selected.clone());
                self.suggestion_selected.emit(selected);
                let close = match self.close_policy {
                    CompletionClosePolicy::Always => true,
                    CompletionClosePolicy::OnCommit => explicit,
                    CompletionClosePolicy::Never => false,
                };
                if close {
                    self.hide_dropdown();
                }
                self.base.request_redraw();
            }
        }
    }

    /// Moves the selection highlight up (towards the first item).
    fn select_previous(&mut self) {
        if let Some(idx) = self.selected_suggestion {
            if idx > 0 {
                self.selected_suggestion = Some(idx - 1);
                self.base.request_redraw();
            }
        }
    }

    /// Moves the selection highlight down (towards the last item).
    ///
    /// The dropdown paints and hit-tests at most `max_visible` rows from the first match, so the
    /// mark must stop there too: letting it walk past the painted window highlighted nothing and
    /// let Enter commit a suggestion the user never saw.
    fn select_next(&mut self) {
        if let Some(idx) = self.selected_suggestion {
            let visible = self.filtered_suggestions.len().min(self.max_visible);
            if idx + 1 < visible {
                self.selected_suggestion = Some(idx + 1);
                self.base.request_redraw();
            }
        }
    }

    /// Returns the index of the highlighted suggestion, or `None` when none is.
    ///
    /// # Why this exists as a public accessor
    ///
    /// The dropdown draws a highlight and the arrow keys move it, but nothing outside the control could
    /// ask *where* it was — so the property contract could only publish `suggestion_count`. A driver
    /// that cannot read the highlight cannot confirm its own navigation worked.
    pub fn selected_suggestion(&self) -> Option<usize> {
        self.selected_suggestion
    }

    /// Highlights the suggestion at `index`, or clears the highlight if it is out of range.
    ///
    /// Out of range clears rather than being ignored: the caller asked for a highlight that cannot be
    /// shown, and leaving the previous one up would silently select a different suggestion than the one
    /// requested.
    pub fn set_selected_suggestion(&mut self, index: usize) {
        let next = if index < self.filtered_suggestions.len() { Some(index) } else { None };
        if self.selected_suggestion != next {
            self.selected_suggestion = next;
            self.base.request_redraw();
        }
    }

    /// Clears the highlight, leaving the dropdown open.
    ///
    /// Distinct from `hide_dropdown`, which also closes the list — the two are different facts and the
    /// property contract publishes them separately.
    pub fn clear_selected_suggestion(&mut self) {
        if self.selected_suggestion.is_some() {
            self.selected_suggestion = None;
            self.base.request_redraw();
        }
    }

    /// Whether the field owns keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Sets the focus flag and starts or stops the caret blink with it.
    pub fn set_focused(&mut self, focused: bool) {
        if self.focused == focused {
            return;
        }
        self.focused = focused;
        if focused {
            self.cursor_blink.start();
        } else {
            self.cursor_blink.stop();
        }
        self.base.request_redraw();
    }

    /// Advances the caret's blink, reporting whether another frame is due.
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

    /// Supplies the host's available area, which is what makes the drop-down flip measurable.
    pub fn set_viewport(&mut self, viewport: Option<Rect>) {
        if self.viewport == viewport {
            return;
        }
        self.viewport = viewport;
        self.base.request_redraw();
    }

    /// The host's available area, if one was supplied.
    pub fn viewport(&self) -> Option<Rect> {
        self.viewport
    }

    /// One drop-down row's height, derived from the effective font.
    fn dropdown_row_height(&self) -> u32 {
        crate::widget::input_widgets::popup_support::row_height_for(effective_font(self.style()))
    }

    /// The drop-down box: below the field, flipped above when the viewport has no room, and
    /// clamped into the viewport on every side (I-009).
    ///
    /// The placement rule is the one `SuggestionPopup` uses: measure the rows, prefer the space
    /// under the anchor, flip when that does not fit, then clamp the result.
    fn dropdown_rect(&self) -> Rect {
        let rect = self.geometry();
        let visible = self.filtered_suggestions.len().min(self.max_visible).max(1);
        let height = self.dropdown_row_height().saturating_mul(visible as u32);
        let below = rect.y + rect.height as i32;
        let fits_below = self
            .viewport
            .is_none_or(|viewport| below + height as i32 <= viewport.y + viewport.height as i32);
        let y = if fits_below { below } else { rect.y - height as i32 };
        let placed = Rect::new(rect.x, y, rect.width, height);
        match self.viewport {
            Some(viewport) => {
                crate::widget::input_widgets::popup_support::clamp_rect_into(placed, viewport)
            }
            None => placed,
        }
    }

    /// The advance of `text[..end]`, read from the shared `measure_cache` (IP-005).
    ///
    /// The cache is keyed by the text revision and font, so the draw path and the click hit test
    /// share one table. A miss rebuilds it with the same per-character estimate the hit test uses.
    fn cached_prefix_advance(&self, font: &Font, end: usize) -> i32 {
        let end =
            crate::widget::text_utils::floor_char_boundary(&self.text, end.min(self.text.len()));
        let mut cache = self.measure_cache.borrow_mut();
        if cache.0 != self.text_revision || cache.1.as_ref() != Some(font) {
            let mut cuts = Vec::with_capacity(self.text.len() + 1);
            cuts.push((0usize, 0i32));
            let mut advance = 0i32;
            for (start, ch) in self.text.char_indices() {
                advance = advance.saturating_add(crate::widget::metrics::estimate_text_width(
                    &self.text[start..start + ch.len_utf8()],
                    font,
                    1.0,
                ) as i32);
                cuts.push((start + ch.len_utf8(), advance));
            }
            cache.0 = self.text_revision;
            cache.1 = Some(font.clone());
            cache.2 = cuts;
        }
        cache
            .2
            .iter()
            .find(|(offset, _)| *offset >= end)
            .map(|(_, advance)| *advance)
            .unwrap_or_else(|| cache.2.last().map(|(_, advance)| *advance).unwrap_or(0))
    }

    /// The caret's advance, routed through the visual order when the value reorders (W7-18).
    ///
    /// The renderer paints a right-to-left value in visual order, so the logical prefix would
    /// place the caret at the opposite end of the run. An all-LTR value keeps the cached logical
    /// advance, which is the steady state.
    fn caret_advance(&self, font: &Font, byte: usize) -> i32 {
        crate::widget::text_utils::visual_caret_advance(&self.text, font, byte)
            .unwrap_or_else(|| self.cached_prefix_advance(font, byte))
    }

    /// The caret's window rectangle and byte offset, as a native IME asks for them (X-001).
    fn caret_query(&self) -> crate::widget::widget_trait::InputMethodQuery {
        let rect = self.geometry();
        let font = effective_font(self.style());
        let caret = crate::widget::text_utils::floor_char_boundary(&self.text, self.cursor);
        let padding = 6i32;
        let x = rect.x + padding + self.caret_advance(font, caret);
        let height = font.effective_line_height().max(1.0) as u32;
        let y = rect.y + ((rect.height.saturating_sub(height)) / 2) as i32;
        crate::widget::widget_trait::InputMethodQuery {
            caret_rect: Rect::new(x.min(rect.x + rect.width as i32 - 1).max(rect.x), y, 1, height),
            caret_byte: Some(caret),
        }
    }

    /// Returns how many rows the dropdown will show at once.
    pub fn max_visible(&self) -> usize {
        self.max_visible
    }

    /// Sets how many rows the dropdown shows at once, floored at one.
    ///
    /// A zero would draw an open dropdown with no rows in it, which reads as a glitch rather than as a
    /// setting, so the floor is applied here rather than left to the caller.
    pub fn set_max_visible(&mut self, max_visible: usize) {
        let next = max_visible.max(1);
        if self.max_visible != next {
            self.max_visible = next;
            self.base.request_redraw();
        }
    }
}

impl Widget for AutoCompleteEdit {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(200, 28)
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();

    /// Advances the caret blink, so the host keeps scheduling frames only while it cycles.
    fn tick(&mut self, delta_ms: u32) -> bool {
        AutoCompleteEdit::tick(self, delta_ms)
    }

    fn is_animating(&self) -> bool {
        self.focused
    }

    /// Reports the caret rectangle an IME candidate window anchors to (X-001).
    fn input_method_query(&self) -> Option<crate::widget::widget_trait::InputMethodQuery> {
        Some(self.caret_query())
    }

    /// Reports whether the suggestion list is open (X-002).
    fn has_open_popup(&self) -> bool {
        self.show_dropdown
    }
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
            "suggestion_selected" => Some(EventSignalRef::mapped(
                "suggestion_selected",
                &self.suggestion_selected,
                |v| CapabilityValue::String(v.clone()),
            )),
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

/// `AutoCompleteEdit`'s property contract.
///
/// # The defect this replaces
///
/// The control published `suggestion_count` and nothing else — a *derived* number. A consumer driving
/// it could count the suggestions but could not read which one was highlighted, could not ask whether
/// the dropdown was actually open, and could not ask whether an undo was available, even though the
/// control answers all three (`selected_suggestion`, `show_dropdown`, `can_undo`). Those are the
/// facts a driver or a test needs; a count alone describes the list but not the control's *state*.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_input.in.rs` / `access_write_input.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before. `suggestion_count` is derived
/// from the filtered list, so it is refused as read-only rather than reported as a
/// name this control does not know.
impl WidgetProperties for AutoCompleteEdit {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "text" => Ok(CapabilityValue::String(self.text().to_string())),
            "placeholder" => Ok(CapabilityValue::String(self.placeholder().to_string())),
            "suggestion_count" => Ok(CapabilityValue::UInt(self.suggestion_count() as u64)),
            // `Null` for "nothing highlighted", the same encoding `hovered_index`-style properties
            // use elsewhere in the crate: index 0 is a real selection and must not stand in for
            // "none".
            "selected_index" => match self.selected_suggestion() {
                Some(index) => Ok(CapabilityValue::UInt(index as u64)),
                None => Ok(CapabilityValue::Null),
            },
            "selected_suggestion" => Ok(match self.selected_suggestion() {
                Some(index) => match self.filtered_suggestions.get(index) {
                    Some(text) => CapabilityValue::String(text.clone()),
                    None => CapabilityValue::Null,
                },
                None => CapabilityValue::Null,
            }),
            // `dropdown_visible` is the *state*; `suggestion_count` is the size of what it would show.
            // A consumer that only reads `suggestion_count > 0` is guessing.
            "dropdown_visible" => Ok(CapabilityValue::Bool(self.is_showing_dropdown())),
            "max_visible" => Ok(CapabilityValue::UInt(self.max_visible as u64)),
            "alignment" => Ok(CapabilityValue::String(
                horizontal_alignment_to_str(self.alignment()).to_string(),
            )),
            // Publishing undo/redo availability is what lets a toolbar button bind to it; the
            // commands exist regardless, so a driver that cannot ask ends up issuing a no-op.
            "can_undo" => Ok(CapabilityValue::Bool(self.can_undo())),
            "can_redo" => Ok(CapabilityValue::Bool(self.can_redo())),
            "match_mode" => {
                Ok(CapabilityValue::String(match_mode_token(self.match_mode()).to_string()))
            }
            "case_sensitive" => Ok(CapabilityValue::Bool(self.is_case_sensitive())),
            "inline_completion" => Ok(CapabilityValue::Bool(self.is_inline_completion())),
            "close_policy" => {
                Ok(CapabilityValue::String(close_policy_token(self.close_policy()).to_string()))
            }
            // The word being completed: the text after the last whitespace. Derived from the
            // value, so it is published read-only right beside the mode that decides how it is
            // matched.
            "completion_prefix" => {
                Ok(CapabilityValue::String(completion_prefix(&self.text).to_string()))
            }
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
                let text = expect_string(value)?;
                self.set_placeholder(&text);
                Ok(())
            }
            // Selecting an index is a real write the control already supported through
            // `set_selected_suggestion`; publishing it makes keyboard-style navigation drivable.
            "selected_index" => match value {
                CapabilityValue::Null => {
                    self.clear_selected_suggestion();
                    Ok(())
                }
                other => {
                    self.set_selected_suggestion(expect_usize(other)?);
                    Ok(())
                }
            },
            "max_visible" => {
                self.set_max_visible(expect_usize(value)?);
                Ok(())
            }
            "alignment" => {
                self.set_alignment(expect_horizontal_alignment(value)?);
                Ok(())
            }
            "match_mode" => {
                let token = expect_string(value)?;
                let mode =
                    match_mode_from_token(&token).ok_or(CapabilityAccessError::OutOfRange)?;
                self.set_match_mode(mode);
                Ok(())
            }
            "case_sensitive" => {
                self.set_case_sensitive(expect_bool(value)?);
                Ok(())
            }
            "inline_completion" => {
                self.set_inline_completion(expect_bool(value)?);
                Ok(())
            }
            "close_policy" => {
                let token = expect_string(value)?;
                let policy =
                    close_policy_from_token(&token).ok_or(CapabilityAccessError::OutOfRange)?;
                self.set_close_policy(policy);
                Ok(())
            }
            // Derived or read-only: the two counts describe the list, and the two booleans describe
            // what the control has already done.
            "suggestion_count"
            | "selected_suggestion"
            | "dropdown_visible"
            | "can_undo"
            | "can_redo"
            | "completion_prefix" => Err(CapabilityAccessError::ReadOnlyProperty),
            "cursor_position" => {
                self.set_cursor_position(crate::widget::capability::coercion::expect_usize(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "text",
            "placeholder",
            "suggestion_count",
            "selected_index",
            "selected_suggestion",
            "dropdown_visible",
            "max_visible",
            "alignment",
            "can_undo",
            "can_redo",
            "match_mode",
            "case_sensitive",
            "inline_completion",
            "close_policy",
            "completion_prefix",
            "cursor_position",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `auto_complete_edit` publishes.
    ///
    /// `set_text` assigns the edit contents and needs a payload, so it is answered
    /// through the property route — the capability publishes no zero-argument action.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "set_text" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

impl Draw for AutoCompleteEdit {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();

        // Chrome colours resolve explicit style first, then the theme's resolved style
        // for this control, and only then fall back to a literal. Without the theme step
        // a light/dark switch would change nothing on screen, because the field fill and
        // its outline were previously hardcoded.
        //
        // The theme read is a separate manager lock, taken and released inside
        // `resolved_theme_style`, so it is not held across the draw — the global
        // manager's mutex is not re-entrant.
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("auto_complete_edit");
        let field_background = style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(Color::rgba(255, 255, 255, 255));
        let border_color = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .unwrap_or(Color::rgba(180, 180, 180, 255));
        let text_color = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::BLACK);
        // The surface the field sits on, for the *disabled* rules below: a disabled ink recedes
        // toward the field's contrast colour and a disabled fill toward the window it is painted on.
        let window_fill = crate::style::resolved_theme_style_shared("window")
            .and_then(|theme| theme.background_color)
            .unwrap_or(field_background);
        // The list is chrome of the same family as the field it drops from: its fill
        // and its ink are the resolved field colours, so both move with the appearance.
        let dropdown_background = if style.background_color.is_some() || theme.is_some() {
            field_background
        } else {
            Color::rgba(255, 255, 255, 255)
        };
        let dropdown_text = text_color;

        // Background
        // A disabled field recedes toward the window rather than snapping to a fixed near-white
        // slab, which on a dark theme made a disabled field the brightest thing on screen.
        let bg_color = self.base.disabled_surface_near(field_background, window_fill);
        context.fill_rounded_rect(rect, 4, bg_color);

        // Border
        context.draw_rounded_rect_stroke(rect, 4, border_color, 1);

        // Draw text
        // The **effective font** — the resolved theme/caller font — so the value and the
        // suggestion rows honour the theme body font and the user's text scale (D09-STYLE-01).
        let font = effective_font(style);
        // The glyph origin is the line box's top edge, so the vertical anchor comes from
        // `text_line` rather than the fixed `padding + 13` that assumed a 13 px face.
        let input_line = context.text_line(rect, font);
        let text_y = input_line.y;

        // The hint is the host's string and may be empty, in which case an empty field paints
        // nothing beyond its chrome (I-04).
        let display_text =
            if self.text.is_empty() { self.placeholder.as_str() } else { &self.text };
        // The run's left edge comes from `value_origin_x`, the same origin the caret, the inline
        // hint and the press mapping read; the run is then painted from that edge.
        let run_width = if self.text.is_empty() {
            crate::widget::metrics::estimate_text_width(display_text, font, 1.0) as i32
        } else {
            self.cached_prefix_advance(font, self.text.len())
        };
        let text_x = self.value_origin_x(run_width);
        // Empty field = placeholder: the resolved ink damped toward the fill, so the
        // hint stays legible on either appearance.
        let input_text_color = if self.text.is_empty() {
            text_color.blend(&field_background, 0.4)
        } else {
            // Both branches step off the surface; the disabled one used a fixed grey that never
            // moved with the appearance.
            self.base.disabled_ink_on(text_color, bg_color)
        };
        context.draw_text(
            Point::new(text_x, text_y),
            display_text,
            font,
            input_text_color,
            // `text_x` is already the run's left edge (the alignment was applied by
            // `value_origin_x`), so the anchor is Left.
            HorizontalAlignment::Left,
        );

        // Inline completion: the completed remainder follows the caret, dimmed, so the
        // suggestion is readable at the insertion point rather than only in the list.
        let caret = crate::widget::text_utils::floor_char_boundary(&self.text, self.cursor);
        let caret_x = text_x + self.caret_advance(font, caret);
        if !self.text.is_empty() {
            let font_width = self.cached_prefix_advance(font, self.text.len());
            if !self.inline_suffix.is_empty() {
                context.draw_text(
                    Point::new(text_x + font_width, text_y),
                    &self.inline_suffix,
                    font,
                    input_text_color.blend(&bg_color, 0.45),
                    HorizontalAlignment::Left,
                );
            }
            // The caret at its own byte offset, for the same reason the other fields draw one:
            // a focused text entry with no visible insertion point does not say where typing lands.
            if self.focused && self.cursor_blink.is_visible() {
                context.draw_line(
                    Point::new(caret_x, text_y),
                    Point::new(caret_x, text_y + input_line.height as i32),
                    text_color,
                );
            }
        }

        // The uncommitted composition is painted where it will land when committed, underlined.
        // It is drawn independently of the blink, because a composition is ink the user is
        // reading, not the caret's own marker.
        if !self.preedit.is_empty() {
            let max_x = rect.x + rect.width as i32 - 1;
            let preedit_x = caret_x.min(max_x).max(rect.x);
            let width = (context.measure_text(&self.preedit, font).width as i32)
                .min(max_x - preedit_x)
                .max(0);
            context.push_clip(rect.x, rect.y, rect.width, rect.height);
            context.draw_text(
                Point::new(preedit_x, text_y),
                &self.preedit,
                font,
                text_color,
                HorizontalAlignment::Left,
            );
            let underline_y = text_y + input_line.height as i32 + 1;
            context.draw_line(
                Point::new(preedit_x, underline_y),
                Point::new(preedit_x + width, underline_y),
                text_color,
            );
            context.pop_clip();
        }

        // Draw dropdown if visible
        if !self.show_dropdown || self.filtered_suggestions.is_empty() {
            self.draw_focus_ring(context, rect, bg_color);
            return;
        }

        let visible_count = self.filtered_suggestions.len().min(self.max_visible);
        let item_height = self.dropdown_row_height();
        let drop_rect = self.dropdown_rect();

        // Dropdown background
        context.fill_rounded_rect(drop_rect, 2, dropdown_background);
        context.draw_rounded_rect_stroke(
            drop_rect,
            2,
            border_color.blend(&dropdown_background, 0.3),
            1,
        );

        for i in 0..visible_count {
            let item_rect = Rect::new(
                drop_rect.x + 1,
                drop_rect.y + (i as i32) * (item_height as i32),
                drop_rect.width.saturating_sub(2),
                item_height,
            );

            if Some(i) == self.selected_suggestion {
                context.fill_rounded_rect(
                    item_rect,
                    2,
                    dropdown_text.blend(&dropdown_background, 0.85),
                );
            }

            if let Some(suggestion) = self.filtered_suggestions.get(i) {
                let item_text_x = item_rect.x + 4;
                let item_line = context.text_line(item_rect, font);
                // Fitted to the row: a long suggestion used to paint past the popup's
                // own edge.
                let item_text_width = item_rect.width.saturating_sub(8).max(1);
                context.draw_text_fitted_ellipsis(
                    Rect::new(item_text_x, item_line.y, item_text_width, item_line.height.max(1)),
                    suggestion,
                    font,
                    dropdown_text,
                    HorizontalAlignment::Left,
                );
            }
        }

        // The ring is painted last in *both* branches, so the value, the inline completion and the
        // dropdown cannot cover its edge.
        self.draw_focus_ring(context, rect, bg_color);
    }
}

impl EventHandler for AutoCompleteEdit {
    fn handle_event(&mut self, event: &Event) {
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                self.press_with_pointer(*pos);
            }
            // UX6-09: a double-click selects the word under the pointer, the same rule the
            // `LineEdit` family applies. The suggestion list is tested first: a double-click on a
            // row must not select text behind the popup.
            Event::MouseDoubleClick { pos, button, .. }
                if *button == 1
                    && self.geometry().contains_point(*pos)
                    && !(self.show_dropdown && self.dropdown_rect().contains_point(*pos)) =>
            {
                let index = self.byte_index_at_x(pos.x);
                let (start, end) = crate::widget::text_utils::word_range_at(&self.text, index);
                self.selection_anchor = Some(start);
                self.cursor = end;
                self.base.request_redraw();
            }
            // ── Touch ──
            //
            // A finger takes the same route the pointer does: the contact focuses the field,
            // places the caret or takes the suggestion row it landed on. The field holds no
            // pressed or drag latch, so a lift has nothing of its own to clear — and no separate
            // `Tap` arm is needed, because the press is the whole click for this control.
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => {
                self.press_with_pointer(*pos);
            }
            Event::FocusGained { .. } => self.set_focused(true),
            Event::FocusLost => {
                self.set_focused(false);
                // The composition belongs to the focused field; a blur withdraws it (WC6-03).
                self.preedit.clear();
            }
            Event::KeyPress { key, modifiers } => {
                if *key == key_codes::ENTER {
                    if self.show_dropdown {
                        // Enter commits explicitly, so `OnCommit` closes the list.
                        self.select_highlighted(true);
                    }
                } else if *key == key_codes::TAB {
                    // Tab accepts an inline completion; with no inline hint it accepts the
                    // highlighted row, which is the keyboard path a completer needs.
                    self.accept_highlighted();
                } else if *key == key_codes::ESCAPE {
                    // Escape
                    if self.show_dropdown {
                        self.hide_dropdown();
                    }
                } else if *key == key_codes::UP && *modifiers == 0 && self.show_dropdown {
                    // Up arrow
                    self.select_previous();
                } else if *key == key_codes::DOWN && *modifiers == 0 && self.show_dropdown {
                    // Down arrow
                    self.select_next();
                } else if *key == key_codes::LEFT {
                    let shift = crate::shortcut::Modifiers::from_event_bits(*modifiers)
                        .contains(crate::shortcut::Modifiers::SHIFT);
                    self.move_caret(-1, shift);
                } else if *key == key_codes::RIGHT {
                    let shift = crate::shortcut::Modifiers::from_event_bits(*modifiers)
                        .contains(crate::shortcut::Modifiers::SHIFT);
                    self.move_caret(1, shift);
                } else if *key == key_codes::HOME {
                    self.set_cursor_position(0);
                } else if *key == key_codes::END {
                    self.set_cursor_position(self.text.len());
                } else if *key == key_codes::DELETE_ASCII {
                    let (start, end) = self.selection_range().unwrap_or_else(|| {
                        (
                            self.cursor,
                            crate::widget::text_utils::next_char_boundary(&self.text, self.cursor),
                        )
                    });
                    if start != end {
                        // In place, with the pre-edit value captured for the undo record only
                        // (I-P02).
                        let before = self.text.clone();
                        self.text.replace_range(start..end, "");
                        self.cursor = start;
                        self.selection_anchor = None;
                        self.publish_text_change(before);
                    }
                } else if primary_shortcut_pressed(*key, *modifiers, Key::Z) {
                    let _ = self.undo();
                } else if primary_shortcut_pressed(*key, *modifiers, Key::Y) {
                    let _ = self.redo();
                } else if *key >= key_codes::SPACE && *key <= 126 {
                    // Printable content arrives as `Event::TextInput`/`ImeCommit` (W4-01) and
                    // the committed arm appends it through the same entry point; accepting the
                    // raw key as well would type every character twice on Windows.
                } else if *key == key_codes::BACKSPACE {
                    // Backspace removes the selection, or the character before the caret.
                    let (start, end) = self.selection_range().unwrap_or_else(|| {
                        (
                            crate::widget::text_utils::previous_char_boundary(
                                &self.text,
                                self.cursor,
                            ),
                            self.cursor,
                        )
                    });
                    if start != end {
                        let before = self.text.clone();
                        self.text.replace_range(start..end, "");
                        self.cursor = start;
                        self.selection_anchor = None;
                        self.publish_text_change(before);
                    }
                }
            }
            // Platform-committed text (D09-INPUT-01). A printable character or an IME commit reaches
            // the widget as `TextInput`/`ImeCommit`, not as a `KeyPress`, so this branch is what
            // actually receives typing from the desktop backends. It funnels into the shared
            // `append_committed_text`, which filters control characters and drives `set_text`, the
            // same entry point the printable key arm uses. The `is_enabled` guard above already ran.
            Event::TextInput { text } | Event::ImeCommit { text } => {
                // A commit ends the composition: an input method may deliver it before its
                // `preedit_end`, and the field would otherwise paint a stale preview beside the
                // characters it just committed.
                self.preedit.clear();
                self.append_committed_text(text);
            }
            // The uncommitted composition is painted at the caret and never reaches the value, so
            // the suggestion filter does not run on half-built text (WC6-03).
            Event::ImePreedit { text, .. } => {
                if self.preedit != *text {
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

/// The word completion matches against: the text after the last whitespace.
fn completion_prefix(text: &str) -> &str {
    text.rsplit(|ch: char| ch.is_whitespace()).next().unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::svg::render_to_svg;
    use std::sync::{Arc, Mutex};

    #[test]
    fn auto_complete_edit_default_creation() {
        let edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        assert_eq!(edit.kind(), WidgetKind::AutoCompleteEdit);
        assert!(edit.text().is_empty());
        assert!(edit.suggestions().is_empty());
        assert!(!edit.is_showing_dropdown());
        assert_eq!(edit.geometry(), Rect::new(0, 0, 200, 30));
    }

    #[test]
    fn auto_complete_edit_add_and_remove_suggestion() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.add_suggestion("Apple".to_string());
        edit.add_suggestion("Banana".to_string());
        edit.add_suggestion("Cherry".to_string());
        assert_eq!(edit.suggestions().len(), 3);

        assert!(edit.remove_suggestion("Banana"));
        assert_eq!(edit.suggestions().len(), 2);

        assert!(!edit.remove_suggestion("NonExistent"));
        assert_eq!(edit.suggestions().len(), 2);
    }

    #[test]
    fn auto_complete_edit_set_text_filters_suggestions() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.set_suggestions(vec![
            "Apple".to_string(),
            "Banana".to_string(),
            "Apricot".to_string(),
            "Cherry".to_string(),
        ]);
        assert_eq!(edit.suggestions().len(), 4);

        edit.set_text("Ap".to_string());
        assert_eq!(edit.text(), "Ap");
        assert!(edit.is_showing_dropdown());

        edit.set_text("XYZ".to_string());
        assert!(!edit.is_showing_dropdown());
    }

    #[test]
    fn auto_complete_edit_text_changed_signal() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        let captured = Arc::new(Mutex::new(None::<String>));
        edit.text_changed.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<String>| {
                *captured.lock().unwrap() = Some(val.to_string());
            }
        });

        edit.set_text("Hello".to_string());
        assert_eq!(captured.lock().unwrap().as_deref(), Some("Hello"));
    }

    #[test]
    fn auto_complete_edit_suggestion_selected_signal() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.set_suggestions(vec!["Option 1".to_string(), "Option 2".to_string()]);
        edit.set_text("Opt".to_string());

        let captured = Arc::new(Mutex::new(None::<String>));
        edit.suggestion_selected.connect({
            let captured = Arc::clone(&captured);
            move |val: Arc<String>| {
                *captured.lock().unwrap() = Some(val.to_string());
            }
        });

        // Simulate Enter key to select highlighted suggestion
        edit.handle_event(&Event::KeyPress { key: 13, modifiers: 0 });
        assert_eq!(captured.lock().unwrap().as_deref(), Some("Option 1"));
    }

    #[test]
    fn auto_complete_edit_clear_suggestions() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.add_suggestion("Test".to_string());
        assert_eq!(edit.suggestions().len(), 1);

        edit.clear_suggestions();
        assert!(edit.suggestions().is_empty());
        assert!(!edit.is_showing_dropdown());
    }

    #[test]
    fn auto_complete_edit_toggle_dropdown() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.set_suggestions(vec!["Item".to_string()]);
        edit.set_text("It".to_string());

        assert!(edit.is_showing_dropdown());
        edit.hide_dropdown();
        assert!(!edit.is_showing_dropdown());
        edit.show_dropdown();
        assert!(edit.is_showing_dropdown());
        edit.toggle_dropdown();
        assert!(!edit.is_showing_dropdown());
    }

    #[test]
    fn auto_complete_edit_svg_output() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.add_suggestion("Suggestion".to_string());
        edit.set_text("Sug".to_string());
        let svg = render_to_svg(&mut edit);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
    }

    /// WC6-03: an uncommitted composition is previewed without entering the value.
    ///
    /// The composition must not reach `text`, because that would run the suggestion filter and
    /// `text_changed` against characters the user has not confirmed.
    #[test]
    fn an_ime_composition_is_previewed_without_changing_the_value() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.set_focused(true);
        edit.add_suggestion("にほん".to_string());

        edit.handle_event(&Event::ImePreedit { text: "に".to_string(), cursor: Some(3) });
        assert_eq!(edit.preedit, "に");
        assert_eq!(edit.text(), "", "an uncommitted composition is not a value");
        assert!(!edit.is_showing_dropdown(), "half-built text must not filter the list");

        edit.handle_event(&Event::ImeCommit { text: "に".to_string() });
        assert!(edit.preedit.is_empty(), "the commit ends the preview");
        assert_eq!(edit.text(), "に");
    }

    /// The composition is painted at the caret, and a blur withdraws it.
    #[test]
    fn the_ime_composition_is_painted_and_dropped_on_blur() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.set_focused(true);
        let without = crate::widget::svg::text_subpath_count(&render_to_svg(&mut edit));
        edit.handle_event(&Event::ime_preedit("ka", 0));
        let with = crate::widget::svg::text_subpath_count(&render_to_svg(&mut edit));
        assert!(with > without, "the composition is drawn at the caret: {without} -> {with}");

        edit.handle_event(&Event::FocusLost);
        assert!(edit.preedit.is_empty(), "a blurred field owns no composition");
    }

    /// The contract describes the control's *state*, not just the size of its list.
    ///
    /// # The defect this pins
    ///
    /// `suggestion_count` was the only property, and it is derived: a consumer could count the rows
    /// but could not ask whether the dropdown was open, which row was highlighted, or whether an undo
    /// was available — all three of which the control already knew.
    #[test]
    fn the_contract_reports_the_dropdown_and_highlight_state() {
        use crate::widget::capability::WidgetProperties;

        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        assert_eq!(edit.get("dropdown_visible").unwrap().as_bool(), Some(false));
        assert_eq!(edit.get("selected_index").unwrap(), CapabilityValue::Null);
        assert_eq!(edit.get("selected_suggestion").unwrap(), CapabilityValue::Null);
        assert_eq!(edit.get("max_visible").unwrap().as_u64(), Some(5));
        assert_eq!(edit.get("can_undo").unwrap().as_bool(), Some(false));

        edit.add_suggestion("Alpha".to_string());
        edit.add_suggestion("Alpine".to_string());
        edit.set_text("Al".to_string());

        // Typing opens the dropdown and highlights the first row, which the contract must now show.
        assert_eq!(edit.get("suggestion_count").unwrap().as_u64(), Some(2));
        assert_eq!(edit.get("dropdown_visible").unwrap().as_bool(), Some(true));
        assert_eq!(edit.get("selected_index").unwrap().as_u64(), Some(0));
        assert_eq!(edit.get("selected_suggestion").unwrap().as_str(), Some("Alpha"));

        // `selected_suggestion` is the *text* of the highlighted row; it follows the index.
        edit.set("selected_index", CapabilityValue::UInt(1)).unwrap();
        assert_eq!(edit.get("selected_suggestion").unwrap().as_str(), Some("Alpine"));

        // And `Null` index clears the highlight without closing the list, which is a different fact.
        edit.set("selected_index", CapabilityValue::Null).unwrap();
        assert_eq!(edit.get("selected_index").unwrap(), CapabilityValue::Null);
        assert_eq!(edit.get("dropdown_visible").unwrap().as_bool(), Some(true));
    }

    /// An index out of range clears the highlight rather than silently selecting a different row.
    #[test]
    fn selecting_an_index_out_of_range_clears_the_highlight() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.add_suggestion("Alpha".to_string());
        edit.set_text("Al".to_string());
        assert_eq!(edit.selected_suggestion(), Some(0));

        edit.set_selected_suggestion(99);
        assert_eq!(
            edit.selected_suggestion(),
            None,
            "an unreachable index must not leave the previous row highlighted"
        );
    }

    /// `max_visible` floors at one, so an open dropdown can never be asked to draw no rows.
    #[test]
    fn max_visible_floors_at_one_row() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.set_max_visible(0);
        assert_eq!(edit.max_visible(), 1);
        edit.set("max_visible", CapabilityValue::UInt(3)).unwrap();
        assert_eq!(edit.max_visible(), 3);
    }

    // ─── D09-INPUT-01: platform-committed text reaches the value ───

    /// A `TextInput` from the platform must be appended to the field.
    ///
    /// # The defect this pins (D09-INPUT-01)
    ///
    /// The desktop backends deliver a printable character or an IME commit as `Event::TextInput`,
    /// not as a `KeyPress`; the handler only matched `KeyPress`, so committed text was dropped. The
    /// test feeds `TextInput` to prove that path itself is wired.
    #[test]
    fn text_input_is_appended_to_the_value() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.handle_event(&Event::TextInput { text: "hé".to_string() });
        assert_eq!(edit.text(), "hé");
    }

    /// An IME commit is appended the same way.
    #[test]
    fn ime_commit_is_appended_to_the_value() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.handle_event(&Event::ime_commit("你好"));
        assert_eq!(edit.text(), "你好");
    }

    /// Committed text re-runs completion and emits `text_changed`.
    #[test]
    fn text_input_emits_text_changed_and_filters() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.add_suggestion("Apple".to_string());
        edit.add_suggestion("Banana".to_string());
        let last = std::sync::Arc::new(Mutex::new(String::new()));
        edit.text_changed.connect({
            let last = std::sync::Arc::clone(&last);
            move |text| *last.lock().unwrap() = text.to_string()
        });
        edit.handle_event(&Event::TextInput { text: "Ap".to_string() });
        assert_eq!(edit.text(), "Ap");
        assert_eq!(*last.lock().unwrap(), "Ap");
        assert!(edit.is_showing_dropdown(), "the committed text must re-run completion");
    }

    /// A disabled field ignores committed text.
    #[test]
    fn disabled_ignores_text_input() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        edit.set_enabled(false);
        edit.handle_event(&Event::TextInput { text: "X".to_string() });
        assert_eq!(edit.text(), "");
    }

    /// Match modes and case sensitivity decide which suggestions are offered.
    #[test]
    fn match_modes_choose_the_filter() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 28));
        edit.set_suggestions(vec!["alpha".to_string(), "beta".to_string(), "alphabet".to_string()]);
        edit.set_match_mode(CompletionMatchMode::StartsWith);
        edit.set_text("alph");
        assert_eq!(edit.filtered_suggestions.len(), 2);

        edit.set_match_mode(CompletionMatchMode::EndsWith);
        assert_eq!(edit.filtered_suggestions.len(), 0);
        edit.set_case_sensitive(true);
        edit.set_text("ALPH");
        assert!(edit.filtered_suggestions.is_empty(), "case sensitivity is enforced");
    }

    /// The pattern mode treats the typed text as a pattern over each suggestion.
    #[test]
    fn the_pattern_mode_matches_patterns() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 28));
        edit.set_suggestions(vec!["alpha".to_string(), "alpine".to_string(), "beta".to_string()]);
        edit.set_match_mode(CompletionMatchMode::RegExp);
        assert_eq!(edit.get("match_mode").unwrap(), CapabilityValue::String("regexp".to_string()));

        edit.set_text("e$");
        assert_eq!(edit.filtered_suggestions, vec!["alpine".to_string()]);
        edit.set_text("^b[a-z]ta$");
        assert_eq!(edit.filtered_suggestions, vec!["beta".to_string()]);
        edit.set_text("[invalid");
        assert!(
            edit.filtered_suggestions.is_empty(),
            "a malformed pattern matches nothing rather than everything"
        );
    }

    /// The caret edits mid-value, and an inline completion exposes its suffix.
    #[test]
    fn the_caret_and_inline_completion_work() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 28));
        edit.set_suggestions(vec!["alpha".to_string()]);
        edit.set_text("alp");
        assert_eq!(edit.inline_suffix(), "");
        edit.set_inline_completion(true);
        assert_eq!(edit.inline_suffix(), "ha");

        edit.set_text("helo");
        edit.handle_event(&Event::KeyPress { key: 37, modifiers: 0 });
        edit.handle_event(&Event::text_input("l"));
        assert_eq!(edit.text(), "hello");
        assert_eq!(edit.cursor_position(), 4);
    }

    /// Accepting a suggestion honours the close policy.
    #[test]
    fn the_close_policy_controls_the_popup() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 28));
        edit.set_suggestions(vec!["alpha".to_string()]);
        edit.set_text("al");
        edit.set_close_policy(CompletionClosePolicy::Never);
        assert!(edit.accept_highlighted());
        assert!(edit.is_showing_dropdown(), "Never keeps the list open");
        assert_eq!(edit.text(), "alpha");
    }

    /// The matching and popup knobs are published by token and round-trip.
    /// UX6-09: a double-click selects the word under the pointer, as `LineEdit` does.
    #[test]
    fn a_double_click_selects_the_word_under_the_pointer() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 32));
        edit.set_text("alpha beta");
        edit.handle_event(&Event::MouseDoubleClick {
            pos: Point::new(2, 16),
            button: 1,
            modifiers: 0,
        });
        let (start, end) = edit.selection_range().expect("a double-click must select a word");
        assert_eq!(&edit.text()[start..end], "alpha");
    }

    #[test]
    fn the_completion_contract_is_published() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 28));
        edit.set_text("alpha al");
        assert_eq!(
            edit.get("match_mode").unwrap(),
            CapabilityValue::String("contains".to_string())
        );
        assert_eq!(
            edit.get("completion_prefix").unwrap(),
            CapabilityValue::String("al".to_string()),
            "the completed word is the text after the last whitespace"
        );

        edit.set("match_mode", CapabilityValue::String("starts_with".to_string())).unwrap();
        assert_eq!(edit.match_mode(), CompletionMatchMode::StartsWith);
        assert_eq!(
            edit.set("match_mode", CapabilityValue::String("fuzzy".to_string())),
            Err(CapabilityAccessError::OutOfRange),
            "an unsupported mode is refused, not approximated"
        );

        edit.set("case_sensitive", CapabilityValue::Bool(true)).unwrap();
        assert!(edit.is_case_sensitive());
        edit.set("inline_completion", CapabilityValue::Bool(true)).unwrap();
        assert!(edit.is_inline_completion());
        edit.set("close_policy", CapabilityValue::String("on_commit".to_string())).unwrap();
        assert_eq!(edit.close_policy(), CompletionClosePolicy::OnCommit);

        assert_eq!(
            edit.set("completion_prefix", CapabilityValue::String("x".to_string())),
            Err(CapabilityAccessError::ReadOnlyProperty),
            "the prefix follows the value"
        );
    }

    /// The configured separator follows an accepted candidate, and unset is the bare value (I-019).
    #[test]
    fn a_completion_separator_is_optional() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        assert_eq!(edit.completion_separator(), None);
        edit.set_completion_separator(Some(CompletionSeparator::comma()));
        edit.add_suggestion("alpine".to_string());
        edit.set_text("al".to_string());
        assert!(edit.accept_highlighted());
        assert_eq!(edit.text(), "alpine, ");
    }

    /// Undo clamps the caret to the restored value and drops its selection.
    ///
    /// The restored value may be shorter than the one it replaces; leaving the caret past its
    /// end made the next `append_committed_text` splice panic in `String::replace_range`.
    #[test]
    fn an_undo_never_leaves_the_caret_past_the_text() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 28));
        edit.set_suggestions(vec!["alpha".to_string()]);
        edit.handle_event(&Event::TextInput { text: "alp".to_string() });
        edit.handle_event(&Event::TextInput { text: "ha".to_string() });
        assert_eq!(edit.text(), "alpha");
        assert!(edit.is_showing_dropdown(), "the typed prefix opens the list");

        // Extend the caret back into a selection so the undo has one to clear.
        edit.handle_event(&Event::KeyPress { key: 37, modifiers: 1 });
        assert!(edit.selection_range().is_some(), "Shift+Left starts a selection");

        assert!(edit.undo());
        assert_eq!(edit.text(), "alp", "the undo restores the pre-edit value");
        assert!(
            edit.cursor_position() <= edit.text().len(),
            "the caret must sit inside the restored value"
        );
        assert!(edit.selection_range().is_none(), "the restored value carries no selection");
    }

    /// Clearing the list takes the inline ghost suffix with it.
    #[test]
    fn clearing_suggestions_clears_the_inline_hint() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 28));
        edit.set_suggestions(vec!["alpha".to_string()]);
        edit.set_inline_completion(true);
        edit.set_text("al");
        assert_eq!(edit.inline_suffix(), "pha");

        edit.clear_suggestions();
        assert!(edit.suggestions().is_empty());
        assert!(!edit.is_showing_dropdown());
        assert_eq!(edit.inline_suffix(), "", "the hint belonged to a suggestion that is gone");
    }

    /// `OnCommit` keeps the list for Tab's inline acceptance and closes it for Enter's commit.
    #[test]
    fn on_commit_keeps_the_list_open_for_tab_and_closes_it_for_enter() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 28));
        edit.set_suggestions(vec!["alpha".to_string()]);
        edit.set_close_policy(CompletionClosePolicy::OnCommit);
        edit.set_text("al");
        assert!(edit.is_showing_dropdown());

        edit.handle_event(&Event::KeyPress { key: 9, modifiers: 0 }); // Tab
        assert_eq!(edit.text(), "alpha");
        assert!(edit.is_showing_dropdown(), "Tab is an inline acceptance, not a commit");

        edit.set_text("al");
        assert!(edit.is_showing_dropdown(), "the prefix reopens the list");
        edit.handle_event(&Event::KeyPress { key: key_codes::ENTER, modifiers: 0 });
        assert_eq!(edit.text(), "alpha");
        assert!(!edit.is_showing_dropdown(), "Enter commits explicitly, so the list closes");
    }

    /// W6-19b: the availability signals are edge-triggered, not per keystroke.
    #[test]
    fn undo_available_fires_only_when_availability_changes() {
        let mut edit = AutoCompleteEdit::new(Rect::new(0, 0, 200, 30));
        let undo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&undo);
        edit.undo_available.connect(move |value: Arc<bool>| sink.lock().unwrap().push(*value));
        let redo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&redo);
        edit.redo_available.connect(move |value: Arc<bool>| sink.lock().unwrap().push(*value));

        assert!(!edit.undo());
        assert_eq!(*undo.lock().unwrap(), Vec::<bool>::new(), "nothing to report before an edit");

        edit.set_text("a");
        assert!(edit.undo());
        assert!(!edit.undo(), "the history is exhausted after one undo");
        assert_eq!(*undo.lock().unwrap(), vec![true, false], "only changes are announced");
        assert_eq!(*redo.lock().unwrap(), vec![true], "redo becomes available once");
    }
}
