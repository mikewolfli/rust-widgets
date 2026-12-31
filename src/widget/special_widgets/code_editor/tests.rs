// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Behavioural test-suite for the [`CodeEditor`] widget.
//!
//! The module-level tests cover the widget as a whole: lifecycle, mutation,
//! history, multi-caret editing, auto-pairing, line commands, find/replace,
//! folding, tabs and rendering. Pure algorithms are tested next to their
//! implementation in the sibling modules.

// The module-level gate, so tooling that scans file text recognises this as a test module.
// The parent declares `mod tests;` under `#[cfg(test)]`, which the compiler sees but a text scan
// of this file does not — and a scan that cannot tell a test module from production code reports
// its `Mutex` as widget state (`tools/check_locking.sh`). Same line as
// `special_widgets/toast/tests.rs`, which records the reasoning in full.
#![cfg(test)]

use super::*;
use crate::core::{Point, Rect};
use crate::event::EventHandler;
use crate::widget::svg::render_to_svg;

fn editor() -> CodeEditor {
    CodeEditor::new(Rect::new(0, 0, 800, 600))
}

fn editor_with(config: CodeEditorConfig) -> CodeEditor {
    CodeEditor::with_config(Rect::new(0, 0, 800, 600), config).expect("valid configuration")
}

// ── 1. Lifecycle & configuration ────────────────────────────────────────────

/// The caret blinks in an editable buffer and is steady in a read-only one.
///
/// A caret that never changed was indistinguishable from a frozen marker, which is why the
/// negative half of this test matters as much as the positive one: a read-only editor must not keep
/// asking its host for frames to animate a caret it never draws.
#[test]
fn the_caret_blinks_when_editable_and_not_when_read_only() {
    let mut editor = editor();

    assert!(editor.tick(0), "an editable buffer blinks its caret");
    assert!(editor.is_caret_visible(), "it starts visible");
    assert!(editor.tick(500), "a blink is periodic and never settles");
    assert!(!editor.is_caret_visible(), "the half-period boundary flips it");
    assert!(editor.tick(500));
    assert!(editor.is_caret_visible(), "and it flips back");

    editor.set_read_only(true);
    assert!(!editor.tick(500), "a read-only editor has no caret to animate");
}

#[test]
fn default_state_is_an_empty_untitled_buffer() {
    let editor = editor();
    assert_eq!(editor.text(), "");
    assert_eq!(editor.cursor(), (0, 0));
    assert_eq!(editor.line_count(), 1, "a document always owns one line");
    assert!(editor.markers().is_empty());
    assert_eq!(editor.active_buffer(), 0);
    assert_eq!(editor.title(), "untitled");
    assert!(!editor.find_visible());
    assert!(!editor.completion_state().visible);
    assert!(!editor.context_menu().visible);
    assert!(!editor.has_multiple_cursors());
    assert_eq!(editor.language_name(), "Plain Text");
}

#[test]
fn config_validation_rejects_impossible_values() {
    assert!(CodeEditorConfig::new().tab_width(0).validate().is_err());
    assert!(CodeEditorConfig::new().tab_width(99).validate().is_err());
    assert!(CodeEditorConfig::new().font_size(0.0).validate().is_err());
    assert!(CodeEditorConfig::new().font_size(f32::NAN).validate().is_err());
    assert!(CodeEditorConfig::new().font_family("").validate().is_err());
    assert!(CodeEditorConfig::new().space_advance(0.0).validate().is_err());
    assert!(CodeEditorConfig::new().font_size(20.0).line_advance(10.0).validate().is_err());
    assert!(CodeEditorConfig::new().column_ruler(20_000).validate().is_err());
    assert!(CodeEditorConfig::new().validate().is_ok());
}

#[test]
fn with_config_propagates_validation_errors() {
    let geometry = Rect::new(0, 0, 400, 300);
    assert!(CodeEditor::with_config(geometry, CodeEditorConfig::new().tab_width(0)).is_err());
    let editor =
        CodeEditor::with_config(geometry, CodeEditorConfig::new().language(LanguageId::Rust));
    assert!(editor.is_ok());
    assert_eq!(editor.expect("valid config").language_name(), "Rust");
}

#[test]
fn language_selection_drives_tab_width_and_keywords() {
    let mut editor = editor();
    editor.set_language(LanguageId::Python);
    assert_eq!(editor.tab_width(), LanguageId::Python.default_tab_width());
    assert!(editor.keywords().contains(&"def"));
    assert!(!editor.keywords().contains(&"fn"));
    editor.set_language(LanguageId::Rust);
    assert!(editor.keywords().contains(&"fn"));
}

#[test]
fn display_options_are_builder_settable() {
    let config =
        CodeEditorConfig::new().auto_close_brackets(false).show_whitespace(true).column_ruler(80);
    assert!(!config.auto_close_brackets);
    assert!(config.show_whitespace);
    assert_eq!(config.column_ruler, 80);
    assert!(config.validate().is_ok());
}

// ── 2. Text mutation ────────────────────────────────────────────────────────

#[test]
fn set_text_get_text_roundtrip() {
    let mut editor = editor();
    editor.set_text("hello world");
    assert_eq!(editor.text(), "hello world");
    editor.set_text("hello world");
    assert_eq!(editor.text(), "hello world");
}

/// RW-120: `set_text` is a user-level replacement, so undo returns to the previous text.
#[test]
fn set_text_is_undoable() {
    let mut editor = editor();
    editor.set_text("first");
    editor.set_text("second");
    assert!(editor.can_undo());
    assert!(editor.undo());
    assert_eq!(editor.text(), "first");
}

/// RW-120: loading a document pushes no checkpoint and clears the previous document's history,
/// so the first Ctrl+Z cannot empty the buffer the host just opened.
#[test]
fn load_document_is_not_undoable_and_clears_stale_history() {
    let mut editor = editor();
    editor.set_text("before");
    editor.set_text("user edit");
    assert!(editor.can_undo());

    editor.load_document("loaded");
    assert_eq!(editor.text(), "loaded");
    assert!(!editor.can_undo(), "a load must not be a checkpoint");
    assert!(!editor.undo(), "undo must not restore the previous document");
    assert_eq!(editor.text(), "loaded");
}

