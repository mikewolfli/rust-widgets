// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Rich text editor widget.
//!
//! # Relationship to the other span types
//!
//! [`TextSpan`]/[`CharFormat`] here carry a byte range plus the rich editor's attributes,
//! including strikeout and font family/size overrides. `textedit::CharFormat` is the plain-text
//! editor's smaller set, and `render::rich_text::TextSpan` is a paint-time text/style pair. The
//! three describe different roles, not duplicate definitions (principles #49 and #51).
#[cfg(full_widgets)]
use crate::compat::lock;
use crate::compat::{Arc, Mutex};
use crate::core::{Font, HorizontalAlignment, Point, Rect, Size};
use crate::event::key_codes;
use crate::event::wheel::WheelScroll;
use crate::event::{Event, EventHandler};
use crate::impl_widget_property_hooks;
use crate::property_names_of;
use crate::render::RenderContext;
use crate::signal::{ConnectionScope, GenericSignal, Signal1};
use crate::undo::{CommandDescription, CommandId, UndoCommand, UndoStack};
use crate::widget::capability::coercion::{expect_bool, expect_selection_range, expect_string};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::input_widgets::text_target::{self, TextTargetEdit, TextTargetQueue};
use crate::widget::metrics::{effective_font, estimate_text_width};
use crate::widget::text_utils::floor_char_boundary;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use std::cell::RefCell;
use std::rc::Rc;

use super::input_companions::{FormatAction, FormatToolbar, FORMAT_TOOLBAR_HEIGHT};

/// A styled run of a [`RichEdit`] document.
///
/// The range is a byte range into the value and the format applies to every character it covers.
/// Spans may overlap (a later span wins) and need not cover the whole document.
#[derive(Debug, Clone, PartialEq)]
/// A styled run of a rich-editor document.
///
/// # Same name, different model (R-26 / principle #49)
///
/// `textedit::model::TextSpan` has the same shape with a smaller `CharFormat`; this one adds
/// strikeout and font family/size overrides. The two are deliberately separate rather than one
/// shared type carrying attributes a plain editor cannot honour.
pub struct TextSpan {
    /// The byte range the format applies to.
    pub range: core::ops::Range<usize>,
    /// The format painted over that range.
    pub format: CharFormat,
}

/// The character attributes a [`TextSpan`] can carry.
///
/// The default inherits the editor's own style; an empty span list therefore paints exactly as
/// an unstyled document.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CharFormat {
    /// Paint the run in a bold face.
    pub bold: bool,
    /// Paint the run in an italic face.
    pub italic: bool,
    /// Draw a line under the run.
    pub underline: bool,
    /// Draw a line through the middle of the run.
    pub strikeout: bool,
    /// Override the run's family; `None` keeps the editor's own face.
    pub font_family: Option<String>,
    /// Override the run's point size; `None` keeps the editor's own size.
    ///
    /// Integral, so `CharFormat` keeps `Eq` (a float field would have removed that impl).
    pub font_size: Option<u32>,
    /// Override the run's ink; `None` keeps the editor's text colour.
    pub color: Option<crate::core::Color>,
}

impl CharFormat {
    /// Whether this format changes anything about the painted run.
    pub fn is_plain(&self) -> bool {
        !self.bold
            && !self.italic
            && !self.underline
            && !self.strikeout
            && self.font_family.is_none()
            && self.font_size.is_none()
            && self.color.is_none()
    }
}

/// A splice shared between an undo entry and the typing run that extends it (I-P55).
#[derive(Debug, Default)]
struct RichDelta {
    offset: usize,
    removed: String,
    inserted: String,
}

/// One rich-edit splice, recorded as a delta instead of two whole documents (I-P55).
///
/// The delta lives in an `Rc<RefCell<_>>` so a continuous typing run can extend the *same* undo
/// entry instead of pushing one entry per keystroke: the command reads the shared run when it is
/// undone, so the last key of a word is the state the single undo step reverses.
struct RichTextDeltaCommand {
    id: CommandId,
    target: Rc<RefCell<String>>,
    delta: Rc<RefCell<RichDelta>>,
}

/// One formatting change, recorded on the same undo stack as text edits (I-016).
///
/// Applying a char format used to be irreversible: `apply_char_format` only pushed a span, so no
/// stack entry described it and `Ctrl+Z` skipped straight to an earlier text edit (or did
/// nothing). The command snapshots the span list before and after and writes the requested side
/// back on execute/undo.
struct RichFormatCommand {
    id: CommandId,
    target: Rc<RefCell<Vec<TextSpan>>>,
    before: Vec<TextSpan>,
    after: Vec<TextSpan>,
}

impl RichFormatCommand {
    fn new(
        target: Rc<RefCell<Vec<TextSpan>>>,
        before: Vec<TextSpan>,
        after: Vec<TextSpan>,
    ) -> Self {
        Self {
            id: CommandId(NEXT_RICH_COMMAND_ID.fetch_add(1, core::sync::atomic::Ordering::Relaxed)),
            target,
            before,
            after,
        }
    }
}

impl UndoCommand for RichFormatCommand {
    fn id(&self) -> CommandId {
        self.id
    }

    fn description(&self) -> CommandDescription {
        CommandDescription {
            text: "Format text".to_string(),
            timestamp_ms: 0,
            command_type: "rich_edit_format",
        }
    }

    fn execute(&mut self) -> Result<(), String> {
        *self.target.borrow_mut() = self.after.clone();
        Ok(())
    }

    fn undo(&mut self) -> Result<(), String> {
        *self.target.borrow_mut() = self.before.clone();
        Ok(())
    }
}

static NEXT_RICH_COMMAND_ID: crate::compat::atomic::AtomicU64 =
    crate::compat::atomic::AtomicU64::new(1);

impl RichTextDeltaCommand {
    fn new(target: Rc<RefCell<String>>, delta: Rc<RefCell<RichDelta>>) -> Self {
        Self {
            id: CommandId(NEXT_RICH_COMMAND_ID.fetch_add(1, core::sync::atomic::Ordering::Relaxed)),
            target,
            delta,
        }
    }

    fn splice(&self, removed_len: usize, inserted: &str) {
        let delta = self.delta.borrow();
        let mut text = self.target.borrow_mut();
        let start = delta.offset.min(text.len());
        let end = (start + removed_len).min(text.len());
        text.replace_range(start..end, inserted);
    }
}

/// The differing middle of a before/after pair, for programmatic replacements (I-P55).
fn diff_delta(before: &str, after: &str) -> RichDelta {
    let mut prefix = 0usize;
    for (old, new) in before.chars().zip(after.chars()) {
        if old != new {
            break;
        }
        prefix += old.len_utf8();
    }
    let mut suffix = 0usize;
    for ((_, old), (_, new)) in
        before[prefix..].char_indices().rev().zip(after[prefix..].char_indices().rev())
    {
        if old != new {
            break;
        }
        suffix += old.len_utf8();
    }
    RichDelta {
        offset: prefix,
        removed: before[prefix..before.len() - suffix].to_string(),
        inserted: after[prefix..after.len() - suffix].to_string(),
    }
}

impl UndoCommand for RichTextDeltaCommand {
    fn id(&self) -> CommandId {
        self.id
    }

    fn description(&self) -> CommandDescription {
        CommandDescription {
            text: "Edit text".to_string(),
            timestamp_ms: 0,
            command_type: "rich_edit_text",
        }
    }

    fn execute(&mut self) -> Result<(), String> {
        let inserted = self.delta.borrow().inserted.clone();
        let removed_len = self.delta.borrow().removed.len();
        self.splice(removed_len, &inserted);
        Ok(())
    }

    fn undo(&mut self) -> Result<(), String> {
        let removed = self.delta.borrow().removed.clone();
        let inserted_len = self.delta.borrow().inserted.len();
        self.splice(inserted_len, &removed);
        Ok(())
    }
}

/// Rich text/code editor baseline widget contract.
///
/// Holds a plain `String` plus a byte-offset selection and a set of change
/// signals. Despite the name it stores no styling or markup: it is a text
/// buffer with editor signalling, and "rich" refers to the role it fills (the
/// editing surface that richer tooling builds on) rather than to its contents.
///
/// Offsets in the selection and cursor signals are **byte** indices into the
/// UTF-8 text, not character indices, so they are not guaranteed to land on
/// character boundaries unless the writer keeps them there.
///
pub struct RichEdit {
    base: BaseWidget,
    text: String,
    selection: Option<(usize, usize)>,
    /// Whether this editor currently owns keyboard focus.
    ///
    /// # Why a text editor has to know
    ///
    /// The `KeyPress` arm ran for **every** event, so a document that had never been clicked into
    /// still consumed the keyboard: with two editors on a page, typing into one edited both, and an
    /// unfocused editor swallowed accelerators the host meant for something else. The framework does
    /// deliver `FocusGained` / `FocusLost` (see `crate::widget::runtime`), so the fact was available —
    /// this control simply had no field to record it in.
    ///
    /// Defaults to `false`, so a control that was never focused does not consume keys; the pointer
    /// path focuses on press, which is how a user reaches it.
    focused: bool,
    /// Which end of `selection` the caret is at.
    ///
    /// The range is stored as an ordered pair, so the moving end is not recoverable from it —
    /// [`Self::cursor_position`] reports `start`, which is the wrong end for a range built
    /// leftwards. A `Shift`-extension needs to know which end must stay put, so the caret's own
    /// position is tracked here and updated by every path that moves it.
    extend_caret: usize,
    read_only: bool,
    /// Emitted with the full new text on every accepted change. Carries the
    /// whole document, not a delta.
    pub text_changed: Signal1<String>,
    /// Emitted with the new selection as byte offsets `(start, end)`, or `None`
    /// when the selection is cleared.
    pub selection_changed: Signal1<Option<(usize, usize)>>,
    /// Emitted with the new flag from [`RichEdit::set_read_only`].
    pub read_only_changed: Signal1<bool>,
    /// Emitted with the new cursor byte offset whenever the text is replaced.
    /// Note the name does not match the payload: it reports an offset, not a
    /// position struct.
    pub cursor_position_changed: Signal1<usize>,
    /// Emitted when editing ends — the editor loses focus.
    ///
    /// A document is multi-line content, so focus loss is the one unambiguous end of an editing
    /// session here; the single-line field publishes the same signal on focus loss and on
    /// Enter/Escape. Carries no payload.
    pub editing_finished: GenericSignal,
    /// Emitted with the new value whenever undo availability changes.
    pub undo_available: Signal1<bool>,
    /// Emitted with the new value whenever redo availability changes.
    pub redo_available: Signal1<bool>,
    /// Last availability values announced, so each signal is edge-triggered rather than emitted
    /// on every keystroke that left it unchanged.
    undo_available_announced: bool,
    redo_available_announced: bool,
    /// Whether the current editing session already ended with `editing_finished`.
    ///
    /// Starts `true` because no session is open before the editor gains focus, so a `FocusLost`
    /// that arrives without a preceding focus cannot report an end that never began. Gaining
    /// focus — or a press, which focuses the control — opens the next session.
    editing_finished_announced: bool,
    undo_stack: UndoStack,
    history_target: Rc<RefCell<String>>,
    restoring_history: bool,
    /// Styled runs painted over the value; empty by default.
    spans: Vec<TextSpan>,
    /// The span list a formatting undo command writes back.
    ///
    /// The command cannot reach the editor, so the editor publishes its spans here; the replay
    /// reads them back in [`Self::restore_history_text`] (I-016).
    spans_target: Rc<RefCell<Vec<TextSpan>>>,
    /// The first document line the viewport paints.
    ///
    /// Zero until the user scrolls, so a document that fits moves exactly as it did.
    first_visible_line: usize,
    /// Whether a pointer drag is extending the selection.
    dragging_selection: bool,
    /// The byte offset where the pointer drag began.
    drag_anchor: usize,
    /// Whether long logical lines wrap at the interior's width instead of being clipped.
    ///
    /// Off by default, so a document that was clipped at the control's edge keeps that layout.
    line_wrap: bool,
    /// Text painted when the document is empty.
    placeholder_text: String,
    /// The format applied to text typed at a bare caret.
    ///
    /// [`Self::apply_char_format`] stores the format here when there is no selection; the next
    /// inserted run is then stamped with it. `None` inherits the editor's own style.
    typing_format: Option<CharFormat>,
    /// Bumped on every value change (I-P56).
    revision: u64,
    /// Bumped whenever the styled runs change (I-P56).
    spans_revision: u64,
    /// The wrapped row table, keyed by the inputs that derive it (I-P56).
    rows_cache: RefCell<Option<VisualRowsCache>>,
    /// Contiguous format runs, keyed by the text and span revisions (I-P56).
    format_cache: RefCell<Option<FormatRunsCache>>,
    /// Logical line starts, keyed by the text revision (I-P56).
    line_starts_cache: RefCell<Option<(u64, Rc<Vec<usize>>)>>,
    /// The typing run the next keystroke may extend, so a word is one undo step (I-P55).
    typing_run: Option<Rc<RefCell<RichDelta>>>,
    /// The optional formatting strip, drawn above the document (COMP-C05).
    ///
    /// `None` is the default, which is what keeps this control's paint byte-identical to the
    /// strip-less editor: with no toolbar the body occupies the whole geometry and no extra
    /// pixels are touched. When a control is here, it is the **standard**
    /// [`FormatToolbar`](super::input_companions::FormatToolbar) rather than a private copy —
    /// the strip and a host-driven toolbar therefore share one action set, one cell layout, one
    /// hit test and one preview rule. The editor applies a pressed action itself, so the strip
    /// is functional without host wiring; `format_requested` still fires for observers.
    format_toolbar: Option<FormatToolbar>,
    /// The caret's blink phase (X-003). Advanced once per frame while the editor is focused.
    cursor_blink: crate::style::CursorBlink,
    /// The uncommitted input-method composition, or `None` when no IME session is active.
    ///
    /// # Why the preedit is a field of the editor and not only an overlay
    ///
    /// `ImePreedit` is an overlay widget: the string it shows never reaches a text model, so a
    /// composition could not be seen *at the caret* while the user was building it. The field's
    /// value must also not change per keystroke of an unfinished word — firing `text_changed` for
    /// text the user has not committed would make a host validate a half-typed phrase. Keeping
    /// the composition beside the value, and painting it inline, is what makes CJK input legible
    /// without pretending the value changed (IN2-04).
    /// The attached shared find/replace strip, when a host bound one (W5-12).
    #[cfg_attr(not(full_widgets), allow(dead_code))]
    find_replace_bar: Option<FindReplaceBinding>,
    composition: Option<String>,
    /// The queue an attached emoji picker writes glyphs into (W25-28).
    text_target_queue: Option<TextTargetQueue>,
}

/// The shared slot and subscriptions an attached `FindReplaceBar` reports through.
///
/// The bar owns no document, so its four intents are queued here and applied by
/// [`RichEdit::poll_find_replace_bar`]; the context and counters are the bar's own handles, so the
/// editor never holds a stale copy (W5-12, the same shape `TextEdit` uses).
#[cfg_attr(not(full_widgets), allow(dead_code))]
struct FindReplaceBinding {
    /// The intents reported since the last poll.
    intents: Arc<Mutex<Vec<FindRequest>>>,
    /// `(query, replacement, match_case, use_regex)` as last written by the bar.
    context: Arc<Mutex<(String, String, bool, bool)>>,
    /// `(total, current)` match counters written back to the bar.
    matches: Arc<Mutex<(usize, usize)>>,
    /// The bar's paint request, emitted after a counter write.
    redraw: GenericSignal,
    /// The subscriptions, dropped with the binding so a detach leaves no slot behind.
    _scope: ConnectionScope,
}

/// One intent reported by an attached `FindReplaceBar` and not yet applied.
#[cfg_attr(not(full_widgets), allow(dead_code))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum FindRequest {
    Next,
    Previous,
    ReplaceOne,
    ReplaceAll,
}

struct VisualRowsCache {
    revision: u64,
    spans_revision: u64,
    width: u32,
    line_wrap: bool,
    font: Font,
    rows: Rc<Vec<(usize, usize)>>,
}

struct FormatRunsCache {
    revision: u64,
    spans_revision: u64,
    runs: Rc<Vec<(usize, usize, CharFormat)>>,
}

/// The end offset of a literal match of `query` starting at `start`, or `None`.
///
/// A character-wise comparison keeps the answer on a character boundary for multi-byte text. Case
/// folding is per character, which is the honest limit without the Unicode multi-character tables.
#[cfg(full_widgets)]
fn match_query_at(haystack: &str, start: usize, query: &str, match_case: bool) -> Option<usize> {
    if !haystack.is_char_boundary(start) {
        return None;
    }
    let mut consumed = start;
    let mut chars = haystack[start..].chars();
    for wanted in query.chars() {
        let found = chars.next()?;
        let same = if match_case {
            found == wanted
        } else {
            found == wanted || found.to_lowercase().eq(wanted.to_lowercase())
        };
        if !same {
            return None;
        }
        consumed += found.len_utf8();
    }
    Some(consumed)
}

/// The bidi levels, per-character byte ranges and advances of one display row, or `None` for a
/// left-to-right row.
///
/// # Why the logical prefix is the wrong side for an RTL row
///
/// The renderer paints a right-to-left row in **visual** order
/// ([`crate::render::text::line`] reorders its clusters), while the caret and the selection band
/// were placed at "the width of the logical prefix". That width is the on-screen x only while
/// the row paints left to right: in an RTL row logical offset 0 is the *right* end, so the
/// markers landed at the opposite end of the row (W6-21, the document sibling of UX6-02).
///
/// The all-LTR row is the steady state and allocates nothing: [`has_rtl_char`] rejects it before
/// any range or level table is built.
///
/// [`has_rtl_char`]: crate::render::text::bidi::has_rtl_char
fn row_bidi_metrics(row: &str, font: &Font) -> Option<crate::render::text::bidi::RowBidiMetrics> {
    if !crate::render::text::bidi::has_rtl_char(row) {
        return None;
    }
    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(row.len());
    let mut advances: Vec<f32> = Vec::with_capacity(row.len());
    for (start, ch) in row.char_indices() {
        let end = start + ch.len_utf8();
        ranges.push((start, end));
        advances.push(estimate_text_width(&row[start..end], font, 1.0) as f32);
    }
    if ranges.is_empty() {
        return None;
    }
    let levels = crate::render::text::line::line_bidi_levels(row, &ranges, font, 1.0);
    Some((levels, ranges, advances))
}

