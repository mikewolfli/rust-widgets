// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The disabled-state half of the S2 five-element matrix for `CodeEditor`.
//!
//! The editor's other four elements already have coverage; an inert editor did not. These tests
//! pin the two facts a caller depends on: a disabled editor accepts no edit and moves no caret,
//! and it still paints (with the disabled ink) rather than disappearing.

use super::*;
use crate::core::{Point, Rect};
use crate::event::{Event, EventHandler};
use crate::widget::Widget;

fn editor() -> CodeEditor {
    let mut editor = CodeEditor::new(Rect::new(0, 0, 480, 240));
    editor.set_text("abc");
    editor
}

#[test]
fn a_disabled_editor_ignores_text_and_pointer_input() {
    let mut editor = editor();
    // The same input edits an enabled editor, so the zero below is the guard and not a no-op.
    editor.handle_event(&Event::text_input("Z"));
    assert!(editor.text().contains('Z'), "an enabled editor accepts text");
    let edited = editor.text();

    let caret = editor.cursor();
    editor.set_enabled(false);
    editor.handle_event(&Event::text_input("Q"));
    assert_eq!(editor.text(), edited, "a disabled editor must not edit the buffer");

    editor.handle_event(&Event::MousePress { pos: Point::new(20, 20), button: 1, modifiers: 0 });
    editor.handle_event(&Event::MouseRelease { pos: Point::new(20, 20), button: 1, modifiers: 0 });
    assert_eq!(editor.cursor(), caret, "a disabled editor must not move the caret");
}

#[test]
fn a_disabled_editor_still_paints_an_inert_surface() {
    let mut editor = editor();
    let enabled = crate::widget::svg::render_to_svg(&mut editor);
    editor.set_enabled(false);
    let disabled = crate::widget::svg::render_to_svg(&mut editor);
    assert!(disabled.starts_with("<svg"));
    assert_ne!(enabled, disabled, "disabled ink is visible in the paint");
}