/// RW-121: an already-created view can join a shared document without being rebuilt.
#[test]
fn link_document_joins_an_existing_shared_document() {
    let mut editor = editor();
    let mut document = CodeEditorDocument::new("shared");
    editor.link_document(&document);
    assert_eq!(editor.text(), "shared");

    document.set_text("edited elsewhere");
    assert_eq!(
        editor.text(),
        "edited elsewhere",
        "the view reads the same buffer the document handle edited"
    );
}

#[test]
fn append_line_grows_document_and_moves_caret() {
    let mut editor = editor();
    editor.append_line("first");
    assert_eq!(editor.line_count(), 1);
    editor.append_line("second");
    assert_eq!(editor.line_count(), 2);
    assert_eq!(editor.text(), "first\nsecond");
    assert_eq!(editor.cursor().0, 1);
}

#[test]
fn insert_at_caret_splices_mid_line() {
    let mut editor = editor();
    editor.set_text("fn main() {}\n");
    editor.set_cursor(0, 11, false);
    editor.insert("let x = 1;");
    assert_eq!(editor.line_text(0).as_deref(), Some("fn main() {let x = 1;}"));
    assert_eq!(editor.cursor(), (0, 21));
}

#[test]
fn insert_with_indent_expands_tabs() {
    let mut editor = editor_with(CodeEditorConfig::new().tab_width(2).insert_spaces(true));
    editor.insert_with_indent("a\tb");
    assert_eq!(editor.text(), "a  b");
}

#[test]
fn read_only_blocks_every_mutation() {
    let mut editor = editor_with(CodeEditorConfig::new().read_only(true));
    editor.set_text("locked");
    let before = editor.text();
    editor.insert("x");
    editor.insert_newline();
    editor.backspace();
    editor.delete_forward();
    editor.insert_tab();
    editor.outdent();
    editor.indent_selection();
    editor.toggle_line_comment();
    editor.delete_selection();
    editor.move_line(1);
    editor.duplicate_line();
    editor.delete_line();
    editor.join_lines();
    editor.sort_lines();
    assert_eq!(editor.text(), before);
    assert!(!editor.undo());
    assert!(!editor.redo());
}

#[test]
fn backspace_and_delete_forward_handle_line_boundaries() {
    let mut editor = editor();
    editor.set_text("ab\ncd");
    editor.set_cursor(1, 0, false);
    editor.backspace();
    assert_eq!(editor.text(), "abcd");
    editor.set_cursor(0, 2, false);
    editor.delete_forward();
    assert_eq!(editor.text(), "abd");
    editor.set_cursor(0, 0, false);
    editor.backspace();
    assert_eq!(editor.text(), "abd", "backspace at the document start is a no-op");
}

#[test]
fn delete_word_backward_removes_whole_identifier() {
    let mut editor = editor();
    editor.set_text("let counter_value = 1;");
    editor.set_cursor(0, 18, false);
    editor.delete_word_backward();
    assert_eq!(editor.text(), "let = 1;");
}

#[test]
fn newline_auto_indents_and_expands_braces() {
    let mut editor = editor_with(CodeEditorConfig::new().tab_width(4).insert_spaces(true));
    editor.set_text("fn main() {");
    editor.set_cursor(0, 11, false);
    editor.insert_newline();
    assert_eq!(editor.text(), "fn main() {\n    ");
    assert_eq!(editor.cursor(), (1, 4));
}

#[test]
fn newline_between_braces_opens_a_block() {
    let mut editor = editor_with(CodeEditorConfig::new().tab_width(4).insert_spaces(true));
    editor.set_text("{}");
    editor.set_cursor(0, 1, false);
    editor.insert_newline();
    assert_eq!(editor.text(), "{\n    \n}");
    assert_eq!(editor.cursor(), (1, 4));
}

// ── 3. History ──────────────────────────────────────────────────────────────

#[test]
fn undo_redo_round_trips_insertions() {
    let mut editor = editor();
    editor.set_text("one");
    editor.append_line("two");
    let after = editor.text();
    assert!(editor.can_undo());
    assert!(editor.undo());
    assert_eq!(editor.text(), "one");
    assert!(editor.redo());
    assert_eq!(editor.text(), after);
}

#[test]
fn multi_caret_edit_is_one_undo_step() {
    let mut editor = editor();
    editor.set_text("a\nb\nc");
    editor.clear_history();
    editor.set_cursor(0, 0, false);
    assert!(editor.add_cursor_below());
    assert!(editor.add_cursor_below());
    editor.insert(">");
    assert_eq!(editor.text(), ">a\n>b\n>c");
    assert!(editor.undo());
    assert_eq!(editor.text(), "a\nb\nc");
    assert!(!editor.can_undo());
}

// ── 4. Multi-caret editing ──────────────────────────────────────────────────

#[test]
fn added_carets_track_the_primary_and_insert_everywhere() {
    let mut editor = editor();
    editor.set_text("a\nbb\nccc");
    editor.set_cursor(0, 0, false);
    assert!(editor.add_cursor_below());
    assert!(editor.add_cursor_below());
    assert_eq!(editor.cursors().len(), 3);
    assert!(editor.has_multiple_cursors());
    editor.insert("x");
    assert_eq!(editor.text(), "xa\nxbb\nxccc");
    assert_eq!(editor.cursors().len(), 3);
}

#[test]
fn select_all_occurrences_edits_every_match() {
    let mut editor = editor();
    editor.set_text("let a = 1;\nlet b = 1;\nlet c = 1;");
    editor.set_cursor(0, 0, false);
    editor.set_cursor(0, 8, false);
    editor.select_next_occurrence();
    let count = editor.select_all_occurrences();
    assert_eq!(count, 3);
    editor.insert("2");
    assert_eq!(editor.text(), "let a = 2;\nlet b = 2;\nlet c = 2;");
}