/// The **visual** advance of the caret at `byte` within a display row, or `None` for an
/// all-left-to-right row.
fn visual_caret_advance(row: &str, font: &Font, byte: usize) -> Option<i32> {
    let (levels, ranges, advances) = row_bidi_metrics(row, font)?;
    crate::render::text::bidi::caret_visual_advance_from_levels(
        levels.as_ref(),
        &ranges,
        &advances,
        byte,
    )
    .map(|x| x.round() as i32)
}

/// The **visual** `(left, width)` of the selection `from..to` within a display row, or `None`
/// for an all-left-to-right row.
///
/// A reordered row paints its runs right to left, so the two mapped edges are ordered before the
/// rectangle is built. The width is the band's bounding box: a range that a nested run splits
/// into two visual pieces still paints as one rectangle, which is what a single `fill_rect` per
/// row expresses.
fn visual_selection_band(row: &str, font: &Font, from: usize, to: usize) -> Option<(i32, u32)> {
    let (levels, ranges, advances) = row_bidi_metrics(row, font)?;
    let edge = |byte: usize| {
        crate::render::text::bidi::caret_visual_advance_from_levels(
            levels.as_ref(),
            &ranges,
            &advances,
            byte,
        )
    };
    let start = edge(from)?;
    let end = edge(to)?;
    let (left, right) = if start <= end { (start, end) } else { (end, start) };
    Some((left.round() as i32, (right - left).max(0.0).round() as u32))
}