#[test]
fn escape_style_collapse_keeps_only_the_primary() {
    let mut editor = editor();
    editor.set_text("a\nb\nc");
    editor.set_cursor(0, 0, false);
    assert!(editor.add_cursor_below());
    assert!(editor.add_cursor_below());
    assert_eq!(editor.cursors().len(), 3);
    assert!(editor.collapse_cursors());
    assert_eq!(editor.cursors().len(), 1);
    assert!(!editor.has_multiple_cursors());
    assert!(!editor.collapse_cursors(), "collapsing again is a no-op");
}

#[test]
fn backspace_applies_at_every_caret() {
    let mut editor = editor();
    editor.set_text("xa\nxb\nxc");
    editor.set_cursor(0, 1, false);
    assert!(editor.add_cursor_below());
    assert!(editor.add_cursor_below());
    editor.backspace();
    assert_eq!(editor.text(), "a\nb\nc");
}

// ── 5. Auto-pairing ─────────────────────────────────────────────────────────

#[test]
fn typing_an_opener_inserts_the_pair_and_centres_the_caret() {
    let mut editor = editor();
    editor.input_text("(");
    assert_eq!(editor.text(), "()");
    assert_eq!(editor.cursor(), (0, 1));
}

#[test]
fn typing_a_closer_skips_over_the_existing_partner() {
    let mut editor = editor();
    editor.set_text("()");
    editor.set_cursor(0, 1, false);
    editor.input_text(")");
    assert_eq!(editor.text(), "()");
    assert_eq!(editor.cursor(), (0, 2));
}

#[test]
fn typing_an_opener_wraps_the_selection() {
    let mut editor = editor();
    editor.set_text("hello world");
    editor.set_cursor(0, 0, false);
    editor.move_cursor_with_selection(0, 5, true);
    editor.input_text("(");
    assert_eq!(editor.text(), "(hello) world");
    assert_eq!(editor.selected_text().as_deref(), Some("hello"));
}

#[test]
fn auto_pairing_can_be_disabled() {
    let mut editor = editor_with(CodeEditorConfig::new().auto_close_brackets(false));
    editor.input_text("(");
    assert_eq!(editor.text(), "(");
}

#[test]
fn backspace_removes_an_empty_pair_together() {
    let mut editor = editor();
    editor.set_text("()");
    editor.set_cursor(0, 1, false);
    editor.backspace();
    assert_eq!(editor.text(), "");
}

// ── 6. Line commands ────────────────────────────────────────────────────────

#[test]
fn duplicate_line_copies_below_and_selects_the_copy() {
    let mut editor = editor();
    editor.set_text("alpha\nbeta");
    editor.set_cursor(0, 2, false);
    editor.duplicate_line();
    assert_eq!(editor.text(), "alpha\nalpha\nbeta");
    assert_eq!(editor.selected_text().as_deref(), Some("alpha"));
}

#[test]
fn delete_line_removes_the_caret_line() {
    let mut editor = editor();
    editor.set_text("alpha\nbeta\ngamma");
    editor.set_cursor(1, 0, false);
    editor.delete_line();
    assert_eq!(editor.text(), "alpha\ngamma");
}

#[test]
fn join_lines_merges_with_the_following_line() {
    let mut editor = editor();
    editor.set_text("foo\n    bar");
    editor.set_cursor(0, 0, false);
    editor.join_lines();
    assert_eq!(editor.text(), "foo bar");
    assert_eq!(editor.cursor(), (0, 3));
}

#[test]
fn sort_lines_orders_the_selected_block() {
    let mut editor = editor();
    editor.set_text("c\na\nb\nd");
    editor.set_cursor(0, 0, false);
    editor.move_cursor_with_selection(2, 0, true);
    editor.sort_lines();
    assert_eq!(editor.text(), "a\nb\nc\nd");
}

/// With nothing selected, the whole document is sorted.
///
/// A collapsed caret is the common case (the user just pressed the chord), and the
/// method's own summary promises "the whole document when none are selected". Reading
/// the caret's bounds literally instead sorted only the line the caret sat on, which is
/// a silent partial sort — the demo's `line_commands_edit_the_document` caught it.
#[test]
fn sort_lines_sorts_the_whole_document_when_nothing_is_selected() {
    let mut editor = editor();
    editor.set_text("beta\nalpha");
    editor.set_cursor(0, 0, false);
    assert!(!editor.has_selection(), "the premise: a collapsed caret");
    editor.sort_lines();
    assert_eq!(editor.text(), "alpha\nbeta");
}

#[test]
fn goto_line_moves_to_the_first_non_blank_column() {
    let mut editor = editor();
    editor.set_text("zero\n    two\nthree");
    editor.goto_line(1);
    assert_eq!(editor.cursor(), (1, 4));
    editor.goto_line(999);
    assert_eq!(editor.cursor(), (2, 0));
}

#[test]
fn trim_trailing_whitespace_cleans_every_line() {
    let mut editor = editor();
    editor.set_text("a  \nb\t\nc");
    editor.trim_trailing_whitespace();
    assert_eq!(editor.text(), "a\nb\nc");
}

// ── 7. Find & replace ───────────────────────────────────────────────────────

#[test]
fn find_bar_tracks_hits_and_navigates() {
    let mut editor = editor();
    editor.set_text("foo bar foo baz foo");
    editor.open_find(false);
    assert!(editor.find_visible());
    editor.set_search_query("foo");
    assert_eq!(editor.search_matches().len(), 3);
    editor.find_next(false);
    let first = editor.selected_text();
    editor.find_next(false);
    let second = editor.selected_text();
    assert_eq!(first, second);
    assert_eq!(first.as_deref(), Some("foo"));
    editor.close_find();
    assert!(!editor.find_visible());
}

#[test]
fn replace_all_rewrites_every_hit_in_one_step() {
    let mut editor = editor();
    editor.set_text("a-b-c");
    editor.open_find(true);
    editor.set_search_query("-");
    editor.set_search_replacement("+");
    let replaced = editor.replace_all();
    assert_eq!(replaced, 2);
    assert_eq!(editor.text(), "a+b+c");
    assert!(editor.undo());
    assert_eq!(editor.text(), "a-b-c");
}

// ── 8. Folding ──────────────────────────────────────────────────────────────

#[test]
fn folding_hides_interior_lines_and_unfolding_restores_them() {
    let mut editor = editor_with(CodeEditorConfig::new().language(LanguageId::Rust));
    editor.set_text("fn main() {\n    let x = 1;\n    let y = 2;\n}");
    editor.fold(0, 3);
    assert!(editor.is_line_folded(0));
    assert_eq!(editor.folded_line_count(), 3);
    editor.unfold_all();
    assert_eq!(editor.folded_line_count(), 0);
}

/// `is_line_folded` must agree with `folded_line_count` at any fold count.
///
/// They used to answer from *different* sources — this predicate scanned the
/// derived `folded_lines` cache while the count read the model. The two agree in
/// every configuration that actually compiles today, so this is a consistency
/// guard rather than a reproduction: it pins the invariant that the read paths
/// cannot diverge, and it exceeds the `MiniVec` capacity so the cache cannot hold
/// every folded start. If `code_editor` is ever enabled on an `alloc_frugal`
/// build, this is the test that would catch the drift first.
#[test]
fn folding_more_regions_than_the_cache_holds_stays_consistent() {
    let mut editor = editor_with(CodeEditorConfig::new().language(LanguageId::Rust));
    // 100 foldable regions, comfortably past the 64-element cache.
    let mut text = String::new();
    for i in 0..100 {
        text.push_str(&format!("fn f{i}() {{\n    let x = {i};\n}}\n"));
    }
    editor.set_text(&text);

    let last_line = editor.line_count().saturating_sub(1);
    let mut line = 0usize;
    while line < editor.line_count() {
        editor.fold(line, (line + 2).min(last_line));
        line += 3;
    }
    let folded = editor.fold_regions().iter().filter(|r| r.folded).count();
    assert!(folded > 64, "the test must exceed the 64-element cache, got {folded}");

    // Every folded region must be reported, including one the cache would have
    // had to drop first.
    let mut folded_starts: Vec<usize> =
        editor.fold_regions().iter().filter(|r| r.folded).map(|r| r.start_line).collect();
    folded_starts.sort_unstable();
    for start in [folded_starts[0], *folded_starts.last().expect("non-empty")] {
        assert!(
            editor.is_line_folded(start),
            "folded region at line {start} must be reported as folded"
        );
    }

    // A line that is NOT folded must not be reported as folded either — the
    // predicate has to stay exact, not just permissive.
    let unfolded = (0..editor.line_count()).find(|l| !folded_starts.contains(l));
    if let Some(line) = unfolded {
        assert!(!editor.is_line_folded(line));
    }

    editor.unfold_all();
    assert_eq!(editor.folded_line_count(), 0);
    assert!(!editor.is_line_folded(folded_starts[0]));
}

// ── 9. Tabs ─────────────────────────────────────────────────────────────────

#[test]
fn buffers_open_switch_and_close() {
    let mut editor = editor();
    let first = editor.active_buffer();
    let second = editor.open_buffer("second.rs", "fn b() {}");
    assert_eq!(editor.active_buffer(), second);
    assert_eq!(editor.text(), "fn b() {}");
    assert!(editor.activate_buffer(first));
    assert_eq!(editor.text(), "");
    assert!(editor.close_buffer(second));
    assert_eq!(editor.buffers().len(), 1);
}

// ── S-58..S-61 tab/history/read-only regression tests ────────────────────

#[test]
fn closing_the_active_tab_keeps_the_survivor_content() {
    let mut editor = editor();
    editor.set_text("original A");
    let b = editor.open_buffer("B", "original B");
    assert_eq!(editor.active_buffer(), b);
    assert_eq!(editor.text(), "original B");

    assert!(editor.close_buffer(b));
    assert_eq!(editor.buffers().len(), 1);
    assert_eq!(editor.text(), "original A", "the surviving tab keeps its own text");
    assert_eq!(editor.buffers()[0].text, "original A");
    assert!(editor.is_modified(), "and its modified state is preserved");
}

#[test]
fn closing_first_middle_and_last_active_tabs_keeps_every_survivor() {
    let mut editor = editor();
    editor.set_text("A");
    editor.open_buffer("B", "B");
    editor.open_buffer("C", "C");

    // Active is C (last). Close it -> B survives and becomes active.
    assert!(editor.close_buffer(editor.active_buffer()));
    assert_eq!(editor.text(), "B");
    // Active is B (middle, index 1 of [A, B]). Close it -> A survives.
    assert!(editor.close_buffer(editor.active_buffer()));
    assert_eq!(editor.text(), "A");
    // Active is A (first). Closing the last buffer empties it instead.
    assert!(editor.close_buffer(editor.active_buffer()));
    assert_eq!(editor.text(), "");
}

#[test]
fn closing_an_inactive_tab_preserves_the_active_content() {
    let mut editor = editor();
    editor.set_text("active text");
    let inactive = editor.open_buffer("inactive", "inactive text");
    assert!(editor.activate_buffer(0));
    assert_eq!(editor.text(), "active text");

    assert!(editor.close_buffer(inactive));
    assert_eq!(editor.buffers().len(), 1);
    assert_eq!(editor.text(), "active text");
}

#[test]
fn closing_an_earlier_tab_keeps_the_active_cursor_and_text() {
    let mut editor = editor();
    editor.set_text("A");
    editor.open_buffer("B", "BB");
    editor.open_buffer("C", "CCC");
    editor.set_cursor(0, 2, false);

    // The active buffer is C at index 2; removing A shifts it to index 1. Its own caret
    // snapshot must move with it rather than being written into a neighbour's slot.
    assert!(editor.close_buffer(0));
    assert_eq!(editor.buffers().len(), 2);
    assert_eq!(editor.active_buffer(), 1);
    assert_eq!(editor.text(), "CCC");
    assert_eq!(editor.cursor(), (0, 2));
}