impl RichEdit {
    /// Creates an empty rich editor.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::RichEdit, geometry, "RichEdit"),
            text: String::new(),
            selection: None,
            focused: false,
            extend_caret: 0,
            read_only: false,
            text_changed: Signal1::new(),
            selection_changed: Signal1::new(),
            read_only_changed: Signal1::new(),
            cursor_position_changed: Signal1::new(),
            editing_finished: GenericSignal::new(),
            undo_available: Signal1::new(),
            redo_available: Signal1::new(),
            undo_available_announced: false,
            redo_available_announced: false,
            editing_finished_announced: true,
            undo_stack: UndoStack::new(),
            history_target: Rc::new(RefCell::new(String::new())),
            restoring_history: false,
            spans: Vec::new(),
            spans_target: Rc::new(RefCell::new(Vec::new())),
            first_visible_line: 0,
            dragging_selection: false,
            drag_anchor: 0,
            line_wrap: false,
            placeholder_text: String::new(),
            typing_format: None,
            revision: 0,
            spans_revision: 0,
            rows_cache: RefCell::new(None),
            format_cache: RefCell::new(None),
            line_starts_cache: RefCell::new(None),
            typing_run: None,
            format_toolbar: None,
            cursor_blink: crate::style::CursorBlink::new(),
            composition: None,
            find_replace_bar: None,
            text_target_queue: None,
        }
    }

    /// Advances the caret blink by `delta_ms` and reports whether another frame is needed.
    ///
    /// The crate-wide `tick(delta_ms) -> bool` convention (I-116/X-003): the host owns the clock,
    /// and a blurred or read-only document never asks for a frame.
    pub fn tick(&mut self, delta_ms: u32) -> bool {
        if !self.focused || self.read_only {
            return false;
        }
        let running = self.cursor_blink.tick(delta_ms);
        if running {
            self.base.request_frame_repaint();
        }
        running
    }

    /// Whether a formatting strip is shown above the document.
    pub fn is_format_strip_enabled(&self) -> bool {
        self.format_toolbar.is_some()
    }

    /// Shows or hides the standard [`FormatToolbar`] above the document.
    ///
    /// Enabling is additive: nothing about the document, the selection or the existing paint
    /// path changes, and the strip is laid out in the control's own box (the body moves below
    /// it). Disabling drops the toolbar and restores the full-height body, so the default paint
    /// is exactly the strip-less picture.
    pub fn enable_format_strip(&mut self, enabled: bool) {
        if enabled == self.format_toolbar.is_some() {
            return;
        }
        self.format_toolbar = enabled.then(FormatToolbar::new);
        self.sync_format_strip_bounds();
        self.base.request_redraw();
    }

    /// The hosted formatting strip, when one is enabled.
    pub fn format_strip(&self) -> Option<&FormatToolbar> {
        self.format_toolbar.as_ref()
    }

    /// The hosted formatting strip mutably, when one is enabled.
    pub fn format_strip_mut(&mut self) -> Option<&mut FormatToolbar> {
        self.format_toolbar.as_mut()
    }

    /// Applies the format `action` would produce to the selection (or the typing format).
    ///
    /// This is the editor half of COMP-C05's contract: the toolbar only reports intent, and the
    /// editor decides what a format is. The rule is taken from the hosted toolbar's own
    /// [`FormatToolbar::preview_from`], so the strip and a host-driven toolbar cannot disagree
    /// about what a button does; with no strip enabled a default toolbar supplies the same rule.
    /// A read-only document ignores the request, and an action the toolbar does not publish is
    /// refused, exactly as [`FormatToolbar::press`] would refuse it.
    pub fn apply_format_action(&mut self, action: FormatAction) {
        if self.read_only {
            return;
        }
        let base = self.cursor_format();
        let format = match self.format_toolbar.as_ref() {
            Some(toolbar) => {
                if !toolbar.is_enabled(action) {
                    return;
                }
                toolbar.preview_from(&base, action)
            }
            None => FormatToolbar::new().preview_from(&base, action),
        };
        self.apply_char_format(format);
    }

    /// The format at the caret, or the pending typing format at a bare caret.
    fn cursor_format(&self) -> CharFormat {
        if let Some(format) = self.typing_format.as_ref().filter(|_| self.selection.is_none()) {
            return format.clone();
        }
        let offset = self
            .selection
            .map(|(start, end)| start.min(end))
            .unwrap_or(self.extend_caret)
            .min(self.text.len());
        self.format_at(offset)
    }

    /// Keeps the hosted toolbar's hit-test box on the strip's rectangle.
    fn sync_format_strip_bounds(&mut self) {
        let rect = self.base.geometry();
        if let Some(toolbar) = self.format_toolbar.as_mut() {
            toolbar.set_bounds(Rect::new(
                rect.x,
                rect.y,
                rect.width,
                FORMAT_TOOLBAR_HEIGHT.min(rect.height),
            ));
        }
    }

    /// The box the document paints in: the control less the formatting strip, when shown.
    fn body_rect(&self) -> Rect {
        let rect = self.base.geometry();
        if self.format_toolbar.is_none() {
            return rect;
        }
        let strip = FORMAT_TOOLBAR_HEIGHT.min(rect.height);
        Rect::new(rect.x, rect.y + strip as i32, rect.width, rect.height - strip)
    }

    /// The action under `pos` when a formatting strip is shown.
    fn format_strip_action_at(&self, pos: Point) -> Option<FormatAction> {
        self.format_toolbar.as_ref()?.action_at(pos)
    }
    /// Returns current editor text.
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Replaces editor text and resets selection/cursor to end.
    ///
    /// Ignored entirely — no change, no signals — when the editor is read-only
    /// or when `text` equals the current content. Otherwise the previous content
    /// is pushed onto the undo stack (unless an undo/redo is being replayed),
    /// the selection is cleared, and `text_changed` then `cursor_position_changed`
    /// fire, followed by a redraw request.
    ///
    /// The cursor is reported as `text.len()`, a byte offset at the end of the
    /// document.
    pub fn set_text(&mut self, text: String) {
        if self.read_only || self.text == text {
            return;
        }
        let before = self.text.clone();
        self.text = text;
        self.revision = self.revision.wrapping_add(1);
        self.clamp_spans();
        self.typing_run = None;
        if !self.restoring_history {
            *self.history_target.borrow_mut() = self.text.clone();
            let delta = Rc::new(RefCell::new(diff_delta(&before, &self.text)));
            self.undo_stack
                .push(Box::new(RichTextDeltaCommand::new(self.history_target.clone(), delta)));
        }
        self.selection = None;
        self.first_visible_line = 0;
        self.text_changed.emit_lazy(|| self.text.clone());
        self.cursor_position_changed.emit(self.text.len());
        self.refresh_history_capabilities();
        self.base.request_redraw();
    }

    /// Applies one in-place splice, records it as a delta and keeps the spans aligned (I-P55/I-P57).
    ///
    /// `mergeable` marks an ordinary typing insertion: consecutive insertions at the caret's own
    /// end extend the same undo entry, so a typed word undoes as one step. The history mirror is
    /// advanced with the same splice rather than replaced by a whole-document clone.
    fn apply_splice(&mut self, at: usize, removed_len: usize, inserted: &str, mergeable: bool) {
        if self.read_only {
            return;
        }
        let at = floor_char_boundary(&self.text, at.min(self.text.len()));
        let removed_len = removed_len.min(self.text.len().saturating_sub(at));
        let removed = self.text[at..at + removed_len].to_string();
        self.text.replace_range(at..at + removed_len, inserted);
        self.revision = self.revision.wrapping_add(1);
        self.shift_spans(at, removed_len, inserted.len());
        {
            let mut target = self.history_target.borrow_mut();
            let start = at.min(target.len());
            let end = (start + removed_len).min(target.len());
            target.replace_range(start..end, inserted);
        }
        if !self.restoring_history {
            let extended = if mergeable {
                self.typing_run.as_ref().is_some_and(|run| {
                    let run = run.borrow();
                    run.removed.is_empty() && run.offset + run.inserted.len() == at
                })
            } else {
                false
            };
            if extended {
                if let Some(run) = self.typing_run.as_ref() {
                    run.borrow_mut().inserted.push_str(inserted);
                }
            } else {
                let run = Rc::new(RefCell::new(RichDelta {
                    offset: at,
                    removed,
                    inserted: inserted.to_string(),
                }));
                self.undo_stack.push(Box::new(RichTextDeltaCommand::new(
                    self.history_target.clone(),
                    run.clone(),
                )));
                self.typing_run = mergeable.then_some(run);
            }
        }
        self.text_changed.emit_lazy(|| self.text.clone());
        self.scroll_caret_into_view();
        self.refresh_history_capabilities();
        self.base.request_redraw();
    }

    /// Shifts existing spans across one splice (I-P57).
    fn shift_spans(&mut self, at: usize, removed: usize, inserted: usize) {
        if self.spans.is_empty() {
            return;
        }
        let end = at + removed;
        let map = |pos: usize| -> usize {
            if pos < at || (removed > 0 && pos == at) {
                pos
            } else if pos >= end {
                (pos - removed + inserted).max(at)
            } else {
                at
            }
        };
        self.spans = self
            .spans
            .drain(..)
            .filter_map(|mut span| {
                span.range.start = map(span.range.start).min(self.text.len());
                span.range.end = map(span.range.end).min(self.text.len());
                (span.range.start < span.range.end).then_some(span)
            })
            .collect();
        self.spans_revision = self.spans_revision.wrapping_add(1);
        *self.spans_target.borrow_mut() = self.spans.clone();
    }

    /// Drops spans that no longer address the document after a whole-value replacement.
    fn clamp_spans(&mut self) {
        let len = self.text.len();
        self.spans = self
            .spans
            .drain(..)
            .filter_map(|mut span| {
                span.range.start = floor_char_boundary(&self.text, span.range.start.min(len));
                span.range.end = floor_char_boundary(&self.text, span.range.end.min(len));
                (span.range.start < span.range.end).then_some(span)
            })
            .collect();
        self.spans_revision = self.spans_revision.wrapping_add(1);
    }

    /// The styled runs painted over the document.
    pub fn spans(&self) -> &[TextSpan] {
        &self.spans
    }

    /// Replaces the styled runs.
    ///
    /// Ranges are clamped to the current document and empty or reversed ranges are dropped. An
    /// empty list returns the control to its unstyled paint path.
    pub fn set_spans(&mut self, spans: Vec<TextSpan>) {
        let len = self.text.len();
        let next: Vec<TextSpan> = spans
            .into_iter()
            .filter_map(|mut span| {
                span.range.start = floor_char_boundary(&self.text, span.range.start.min(len));
                span.range.end = floor_char_boundary(&self.text, span.range.end.min(len));
                (span.range.start < span.range.end).then_some(span)
            })
            .collect();
        if self.spans == next {
            return;
        }
        self.spans = next;
        self.spans_revision = self.spans_revision.wrapping_add(1);
        *self.spans_target.borrow_mut() = self.spans.clone();
        self.base.request_redraw();
    }

    /// The format that applies at `offset`, taken from the last span covering it.
    pub fn format_at(&self, offset: usize) -> CharFormat {
        self.spans
            .iter()
            .rev()
            .find(|span| span.range.contains(&offset))
            .map_or(CharFormat::default(), |span| span.format.clone())
    }

    /// Whether long lines wrap at the interior's width.
    pub fn line_wrap(&self) -> bool {
        self.line_wrap
    }

    /// Enables or disables soft wrapping of long logical lines.
    pub fn set_line_wrap(&mut self, wrap: bool) {
        if self.line_wrap == wrap {
            return;
        }
        self.line_wrap = wrap;
        self.first_visible_line = 0;
        self.rows_cache.borrow_mut().take();
        self.base.request_redraw();
    }

    /// The text painted when the document is empty.
    pub fn placeholder_text(&self) -> &str {
        &self.placeholder_text
    }

    /// Sets the placeholder text.
    pub fn set_placeholder_text(&mut self, text: String) {
        if self.placeholder_text == text {
            return;
        }
        self.placeholder_text = text;
        self.base.request_redraw();
    }

    /// Applies `format` to the selection, or to text typed next when nothing is selected.
    ///
    /// The format is stored as a span over the selected range; spans are resolved last-wins, so a
    /// later call can restyle a range it previously covered. With a bare caret the format is kept
    /// as the typing format and stamped onto the next inserted run instead of changing anything
    /// already in the document.
    pub fn apply_char_format(&mut self, format: CharFormat) {
        if self.read_only {
            return;
        }
        let Some((start, end)) = self.selection.filter(|(start, end)| start != end) else {
            self.typing_format = Some(format);
            return;
        };
        let len = self.text.len();
        let (lo, hi) = if start < end { (start, end) } else { (end, start) };
        let lo = floor_char_boundary(&self.text, lo.min(len));
        let hi = floor_char_boundary(&self.text, hi.min(len));
        if lo >= hi {
            self.typing_format = Some(format);
            return;
        }
        let before = self.spans.clone();
        self.spans.push(TextSpan { range: lo..hi, format });
        let after = self.spans.clone();
        *self.spans_target.borrow_mut() = after.clone();
        self.undo_stack.push(Box::new(RichFormatCommand::new(
            self.spans_target.clone(),
            before,
            after,
        )));
        self.refresh_history_capabilities();
        self.base.request_redraw();
    }

    /// The width a display row has for text, after the field's padding.
    fn content_width(&self) -> f32 {
        self.geometry().width.saturating_sub(8).max(1) as f32
    }

    /// The face a run at `offset` is painted with, after its span's attributes are applied.
    fn face_at(&self, offset: usize) -> Font {
        let format = self.format_at(offset);
        let mut face = effective_font(self.style()).clone();
        if let Some(family) = format.font_family {
            face = face.with_family(family);
        }
        if let Some(size) = format.font_size {
            face = face.with_size(size as f32);
        }
        if format.bold {
            face = face.with_bold(true);
        }
        if format.italic {
            face = face.with_italic(true);
        }
        face
    }

    /// The byte ranges of the rows the paint and hit test share.
    ///
    /// With wrapping off this is one row per logical line; with it on, a long line contributes as
    /// many rows as it takes to fit the interior width. Deriving both readers from this one table
    /// is what keeps a click on the row it was painted on.
    fn visual_rows(&self) -> Rc<Vec<(usize, usize)>> {
        let rect = self.geometry();
        let width = rect.width;
        let font = effective_font(self.style()).clone();
        if let Some(cache) = self.rows_cache.borrow().as_ref() {
            if cache.revision == self.revision
                && cache.spans_revision == self.spans_revision
                && cache.width == width
                && cache.line_wrap == self.line_wrap
                && cache.font == font
            {
                return Rc::clone(&cache.rows);
            }
        }
        let mut rows = Vec::new();
        let mut line_start = 0usize;
        for line in self.text.split('\n') {
            let line_end = line_start + line.len();
            // A trailing carriage return (from CRLF) is invisible and was never painted by
            // `.lines()`, so excluding it keeps this table's rows the same spans the old paint used.
            let content = line.strip_suffix('\r').unwrap_or(line);
            let content_end = line_start + content.len();
            if !self.line_wrap || content.is_empty() {
                rows.push((line_start, content_end));
            } else {
                let limit = self.content_width();
                let mut row_start = line_start;
                let mut width = 0.0f32;
                let mut glyph = [0u8; 4];
                for (index, ch) in content.char_indices() {
                    let face = self.face_at(line_start + index);
                    let advance =
                        estimate_text_width(ch.encode_utf8(&mut glyph), &face, 1.0) as f32;
                    if width > 0.0 && width + advance > limit {
                        rows.push((row_start, line_start + index));
                        row_start = line_start + index;
                        width = 0.0;
                    }
                    width += advance;
                }
                rows.push((row_start, content_end));
            }
            line_start = line_end + 1;
        }
        let rows = Rc::new(rows);
        *self.rows_cache.borrow_mut() = Some(VisualRowsCache {
            revision: self.revision,
            spans_revision: self.spans_revision,
            width,
            line_wrap: self.line_wrap,
            font,
            rows: Rc::clone(&rows),
        });
        rows
    }

    /// Contiguous format runs over the document, cached by both revisions (I-P56).
    ///
    /// Built from span boundaries, so the painter sees one run per format change instead of
    /// probing every character.
    fn format_runs(&self) -> Rc<Vec<(usize, usize, CharFormat)>> {
        if let Some(cache) = self.format_cache.borrow().as_ref() {
            if cache.revision == self.revision && cache.spans_revision == self.spans_revision {
                return Rc::clone(&cache.runs);
            }
        }
        let len = self.text.len();
        let mut bounds = vec![0usize, len];
        for span in &self.spans {
            bounds.push(span.range.start.min(len));
            bounds.push(span.range.end.min(len));
        }
        bounds.sort_unstable();
        bounds.dedup();
        let window_count = bounds.len().saturating_sub(1);
        // Resolve the format of each window without probing every span per window.
        //
        // Spans are last-wins, so walking them from the newest to the oldest and filling only the
        // windows that are still unset gives every window the same answer the reverse scan did,
        // while each window is written at most once. The old loop scanned all spans for every
        // boundary pair, which is O(spans²) once a document carries many styled runs (I-009).
        let mut owners: Vec<Option<usize>> = vec![None; window_count];
        let mut unfilled = window_count;
        for (index, span) in self.spans.iter().enumerate().rev() {
            if unfilled == 0 {
                break;
            }
            let start = span.range.start.min(len);
            let end = span.range.end.min(len);
            if start >= end {
                continue;
            }
            let first = bounds.partition_point(|bound| *bound < start);
            let stop = bounds.partition_point(|bound| *bound < end);
            for owner in owners.iter_mut().take(stop).skip(first) {
                if owner.is_none() {
                    *owner = Some(index);
                    unfilled -= 1;
                }
            }
        }
        let mut runs: Vec<(usize, usize, CharFormat)> = Vec::new();
        for (window, owner) in owners.iter().enumerate() {
            let (start, end) = (bounds[window], bounds[window + 1]);
            if start >= end {
                continue;
            }
            let format = owner
                .and_then(|index| self.spans.get(index))
                .map_or_else(CharFormat::default, |span| span.format.clone());
            if let Some(last) = runs.last_mut() {
                if last.1 == start && last.2 == format {
                    last.1 = end;
                    continue;
                }
            }
            runs.push((start, end, format));
        }
        let runs = Rc::new(runs);
        *self.format_cache.borrow_mut() = Some(FormatRunsCache {
            revision: self.revision,
            spans_revision: self.spans_revision,
            runs: Rc::clone(&runs),
        });
        runs
    }

    /// The byte offset of every logical line start, cached per revision (I-P56).
    fn line_starts(&self) -> Rc<Vec<usize>> {
        if let Some((revision, starts)) = self.line_starts_cache.borrow().as_ref() {
            if *revision == self.revision {
                return Rc::clone(starts);
            }
        }
        let mut starts = vec![0usize];
        for (index, ch) in self.text.char_indices() {
            if ch == '\n' {
                starts.push(index + 1);
            }
        }
        let starts = Rc::new(starts);
        *self.line_starts_cache.borrow_mut() = Some((self.revision, Rc::clone(&starts)));
        starts
    }

    /// The number of rows the current wrap layout paints.
    fn display_row_count(&self) -> usize {
        if self.line_wrap {
            self.visual_rows().len()
        } else {
            self.line_count()
        }
    }

    /// The first document line the viewport paints.
    pub fn first_visible_line(&self) -> usize {
        self.first_visible_line
    }

    /// Sets the first painted line, clamped to the document.
    pub fn set_first_visible_line(&mut self, line: usize) {
        let max = self.text.lines().count().saturating_sub(1);
        let line = line.min(max);
        if self.first_visible_line == line {
            return;
        }
        self.first_visible_line = line;
        self.base.request_redraw();
    }

    /// The document's lines, as the painter and the hit test both count them.
    fn line_count(&self) -> usize {
        self.text.lines().count().max(1)
    }

    /// How many whole lines fit in the interior at the current font.
    fn visible_line_count(&self) -> usize {
        // The strip, when shown, is not document space: counting it as rows would let the last
        // document line scroll under the toolbar.
        let rect = self.body_rect();
        let line_height = effective_font(self.style()).effective_line_height().max(1.0) as i32;
        let usable = (rect.height as i32 - 8).max(line_height);
        (usable / line_height).max(1) as usize
    }

    /// Scrolls by `lines` document rows toward the end of the value.
    fn scroll_lines(&mut self, lines: i32) -> bool {
        if lines == 0 {
            return false;
        }
        let max_first = self.display_row_count().saturating_sub(self.visible_line_count());
        let next =
            (self.first_visible_line as i64 + lines as i64).clamp(0, max_first as i64) as usize;
        if next == self.first_visible_line {
            return false;
        }
        self.first_visible_line = next;
        true
    }

    /// Scrolls the viewport the minimum amount that brings `offset`'s line into view.
    fn scroll_caret_into_view(&mut self) {
        let row = if self.line_wrap {
            let rows = self.visual_rows();
            rows.iter()
                .position(|(_, end)| *end >= self.extend_caret)
                .unwrap_or_else(|| rows.len().saturating_sub(1))
        } else {
            match self.byte_offset_to_line_col(self.extend_caret) {
                Some((line, _)) => line,
                None => return,
            }
        };
        let visible = self.visible_line_count();
        if row < self.first_visible_line {
            self.first_visible_line = row;
        } else if row >= self.first_visible_line + visible {
            self.first_visible_line = row + 1 - visible;
        }
    }

    /// Copies the selected text to the platform clipboard, returning it.
    #[cfg(not(alloc_frugal))]
    fn copy_selection_to_clipboard(&self) -> Option<String> {
        let (start, end) = self.selection?;
        if start == end {
            return None;
        }
        let (lo, hi) = if start < end { (start, end) } else { (end, start) };
        let lo = floor_char_boundary(&self.text, lo.min(self.text.len()));
        let hi = floor_char_boundary(&self.text, hi.min(self.text.len()));
        let selected = self.text[lo..hi].to_string();
        crate::set_clipboard_text(&selected);
        Some(selected)
    }

    /// The allocation-frugal build has no clipboard integration.
    #[cfg(alloc_frugal)]
    fn copy_selection_to_clipboard(&self) -> Option<String> {
        None
    }

    /// Inserts the platform clipboard's text at the caret.
    #[cfg(not(alloc_frugal))]
    fn paste_from_clipboard(&mut self) {
        let text = crate::get_clipboard_text();
        if !text.is_empty() {
            self.insert_committed_text(&text);
        }
    }

    /// The allocation-frugal build has no clipboard integration.
    #[cfg(alloc_frugal)]
    fn paste_from_clipboard(&mut self) {}

    /// Inserts committed text at the caret, replacing the selection when one is active
    /// (D09-INPUT-01).
    ///
    /// This is the single editing entry point for text that came from the platform rather than a
    /// single key: `Event::TextInput`/`Event::ImeCommit` route here, and the `KeyPress` printable
    /// arm calls it too, so selection replacement, the undo push, `text_changed` and
    /// `cursor_position_changed` are implemented once. Control characters are dropped because a
    /// stray one must not enter the document as a non-printing byte.
    pub fn insert_committed_text(&mut self, text: &str) {
        if self.read_only {
            return;
        }
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
            return;
        }
        // The insertion point is the caret end of the range, which is where a user typing sees the
        // next character land. A non-empty selection is replaced rather than appended to.
        let caret = self.extend_caret.min(self.text.len());
        let (start, end) = match self.selection {
            Some((a, b)) => {
                let lo = a.min(b).min(self.text.len());
                let hi = a.max(b).min(self.text.len());
                (floor_char_boundary(&self.text, lo), floor_char_boundary(&self.text, hi))
            }
            None => {
                (floor_char_boundary(&self.text, caret), floor_char_boundary(&self.text, caret))
            }
        };
        // The splice is applied in place and recorded as a delta; an ordinary typed run extends
        // the previous typing step (I-P55).
        self.apply_splice(start, end - start, &filtered, true);
        let new_caret = (start + filtered.len()).min(self.text.len());
        // Stamp the run with the format a bare caret asked for. Insertion is the only moment the
        // range is known, and the splice leaves existing spans aligned.
        if let Some(format) = self.typing_format.clone() {
            if start < new_caret {
                self.spans.push(TextSpan { range: start..new_caret, format });
                self.spans_revision = self.spans_revision.wrapping_add(1);
            }
        }
        self.selection = Some((new_caret, new_caret));
        self.extend_caret = new_caret;
        self.cursor_position_changed.emit(new_caret);
        self.base.request_redraw();
    }

    /// Steps back one text change and returns `true`, or `false` when there is
    /// nothing to undo.
    ///
    /// Replaying history emits `text_changed` but does not consult the read-only
    /// flag, so an undo can alter the text of a read-only editor. No undo entry
    /// is created for the replay.
    pub fn undo(&mut self) -> bool {
        if self.undo_stack.undo().is_err() {
            return false;
        }
        self.restore_history_text();
        self.refresh_history_capabilities();
        true
    }

    /// Steps forward one undone change and returns `true`, or `false` when there
    /// is nothing to redo. Signal behaviour matches [`RichEdit::undo`], including
    /// the ignored read-only flag.
    pub fn redo(&mut self) -> bool {
        if self.undo_stack.redo().is_err() {
            return false;
        }
        self.restore_history_text();
        self.refresh_history_capabilities();
        true
    }

    /// Returns `true` if [`RichEdit::undo`] would change the text.
    pub fn can_undo(&self) -> bool {
        self.undo_stack.can_undo()
    }
    /// Returns `true` if [`RichEdit::redo`] would change the text.
    pub fn can_redo(&self) -> bool {
        self.undo_stack.can_redo()
    }

    /// Announces undo/redo availability after a history mutation.
    ///
    /// The signals are edge-triggered: a typed run that extends one undo step still leaves the
    /// availability at `true`, so re-announcing it on every keystroke would make a subscriber's
    /// enable state flicker for no change of fact.
    fn refresh_history_capabilities(&mut self) {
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
        let text = self.history_target.borrow().clone();
        self.restoring_history = true;
        self.text = text;
        // A formatting command has already written the span list it wants restored (I-016).
        // Otherwise keep the existing behaviour: the current spans are clamped to the replayed
        // document, which is what a text undo could always do.
        self.spans = self.spans_target.borrow().clone();
        self.revision = self.revision.wrapping_add(1);
        self.clamp_spans();
        *self.spans_target.borrow_mut() = self.spans.clone();
        self.typing_run = None;
        let caret = self.extend_caret.min(self.text.len());
        self.selection = Some((caret, caret));
        self.restoring_history = false;
        self.text_changed.emit_lazy(|| self.text.clone());
        self.cursor_position_changed.emit(caret);
        // I-P57: keep the viewport on the caret after a history replay instead of jumping to the
        // document's first line.
        self.scroll_caret_into_view();
        self.base.request_redraw();
    }
    /// Returns current selection range.
    pub fn selection(&self) -> Option<(usize, usize)> {
        self.selection
    }
    /// Sets selection range.
    ///
    /// The caret is left at `end`, so a following `Shift`-movement extends from `start` — the
    /// convention every other control in the crate has, and the one a caller writing
    /// `set_selection(0, 5)` then pressing Shift+Left expects.
    pub fn set_selection(&mut self, start: usize, end: usize) {
        if self.read_only {
            return;
        }
        self.typing_run = None;
        let start = start.min(self.text.len());
        let end = end.min(self.text.len());
        self.extend_caret = end;
        if self.selection == Some((start, end)) {
            return;
        }
        self.selection = Some((start, end));
        self.selection_changed.emit(self.selection);
        self.base.request_redraw();
    }

    // ── FindReplaceBar wiring (W5-12) ──

    /// Attaches the shared find/replace strip to this editor.
    ///
    /// Rich text was the one long-document editor with no find surface: `TextEdit` and `TextArea`
    /// both consume this bar, and a rich document needs the same strip. The four intents are
    /// queued and applied by [`Self::poll_find_replace_bar`], so a strip click reaches the
    /// document on the next frame. Attaching replaces any previous bar.
    ///
    /// Matching is **literal**: the crate has no regular-expression engine, so the bar's
    /// `use_regex` flag is a host concern (the same boundary `TextEdit` documents).
    /// `match_case` is honoured.
    #[cfg(full_widgets)]
    pub fn attach_find_replace_bar(&mut self, bar: &crate::widget::companions::FindReplaceBar) {
        let intents = Arc::new(Mutex::new(Vec::new()));
        let scope = ConnectionScope::new();
        let redraw = self.base.redraw_requested_signal().clone();

        let sink = Arc::clone(&intents);
        let request_redraw = redraw.clone();
        bar.find_next.connect_scoped(&scope, move || {
            lock(&sink).push(FindRequest::Next);
            request_redraw.emit();
        });
        let sink = Arc::clone(&intents);
        let request_redraw = redraw.clone();
        bar.find_previous.connect_scoped(&scope, move || {
            lock(&sink).push(FindRequest::Previous);
            request_redraw.emit();
        });
        let sink = Arc::clone(&intents);
        let request_redraw = redraw.clone();
        bar.replace_one.connect_scoped(&scope, move || {
            lock(&sink).push(FindRequest::ReplaceOne);
            request_redraw.emit();
        });
        let sink = Arc::clone(&intents);
        bar.replace_all.connect_scoped(&scope, move || {
            lock(&sink).push(FindRequest::ReplaceAll);
            redraw.emit();
        });

        let (matches, bar_redraw) = bar.match_counts_handle();
        self.find_replace_bar = Some(FindReplaceBinding {
            intents,
            context: bar.context_handle(),
            matches,
            redraw: bar_redraw,
            _scope: scope,
        });
        // Adopt the bar's current query now, so its counter starts in step with the document.
        let (query, _replacement, match_case, _use_regex) = self.find_replace_context();
        self.report_find_replace_matches(&query, match_case);
        self.base.request_redraw();
    }

    /// Stops following the attached find/replace bar; the last reported counts stay.
    #[cfg(full_widgets)]
    pub fn detach_find_replace_bar(&mut self) {
        if self.find_replace_bar.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`crate::widget::companions::FindReplaceBar`] is attached.
    #[cfg(full_widgets)]
    pub fn is_find_replace_bar_attached(&self) -> bool {
        self.find_replace_bar.is_some()
    }

    /// Applies every find/replace intent reported since the last poll.
    ///
    /// Called from `draw` and `handle_event`, so a strip click reaches the document on the next
    /// frame or interaction. Returns whether the document or the selection moved.
    #[cfg(full_widgets)]
    pub fn poll_find_replace_bar(&mut self) -> bool {
        let Some(binding) = self.find_replace_bar.as_ref() else {
            return false;
        };
        let intents: Vec<FindRequest> = {
            let mut guard = lock(&binding.intents);
            core::mem::take(&mut *guard)
        };
        if intents.is_empty() {
            return false;
        }
        let (query, replacement, match_case, _use_regex) = self.find_replace_context();
        let mut applied = false;
        for intent in intents {
            applied |= match intent {
                FindRequest::Next => self.find_replace_step(&query, match_case, true),
                FindRequest::Previous => self.find_replace_step(&query, match_case, false),
                FindRequest::ReplaceOne => self.find_replace_one(&query, &replacement, match_case),
                FindRequest::ReplaceAll => self.find_replace_all(&query, &replacement, match_case),
            };
        }
        applied
    }

    /// The attached bar's `(query, replacement, match_case, use_regex)`, or empty defaults.
    #[cfg(full_widgets)]
    fn find_replace_context(&self) -> (String, String, bool, bool) {
        match self.find_replace_bar.as_ref() {
            Some(binding) => lock(&binding.context).clone(),
            None => (String::new(), String::new(), false, false),
        }
    }

    /// Moves the selection to the next or previous match, wrapping at the document ends.
    #[cfg(full_widgets)]
    fn find_replace_step(&mut self, query: &str, match_case: bool, forward: bool) -> bool {
        if query.is_empty() {
            self.write_find_replace_counts(0, 0);
            return false;
        }
        let matches = self.find_replace_matches(query, match_case);
        if matches.is_empty() {
            self.write_find_replace_counts(0, 0);
            return false;
        }
        let from =
            self.selection.map(|(start, end)| if forward { end } else { start }).unwrap_or(0);
        let index = if forward {
            matches.iter().position(|&(start, _)| start >= from).unwrap_or(0)
        } else {
            matches.iter().rposition(|&(_, end)| end <= from).unwrap_or(matches.len() - 1)
        };
        let (start, end) = matches[index];
        self.set_selection(start, end);
        self.write_find_replace_counts(matches.len(), index);
        true
    }

    /// Replaces the current match, or the next one when the selection is not a match.
    #[cfg(full_widgets)]
    fn find_replace_one(&mut self, query: &str, replacement: &str, match_case: bool) -> bool {
        if self.read_only || query.is_empty() {
            self.report_find_replace_matches(query, match_case);
            return false;
        }
        let matches = self.find_replace_matches(query, match_case);
        if matches.is_empty() {
            self.write_find_replace_counts(0, 0);
            return false;
        }
        let target = self.selection.filter(|range| matches.contains(range)).or_else(|| {
            let from = self.selection.map_or(0, |(_, end)| end);
            matches
                .iter()
                .copied()
                .find(|&(start, _)| start >= from)
                .or_else(|| matches.first().copied())
        });
        let Some((start, end)) = target else {
            self.write_find_replace_counts(matches.len(), 0);
            return false;
        };
        self.set_selection(start, end);
        let before = self.text.clone();
        self.apply_splice(start, end - start, replacement, false);
        let changed = self.text != before;
        self.report_find_replace_matches(query, match_case);
        changed
    }

    /// Replaces every match in one edit, which is one undo step through the editor's own path.
    #[cfg(full_widgets)]
    fn find_replace_all(&mut self, query: &str, replacement: &str, match_case: bool) -> bool {
        if self.read_only || query.is_empty() {
            self.report_find_replace_matches(query, match_case);
            return false;
        }
        let matches = self.find_replace_matches(query, match_case);
        if matches.is_empty() {
            self.write_find_replace_counts(0, 0);
            return false;
        }
        let mut next = String::with_capacity(self.text.len());
        let mut consumed = 0usize;
        for &(start, end) in &matches {
            next.push_str(&self.text[consumed..start]);
            next.push_str(replacement);
            consumed = end;
        }
        next.push_str(&self.text[consumed..]);
        let before = self.text.clone();
        self.set_text(next);
        let changed = self.text != before;
        self.report_find_replace_matches(query, match_case);
        changed
    }

    /// Counts the matches of `query` and writes `(total, current)` into the attached bar.
    #[cfg(full_widgets)]
    fn report_find_replace_matches(&self, query: &str, match_case: bool) {
        let matches = self.find_replace_matches(query, match_case);
        let anchor = self.selection.map_or(0, |(start, _)| start);
        let current = matches.iter().position(|&(start, _)| start >= anchor).unwrap_or(0);
        self.write_find_replace_counts(matches.len(), current);
    }

    /// Writes `(total, current)` to the attached bar when it changed.
    #[cfg(full_widgets)]
    fn write_find_replace_counts(&self, total: usize, current: usize) {
        let Some(binding) = self.find_replace_bar.as_ref() else {
            return;
        };
        let current = if total == 0 { 0 } else { current.min(total - 1) };
        {
            let mut guard = lock(&binding.matches);
            if *guard == (total, current) {
                return;
            }
            *guard = (total, current);
        }
        binding.redraw.emit();
    }

    /// Every non-overlapping literal match of `query`, as ordered `(start, end)` byte ranges.
    #[cfg(full_widgets)]
    fn find_replace_matches(&self, query: &str, match_case: bool) -> Vec<(usize, usize)> {
        let mut matches = Vec::new();
        if query.is_empty() {
            return matches;
        }
        let mut start = 0usize;
        while start < self.text.len() {
            if let Some(end) = match_query_at(&self.text, start, query, match_case) {
                matches.push((start, end));
                start = end;
            } else {
                match self.text[start..].chars().next() {
                    Some(ch) => start += ch.len_utf8(),
                    None => break,
                }
            }
        }
        matches
    }
    /// The byte offset a point falls on, resolved against the laid-out lines.
    ///
    /// # How a point becomes an offset
    ///
    /// The line is whichever row `y` lands in, using the same `line_height` and origin the paint path
    /// uses; the within-line offset then comes from [`Self::byte_offset_at_x`], which measures with
    /// the renderer's own width model. Deriving the row from a second layout would let a click land
    /// on a different line than the one drawn there.
    pub fn byte_offset_at_point(&self, pos: crate::core::Point) -> usize {
        // Hit testing and painting must agree about where the document starts, so the strip is
        // subtracted from the same box the painter uses.
        let rect = self.body_rect();
        let padding = 4;
        let font = effective_font(self.style());
        let line_height = font.effective_line_height().max(1.0) as i32;
        let first_line_y = rect.y + padding + line_height;
        let row =
            self.first_visible_line + ((pos.y - first_line_y).max(0) / line_height.max(1)) as usize;

        // Walk the same row table the paint path uses, so a click resolves to the row that was
        // drawn under it — including across a soft-wrapped line.
        let rows = self.visual_rows();
        if let Some((start, end)) = rows.get(row).copied() {
            return start + self.byte_offset_at_x(&self.text[start..end], pos.x - rect.x);
        }
        // Below every row the value has (or an empty value): the caret belongs at the end.
        self.text.len()
    }

    /// Clears selection.
    pub fn clear_selection(&mut self) {
        self.typing_run = None;
        if self.selection.is_none() {
            return;
        }
        self.selection = None;
        self.selection_changed.emit(None);
        self.base.request_redraw();
    }

    /// Moves the caret to `target` (a byte offset), honouring the modifier keys held.
    ///
    /// # The single entry point for every keyboard movement
    ///
    /// Left, Right, Up, Down, Home and End all funnel through here, so "what Shift means" is written
    /// once (principle #101). Each of them used to carry its own `if *modifiers == 0` guard, which
    /// meant **Shift was silently ignored**: the arm did not run, and the probe showed
    /// `Shift+Right` leaving `Some((1, 1))` — the caret had moved and nothing was selected, so the
    /// key did something visible but not what it says.
    ///
    /// The two behaviours are:
    ///
    /// * **Shift** — extend: the caret moves to `target` while the anchor stays put, so the range
    ///   grows from where the gesture began.
    /// * **No modifier** — replace: the caret moves and the range collapses to zero width there,
    ///   which is this control's existing spelling for "just a caret" (see the module docs on why
    ///   `Some((n, n))` rather than `None`).
    ///
    /// # Why the anchor cannot be read back out of the range
    ///
    /// This control stores the range as an ordered pair, so which end is the *caret* is not
    /// recorded. [`Self::cursor_position`] answers `start`, which makes a live range `(0, 1)` look
    /// as though the caret were at 0 — so an implementation that derived the anchor from the caret
    /// picked the wrong end and the range collapsed on the second extension (observed: `(1, 1)` where
    /// `(0, 2)` was due). The moving end is therefore tracked in its own field
    /// (`Self::extend_caret`), which is set whenever the caret moves for any reason.
    ///
    /// `target` is clamped to the value and snapped to a character boundary, so an offset computed
    /// from a pixel can never leave the caret inside a multi-byte character.
    pub fn select_with_modifiers(&mut self, target: usize, modifiers: crate::shortcut::Modifiers) {
        let target = floor_char_boundary(&self.text, target.min(self.text.len()));
        self.typing_run = None;
        // Where the caret is **now**, before it moves. This is the anchor for an extension that has
        // no live range yet: the field is showing a bare caret, and a `Shift`-movement must grow a
        // range *from that caret*. Reading the anchor off `selection` instead would pick the new
        // target — a zero-width range carries no information about where the caret was — and the
        // first extension would select nothing (observed: `Some((1, 1))` for the first `Shift+Right`
        // on a caret at 0).
        let previous_caret = self.extend_caret.min(self.text.len());
        if modifiers.contains(crate::shortcut::Modifiers::SHIFT) {
            let anchor = match self.selection.filter(|(s, e)| s != e) {
                // A live range: the anchor is the end the caret is not at. `extend_caret` records
                // which end that is, which `selection` alone cannot tell (it stores an ordered pair,
                // and `cursor_position()` reports `start`).
                Some((start, end)) => {
                    if self.extend_caret == start {
                        end
                    } else {
                        start
                    }
                }
                // No live range: start one from where the caret already was.
                None => previous_caret,
            };
            let (start, end) = if anchor <= target { (anchor, target) } else { (target, anchor) };
            self.selection = Some((start, end));
        } else {
            // A plain movement collapses the range onto the new position.
            self.selection = Some((target, target));
        }
        self.extend_caret = target;
        self.cursor_position_changed.emit(target);
        self.selection_changed.emit(self.selection);
        self.scroll_caret_into_view();
        self.base.request_redraw();
    }

    /// The byte offset the horizontal coordinate `x` points at on `line`.
    ///
    /// # How a pixel becomes an offset
    ///
    /// The answer is found by walking the line's own characters and measuring the prefix, using
    /// `estimate_text_width` — the same model the
    /// paint path lays the ink out with and the caret is placed by. A division by an assumed advance
    /// would be a fourth copy of the width model, which is precisely the defect the caret's own docs
    /// record ("`col * 7`, with the comment rough char width").
    ///
    /// The result is a character boundary by construction, because it is only ever returned at one.
    pub fn byte_offset_at_x(&self, line: &str, x: i32) -> usize {
        let font = effective_font(self.style());
        let padding = 4;
        let target = (x - padding).max(0) as f32;
        // One accumulated prefix instead of re-measuring the whole prefix per character, which
        // was O(line²) for a click (I-P56).
        let mut best = 0usize;
        let mut prefix = 0.0f32;
        let mut glyph = [0u8; 4];
        for (index, ch) in line.char_indices() {
            let advance = estimate_text_width(ch.encode_utf8(&mut glyph), font, 1.0) as f32;
            if target < prefix + advance / 2.0 {
                break;
            }
            prefix += advance;
            best = index + ch.len_utf8();
        }
        best
    }
    /// Returns read-only state.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }
    /// Sets read-only state.
    pub fn set_read_only(&mut self, read_only: bool) {
        if self.read_only == read_only {
            return;
        }
        self.read_only = read_only;
        self.read_only_changed.emit(read_only);
        self.base.request_redraw();
    }
    /// Returns cursor position.
    pub fn cursor_position(&self) -> usize {
        self.selection.map_or(0, |(start, _)| start)
    }

    /// Converts a byte offset into (line_index, col_index).
    /// Returns `None` when the offset is at end of text.
    fn byte_offset_to_line_col(&self, offset: usize) -> Option<(usize, usize)> {
        if self.text.is_empty() {
            return Some((0, 0));
        }
        let offset = floor_char_boundary(&self.text, offset.min(self.text.len()));
        let starts = self.line_starts();
        // Binary search over the cached line starts instead of scanning the document (I-P56).
        let line = match starts.binary_search(&offset) {
            Ok(index) => index,
            Err(index) => index.saturating_sub(1),
        };
        let start = starts.get(line).copied().unwrap_or(0).min(offset);
        Some((line, self.text[start..offset].chars().count()))
    }

    /// Converts (line_index, col_index) back to a byte offset.
    fn line_col_to_byte_offset(&self, line: usize, col: usize) -> usize {
        let starts = self.line_starts();
        let Some(&start) = starts.get(line) else {
            return self.text.len();
        };
        let end =
            starts.get(line + 1).map(|next| next.saturating_sub(1)).unwrap_or(self.text.len());
        let end = end.min(self.text.len()).max(start);
        match self.text[start..end].char_indices().nth(col) {
            Some((index, _)) => start + index,
            None => end,
        }
    }
    /// Sets cursor position.
    pub fn set_cursor_position(&mut self, position: usize) {
        if self.read_only {
            return;
        }
        self.typing_run = None;
        let position = position.min(self.text.len());
        // I-P57: the caret's own end must move with a programmatic placement, or the paint and
        // the next edit keep using the old anchor.
        self.extend_caret = position;
        if self.selection == Some((position, position)) {
            return;
        }
        self.selection = Some((position, position));
        self.cursor_position_changed.emit(position);
        self.base.request_redraw();
    }

    /// Starts or updates an input-method composition without changing the document (IN2-04).
    ///
    /// The value must not change while the user is building a word: a `text_changed` per preedit
    /// keystroke would run a host's validation against text that was never committed. An empty
    /// string clears the composition, which is what an input method sends when it withdraws.
    pub fn set_composition(&mut self, preedit: &str) {
        let next = if preedit.is_empty() { None } else { Some(preedit.to_string()) };
        if self.composition == next {
            return;
        }
        self.composition = next;
        self.base.request_redraw();
    }

    /// The uncommitted composition, or `None` when no IME session is active.
    pub fn composition(&self) -> Option<&str> {
        self.composition.as_deref()
    }

    /// Whether an input-method composition is in progress.
    pub fn has_composition(&self) -> bool {
        self.composition.is_some()
    }
}
impl Widget for RichEdit {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// Escape has no local binding in a rich editor, so it bubbles to the enclosing container.
    fn accepts_event(&self, event: &Event) -> bool {
        !matches!(event, Event::KeyPress { key, .. } if *key == key_codes::ESCAPE)
    }

    // Trait-visible so a host holding `&mut dyn Widget` can advance the caret blink (X-003).
    fn tick(&mut self, delta_ms: u32) -> bool {
        RichEdit::tick(self, delta_ms)
    }

    fn is_animating(&self) -> bool {
        self.focused && !self.read_only
    }

    /// Reports the caret rectangle so an IME candidate window can anchor to it (X-001).
    fn input_method_query(&self) -> Option<crate::widget::widget_trait::InputMethodQuery> {
        if self.read_only {
            return None;
        }
        let body = self.body_rect();
        let font = effective_font(self.style());
        let line_height = font.effective_line_height().max(1.0) as i32;
        let padding = 2i32;
        let cursor = floor_char_boundary(&self.text, self.extend_caret.min(self.text.len()));
        let rows = self.visual_rows();
        let (row_index, row_start) = rows
            .iter()
            .enumerate()
            .find(|(_, (start, end))| cursor >= *start && cursor <= *end)
            .map(|(index, (start, _))| (index, *start))
            .unwrap_or_else(|| (rows.len().saturating_sub(1), self.text.len()));
        let advance =
            estimate_text_width(&self.text[row_start..cursor.max(row_start)], font, 1.0) as i32;
        let visible_row = row_index.saturating_sub(self.first_visible_line);
        let top = body.y + padding + line_height * visible_row as i32 + 2;
        Some(crate::widget::widget_trait::InputMethodQuery {
            caret_rect: Rect::new(
                body.x + padding + advance,
                top,
                1,
                (line_height - 2).max(1) as u32,
            ),
            caret_byte: Some(cursor),
        })
    }

    /// A document asks for the width of its widest line and the height of its rows.
    ///
    /// The editor used to fall back to whatever default the trait supplied, which ignored the
    /// value entirely. Measuring with the same effective font the paint uses keeps the hint and
    /// the ink in step, and the row count follows the wrap mode so a wrapped document asks for the
    /// height it actually paints. An enabled formatting strip adds its own height on top, which
    /// is zero in the default (strip-less) configuration.
    fn size_hint(&self) -> Size {
        let font = effective_font(self.style());
        let width = self
            .text
            .lines()
            .map(|line| estimate_text_width(line, font, 1.0) as f32)
            .fold(0.0f32, f32::max);
        let line_height = font.effective_line_height().max(1.0);
        let height = self.display_row_count() as f32 * line_height;
        let strip = if self.format_toolbar.is_some() { FORMAT_TOOLBAR_HEIGHT } else { 0 };
        Size::new((width + 16.0).max(120.0) as u32, ((height + 12.0).max(60.0) as u32) + strip)
    }

    /// A rich document's floor is one line plus the optional format strip, not the whole
    /// document's measured height (W5-41).
    fn minimum_size_hint(&self) -> Size {
        let strip = if self.format_toolbar.is_some() { FORMAT_TOOLBAR_HEIGHT } else { 0 };
        Size::new(
            crate::widget::metrics::dimensions::TEXT_FIELD_MIN_WIDTH,
            crate::widget::metrics::dimensions::TEXT_EDIT_DEFAULT_HEIGHT + strip,
        )
    }

    /// A rich editor absorbs the free room on the parent's major axis (W5-41).
    fn default_layout_params(&self) -> crate::layout::LayoutParams {
        crate::layout::LayoutParams::filled()
    }