#[test]
fn untracked_switch_invalidates_cross_document_history() {
    let mut editor = editor();
    let a = editor.active_buffer();
    editor.set_text("xAAAA");
    let b = editor.open_buffer("B", "BBBB");

    assert!(editor.activate_buffer_untracked(a));
    editor.clear_history();
    editor.insert("y");
    assert_eq!(editor.text(), "yxAAAA");

    assert!(editor.activate_buffer_untracked(b));
    // The range command recorded against A was invalidated on the untracked
    // switch, so undo must not splice into B.
    assert!(!editor.can_undo(), "the history must be cleared on the switch");
    assert!(!editor.undo());
    assert_eq!(editor.text(), "BBBB");
}

#[test]
fn read_only_spans_do_not_leak_across_buffers() {
    let mut editor = editor();
    editor.set_text("locked A");
    editor.add_read_only_span(ReadOnlySpan::lines(0, 0));
    assert!(!editor.is_position_editable(TextPosition::new(0, 0)), "A's line 0 is locked");

    editor.open_buffer("B", "editable B");
    assert!(editor.is_position_editable(TextPosition::new(0, 0)), "B's line 0 is not locked");
    editor.insert("x");
    assert_eq!(editor.text(), "xeditable B");
}

#[test]
fn a_no_change_outdent_does_not_mark_dirty_or_emit() {
    use std::sync::{Arc, Mutex};

    let mut editor = editor();
    editor.set_text("plain");
    editor.mark_saved();
    assert!(!editor.is_modified());

    let emitted = Arc::new(Mutex::new(0usize));
    let sink = Arc::clone(&emitted);
    editor.text_changed.connect(move |_| *sink.lock().unwrap() += 1);

    editor.set_cursor(0, 0, false);
    editor.outdent_selection();

    assert_eq!(editor.text(), "plain");
    assert!(!editor.is_modified(), "a no-change transform must not mark the document dirty");
    assert_eq!(*emitted.lock().unwrap(), 0, "and must not fire text_changed");
}

// ── 10. Rendering ───────────────────────────────────────────────────────────

#[test]
fn draw_produces_svg_output() {
    let mut editor = editor();
    editor.set_text("fn main() {\n    let x = 1;\n}");
    editor.set_markers(vec![DiagnosticMarker::new(1, "unused", MarkerSeverity::Warning)]);
    let svg = render_to_svg(&mut editor);
    assert!(svg.starts_with("<svg"));
    assert!(svg.len() > 100);
}

#[test]
fn draw_with_multiple_cursors_stays_well_formed() {
    let mut editor = editor();
    editor.set_text("alpha\nbeta\ngamma");
    editor.set_cursor(0, 0, false);
    assert!(editor.add_cursor_below());
    assert!(editor.add_cursor_below());
    let svg = render_to_svg(&mut editor);
    assert!(svg.starts_with("<svg"));
    assert!(svg.ends_with("</svg>"));
}

#[test]
fn whitespace_and_ruler_overlays_render_without_panicking() {
    let mut editor = editor_with(CodeEditorConfig::new().show_whitespace(true).column_ruler(10));
    editor.set_text("let x = 1;\n\tlet y = 2;");
    let svg = render_to_svg(&mut editor);
    assert!(svg.starts_with("<svg"));
    assert!(svg.ends_with("</svg>"));
}

#[test]
fn rect_for_range_is_available_for_a_valid_selection() {
    let editor = editor();
    let rect = editor.rect_for_range(TextPosition::new(0, 0), TextPosition::new(0, 5));
    assert!(rect.is_some());
}

#[test]
fn position_at_point_is_inside_the_document() {
    let editor = editor();
    let position = editor.position_at_point(Point::new(200, 120));
    assert!(position.is_some());
}

/// The editor's palette follows the active appearance, so it is not a white slab in a dark window.
///
/// Regression (BLUE21 P4-4): the constructor used `SyntaxPalette::default()` unconditionally, and
/// that default is the *light* palette. A dark host therefore got a near-white editor background
/// with dark token ink inside a dark window — the same shape `radar_chart` and `font_preview` had.
/// The assertion is a relation between the two palettes, not two literals: the dark background must
/// be darker than the light one, and each palette's plain ink must be legible on its own ground.
#[test]
fn the_syntax_palette_has_a_dark_counterpart_that_reads_on_its_own_ground() {
    let light = SyntaxPalette::light();
    let dark = SyntaxPalette::dark();

    assert!(
        dark.background.luminance() < light.background.luminance(),
        "the dark palette's editor ground must be the darker of the two"
    );
    assert!(
        dark.chrome_background.luminance() < light.chrome_background.luminance(),
        "and its chrome with it"
    );
    for palette in [&light, &dark] {
        let plain = palette.color_for(TokenKind::Plain);
        assert!(
            plain.contrast_ratio(palette.background) >= 4.5,
            "plain text must clear the AA floor on its own ground: {:.2}:1",
            plain.contrast_ratio(palette.background)
        );
        let comment = palette.color_for(TokenKind::Comment);
        assert!(
            comment.contrast_ratio(palette.background) >= 4.5,
            "a comment must be readable, not merely present: {:.2}:1",
            comment.contrast_ratio(palette.background)
        );
        // Every category is distinct from plain: a palette whose keywords look like identifiers is
        // a palette a reader cannot scan.
        for kind in [TokenKind::Keyword, TokenKind::Type, TokenKind::Function, TokenKind::String] {
            assert_ne!(
                palette.color_for(kind),
                plain,
                "{kind:?} must be distinguished from plain text"
            );
        }
    }
    assert_ne!(
        SyntaxPalette::default(),
        dark,
        "the default stays the light palette so an unthemed build is unchanged"
    );
    assert_eq!(SyntaxPalette::default(), light, "and it is exactly the light one");
}

/// A freshly constructed editor picks the palette that matches the active appearance.
///
/// This is the half the palette test above cannot cover: that test proves both palettes exist and
/// read correctly, while this one proves the *constructor* selects the right one. Regression
/// (BLUE21 P4-4): it selected the light one unconditionally, so the dark census SVG carried a
/// near-white editor inside a dark window.
#[test]
fn a_fresh_editor_picks_the_palette_that_matches_the_active_appearance() {
    let _guard = crate::style::theme_test_guard();
    {
        let mut manager = crate::theme::global_theme_manager();
        manager.register_theme(crate::theme::Theme::default());
        manager.register_theme(crate::theme::Theme::dark());
    }

    crate::theme::global_theme_manager().set_appearance(crate::theme::AppearanceMode::Light);
    let light = editor().palette().background;
    crate::theme::global_theme_manager().set_appearance(crate::theme::AppearanceMode::Dark);
    let dark = editor().palette().background;

    assert!(
        dark.luminance() < light.luminance(),
        "the dark editor must have the darker ground: light={light:?} dark={dark:?}"
    );
    assert_eq!(light, SyntaxPalette::light().background, "light selects the light palette");
    crate::theme::global_theme_manager().set_appearance(crate::theme::AppearanceMode::Light);
}

/// The two palettes are opposite in the way that matters: every dark token ink is lighter than its
/// light counterpart, and every one clears the AA floor on its own ground.
///
/// # Why this replaces a pixel assertion
///
/// A first attempt rendered the editor with text and compared the emitted token fills. That
/// assertion **did not bear weight**: the renderer pushes a token's ink toward the *field* it sits
/// on, and the field follows the theme — so the two appearances' token fills differ even when both
/// draw the same palette, and forcing the light palette into the dark editor still left the dark
/// render's tokens far lighter (min luminance 181 vs the light render's max 68). The palette's own
/// effect is entangled with the field blend at that level.
///
/// The property that *is* the defect is a property of the palette itself — a light-ground palette
/// used on a dark ground — so it is asserted on the palettes, where it is exact, rather than on a
/// derivation that cannot separate the two.
#[test]
fn every_dark_token_ink_is_lighter_than_its_light_counterpart() {
    let light = SyntaxPalette::light();
    let dark = SyntaxPalette::dark();
    let mut checked = 0;
    for kind in [
        TokenKind::Plain,
        TokenKind::Keyword,
        TokenKind::Type,
        TokenKind::Function,
        TokenKind::String,
        TokenKind::Comment,
        TokenKind::Number,
    ] {
        let l = light.color_for(kind);
        let d = dark.color_for(kind);
        assert!(
            d.luminance() > l.luminance(),
            "{kind:?} must be a lighter ink in the dark palette: light={l:?} dark={d:?}"
        );
        assert!(
            d.contrast_ratio(dark.background) >= 4.5,
            "{kind:?} must clear the AA floor on the dark ground: {:.2}:1",
            d.contrast_ratio(dark.background)
        );
        checked += 1;
    }
    assert_eq!(checked, 7, "the loop must actually cover the categories it names");
}

// ── Text version and version-guarded edits (BLUE26 B26.08) ──────────────────

/// The revision must start at zero and advance on every committed change.
#[test]
fn the_revision_advances_on_each_committed_edit() {
    let mut editor = editor();
    assert_eq!(editor.revision(), 0, "a fresh document is revision 0");
    editor.set_text("hello");
    let after_set = editor.revision();
    assert!(after_set > 0, "setting the text is a committed change");

    editor.insert("!");
    assert!(editor.revision() > after_set, "an insert advances the revision");
}

/// A no-op change must not advance the revision — otherwise a host would treat an unchanged
/// document as changed and invalidate cached work for nothing.
#[test]
fn a_no_op_change_does_not_advance_the_revision() {
    let mut editor = editor();
    editor.set_text("hello");
    let before = editor.revision();
    // Setting the same text again is not a change.
    editor.set_text("hello");
    assert_eq!(editor.revision(), before, "an identical set_text is not an edit");

    // A guarded replace with empty text over an empty range is not a change either.
    let revision = editor
        .replace_range(before, TextPosition::new(0, 0), TextPosition::new(0, 0), "")
        .expect("a same-revision no-op is accepted");
    assert_eq!(revision, before, "an empty replace is not an edit");
}

/// A replace against the current revision must apply, and bump the revision.
#[test]
fn a_replace_at_the_current_revision_applies() {
    let mut editor = editor();
    editor.set_text("hello world");
    let revision = editor.revision();
    let next = editor
        .replace_range(revision, TextPosition::new(0, 6), TextPosition::new(0, 11), "there")
        .expect("the revision matches");
    assert_eq!(editor.text(), "hello there");
    assert!(next > revision, "the applied edit advanced the revision");
}

/// A replace against a **stale** revision must be refused and leave the text untouched.
///
/// This is the whole point of the guard: a fix computed from an old snapshot must not be applied to
/// text that has since changed.
#[test]
fn a_replace_at_a_stale_revision_is_refused() {
    let mut editor = editor();
    editor.set_text("hello");
    let stale = editor.revision();
    // The document moves on after the caller captured `stale`.
    editor.insert("!");

    let result = editor.replace_range(stale, TextPosition::new(0, 0), TextPosition::new(0, 1), "H");
    assert!(
        matches!(result, Err(EditRejection::StaleRevision { .. })),
        "a stale edit must be refused, got {result:?}"
    );
    assert_eq!(editor.text(), "!hello", "a refused edit must not touch the text");
}

/// A replace on a read-only editor must be refused, distinctly from a stale one.
#[test]
fn a_replace_on_a_read_only_editor_is_refused() {
    let mut editor = editor();
    editor.set_text("hello");
    editor.set_read_only(true);
    let revision = editor.revision();
    let result =
        editor.replace_range(revision, TextPosition::new(0, 0), TextPosition::new(0, 1), "H");
    assert_eq!(result, Err(EditRejection::ReadOnly));
    assert_eq!(editor.text(), "hello");
}

/// A replace over a **backwards** range must edit the same span as a forwards one.
#[test]
fn a_backwards_range_edits_the_same_span() {
    let mut editor = editor();
    editor.set_text("abcdef");
    let revision = editor.revision();
    // `start` after `end`: the caller handed over an unnormalised selection.
    editor
        .replace_range(revision, TextPosition::new(0, 4), TextPosition::new(0, 1), "X")
        .expect("the revision matches");
    assert_eq!(editor.text(), "aXef", "the range must be normalised before editing");
}