    /// Lays the control out and keeps the hosted strip's hit-test box on its rectangle.
    fn set_geometry(&mut self, geometry: Rect) {
        self.base.set_geometry(geometry);
        self.sync_format_strip_bounds();
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why the field is named per arm
    ///
    /// The published name and the Rust field name are not always the same (`find_next` is backed by
    /// `find_next_signal`, `dismissed` by a `Signal1<()>` field). `connect_event` validates a name
    /// against the capability table and registers a hub slot; only `event_signal_dyn` joins that
    /// name to the signal the control actually **emits**. A wrong arm is worse than no arm, because
    /// it reports a wire as live and never fires it, so each field is named explicitly here rather
    /// than derived from the published name.
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        match name {
            "text_changed" => {
                Some(EventSignalRef::mapped("text_changed", &self.text_changed, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "selection_changed" => {
                Some(EventSignalRef::mapped("selection_changed", &self.selection_changed, |v| {
                    // The declared shape is `OptionalTuple2` of `UInt`, so a present selection is a
                    // real `(start, end)` pair of offsets and a cleared one is `Null` — not a
                    // `Debug` string that a subscriber cannot read as numbers.
                    match v {
                        Some((start, end)) => CapabilityValue::Tuple(crate::compat::Vec::from([
                            CapabilityValue::UInt(*start as u64),
                            CapabilityValue::UInt(*end as u64),
                        ])),
                        None => CapabilityValue::Null,
                    }
                }))
            }
            "cursor_position_changed" => Some(EventSignalRef::mapped(
                "cursor_position_changed",
                &self.cursor_position_changed,
                |v| CapabilityValue::UInt(*v as u64),
            )),
            "editing_finished" => {
                Some(EventSignalRef::unit("editing_finished", &self.editing_finished))
            }
            "read_only_changed" => {
                Some(EventSignalRef::mapped("read_only_changed", &self.read_only_changed, |v| {
                    CapabilityValue::Bool(*v)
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

/// `RichEdit`'s property contract.
///
/// `WidgetKind::RichEdit` is the kind the capability layer pairs with the
/// [`CodeEditor`](crate::widget::CodeEditor) control
/// (`capability::properties::code_editor_capability`), so the `RichEdit` arm of
/// the old centralised dispatch was answered by `CodeEditor`, not by this widget.
/// The trait impl therefore lives beside `CodeEditor` in its own file; this widget
/// declares that it has no properties of its own rather than claiming another
/// control's, which is the honest answer the property layer asks for.
impl WidgetProperties for RichEdit {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "text" => Ok(CapabilityValue::String(self.text().to_string())),
            "line_count" => Ok(CapabilityValue::UInt(self.text().lines().count() as u64)),
            "read_only" => Ok(CapabilityValue::Bool(self.read_only)),
            "line_wrap" => Ok(CapabilityValue::Bool(self.line_wrap)),
            "placeholder_text" => Ok(CapabilityValue::String(self.placeholder_text.clone())),
            // The caret and the live range, published the way the rest of the text family publishes
            // them (IN2-05): `cursor_position` is the caret byte offset and `selection` is the
            // `"start,end"` pair (API-03), or `Null` when no range is live.
            "cursor_position" => Ok(CapabilityValue::UInt(self.cursor_position() as u64)),
            "selection" => Ok(match self.selection.filter(|(start, end)| start != end) {
                Some((start, end)) => {
                    CapabilityValue::String(crate::compat::format!("{start},{end}"))
                }
                None => CapabilityValue::Null,
            }),
            "first_visible_line" => Ok(CapabilityValue::UInt(self.first_visible_line() as u64)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "text" => {
                self.set_text(expect_string(value)?);
                Ok(())
            }
            "read_only" => {
                // I-109: route through the setter, so the property and method entry points emit
                // the same `read_only_changed` signal.
                self.set_read_only(expect_bool(value)?);
                Ok(())
            }
            "line_wrap" => {
                self.set_line_wrap(expect_bool(value)?);
                Ok(())
            }
            "placeholder_text" => {
                self.set_placeholder_text(expect_string(value)?);
                Ok(())
            }
            "cursor_position" => {
                match value {
                    // The declared kind is `UInt`; a larger offset cannot be a byte index on any
                    // target this crate builds for, so it is refused rather than truncated.
                    CapabilityValue::UInt(position) => {
                        let position = usize::try_from(position)
                            .map_err(|_| CapabilityAccessError::OutOfRange)?;
                        self.set_cursor_position(position);
                        Ok(())
                    }
                    _ => Err(CapabilityAccessError::TypeMismatch),
                }
            }
            "selection" => {
                // `Null` is the getter's "no range" answer and the declared default, so the write
                // back round trip accepts it by clearing the range (API-03).
                if matches!(value, CapabilityValue::Null) {
                    self.clear_selection();
                    return Ok(());
                }
                let (start, end) = expect_selection_range(value)?;
                let len = self.text.len();
                let start = floor_char_boundary(&self.text, start.min(len));
                let end = floor_char_boundary(&self.text, end.min(len));
                // The caret is the moving end; installing it first keeps `extend_caret` in step,
                // and the anchor is then a live range. The final notification announces the pair
                // exactly as a keyboard movement would (IN2-05).
                self.set_cursor_position(end);
                self.set_selection(start, end);
                self.cursor_position_changed.emit(end);
                self.base.request_redraw();
                Ok(())
            }
            // Derived from the document body.
            "line_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            "first_visible_line" => {
                self.set_first_visible_line(crate::widget::capability::coercion::expect_usize(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "text",
            "line_count",
            "read_only",
            "line_wrap",
            "placeholder_text",
            "cursor_position",
            "selection",
            "first_visible_line",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `rich_edit` publishes.
    ///
    /// `set_text` assigns the document body and needs a payload, so it is answered
    /// through the property route — the capability publishes no zero-argument action.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "set_text" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}
impl Draw for RichEdit {
    fn draw(&mut self, context: &mut RenderContext) {
        self.apply_text_target_edits();
        // Apply an attached find/replace bar's intents before the frame is painted, so a strip
        // click moves the selection on the next frame (W5-12).
        #[cfg(full_widgets)]
        self.poll_find_replace_bar();
        let rect = self.base.geometry();
        use crate::core::Color;

        // Chrome colours resolve the explicit style first, then the theme's resolved style for
        // this control, and only then fall back to a literal. Every colour below used to be a
        // literal, so a light/dark switch left the page, its border, its text and its cursor
        // unchanged — the rendering census reported the control as theme-blind.
        //
        // The theme read is a separate manager lock, taken and released inside
        // `resolved_theme_style`, so it is not held across the draw — the global manager's mutex
        // is not re-entrant.
        let style = self.base.style();
        // The fallback name matters: the role table is keyed on **role** names, so `rich_edit`
        // (the factory name) is not in it and would classify as `Surface`, i.e. the window fill.
        // `richedit` is, and resolves to the editable interior plus the theme's foreground.
        let theme = crate::style::resolved_theme_style_shared("rich_edit")
            .or_else(|| crate::style::resolved_theme_style_shared("richedit"));
        // The window fill, read from the shared palette snapshot, so no manager guard is held
        // while anything else touches the theme.
        let window_fill =
            crate::style::palette_shared().map(|colors| colors.background).unwrap_or(Color::WHITE);
        let paper_from_theme =
            theme.as_ref().and_then(|t| t.background_color).unwrap_or(Color::rgb(255, 255, 255));
        // The filter is on the **resolved** value, not only on the theme's: a control absent from
        // the role table resolves its background to the window fill, and `text_edit`/`rich_edit`
        // are exactly those controls, so letting that value through would paint the document in
        // the window's own colour — invisible on screen. A caller's own colour still wins.
        let paper = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => paper_from_theme,
        };
        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::BLACK);
        // The border is one step from the page toward the ink, and a read-only document is
        // recessed a further step so the two states stay distinguishable on either appearance.
        let border = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .unwrap_or_else(|| paper.blend(&ink, 0.28));
        // The selection band is a step from the page toward the accent — visible on both appearances
        // and distinct from the caret, which is the accent at full strength.
        let selection_fill = crate::style::semantic_color(crate::style::SemanticColor::Info)
            .unwrap_or(ink)
            .blend(&paper, 0.65);

        // Draw background
        context.face_with_gradient_corners(
            rect,
            paper,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        // Draw border (rounded with the fill, so the corners are not cut open)
        crate::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            if self.read_only { border.blend(&paper, 0.50) } else { border },
            1,
        );
        // Draw text content — all lines. I-P57: the row height comes from the font the ink is
        // actually drawn with, not a hardcoded 16 that disagreed with `size_hint`.
        //
        // The formatting strip (COMP-C05), when enabled, is painted into the top of the box and
        // the document body starts below it. With no strip the body **is** `rect`, which is what
        // keeps this control's default paint identical to the strip-less editor.
        if self.format_toolbar.is_some() {
            // Read the caret's format and the strip box **before** borrowing the toolbar
            // mutably: both readers borrow the editor, and the toolbar lives inside it.
            let format = self.cursor_format();
            let strip_bounds =
                Rect::new(rect.x, rect.y, rect.width, FORMAT_TOOLBAR_HEIGHT.min(rect.height));
            // Keep the toolbar's highlight on the caret's real format, and its hit-test box on
            // the strip rectangle, before it paints.
            if let Some(toolbar) = self.format_toolbar.as_mut() {
                toolbar.set_active_format(format);
                toolbar.set_bounds(strip_bounds);
                toolbar.draw(context);
            }
        }
        let body = self.body_rect();
        let font = effective_font(self.style());
        let line_height = font.effective_line_height().max(1.0) as i32;
        let padding = 2i32;
        // I-P57: the caret is the *moving* end of the range, not the range's lower bound.
        let cursor_before = self.extend_caret.min(self.text.len());

        // The selection highlight is drawn as a background band **before** the ink, so the text
        // stays legible on top of it.
        //
        // # The gap this closes (BLUE24 §12 U-4)
        //
        // The control has published `selection()` / `set_selection()` / `clear_selection()` since it
        // was written, and drew **nothing** for them: a caller could select a range and the only
        // visible feedback was a caret at one end. A selection model with no rendering is the
        // "mechanism built, port not opened" shape this whole plan is about.
        //
        // The band's two edges are measured with the same `estimate_text_width` the caret uses, so
        // highlighting a range cancels exactly to the caret at either end. Computing them `col * 7`
        // apart would have reproduced the caret defect twice more. A reordered (RTL) row maps both
        // edges through the visual order, so the band lands on the glyphs it covers rather than on
        // the logical span's mirrors (W6-21).
        //
        // The rows come from `visual_rows`, the same table the hit test reads, so a soft-wrapped
        // line is highlighted and clicked on the row it was painted on.
        let selection = self.selection.filter(|(start, end)| start != end);
        let rows = self.visual_rows();
        // I-P57: a long unwrapped row must not paint over the border or its neighbours.
        context.push_clip(
            body.x + padding,
            body.y + padding,
            body.width.saturating_sub(padding as u32 * 2),
            body.height.saturating_sub(padding as u32 * 2),
        );
        // An empty document still shows a caret and its placeholder.
        if self.text.is_empty() && !self.placeholder_text.is_empty() {
            context.draw_text(
                crate::core::Point::new(body.x + padding, body.y + padding + line_height),
                &self.placeholder_text,
                font,
                ink.blend(&paper, 0.45),
                HorizontalAlignment::Left,
            );
        }
        for (row_idx, (row_start, row_end)) in rows.iter().copied().enumerate() {
            // The viewport starts at `first_visible_line`; rows above it are skipped without
            // consuming a row of the paint grid, which is what makes the scroll offset real.
            if row_idx < self.first_visible_line {
                continue;
            }
            let line_y =
                body.y + padding + line_height * ((row_idx - self.first_visible_line) as i32 + 1);
            if line_y > body.y + body.height as i32 {
                break;
            }
            let row_text = &self.text[row_start..row_end];
            if let Some((start, end)) = selection {
                // Clamp the selection to this row, so a range spanning several rows highlights
                // each of them only over its own part. The offsets are byte indices and
                // `set_selection` only clamps them to the value's length, so each is floored to a
                // character boundary before slicing (a mid-character slice would panic).
                let from = (start.max(row_start).min(row_end) - row_start).min(row_text.len());
                let to = (end.max(row_start).min(row_end) - row_start).min(row_text.len());
                let from = floor_char_boundary(row_text, from);
                let to = floor_char_boundary(row_text, to);
                if from < to {
                    let (advance, width) = visual_selection_band(row_text, font, from, to)
                        .unwrap_or_else(|| {
                            (
                                estimate_text_width(&row_text[..from], font, 1.0) as i32,
                                estimate_text_width(&row_text[from..to], font, 1.0),
                            )
                        });
                    let left = rect.x + padding + advance;
                    context.fill_rect(
                        crate::core::Rect::new(
                            left,
                            line_y - line_height + 2,
                            width,
                            line_height as u32,
                        ),
                        selection_fill,
                    );
                }
            }
            // Draw the row's text
            if self.spans.is_empty() {
                context.draw_text(
                    crate::core::Point::new(rect.x + padding, line_y),
                    row_text,
                    font,
                    ink,
                    HorizontalAlignment::Left,
                );
            } else {
                self.draw_rich_line(
                    context,
                    row_text,
                    row_start,
                    rect.x + padding,
                    line_y,
                    font,
                    ink,
                );
            }
            // Draw the caret on the row that owns it. At a soft-wrap boundary the boundary offset
            // belongs to the **previous** row, so the character the caret follows stays on screen;
            // a logical line's own start is still included (the newline separates the offsets).
            let wrapped_continuation = row_idx > 0 && rows[row_idx - 1].1 == row_start;
            if !self.read_only
                && self.cursor_blink.is_visible()
                && cursor_before >= row_start
                && cursor_before <= row_end
                && !(cursor_before == row_start && wrapped_continuation)
            {
                // The caret sits where the text **actually** ends, measured with the renderer's
                // own advance model, rather than at `col * 7`. A reordered (RTL) row places it by
                // visual order; the logical prefix would put it at the wrong end of the run.
                let prefix_end = floor_char_boundary(&self.text, cursor_before);
                let prefix = &self.text[row_start..prefix_end.max(row_start)];
                let advance = visual_caret_advance(row_text, font, prefix.len())
                    .unwrap_or_else(|| estimate_text_width(prefix, font, 1.0) as i32);
                let cursor_x = rect.x + padding + advance;
                // The caret is the selection indicator, so it carries the accent rather than a
                // fixed black the user could not find on a dark page.
                let caret =
                    crate::style::semantic_color(crate::style::SemanticColor::Info).unwrap_or(ink);
                context.draw_line(
                    crate::core::Point::new(cursor_x, line_y - line_height + 2),
                    crate::core::Point::new(cursor_x, line_y + 2),
                    caret,
                );
                // The uncommitted composition is drawn at the caret, where it will land when it is
                // committed, with an underline marking it as preedit (IN2-04). Measuring it with
                // the field's own face keeps the underline aligned to the ink, and drawing it here
                // is what the caret's position makes possible — an overlay could never place it.
                if let Some(preedit) = self.composition.as_deref() {
                    let preedit_width = estimate_text_width(preedit, font, 1.0) as i32;
                    context.draw_text(
                        crate::core::Point::new(cursor_x, line_y),
                        preedit,
                        font,
                        caret,
                        HorizontalAlignment::Left,
                    );
                    context.draw_line(
                        crate::core::Point::new(cursor_x, line_y + 2),
                        crate::core::Point::new(cursor_x + preedit_width, line_y + 2),
                        caret,
                    );
                }
            }
        }
        context.pop_clip();

        // ── Focus ring ──
        //
        // Only a keyboard focus draws it: a pointer (or touch) press focuses the document without
        // claiming visual focus, so no ring appears under the cursor.
        if self.base.draws_focus_ring() {
            let ring = crate::widget::metrics::FocusRing::for_control(
                rect,
                self.style().border_radius.unwrap_or(0),
            );
            if ring.is_drawable() {
                context.draw_rounded_rect_stroke(
                    ring.rect,
                    ring.radius,
                    crate::widget::metrics::focus_ring_color(paper.contrast_color()),
                    crate::widget::metrics::FOCUS_RING_WIDTH,
                );
            }
        }
        // A hovered editor paints the shared wash so a bare hover is visible (W25-26).
        self.base.paint_hover_wash(context, body);
        // `read_only` already recesses the border, but that is a different fact from disabled:
        // the document still has to recede when the editor itself is unavailable.
        self.base.paint_disabled_veil(context, rect);
    }
}

impl RichEdit {
    /// A primary press at `pos`: a press on the formatting strip belongs to a toolbar cell, and a
    /// press in the document focuses it, places the caret and anchors the selection.
    ///
    /// Shared by the mouse and touch press arms, so a finger enters exactly the same state machine
    /// a pointer does instead of a second copy of it.
    fn press_with_pointer(&mut self, pos: crate::core::Point) {
        // A press on the formatting strip belongs to a toolbar cell, not to the
        // document. Intercepting it here is what keeps the strip usable without host
        // wiring while leaving the editor's own public contract unchanged.
        if let Some(action) = self.format_strip_action_at(pos) {
            if let Some(toolbar) = self.format_toolbar.as_mut() {
                // `press` emits `format_requested` as it always has, so an observer still
                // sees the intent; the editor then applies it through the same rule.
                toolbar.press(action);
            }
            self.apply_format_action(action);
            self.base.request_redraw();
            return;
        }
        self.base.set_mouse_pressed(true);
        // A press focuses the control, which is how the user reaches it with the pointer. It also
        // opens an editing session, so the matching blur can report `editing_finished`.
        self.focused = true;
        self.editing_finished_announced = false;
        // A press places the caret where the user aimed, anchoring a selection a drag can grow.
        let index = self.byte_offset_at_point(pos);
        self.set_selection(index, index);
        self.drag_anchor = index;
        self.dragging_selection = true;
    }

    /// Paints one line as a sequence of formatted runs.
    ///
    /// Each run is measured with its own face, so a bold run advances further than the same text
    /// in the regular face. The unstyled path in [`Draw`] is untouched, which is what keeps a
    /// document without spans pixel-identical to its pre-span rendering.
    fn draw_rich_line(
        &self,
        context: &mut RenderContext,
        line: &str,
        line_start: usize,
        origin_x: i32,
        baseline_y: i32,
        font: &crate::core::Font,
        ink: crate::core::Color,
    ) {
        // Slice the cached document-wide run table to this line (I-P56) instead of calling
        // `format_at` — a reverse span scan — for every character painted.
        let runs = self.format_runs();
        let line_end = line_start + line.len();
        let first = runs.partition_point(|(_, end, _)| *end <= line_start);

        let mut pen_x = origin_x;
        // The runs are walked in place: collecting them into a `Vec` built one allocation per
        // painted line, and cloning each `CharFormat` cloned the run's family `String` on top of
        // that (a styled document paid both on every frame).
        for (start, end, format) in runs.iter().skip(first) {
            if *start >= line_end {
                break;
            }
            let start = (*start).max(line_start) - line_start;
            let end = (*end).min(line_end) - line_start;
            if start >= end {
                continue;
            }
            let mut face = font.clone();
            if let Some(family) = format.font_family.as_deref() {
                face = face.with_family(family);
            }
            if let Some(size) = format.font_size {
                face = face.with_size(size as f32);
            }
            if format.bold {
                face = face.with_bold(true);
            }
            if format.italic {
                face = face.with_italic(true);
            }
            let run = &line[start..end];
            let run_ink = format.color.unwrap_or(ink);
            context.draw_text(
                crate::core::Point::new(pen_x, baseline_y),
                run,
                &face,
                run_ink,
                HorizontalAlignment::Left,
            );
            let advance = estimate_text_width(run, &face, 1.0) as i32;
            if format.underline {
                let underline_y = baseline_y + 1;
                context.draw_line(
                    crate::core::Point::new(pen_x, underline_y),
                    crate::core::Point::new(pen_x + advance, underline_y),
                    run_ink,
                );
            }
            if format.strikeout {
                // Through the middle of the glyph box rather than at the baseline, so the line
                // reads as a strike rather than a second underline.
                let strike_y = baseline_y - face.effective_line_height() as i32 / 2;
                context.draw_line(
                    crate::core::Point::new(pen_x, strike_y),
                    crate::core::Point::new(pen_x + advance, strike_y),
                    run_ink,
                );
            }
            pen_x += advance;
        }
    }
}

impl crate::event::EventHandler for RichEdit {
    fn handle_event(&mut self, event: &crate::event::Event) {
        self.apply_text_target_edits();
        #[cfg(full_widgets)]
        self.poll_find_replace_bar();
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        // Copying is the one edit gesture a read-only document still supports. It still belongs
        // to the focused editor only: an unfocused editor that happens to hold a selection must
        // not overwrite the host clipboard or swallow Ctrl+C on behalf of the focused control
        // (GX-01's remaining arm).
        if let crate::event::Event::KeyPress { key: 67, modifiers } = event {
            if self.focused && crate::shortcut::event_carries_primary(*modifiers) {
                let _ = self.copy_selection_to_clipboard();
                return;
            }
        }
        if self.read_only {
            return;
        }
        match event {
            crate::event::Event::FocusGained { .. } => {
                self.focused = true;
                // Focus arrival opens an editing session, so its end is reportable exactly once.
                self.editing_finished_announced = false;
                self.cursor_blink.start();
                self.base.request_redraw();
            }
            crate::event::Event::FocusLost => {
                self.focused = false;
                self.cursor_blink.stop();
                // Losing focus is the end of the editing session, announced the same way the
                // single-line field announces it. The flag keeps a duplicate `FocusLost`, or one
                // for an editor that never gained focus, from reporting an end that did not happen.
                if !self.editing_finished_announced {
                    self.editing_finished_announced = true;
                    self.editing_finished.emit();
                }
                self.base.request_redraw();
            }
            crate::event::Event::MousePress { pos, button, .. } if *button == 1 => {
                self.press_with_pointer(*pos);
            }
            // Moving with the button down extends the selection the press began. A bare hover
            // still does nothing, because `dragging_selection` is only set by a press.
            crate::event::Event::MouseMove { pos } => {
                if self.dragging_selection {
                    let index = self.byte_offset_at_point(*pos);
                    let (start, end) = if self.drag_anchor <= index {
                        (self.drag_anchor, index)
                    } else {
                        (index, self.drag_anchor)
                    };
                    self.set_selection(start, end);
                    // The caret is the moving end, whichever end of the ordered pair that is.
                    self.extend_caret = index;
                }
            }
            crate::event::Event::MouseRelease { pos: _, button, .. } if *button == 1 => {
                self.base.set_mouse_pressed(false);
                self.dragging_selection = false;
            }
            // ── Touch ──
            //
            // A finger takes the same route the pointer does: the contact presses the document
            // (or the formatting strip), the lift releases it, and a withdrawn contact clears the
            // same latches. Without these arms the editor was unreachable on a touch-only host.
            // No separate `Tap` arm: a tap is the press plus the release performed here.
            #[cfg(feature = "touch")]
            crate::event::Event::TouchBegin { pos, .. } => {
                self.press_with_pointer(*pos);
            }
            #[cfg(feature = "touch")]
            crate::event::Event::TouchEnd { .. } => {
                self.base.set_mouse_pressed(false);
                self.dragging_selection = false;
            }
            #[cfg(feature = "touch")]
            event if crate::event::translator::is_touch_cancel(event) => {
                self.base.set_mouse_pressed(false);
                self.dragging_selection = false;
            }
            // Wheel: scroll the viewport by the shared three-line desktop notch.
            crate::event::Event::Wheel { delta, modifiers, .. } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 3);
                if self.scroll_lines(-scroll.lines_y) {
                    self.base.request_redraw();
                }
            }
            // Platform-committed text (D09-INPUT-01). The desktop backends deliver a printable
            // character or an IME commit as `TextInput`/`ImeCommit`, so this is the branch that
            // actually receives typing; it funnels into `insert_committed_text`, the same entry
            // point the `KeyPress` printable arm below uses. `set_text`/the helper reject read-only,
            // and an unfocused editor ignores it exactly as the key path does.
            crate::event::Event::TextInput { text } | crate::event::Event::ImeCommit { text } => {
                // A commit ends the composition as well as inserting its text: an input method may
                // deliver the commit before its `preedit_end`, and keeping the preview would paint
                // both the committed run and a stale composition (IN2-04).
                self.composition = None;
                if self.focused {
                    self.insert_committed_text(text);
                }
            }
            // The uncommitted composition belongs to the editor while the user is building it: the
            // value does not change, but the inline preedit at the caret does (IN2-04). An
            // unfocused editor owns no composition, exactly as it owns no typed text.
            crate::event::Event::ImePreedit { text, .. } => {
                if self.focused {
                    self.set_composition(text);
                }
            }
            crate::event::Event::KeyPress { key, modifiers } => {
                // An unfocused editor owns no keys: otherwise a second editor on the page is edited
                // by the same keystroke, and a control the user never reached swallows the host's
                // accelerators. The framework delivers the focus pair, so this is a field to check
                // rather than a condition to guess.
                if !self.focused {
                    return;
                }
                // The **caret** end of the range, not `selection.start`. The two differ as soon as
                // a range is built right-to-left, and every movement below is relative to where the
                // caret is — reading `start` made `Shift+Right` extend in a loop, because `start`
                // stayed pinned at the anchor while the caret advanced.
                //
                // `text.len()` and `0` are clamped in, because `extend_caret` is a stored offset and
                // a `set_text` that shortened the value could have left it past the end.
                let cursor = self.extend_caret.min(self.text.len());
                // The event carries the framework's wire bitmask; translate it once, here.
                let mods = crate::shortcut::Modifiers::from_event_bits(*modifiers);
                let shift = mods.contains(crate::shortcut::Modifiers::SHIFT);
                let primary = crate::shortcut::event_carries_primary(*modifiers);
                match *key {
                    key_codes::BACKSPACE if cursor > 0 => {
                        // Backspace — delete char before cursor, recorded as one splice (I-P55).
                        let boundary = floor_char_boundary(&self.text, cursor - 1);
                        let removed = cursor - boundary;
                        self.apply_splice(boundary, removed, "", false);
                        let new_cursor = boundary;
                        self.selection = Some((new_cursor, new_cursor));
                        self.extend_caret = new_cursor;
                        self.cursor_position_changed.emit(new_cursor);
                    }
                    key_codes::DELETE_ASCII if cursor < self.text.len() => {
                        // Delete — remove the whole *character* after the cursor.
                        //
                        // `floor_char_boundary(cursor + 1)` floors **down**, so for a multi-byte
                        // character it returns `cursor` itself; the old `if end == cursor {
                        // cursor + 1 }` fallback then invented a mid-character bound and `drain`
                        // panicked on `"é"`. The next boundary is found by taking the *end* of the
                        // first character after the caret, which is total for every value.
                        let end = self.text[cursor..]
                            .chars()
                            .next()
                            .map(|ch| cursor + ch.len_utf8())
                            .unwrap_or(self.text.len());
                        self.apply_splice(cursor, end - cursor, "", false);
                        self.selection = Some((cursor, cursor));
                        self.extend_caret = cursor;
                        self.cursor_position_changed.emit(cursor);
                    }
                    13 => {
                        // Enter — insert a newline as its own undo step.
                        self.apply_splice(cursor, 0, "\n", false);
                        let new_cursor = (cursor + 1).min(self.text.len());
                        // A typing format asked for at a bare caret applies to the newline too.
                        if let Some(format) = self.typing_format.clone() {
                            self.spans.push(TextSpan { range: cursor..new_cursor, format });
                            self.spans_revision = self.spans_revision.wrapping_add(1);
                        }
                        self.selection = Some((new_cursor, new_cursor));
                        self.extend_caret = new_cursor;
                        self.cursor_position_changed.emit(new_cursor);
                    }
                    37 if cursor > 0 => {
                        // Left arrow — one character back, extending under Shift.
                        let boundary = floor_char_boundary(&self.text, cursor - 1);
                        self.select_with_modifiers(boundary, mods);
                    }
                    39 if cursor < self.text.len() => {
                        // Right arrow — one character forward.
                        //
                        // `floor_char_boundary(cursor + 1)` floors down, so on a multi-byte
                        // character it returned the caret's own position and the key did nothing —
                        // the caret was stuck at the start of every `é`/han character. Taking the
                        // first character's length advances past it, matching the Left arm above
                        // and the Backspace/Delete arms, which are all character steps.
                        let next = self.text[cursor..]
                            .chars()
                            .next()
                            .map(|ch| cursor + ch.len_utf8())
                            .unwrap_or(self.text.len());
                        self.select_with_modifiers(next, mods);
                    }
                    36 => {
                        // Home — beginning of the current line.
                        let new_cursor = match self.byte_offset_to_line_col(cursor) {
                            Some((line, _)) => self.line_col_to_byte_offset(line, 0),
                            None => 0,
                        };
                        self.select_with_modifiers(new_cursor, mods);
                    }
                    35 => {
                        // End — end of the current line, read from the cached line table instead of
                        // rescanning the whole document per press (IN2-11). The next line's start
                        // minus the newline that precedes it is this line's end; the last line ends
                        // at the document end.
                        let new_cursor = match self.byte_offset_to_line_col(cursor) {
                            Some((line, _)) => match self.line_starts().get(line + 1) {
                                Some(next_start) => next_start.saturating_sub(1),
                                None => self.text.len(),
                            },
                            None => self.text.len(),
                        };
                        self.select_with_modifiers(new_cursor, mods);
                    }
                    38 => {
                        // Up — one line, keeping the column.
                        if let Some((line, col)) = self.byte_offset_to_line_col(cursor) {
                            if line > 0 {
                                let new_cursor = self.line_col_to_byte_offset(line - 1, col);
                                self.select_with_modifiers(new_cursor, mods);
                            } else if !shift {
                                // No line above: a plain press still collapses the range.
                                self.select_with_modifiers(cursor, mods);
                            }
                        }
                    }
                    40 => {
                        // Down — see the Up arm.
                        if let Some((line, col)) = self.byte_offset_to_line_col(cursor) {
                            // Only move when a later line exists; otherwise the cached line table
                            // would send the caret to the document end.
                            if line + 1 < self.line_starts().len() {
                                let new_cursor = self.line_col_to_byte_offset(line + 1, col);
                                self.select_with_modifiers(new_cursor, mods);
                            } else if !shift {
                                self.select_with_modifiers(cursor, mods);
                            }
                        }
                    }
                    65 if primary => {
                        // Primary+A: select the whole value.
                        self.set_selection(0, self.text.len());
                    }
                    // Primary+Z undoes, and the two redo chords are Primary+Shift+Z and Primary+Y
                    // (IN2-01). These used to be literal `key == 90 && modifiers == 2` intercepts
                    // above this match, so Ctrl+Shift+Z (bit 3) and Cmd+Z (bit 8) fell through to
                    // the printable arm below and **typed** `Z`/`z` into the document instead of
                    // editing history — a silent data corruption. `primary` is the family's chord
                    // predicate (`event_carries_primary`), so every platform spelling reaches the
                    // same arms as `text_entry/lineedit/events.rs:328-340`.
                    90 if primary && shift => {
                        let _ = self.redo();
                    }
                    90 if primary => {
                        let _ = self.undo();
                    }
                    89 if primary => {
                        let _ = self.redo();
                    }
                    88 if primary => {
                        // Primary+X: copy, then remove the selection as one splice.
                        let _ = self.copy_selection_to_clipboard();
                        if let Some((start, end)) = self.selection.filter(|(s, e)| s != e) {
                            let (lo, hi) = if start < end { (start, end) } else { (end, start) };
                            let (lo, hi) = (
                                floor_char_boundary(&self.text, lo.min(self.text.len())),
                                floor_char_boundary(&self.text, hi.min(self.text.len())),
                            );
                            self.apply_splice(lo, hi - lo, "", false);
                            self.selection = Some((lo, lo));
                            self.extend_caret = lo;
                            self.cursor_position_changed.emit(lo);
                        }
                    }
                    86 if primary => {
                        // Primary+V: paste at the caret.
                        self.paste_from_clipboard();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl RichEdit {
    /// The host-side handle an attached emoji picker writes glyphs through (W25-28).
    #[cfg_attr(not(full_widgets), allow(dead_code))]
    pub(crate) fn text_target_binding(&mut self) -> text_target::TextTargetBinding {
        let queue = self.text_target_queue.get_or_insert_with(text_target::new_queue).clone();
        text_target::TextTargetBinding {
            queue,
            redraw: self.base.redraw_requested_signal().clone(),
        }
    }

    /// Applies glyphs an attached emoji picker queued at the caret (W25-28).
    pub(crate) fn apply_text_target_edits(&mut self) -> bool {
        let Some(queue) = self.text_target_queue.as_ref() else {
            return false;
        };
        let edits = text_target::take(queue);
        if edits.is_empty() || !self.base.is_enabled() || self.read_only {
            return false;
        }
        let mut applied = false;
        for edit in edits {
            match edit {
                TextTargetEdit::Insert(text) => {
                    self.insert_committed_text(&text);
                    applied = true;
                }
                TextTargetEdit::Backspace => {
                    self.handle_event(&crate::event::Event::KeyPress {
                        key: key_codes::BACKSPACE,
                        modifiers: 0,
                    });
                    applied = true;
                }
                TextTargetEdit::Enter => {
                    self.handle_event(&crate::event::Event::KeyPress {
                        key: key_codes::ENTER,
                        modifiers: 0,
                    });
                    applied = true;
                }
            }
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Rect;
    use crate::event::EventHandler;

    #[test]
    fn richedit_creation_defaults() {
        let re = RichEdit::new(Rect::new(0, 0, 400, 300));
        assert!(re.text().is_empty());
        assert!(re.selection().is_none());
        assert!(!re.is_read_only());
        assert_eq!(re.cursor_position(), 0);
    }

    /// The caret sits at the measured end of the prefix, not at `col * 7`.
    ///
    /// # The defect this pins (BLUE24 §12 U-4's prerequisite)
    ///
    /// The caret was drawn at `rect.x + padding + col * 7`, with the comment "rough char width".
    /// Seven pixels is an average for one proportional face at one size, so on a real face the caret
    /// drifts off the character it should sit on — and on CJK, roughly doubles per character. The
    /// test asserts the **vertical line the renderer emits** against the shared measurement, so the
    /// caret and the ink cannot disagree.
    #[test]
    fn the_caret_is_placed_by_measurement_not_by_a_fixed_advance() {
        use crate::widget::metrics::estimate_text_width;
        use crate::widget::svg::render_widget_to_svg;

        let bounds = Rect::new(0, 0, 400, 300);
        let font = crate::core::Font::default();
        // A line whose characters have very different advances: `ill` is narrow, `www` is wide. A
        // fixed 7 px per character cannot be right for both.
        let text = "illwww";
        let mut re = RichEdit::new(bounds);
        re.set_text(text.to_string());
        // Put the caret after `ill` (column 3).
        re.set_cursor_position(3);
        let svg = render_widget_to_svg(&mut re, bounds);

        // The caret is a vertical `<line>`: x1 == x2. Take the last one (the caret is drawn after
        // the text).
        let caret_x = svg
            .lines()
            .filter_map(|line| {
                let rest = line.split("<line ").nth(1)?;
                let x1: i32 = rest.split("x1=\"").nth(1)?.split('"').next()?.parse().ok()?;
                let x2: i32 = rest.split("x2=\"").nth(1)?.split('"').next()?.parse().ok()?;
                (x1 == x2).then_some(x1)
            })
            .next_back()
            .expect("the caret is drawn as a vertical line");

        // The crate's padding for this control, and the measured advance of `ill`.
        let expected = 2 + estimate_text_width("ill", &font, 1.0) as i32;
        assert_eq!(
            caret_x, expected,
            "the caret must be at the measured end of `ill` ({expected}), not at 3 * 7 = 21"
        );
        assert_ne!(caret_x, 2 + 3 * 7, "the fixed-advance placement is the defect");
    }

    /// A selected range is actually painted, and its band ends where the caret would be.
    ///
    /// # The gap this pins (BLUE24 §12 U-4)
    ///
    /// The control published `selection()` / `set_selection()` / `clear_selection()` and drew
    /// **nothing** for them — a selection model with no rendering. This asserts a filled rect appears
    /// whose left edge is the measured start of the range and whose width is the measured length of
    /// it, so highlighting a range cancels to the caret at either end.
    #[test]
    fn a_selection_range_is_painted_and_measured() {
        use crate::widget::metrics::estimate_text_width;
        use crate::widget::svg::render_widget_to_svg;

        let bounds = Rect::new(0, 0, 400, 300);
        let font = crate::core::Font::default();
        let mut re = RichEdit::new(bounds);
        re.set_text("abcdef".to_string());
        re.set_selection(1, 4); // `bcd`
        let svg = render_widget_to_svg(&mut re, bounds);

        let expected_left = 2 + estimate_text_width("a", &font, 1.0) as i32;
        let expected_width = estimate_text_width("bcd", &font, 1.0);
        // The band is a filled rect at the selection's x, with the selection's width.
        let painted = svg.lines().any(|line| {
            if !line.contains("<rect ") || line.contains("fill=\"none\"") {
                return false;
            }
            let attr = |name: &str| -> Option<i32> {
                line.split(&format!("{name}=\"")).nth(1)?.split('"').next()?.parse().ok()
            };
            attr("x") == Some(expected_left) && attr("width") == Some(expected_width as i32)
        });
        assert!(
            painted,
            "a selection must be painted as a rect at x={expected_left} width={expected_width} \
             (the model existed, the rendering did not)"
        );

        // And an empty selection paints no band, so the highlight is tied to the range rather than
        // to the control always drawing one.
        re.clear_selection();
        let svg = render_widget_to_svg(&mut re, bounds);
        let still_painted = svg.lines().any(|line| {
            line.contains("<rect ")
                && !line.contains("fill=\"none\"")
                && line
                    .split("x=\"")
                    .nth(1)
                    .and_then(|rest| rest.split('"').next())
                    .and_then(|x| x.parse::<i32>().ok())
                    == Some(expected_left)
        });
        assert!(!still_painted, "with no selection there is no band");
    }

    /// The x of the caret the frame painted, read back from the SVG.
    ///
    /// The caret is a vertical line (`x1 == x2`) drawn after the text, so the last such line in
    /// the frame is the caret.
    #[cfg(feature = "text-bidi")]
    fn painted_caret_x(svg: &str) -> i32 {
        svg.lines()
            .filter_map(|line| {
                let rest = line.split("<line ").nth(1)?;
                let x1: i32 = rest.split("x1=\"").nth(1)?.split('"').next()?.parse().ok()?;
                let x2: i32 = rest.split("x2=\"").nth(1)?.split('"').next()?.parse().ok()?;
                (x1 == x2).then_some(x1)
            })
            .next_back()
            .expect("the caret is drawn as a vertical line")
    }

    /// W6-21: an RTL document places the caret by the **visual** order.
    ///
    /// # What this pins
    ///
    /// The caret was placed at "the measured width of the logical prefix", which is the caret's
    /// on-screen x only while the row paints left to right. The renderer reorders a
    /// right-to-left row, so logical offset 0 belongs at the row's *right* end; without the
    /// mapping the marker sat at the left edge of the row the glyphs were not painted at.
    #[cfg(feature = "text-bidi")]
    #[test]
    fn an_rtl_document_places_the_caret_at_its_visual_side() {
        use crate::widget::metrics::estimate_text_width;
        use crate::widget::svg::render_widget_to_svg;

        let bounds = Rect::new(0, 0, 400, 300);
        let font = crate::core::Font::default();
        // אבג — one Hebrew (right-to-left) run.
        let text = "\u{05d0}\u{05d1}\u{05d2}";
        let mut re = RichEdit::new(bounds);
        re.set_text(text.to_string());
        re.set_cursor_position(0);
        let caret_x = painted_caret_x(&render_widget_to_svg(&mut re, bounds));

        // The per-character advances are the table the caret mapping sums, so the right edge is
        // exact rather than approximate.
        let mut glyph = [0u8; 4];
        let row_width: i32 = text
            .chars()
            .map(|ch| estimate_text_width(ch.encode_utf8(&mut glyph), &font, 1.0) as i32)
            .sum();
        assert_eq!(
            caret_x,
            2 + row_width,
            "logical offset 0 is the visual right end of an RTL row"
        );
    }

    /// W6-21: an RTL selection band covers the glyphs it selects, not their logical mirror.
    ///
    /// The first logical character is painted at the row's right end, so its band starts after
    /// the other two characters rather than at the row's left edge.
    #[cfg(feature = "text-bidi")]
    #[test]
    fn an_rtl_selection_band_follows_the_visual_order() {
        use crate::widget::metrics::estimate_text_width;
        use crate::widget::svg::render_widget_to_svg;

        let bounds = Rect::new(0, 0, 400, 300);
        let font = crate::core::Font::default();
        let text = "\u{05d0}\u{05d1}\u{05d2}";
        let mut re = RichEdit::new(bounds);
        re.set_text(text.to_string());
        re.set_selection(0, 2); // the first logical character
        let svg = render_widget_to_svg(&mut re, bounds);

        let mut glyph = [0u8; 4];
        let advance = |ch: char, glyph: &mut [u8; 4]| {
            estimate_text_width(ch.encode_utf8(glyph), &font, 1.0) as i32
        };
        let chars: Vec<char> = text.chars().collect();
        let first = advance(chars[0], &mut glyph);
        let before: i32 = chars[1..].iter().map(|ch| advance(*ch, &mut glyph)).sum();
        let expected_left = 2 + before;
        let painted = svg.lines().any(|line| {
            if !line.contains("<rect ") || line.contains("fill=\"none\"") {
                return false;
            }
            let attr = |name: &str| -> Option<i32> {
                line.split(&format!("{name}=\"")).nth(1)?.split('"').next()?.parse().ok()
            };
            attr("x") == Some(expected_left) && attr("width") == Some(first)
        });
        assert!(
            painted,
            "the first logical character is painted at the right end: band at x={expected_left} \
             width={first}"
        );
    }

    /// W6-21: an all-left-to-right document keeps the plain logical marker path.
    ///
    /// The bidi branch must be a strict addition: with the feature enabled an LTR value still
    /// measures its caret and its band from the logical prefix, byte for byte as before.
    #[cfg(feature = "text-bidi")]
    #[test]
    fn an_ltr_document_keeps_the_logical_marker_path() {
        use crate::widget::metrics::estimate_text_width;
        use crate::widget::svg::render_widget_to_svg;

        let bounds = Rect::new(0, 0, 400, 300);
        let font = crate::core::Font::default();
        let mut re = RichEdit::new(bounds);
        re.set_text("illwww".to_string());
        re.set_cursor_position(3);
        let caret_x = painted_caret_x(&render_widget_to_svg(&mut re, bounds));
        assert_eq!(caret_x, 2 + estimate_text_width("ill", &font, 1.0) as i32);

        re.set_selection(1, 4); // `llw`
        let svg = render_widget_to_svg(&mut re, bounds);
        let expected_left = 2 + estimate_text_width("i", &font, 1.0) as i32;
        let expected_width = estimate_text_width("llw", &font, 1.0) as i32;
        let painted = svg.lines().any(|line| {
            if !line.contains("<rect ") || line.contains("fill=\"none\"") {
                return false;
            }
            let attr = |name: &str| -> Option<i32> {
                line.split(&format!("{name}=\"")).nth(1)?.split('"').next()?.parse().ok()
            };
            attr("x") == Some(expected_left) && attr("width") == Some(expected_width)
        });
        assert!(
            painted,
            "an LTR band stays at the logical x={expected_left} width={expected_width}"
        );
    }

    #[test]
    fn richedit_set_text() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("Hello RichEdit".to_string());
        assert_eq!(re.text(), "Hello RichEdit");
    }

    #[test]
    fn richedit_undo_redo_restores_text() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("one".to_string());
        re.set_text("two".to_string());
        assert!(re.can_undo());
        assert!(re.undo());
        assert_eq!(re.text(), "one");
        assert!(re.can_redo());
        assert!(re.redo());
        assert_eq!(re.text(), "two");
    }

    /// An edit announces undo availability, and the undo announces redo availability.
    ///
    /// # The gap this pins (W5-26a)
    ///
    /// The editor owned a full `UndoStack`, `can_undo`/`can_redo`, and the two shortcuts, but
    /// published no availability signal at all — so a host's Undo/Redo buttons had nothing to bind
    /// them and stayed inert next to a working editor. This subscribes through the public signals
    /// and drives the real edit/undo path, so a signal that is declared but never emitted fails.
    #[test]
    fn an_edit_announces_undo_and_the_undo_announces_redo() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        let undo_seen = Arc::new(AtomicBool::new(false));
        let redo_seen = Arc::new(AtomicBool::new(false));
        let sink = Arc::clone(&undo_seen);
        re.undo_available.connect(move |value: Arc<bool>| sink.store(*value, Ordering::SeqCst));
        let sink = Arc::clone(&redo_seen);
        re.redo_available.connect(move |value: Arc<bool>| sink.store(*value, Ordering::SeqCst));

        re.set_text("one".to_string());
        assert!(undo_seen.load(Ordering::SeqCst), "an edit makes undo available");
        assert!(!redo_seen.load(Ordering::SeqCst), "and leaves nothing to redo");

        assert!(re.undo());
        assert!(redo_seen.load(Ordering::SeqCst), "the undo makes redo available");
    }

    #[test]
    fn richedit_control_z_and_control_y_drive_history() {
        // The host's own primary accelerator, not a literal bit: on macOS `Primary` is Command, so
        // a test written with the raw Control bit (2) exercised a chord this platform never sends.
        let primary = crate::widget::input_widgets::shortcut_editor::primary_modifier_event_bits();
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("before".to_string());
        re.set_text("after".to_string());
        re.handle_event(&crate::event::Event::key_press(90, primary));
        assert_eq!(re.text(), "before");
        re.handle_event(&crate::event::Event::key_press(89, primary));
        assert_eq!(re.text(), "after");
    }

    /// IN2-01: every spelling of undo/redo drives history, and no chord types a letter.
    ///
    /// # The defect this pins
    ///
    /// Undo and redo were intercepted with literal `modifiers == 2` comparisons, so
    /// `Primary+Shift+Z` (bits 3) and `Cmd+Z` (bit 8) missed them and fell into the printable
    /// arm, which had no chord gate at all: the editor **inserted the letter** instead of editing
    /// history. The arms are now keyed on `event_carries_primary`, the same predicate Copy uses,
    /// and the printable arm refuses any control chord.
    #[test]
    fn every_primary_z_chord_drives_history_instead_of_typing() {
        let primary = crate::widget::input_widgets::shortcut_editor::primary_modifier_event_bits();
        let shift = crate::shortcut::Modifiers::SHIFT.bits() as u32;
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("before".to_string());
        re.set_text("after".to_string());

        // Primary+Z undoes.
        re.handle_event(&crate::event::Event::key_press(90, primary));
        assert_eq!(re.text(), "before", "Primary+Z undoes and does not type 'z'");

        // Primary+Shift+Z is the redo chord.
        re.handle_event(&crate::event::Event::key_press(90, primary | shift));
        assert_eq!(re.text(), "after", "Primary+Shift+Z redoes and does not type 'Z'");

        // Primary+Y is the other redo chord.
        re.handle_event(&crate::event::Event::key_press(90, primary));
        re.handle_event(&crate::event::Event::key_press(89, primary));
        assert_eq!(re.text(), "after", "Primary+Y redoes");

        // The Command bit (8) is macOS's spelling of the same accelerator.
        re.handle_event(&crate::event::Event::key_press(90, 0b1000));
        assert_eq!(re.text(), "before", "Cmd+Z undoes and does not type 'z'");
        re.handle_event(&crate::event::Event::key_press(90, 0b1000 | shift));
        assert_eq!(re.text(), "after", "Cmd+Shift+Z redoes");

        // A chord the editor does not bind is not content either.
        re.handle_event(&crate::event::Event::key_press(66, primary));
        assert_eq!(re.text(), "after", "an unbound Primary+B never types 'B'");
    }

    /// IN2-04: the composition is painted at the caret and never reaches the document early.
    #[test]
    fn an_ime_preedit_is_held_apart_and_cleared_by_the_commit() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("a".to_string());
        re.set_cursor_position(1);

        re.handle_event(&crate::event::Event::ImePreedit { text: "に".to_string(), cursor: Some(3) });
        assert_eq!(re.composition(), Some("に"));
        assert!(re.has_composition());
        assert_eq!(re.text(), "a", "an uncommitted composition leaves the value alone");

        re.handle_event(&crate::event::Event::ImeCommit { text: "に".to_string() });
        assert_eq!(re.text(), "aに", "the commit inserts the composed run");
        assert_eq!(re.composition(), None, "the commit clears the preview");

        // An empty preedit is the input method withdrawing.
        re.handle_event(&crate::event::Event::ImePreedit { text: String::new(), cursor: Some(0) });
        assert!(!re.has_composition());
    }

    /// IN2-05: the property contract publishes and accepts the caret and the live range.
    #[test]
    fn the_property_contract_publishes_the_caret_and_the_selection() {
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::capability::WidgetProperties;

        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("hello".to_string());
        // `set_text` clears the range, so the caret is placed explicitly — the property reads the
        // caret the editor actually has, not the one the last write reported.
        re.set_cursor_position(5);
        assert_eq!(re.get("cursor_position"), Ok(CapabilityValue::UInt(5)));
        assert_eq!(re.get("selection"), Ok(CapabilityValue::Null));
        assert!(re.property_names().contains(&"cursor_position"));
        assert!(re.property_names().contains(&"selection"));

        re.set("selection", CapabilityValue::String("1,4".to_string())).expect("a live range");
        assert_eq!(re.selection(), Some((1, 4)));
        assert_eq!(re.get("selection"), Ok(CapabilityValue::String("1,4".to_string())));
        assert_eq!(re.cursor_position(), 1, "the caret sits on the range's moving end");

        re.set("cursor_position", CapabilityValue::UInt(2)).expect("a caret offset");
        assert_eq!(re.cursor_position(), 2);

        re.set("selection", CapabilityValue::Null).expect("clearing is the default");
        assert_eq!(re.selection(), None);
    }

    #[test]
    fn richedit_set_text_read_only() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_read_only(true);
        re.set_text("Should not change".to_string());
        assert!(re.text().is_empty());
    }

    #[test]
    fn richedit_read_only() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        assert!(!re.is_read_only());
        re.set_read_only(true);
        assert!(re.is_read_only());
        re.set_read_only(false);
        assert!(!re.is_read_only());
    }

    #[test]
    fn richedit_set_selection() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("Hello World".to_string());
        re.set_selection(0, 5);
        assert_eq!(re.selection(), Some((0, 5)));
    }

    #[test]
    fn richedit_clear_selection() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("Hello World".to_string());
        re.set_selection(0, 5);
        re.clear_selection();
        assert!(re.selection().is_none());
    }

    #[test]
    fn richedit_set_cursor_position() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("Hello".to_string());
        re.set_cursor_position(3);
        assert_eq!(re.cursor_position(), 3);
        re.set_cursor_position(100); // clamps
        assert_eq!(re.cursor_position(), 5);
    }

    #[test]
    fn richedit_geometry_delegation() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_geometry(Rect::new(10, 10, 500, 400));
        assert_eq!(re.geometry(), Rect::new(10, 10, 500, 400));
    }

    #[test]
    fn richedit_visibility() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        assert!(re.is_visible());
        re.hide();
        assert!(!re.is_visible());
        re.show();
        assert!(re.is_visible());
    }

    #[test]
    fn richedit_enabled() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        assert!(re.is_enabled());
        re.set_enabled(false);
        assert!(!re.is_enabled());
        re.set_enabled(true);
        assert!(re.is_enabled());
    }

    #[test]
    fn richedit_id_kind() {
        let re_a = RichEdit::new(Rect::new(0, 0, 100, 100));
        let re_b = RichEdit::new(Rect::new(0, 0, 100, 100));
        assert_ne!(re_a.id(), re_b.id());
        assert_eq!(re_a.kind(), WidgetKind::RichEdit);
        assert_eq!(re_b.kind(), WidgetKind::RichEdit);
    }

    #[test]
    fn richedit_signal_accessors() {
        let re = RichEdit::new(Rect::new(0, 0, 100, 100));
        let _ = &re.text_changed;
        let _ = &re.selection_changed;
        let _ = &re.read_only_changed;
        let _ = &re.cursor_position_changed;
    }

    /// Delete removes the whole character after the caret, whatever its byte width.
    ///
    /// `floor_char_boundary(cursor + 1)` floors **down**, so for a multi-byte character it
    /// returned the caret itself; the old "advance at least one" fallback then produced a
    /// mid-character bound and `drain` panicked. On `"é"` this took the frame down.
    #[test]
    fn delete_removes_a_whole_multibyte_character() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 300, 100)));
        re.set_text("éa".to_string());
        re.set_selection(0, 0);
        re.handle_event(&crate::event::Event::key_press(127, 0)); // Delete
        assert_eq!(re.text(), "a", "the whole 'é' goes, not one byte of it");
    }

    /// The Right arrow advances past a multi-byte character instead of sticking on it.
    ///
    /// The same floor-down arithmetic returned the caret's own position, so the key was a no-op
    /// at the start of every `é`/han character — the caret could never leave it.
    #[test]
    fn the_right_arrow_moves_past_a_multibyte_character() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 300, 100)));
        re.set_text("éa".to_string());
        re.set_selection(0, 0);
        let moved = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(usize::MAX));
        re.cursor_position_changed.connect({
            let flag = std::sync::Arc::clone(&moved);
            move |position| flag.store(*position, std::sync::atomic::Ordering::SeqCst)
        });
        re.handle_event(&crate::event::Event::key_press(39, 0)); // Right
        assert_eq!(
            moved.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "the caret advances by one character (two bytes for 'é')"
        );
        // And back again, one character at a time.
        re.handle_event(&crate::event::Event::key_press(37, 0)); // Left
        assert_eq!(re.selection(), Some((0, 0)));
    }

    // ─── Shift-extend and pointer placement ───

    /// Focuses an editor, because the keyboard is gated on it.
    ///
    /// Stated as one helper rather than inline at each test: a user reaches a text control by clicking
    /// it, and a fixture that skipped that would be exercising a state no user can be in. The gate
    /// itself is covered by its own test, so this is setup rather than the behaviour under test.
    fn focused(mut re: RichEdit) -> RichEdit {
        re.handle_event(&crate::event::Event::FocusGained {
            reason: crate::event::FocusReason::Programmatic,
        });
        re
    }

    /// The framework's Shift bit on an event mask.
    const SHIFT_BIT: u32 = 0b0001;

    /// A Shift-arrow **extends** the selection instead of being ignored.
    ///
    /// # The defect this pins
    ///
    /// Every movement arm carried its own `if *modifiers == 0` guard, so a `Shift` press did not run
    /// the arm at all. The probe showed what that produced:
    ///
    /// ```text
    /// Shift+Right on "hello world" with the caret at 0  ->  selection = Some((1, 1))
    /// ```
    ///
    /// The caret had moved and the range was zero width, so the key did something visible without
    /// doing what it says. A selection the user cannot grow is a selection model that is present but
    /// unreachable from the keyboard.
    #[test]
    fn a_shift_arrow_extends_instead_of_being_ignored() {
        use crate::event::Event;
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("hello world".to_string());
        re.set_selection(0, 0);

        re.handle_event(&Event::key_press(39, SHIFT_BIT));
        assert_eq!(re.selection(), Some((0, 1)), "Shift+Right selects one character");
        assert_eq!(re.cursor_position(), 0, "and the anchor stays at the start");

        re.handle_event(&Event::key_press(39, SHIFT_BIT));
        assert_eq!(re.selection(), Some((0, 2)), "the second extends the same range");

        // A plain arrow collapses the range onto its new position.
        re.handle_event(&Event::key_press(39, 0));
        let (start, end) = re.selection().expect("a plain move leaves a caret, not `None`");
        assert_eq!(start, end, "a plain arrow is not an extend");
    }

    /// Extending in the other direction moves the anchor to the far end, so the range stays ordered.
    #[test]
    fn extending_leftwards_keeps_the_range_ordered() {
        use crate::event::Event;
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("hello world".to_string());
        re.set_selection(5, 5);

        re.handle_event(&Event::key_press(37, SHIFT_BIT)); // Shift+Left
        assert_eq!(re.selection(), Some((4, 5)), "the range is ordered, and the caret end is 4");
        re.handle_event(&Event::key_press(37, SHIFT_BIT));
        assert_eq!(re.selection(), Some((3, 5)), "and it grows from the same anchor");
    }

    /// Primary+A selects the whole value.
    #[test]
    fn primary_a_selects_the_whole_value() {
        use crate::event::Event;
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("hello".to_string());
        re.set_selection(2, 2);
        re.handle_event(&Event::key_press(65, 0b1000));
        assert_eq!(re.selection(), Some((0, 5)));
    }

    /// A press puts the caret where the pointer landed.
    ///
    /// # The defect this pins
    ///
    /// The `MousePress` arm set only the pressed flag, so a click into the document left the caret
    /// where it was. The probe read `Some((0, 0))` after pressing in the middle of the value, which
    /// means a user could not put the caret anywhere with the pointer — every edit went to whatever
    /// position the last keystroke had left behind.
    #[test]
    fn a_press_places_the_caret_where_the_pointer_landed() {
        use crate::event::Event;
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("hello world".to_string());
        re.set_selection(0, 0);

        // A point well inside the value resolves to a real offset, not to 0.
        let index = re.byte_offset_at_point(crate::core::Point::new(30, 20));
        assert!(index > 0, "a point 30 px in must resolve past the first character, got {index}");

        re.handle_event(&Event::mouse_press(30, 20, 1));
        let (start, end) = re.selection().expect("a press leaves a caret");
        assert_eq!(start, end, "a press places a caret, not a range");
        assert_eq!(start, index, "and it is the offset the map computed");
    }

    /// The pixel-to-offset map is monotonic and total: moving right never moves the caret left, and
    /// no x resolves inside a multi-byte character.
    #[test]
    fn the_pixel_to_offset_map_is_monotonic_and_total() {
        let re = {
            let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
            re.set_text("héllo 中文 world".to_string());
            re
        };
        let line = re.text().to_string();
        let mut previous = 0usize;
        for x in 0..240 {
            let index = re.byte_offset_at_x(&line, x);
            assert!(index <= line.len(), "the offset is inside the value at x={x}");
            assert!(
                line.is_char_boundary(index),
                "x={x} resolved inside a character: {index} in {line:?}"
            );
            assert!(index >= previous, "x={x} moved the caret backwards ({previous} -> {index})");
            previous = index;
        }
        assert_eq!(previous, line.len(), "the far end of the line reaches the end of the value");
    }

    /// A click on a later line resolves to that line, not to the first.
    #[test]
    fn a_press_on_a_later_line_resolves_to_that_line() {
        use crate::event::Event;
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("abc\ndef".to_string());
        let second_line = re.byte_offset_at_point(crate::core::Point::new(5, 40));
        assert!(second_line >= 4, "a point below the first line is in `def`, got {second_line}");

        re.handle_event(&Event::mouse_press(5, 40, 1));
        let (start, _) = re.selection().expect("a press leaves a caret");
        assert_eq!(start, second_line);
    }

    // ─── Focus ───

    /// An unfocused editor ignores the keyboard, and a focused one accepts it.
    ///
    /// # The defect this pins
    ///
    /// The `KeyPress` arm ran for every event, so an editor nobody had clicked into still consumed the
    /// keyboard — with two editors on a page, one keystroke edited both.
    #[test]
    fn an_unfocused_editor_ignores_the_keyboard() {
        let mut re = RichEdit::new(Rect::new(0, 0, 300, 200));
        re.handle_event(&crate::event::Event::text_input("a")); // 'a'
        assert!(re.text().is_empty(), "an unfocused editor must not take the keystroke");

        re.handle_event(&crate::event::Event::FocusGained {
            reason: crate::event::FocusReason::Programmatic,
        });
        re.handle_event(&crate::event::Event::text_input("a"));
        assert_eq!(re.text(), "a", "once focused it does");

        re.handle_event(&crate::event::Event::FocusLost);
        re.handle_event(&crate::event::Event::text_input("b")); // 'b'
        assert_eq!(re.text(), "a", "and losing focus takes the keyboard away again");
    }

    /// Losing focus ends the editing session (W6-19a).
    ///
    /// The editor handled `FocusLost` only to stop the caret blink, so a host that wants to commit
    /// the document on blur had no event to bind. This pins the new edge and checks that neither a
    /// blur with no session nor a duplicate blur reports an end that did not happen.
    #[test]
    fn losing_focus_emits_editing_finished_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut re = RichEdit::new(Rect::new(0, 0, 300, 200));
        let seen = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&seen);
        re.editing_finished.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        re.handle_event(&crate::event::Event::FocusLost);
        assert_eq!(seen.load(Ordering::SeqCst), 0, "no session means no finished event");

        re.handle_event(&crate::event::Event::FocusGained {
            reason: crate::event::FocusReason::Tab,
        });
        re.handle_event(&crate::event::Event::FocusLost);
        assert_eq!(seen.load(Ordering::SeqCst), 1, "losing focus finishes the edit exactly once");

        re.handle_event(&crate::event::Event::FocusLost);
        assert_eq!(seen.load(Ordering::SeqCst), 1, "a duplicate blur is not a second end");
    }

    /// A press focuses the editor, which is how a user reaches it with the pointer.
    #[test]
    fn a_press_focuses_the_editor() {
        let mut re = RichEdit::new(Rect::new(0, 0, 300, 200));
        re.handle_event(&crate::event::Event::mouse_press(6, 6, 1));
        re.handle_event(&crate::event::Event::text_input("a")); // 'a'
        assert_eq!(re.text(), "a", "the press made the editor own the keyboard");
    }

    // ─── D09-INPUT-01: platform-committed text reaches the document ───

    /// A `TextInput` from the platform must enter the document.
    ///
    /// # The defect this pins (D09-INPUT-01)
    ///
    /// The desktop backends deliver a printable character or an IME commit as `Event::TextInput`,
    /// not as a `KeyPress`; the handler only matched `KeyPress`, so committed text was dropped. The
    /// test feeds `TextInput` to prove that path itself is wired.
    #[test]
    fn text_input_enters_the_document() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 300, 200)));
        re.set_selection(0, 0);
        re.handle_event(&crate::event::Event::TextInput { text: "héllo".to_string() });
        assert_eq!(re.text(), "héllo");
    }

    /// An IME commit enters the document the same way.
    #[test]
    fn ime_commit_enters_the_document() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 300, 200)));
        re.set_selection(0, 0);
        re.handle_event(&crate::event::Event::ime_commit("你好"));
        assert_eq!(re.text(), "你好");
    }

    /// A `TextInput` replaces a selection rather than appending to it.
    #[test]
    fn text_input_replaces_the_selection() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 400, 300)));
        re.set_text("hello world".to_string());
        re.set_selection(0, 5); // `hello`
        re.handle_event(&crate::event::Event::TextInput { text: "Z".to_string() });
        assert_eq!(re.text(), "Z world", "the committed text replaced the selected range");
    }

    /// A read-only editor ignores committed text, just as it ignores a printable key.
    #[test]
    fn read_only_ignores_text_input() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 300, 200)));
        re.set_text("locked".to_string());
        re.set_read_only(true);
        re.handle_event(&crate::event::Event::TextInput { text: "X".to_string() });
        assert_eq!(re.text(), "locked");
    }

    /// An unfocused editor ignores committed text, matching the key gate.
    #[test]
    fn unfocused_ignores_text_input() {
        let mut re = RichEdit::new(Rect::new(0, 0, 300, 200));
        re.handle_event(&crate::event::Event::TextInput { text: "X".to_string() });
        assert!(re.text().is_empty());
    }

    /// Committed text emits `text_changed` with the new document.
    #[test]
    fn text_input_emits_text_changed() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 300, 200)));
        re.set_selection(0, 0);
        let last = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        re.text_changed.connect({
            let last = std::sync::Arc::clone(&last);
            move |text| *last.lock().unwrap() = text.to_string()
        });
        re.handle_event(&crate::event::Event::TextInput { text: "abc".to_string() });
        assert_eq!(*last.lock().unwrap(), "abc");
    }

    /// Styled spans are addressable and change the painted document.
    #[test]
    fn spans_format_the_named_run() {
        use crate::widget::svg::render_to_svg;
        let mut re = RichEdit::new(Rect::new(0, 0, 300, 200));
        re.set_text("bold and plain".to_string());
        let plain = render_to_svg(&mut re);
        re.set_spans(vec![TextSpan {
            range: 0..4,
            format: CharFormat { bold: true, ..CharFormat::default() },
        }]);
        assert!(re.format_at(0).bold);
        assert!(!re.format_at(6).bold);
        assert_ne!(plain, render_to_svg(&mut re), "a bold run must change the ink");
    }

    /// A press followed by a drag selects the swept range.
    #[test]
    fn a_drag_extends_the_selection() {
        let mut re = RichEdit::new(Rect::new(0, 0, 300, 200));
        re.set_text("alpha beta".to_string());
        re.handle_event(&crate::event::Event::MousePress {
            pos: crate::core::Point::new(6, 12),
            button: 1,
            modifiers: 0,
        });
        re.handle_event(&crate::event::Event::MouseMove { pos: crate::core::Point::new(60, 12) });
        re.handle_event(&crate::event::Event::MouseRelease {
            pos: crate::core::Point::new(60, 12),
            button: 1,
            modifiers: 0,
        });
        let (start, end) = re.selection().expect("a drag must select");
        assert!(end > start, "the swept range must have width: {start}..{end}");
    }

    /// Primary+C and Primary+V move selected text through the clipboard.
    #[test]
    fn clipboard_shortcuts_copy_and_paste() {
        let _clipboard = crate::clipboard::clipboard_test_guard();
        let mut source = focused(RichEdit::new(Rect::new(0, 0, 300, 200)));
        source.set_text("copy me".to_string());
        source.set_selection(0, source.text().len());
        source.handle_event(&crate::event::Event::KeyPress { key: 67, modifiers: 0b1000 });
        assert_eq!(crate::get_clipboard_text(), "copy me");

        let mut target = focused(RichEdit::new(Rect::new(0, 0, 300, 200)));
        target.handle_event(&crate::event::Event::KeyPress { key: 86, modifiers: 0b1000 });
        assert_eq!(target.text(), "copy me");
    }

    /// The copy shortcut belongs to the focused editor only (GX-01's remaining arm).
    #[test]
    fn an_unfocused_editor_does_not_take_the_copy_shortcut() {
        let _clipboard = crate::clipboard::clipboard_test_guard();
        crate::set_clipboard_text("sentinel");
        let mut unfocused = RichEdit::new(Rect::new(0, 0, 300, 200));
        unfocused.set_text("mine".to_string());
        unfocused.set_selection(0, unfocused.text().len());

        unfocused.handle_event(&crate::event::Event::KeyPress { key: 67, modifiers: 0b1000 });
        assert_eq!(
            crate::get_clipboard_text(),
            "sentinel",
            "an unfocused editor must not overwrite the clipboard"
        );

        unfocused.handle_event(&crate::event::Event::FocusGained {
            reason: crate::event::FocusReason::Tab,
        });
        unfocused.handle_event(&crate::event::Event::KeyPress { key: 67, modifiers: 0b1000 });
        assert_eq!(crate::get_clipboard_text(), "mine", "the focused editor copies");
    }

    /// The wheel scrolls the viewport and clamps it to the document.
    #[test]
    fn the_wheel_scrolls_and_clamps() {
        let mut re = RichEdit::new(Rect::new(0, 0, 200, 60));
        re.set_text((0..30).map(|n| format!("line {n}\n")).collect::<String>());
        assert_eq!(re.first_visible_line(), 0);
        let notch = crate::core::Point::new(0, -1);
        re.handle_event(&crate::event::Event::Wheel { delta: notch, modifiers: 0 });
        let scrolled = re.first_visible_line();
        assert!(scrolled > 0, "a wheel notch must scroll the viewport");
        for _ in 0..40 {
            re.handle_event(&crate::event::Event::Wheel { delta: notch, modifiers: 0 });
        }
        let max_first = re.line_count().saturating_sub(re.visible_line_count());
        assert_eq!(re.first_visible_line(), max_first, "the viewport clamps at the last window");
    }

    /// I-P57: formatting after the edit point follows the characters it was applied to.
    #[test]
    fn edits_shift_existing_spans() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 300, 100)));
        re.set_text("hello world".to_string());
        re.set_spans(vec![TextSpan {
            range: 6..11,
            format: CharFormat { bold: true, ..CharFormat::default() },
        }]);
        re.set_selection(0, 0);
        re.insert_committed_text("X");
        assert_eq!(re.spans()[0].range, 7..12, "the span moves past the insertion");
        assert!(re.spans()[0].format.bold);
    }

    /// I-P55: a continuous typed run is one undo step.
    #[test]
    fn a_typing_run_merges_into_one_undo_step() {
        let mut re = focused(RichEdit::new(Rect::new(0, 0, 300, 100)));
        re.set_selection(0, 0);
        for ch in ["a", "b", "c"] {
            re.handle_event(&crate::event::Event::TextInput { text: ch.to_string() });
        }
        assert_eq!(re.text(), "abc");
        assert!(re.undo());
        assert_eq!(re.text(), "", "one undo reverses the whole typed run");
        assert!(!re.can_undo());
    }

    /// I-P57: an undo replay keeps the viewport on the caret instead of jumping to the top.
    #[test]
    fn undo_keeps_the_viewport_near_the_caret() {
        let mut re = RichEdit::new(Rect::new(0, 0, 200, 60));
        re.set_text((0..30).map(|n| format!("line {n}\n")).collect::<String>());
        re.set_cursor_position(20 * 8);
        re.set_first_visible_line(0);
        re.insert_committed_text("x");
        assert!(re.undo());
        assert!(re.first_visible_line() > 0, "the viewport follows the restored caret");
    }

    /// I-109: the property route emits `read_only_changed` like the method does.
    #[test]
    fn the_property_route_emits_read_only_changed() {
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::capability::WidgetProperties;
        let mut re = RichEdit::new(Rect::new(0, 0, 200, 60));
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        re.read_only_changed.connect({
            let seen = std::sync::Arc::clone(&seen);
            move |flag| {
                if *flag {
                    seen.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
        });
        re.set("read_only", CapabilityValue::Bool(true)).expect("the property is writable");
        assert!(seen.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// Overlapping spans keep last-wins and produce contiguous runs (I-009).
    #[test]
    fn overlapping_spans_resolve_last_wins() {
        let mut re = RichEdit::new(Rect::new(0, 0, 240, 120));
        re.set_text("abcdef".to_string());
        re.set_spans(vec![
            TextSpan { range: 0..4, format: CharFormat { bold: true, ..CharFormat::default() } },
            TextSpan { range: 2..6, format: CharFormat { italic: true, ..CharFormat::default() } },
        ]);
        let runs = re.format_runs();
        let run_at = |offset: usize| {
            runs.iter()
                .find(|(start, end, _)| *start <= offset && offset < *end)
                .map(|(_, _, format)| format.clone())
                .unwrap_or_default()
        };
        assert!(run_at(1).bold, "the earlier span owns the non-overlapping prefix");
        assert!(run_at(3).italic && !run_at(3).bold, "the later span wins the overlap");
        assert!(run_at(5).italic);
        // Adjacent windows of one format are one run, not one per boundary.
        assert!(
            runs.windows(2).all(|pair| pair[0].1 != pair[1].0 || pair[0].2 != pair[1].2),
            "contiguous runs of the same format stay merged"
        );
    }

    /// A formatting change is undoable (I-016).
    #[test]
    fn a_format_change_is_undoable() {
        let mut re = RichEdit::new(Rect::new(0, 0, 240, 120));
        re.set_text("hello".to_string());
        re.set_selection(0, 5);
        re.apply_char_format(CharFormat { bold: true, ..CharFormat::default() });
        assert_eq!(re.spans().len(), 1);
        assert!(re.undo(), "the format change is on the undo stack");
        assert!(re.spans().is_empty(), "undo restores the previous span list");
        assert!(re.redo());
        assert_eq!(re.spans().len(), 1);
    }

    /// The formatting strip is the standard `FormatToolbar`, and it is opt-in (COMP-C05).
    #[test]
    fn the_formatting_strip_is_opt_in_and_restores_the_default_paint() {
        let mut re = RichEdit::new(Rect::new(0, 0, 300, 200));
        re.set_text("hello".to_string());
        assert!(!re.is_format_strip_enabled(), "the editor paints strip-less by default");
        assert!(re.format_strip().is_none());
        let default_hint = re.size_hint();

        re.enable_format_strip(true);
        assert!(re.is_format_strip_enabled());
        assert!(re.format_strip().is_some(), "the strip is the shared toolbar type");
        assert!(re.size_hint().height > default_hint.height, "the strip claims its own height");

        re.enable_format_strip(false);
        assert_eq!(re.size_hint(), default_hint, "disabling restores the default paint");
        assert!(re.format_strip().is_none());
    }

    /// A press on a strip cell applies that action to the selection, without host wiring.
    #[test]
    fn the_formatting_strip_applies_a_pressed_action_to_the_selection() {
        let mut re = RichEdit::new(Rect::new(0, 0, 300, 200));
        re.set_text("hello".to_string());
        re.set_selection(0, 5);
        re.enable_format_strip(true);

        // The first cell is Bold; a press inside it must format, not move the caret.
        let strip = re.format_strip().expect("strip enabled").bounds();
        let pos = Point::new(strip.x + 4, strip.y + 4);
        re.handle_event(&crate::event::Event::MousePress { pos, button: 1, modifiers: 0 });

        assert!(
            re.spans().iter().any(|span| span.format.bold),
            "the B cell bolds the selected run"
        );
        assert_eq!(re.selection(), Some((0, 5)), "a strip press does not disturb the selection");
    }

    /// Escape bubbles out of the rich editor so an enclosing modal dialog can reject (W25-40).
    #[test]
    fn escape_is_declined_so_the_parent_chain_can_handle_it() {
        let re = RichEdit::new(Rect::new(0, 0, 300, 200));
        assert!(!re.accepts_event(&crate::event::Event::KeyPress {
            key: key_codes::ESCAPE,
            modifiers: 0,
        }));
        assert!(re.accepts_event(&crate::event::Event::KeyPress { key: 65, modifiers: 0 }));
    }

    /// W5-12: the rich editor consumes the shared find/replace strip.
    ///
    /// The control already owns a full text model and undo stack, so a long document had no find
    /// surface while both plain-text editors had one. The binding must move the selection to a
    /// match and replace every occurrence in one edit.
    ///
    /// `full_widgets`: `FindReplaceBar` lives in `widget::companions`, which is compiled only
    /// where a device profile installs the full widget set.
    #[cfg(full_widgets)]
    #[test]
    fn the_find_replace_bar_finds_and_replaces_every_match() {
        let mut re = RichEdit::new(Rect::new(0, 0, 320, 200));
        re.set_text("alpha beta alpha gamma alpha".to_string());
        let mut bar = crate::widget::companions::FindReplaceBar::new(Rect::new(0, 0, 320, 40));
        bar.set_query("alpha");
        bar.set_replacement("delta");

        re.attach_find_replace_bar(&bar);
        assert!(re.is_find_replace_bar_attached());
        assert_eq!(re.selection(), None, "attaching only adopts the query");

        bar.find_next.emit();
        assert!(re.poll_find_replace_bar(), "next moves the selection");
        assert_eq!(re.selection(), Some((0, 5)), "the first occurrence is selected");

        bar.find_next.emit();
        assert!(re.poll_find_replace_bar());
        assert_eq!(re.selection(), Some((11, 16)), "the second occurrence is selected");

        bar.replace_all.emit();
        assert!(re.poll_find_replace_bar(), "replace-all edits the document");
        assert_eq!(re.text(), "delta beta delta gamma delta");

        re.detach_find_replace_bar();
        assert!(!re.is_find_replace_bar_attached());
        bar.find_next.emit();
        assert!(!re.poll_find_replace_bar(), "a detached bar moves nothing");
    }
}