/// A Unicode edit must be positioned by character, not byte, so a multi-byte neighbour is untouched.
#[test]
fn a_unicode_range_edit_uses_character_columns() {
    let mut editor = editor();
    editor.set_text("héllo wörld");
    let revision = editor.revision();
    // Columns 6..11 are `wörld` in *characters*; a byte column would land mid-codepoint.
    editor
        .replace_range(revision, TextPosition::new(0, 6), TextPosition::new(0, 11), "there")
        .expect("the revision matches");
    assert_eq!(editor.text(), "héllo there");
}

/// A multi-line replacement must leave the caret on the last inserted line.
#[test]
fn a_multi_line_replace_places_the_caret_at_the_insertion_end() {
    let mut editor = editor();
    editor.set_text("one three");
    let revision = editor.revision();
    editor
        .replace_range(revision, TextPosition::new(0, 4), TextPosition::new(0, 9), "two\nthree")
        .expect("the revision matches");
    assert_eq!(editor.text(), "one two\nthree");
    assert_eq!(editor.caret(), TextPosition::new(1, 5), "the caret ends after the inserted text");
}

// ── Editor family fixes (ED-23, ED-27, ED-34, ED-35, ED-26) ─────────────────

#[test]
fn the_undo_limit_is_configurable_and_reaches_the_stack() {
    let mut editor = editor_with(CodeEditorConfig::new().undo_stack_limit(7));
    assert_eq!(editor.config().undo_stack_limit, 7);
    editor.set_text("one");
    editor.set_cursor(0, 3, false);
    editor.insert(" two");
    assert!(editor.undo_depth() >= 1);

    editor.set_undo_limit(2);
    assert_eq!(editor.config().undo_stack_limit, 2);
    assert!(editor.undo_depth() <= 2);
}

#[test]
fn case_insensitive_search_matches_the_same_hits_including_non_ascii() {
    let mut editor = editor();
    editor.set_text("Alpha alpha ÄLPHA\nbeta");
    editor.set_search_options(SearchOptions {
        case_sensitive: false,
        whole_word: false,
        ..SearchOptions::default()
    });
    editor.set_search_query("alpha");
    assert_eq!(editor.search_matches().len(), 2, "two ASCII spellings");
    editor.set_search_query("älpha");
    assert_eq!(editor.search_matches().len(), 1, "the non-ASCII spelling still matches");
}

#[test]
fn search_result_reports_the_active_hit_and_its_position() {
    let mut editor = editor();
    editor.set_text("one two one\nthree one");
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&seen);
    editor.search_result.connect_ref(move |hit| sink.lock().unwrap().push(*hit));

    editor.set_search_query("one");
    let hits = seen.lock().unwrap().clone();
    assert_eq!(hits.last().copied(), Some((1, 3, 1, 1)));
}

#[test]
fn goto_bar_commits_a_one_based_line_number() {
    let mut editor = editor();
    editor.set_text("one\ntwo\nthree");
    editor.open_goto_bar();
    assert!(editor.goto_bar_visible());
    editor.find.query = "3".to_string();
    assert!(editor.commit_goto());
    assert_eq!(editor.cursor().0, 2, "line 3 is index 2");
    assert!(!editor.goto_bar_visible());
}

/// RW-113: a host can pre-fill the goto bar and jump to a line/column in one call.
#[test]
fn goto_bar_accepts_a_prefilled_line_and_column() {
    let mut editor = editor();
    editor.set_text("one\ntwo\nthree");

    editor.set_goto_text("3:2");
    assert!(editor.goto_bar_visible(), "pre-filling opens the bar");
    assert!(editor.commit_goto());
    assert_eq!(editor.cursor(), (2, 1), "line 3 column 2, both one-based");

    assert!(editor.goto_to(2, 2), "the one-call form shares the parser");
    assert_eq!(editor.cursor(), (1, 1));

    editor.set_goto_text("nope");
    assert!(!editor.commit_goto(), "a non-numeric entry is refused");
    assert_eq!(editor.cursor(), (1, 1), "a refused entry leaves the caret alone");

    assert!(!editor.goto_to(0, 1), "line 0 does not exist");
    assert!(!editor.goto_to(99, 1), "a line past the end is refused");
    assert_eq!(editor.cursor(), (1, 1));
}

/// RW-114: structural selection expands and then shrinks back through the same positions.
#[test]
fn structural_selection_shrinks_back_through_its_history() {
    use crate::widget::special_widgets::code_editor::syntax::StructuralKind;

    let mut editor = editor();
    editor.set_text("let value = (1 + 2);");
    // The caret sits on the `1` inside the brackets.
    editor.set_caret(TextPosition::new(0, 13), false);
    let original = editor.cursor();

    assert!(editor.expand_selection(StructuralKind::Word), "the number is a word");
    let word = editor.cursor();
    assert_ne!(word, original);
    assert!(editor.expand_selection(StructuralKind::Bracket), "the enclosing pair");
    let pair = editor.cursor();
    assert_ne!(pair, word);

    assert!(editor.shrink_selection());
    assert_eq!(editor.cursor(), word, "one step back is the word");
    assert!(editor.shrink_selection());
    assert_eq!(editor.cursor(), original, "two steps back is the original caret");
    assert!(!editor.shrink_selection(), "an empty history refuses");
    assert_eq!(editor.cursor(), original);
}

/// RW-114: an edit invalidates the saved selections rather than restoring stale positions.
#[test]
fn an_edit_clears_the_structural_selection_history() {
    use crate::widget::special_widgets::code_editor::syntax::StructuralKind;

    let mut editor = editor();
    editor.set_text("alpha beta");
    editor.set_caret(TextPosition::new(0, 2), false);
    assert!(editor.expand_selection(StructuralKind::Word));
    editor.insert("x");
    assert!(!editor.shrink_selection(), "the pre-edit selection is gone");
}

#[test]
fn zoom_methods_emit_a_signal_and_clamp() {
    let mut editor = editor();
    let sizes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&sizes);
    editor.zoom_changed.connect_ref(move |size| sink.lock().unwrap().push(*size));

    let initial = editor.config().font_size;
    editor.zoom_in();
    assert_eq!(editor.config().font_size, initial + 1.0);
    editor.zoom_out();
    assert_eq!(editor.config().font_size, initial);
    editor.reset_zoom();
    assert_eq!(editor.config().font_size, super::types::DEFAULT_FONT_SIZE);
    assert!(!sizes.lock().unwrap().is_empty());
}

#[test]
fn preedit_screen_origin_is_available_only_while_composing() {
    let mut editor = editor();
    editor.set_text("hello");
    assert!(editor.preedit_screen_origin().is_none());
    editor
        .handle_event(&crate::event::Event::ImePreedit {
            text: "世".to_string(), cursor: Some(3)
        });
    assert!(editor.preedit_screen_origin().is_some());
}

#[test]
fn toggling_a_breakpoint_reports_the_new_state() {
    let mut editor = editor();
    editor.set_text("one\ntwo\nthree");
    let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&events);
    editor.breakpoint_toggled.connect_ref(move |event| sink.lock().unwrap().push(*event));

    assert!(editor.toggle_breakpoint(1));
    assert!(editor.is_breakpoint(1));
    assert!(!editor.toggle_breakpoint(1));
    assert_eq!(*events.lock().unwrap(), vec![(1, true), (1, false)]);
}

/// Shift+Tab is the outdent gesture. Only Alt was checked, so Shift+Tab inserted another
/// indent unit and outdent was unreachable on Windows/Linux (where Alt+Tab is the window
/// manager's).
#[test]
fn shift_tab_outdents_without_a_snippet() {
    let mut editor = editor();
    editor.set_text("    let x = 1;");
    editor.set_cursor(0, 4, false);

    editor.handle_key_press(9, 1); // Tab + Shift

    assert_eq!(editor.text(), "let x = 1;");
}

/// AltGr arrives as Ctrl+Alt on Windows. The Ctrl shortcuts must not fire for it, or
/// typing an AltGr character also cuts/undoes/selects all.
#[test]
fn altgr_does_not_run_control_shortcuts() {
    let mut editor = editor();
    editor.set_text("abc\ndef");
    editor.select_line(0);

    editor.handle_key_press(88, 2 | 4); // Ctrl + Alt + X (AltGr+X)

    assert_eq!(editor.text(), "abc\ndef", "the document is untouched");
}

/// A find/goto query is chrome, not document content: a read-only buffer can still be
/// searched. The editable gate used to reject the text before the find branch ran.
#[test]
fn a_read_only_editor_accepts_find_query_text() {
    let mut editor = editor();
    editor.set_read_only(true);
    editor.open_find(false);

    editor.input_text("needle");

    assert_eq!(editor.find_state().query, "needle");
}

/// `a{2,}` is open-ended; parsing the empty second component as a failed number collapsed
/// it to “exactly two” and produced the wrong spans for find/replace.
#[test]
fn open_ended_repetition_matches_the_whole_run() {
    let editor = {
        let mut editor = editor();
        editor.set_text("aaaaaaaa");
        editor
    };
    let matches = editor
        .find_all_with("a{2,}", SearchOptions { use_regex: true, ..SearchOptions::default() });
    assert_eq!(matches.len(), 1, "one greedy run, got {matches:?}");
    assert_eq!((matches[0].start_column, matches[0].end_column), (0, 8));
}

/// Tab on a multi-line selection is a block indent regardless of where the anchor column
/// falls. Requiring the selection to start in the indentation replaced the whole block with
/// one indent unit instead.
#[test]
fn tab_over_a_mid_line_multiline_selection_indents_instead_of_replacing() {
    let mut editor = editor();
    editor.set_text("a\nb\nc");
    editor.set_cursor(2, 1, false);
    editor.set_cursor(0, 0, true);

    editor.handle_key_press(9, 0);

    assert_eq!(editor.text(), "    a\n    b\n    c");
}

/// Sorting a selected range must leave that range selected. The old code hard-coded the
/// anchor to `(0,0)`, so the next typed character replaced almost the whole document.
#[test]
fn sorting_a_selected_range_leaves_only_that_range_selected() {
    let mut editor = editor();
    editor.set_text("c\nb\na\n");
    editor.set_cursor(1, 0, false);
    editor.set_cursor(0, 0, true);

    editor.sort_lines();

    assert_eq!(editor.text(), "b\nc\na\n");
    assert_eq!(editor.cursor.anchor.line, 0);
    assert_eq!(editor.cursor.head.line, 1);
}

/// Carets that project onto one position are merged, so the next keystroke edits once.
///
/// Backspace with carets at adjacent columns deletes both characters and leaves both
/// carets at the join; without the merge, typing inserted twice at that spot and the
/// set contradicted the deduplication `caret_count` documents.
#[test]
fn carets_projected_onto_one_position_are_merged() {
    let mut editor = editor();
    editor.set_text("abcde");
    editor.set_cursor(0, 3, false);
    assert!(editor.add_cursor_at(TextPosition::new(0, 4)));

    editor.backspace();

    assert_eq!(editor.caret_count(), 1, "both carets now name the same position");
    editor.insert("x");
    assert_eq!(editor.text(), "abxe", "one keystroke must insert once");
}

/// An undo that shortens the document drops carets it can no longer place.
///
/// `restore_history_text` clamped only the primary caret, unlike `set_text`, which
/// clears the whole caret set for a wholesale replacement.
#[test]
fn an_undo_that_shortens_the_document_moves_its_secondary_carets() {
    let mut editor = editor();
    editor.set_text("start");
    editor.set_caret(TextPosition::new(0, 0), false);
    editor.insert(&"\nline".repeat(200));
    editor.set_caret(TextPosition::new(1, 0), false);
    assert!(editor.add_cursor_at(TextPosition::new(150, 0)));

    assert!(editor.undo());

    assert_eq!(editor.line_count(), 1, "the undo restored the one-line document");
    let last = editor.line_count() - 1;
    assert!(
        editor.cursors().carets().iter().all(|caret| caret.head.line <= last),
        "every caret must point into the restored document"
    );
}
