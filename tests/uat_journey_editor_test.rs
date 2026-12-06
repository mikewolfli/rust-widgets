// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S7-03: a user-acceptance journey for the code editor.
//!
//! The journey is the shape a user actually takes through the control: open a document, edit it
//! (then undo and redo), search it through the find bar, collapse a block, switch the appearance,
//! and put the viewport back where it was. Every step is driven through a published API, read back
//! through the published capability contract where one exists, and proven visible by comparing
//! frames painted by the shared [`uat_headless`] scene.
//!
//! # Public-API boundaries recorded by this journey
//!
//! **Session save/restore.** `CodeEditor` (like `MarkdownEditor`) does **not** implement
//! [`rust_widgets::widget::SaveState`], so `collect_save_state` / `restore_save_state` cannot
//! persist an editor instance. The nearest honest session contract the control publishes is its
//! viewport: [`CodeEditor::viewport_snapshot`] captures the first visual row, the horizontal
//! offset and the caret, and [`CodeEditor::apply_viewport`] restores them without touching the
//! undo history or the modified flag. This journey round-trips that snapshot; a broader session
//! record (active buffer, find policy, fold set) remains a host responsibility because the control
//! publishes no widget-level save blob.
//!
//! **Find.** The editor's in-editor find bar is a model
//! ([`CodeEditor::find_state`]) reached through `open_find` / `set_search_query` / `find_next`.
//! The standalone [`FindBar`] companion is a separate mounted widget with its own published
//! `query`, `visible` and `match_count` properties. Both are exercised, because a host that embeds
//! the companion controls must not be assumed to use the in-editor model.
//!
//! **Theme.** The process-wide theme is switched with `global_theme_manager().set_appearance`
//! and the public `reapply_active_theme()` drain. The editor keeps its own `SyntaxPalette`, whose
//! rebuild lives in the public `Widget::set_state_theme_hook`; this harness paints the tree
//! directly instead of running a frame, so the journey invokes that hook explicitly after each
//! switch. [`SyntaxPalette::for_active_appearance`] is the resolver the hook itself uses, so the
//! assertion compares against the control's own answer rather than a test-local colour guess.

#![cfg(all(full_widgets, feature = "code-editor"))]

mod uat_headless;

use std::any::Any;
use std::sync::atomic::Ordering;

use rust_widgets::core::{ObjectId, Rect};
use rust_widgets::platform::with_platform;
use rust_widgets::theme::{
    global_theme_manager, theme_snapshot, theme_test_guard, AppearanceMode,
};
use rust_widgets::widget::capability::{read_widget_property_by_id, CapabilityValue};
use rust_widgets::widget::runtime::{with_widget, with_widget_mut};
use rust_widgets::widget::special_widgets::code_editor::{
    CodeEditor, SyntaxPalette, TextPosition, ViewportSnapshot,
};
use rust_widgets::widget::{FindBar, Widget};

use uat_headless::HeadlessScene;

/// Reads the mounted editor through the runtime access hook and downcasts to its concrete type.
fn editor_ref<R>(id: ObjectId, f: impl FnOnce(&CodeEditor) -> R) -> R {
    with_widget(id, |widget| {
        let editor = (widget as &dyn Any)
            .downcast_ref::<CodeEditor>()
            .expect("the mounted control must be the code editor this journey created");
        f(editor)
    })
    .expect("the code editor must be mounted")
}

/// Mutable counterpart to [`editor_ref`].
fn editor_mut<R>(id: ObjectId, f: impl FnOnce(&mut CodeEditor) -> R) -> R {
    with_widget_mut(id, |widget| {
        let editor = (widget as &mut dyn Any)
            .downcast_mut::<CodeEditor>()
            .expect("the mounted control must be the code editor this journey created");
        f(editor)
    })
    .expect("the code editor must be mounted")
}

/// Reads one published capability property, failing loudly when the control does not publish it.
fn published(scene: &HeadlessScene, id: ObjectId, name: &str) -> CapabilityValue {
    with_platform(scene.backend, || read_widget_property_by_id(id, name))
        .unwrap_or_else(|error| panic!("the control must publish `{name}`: {error:?}"))
}

#[test]
fn an_editor_journey_opens_edits_searches_folds_retints_and_restores_the_view() {
    let mut scene = HeadlessScene::open("UAT editor journey", 640, 480);
    let editor = scene.mount(CodeEditor::new(Rect::new(0, 0, 640, 440)));
    let find_bar = scene.mount(FindBar::new(Rect::new(0, 440, 640, 28)));

    assert_eq!(scene.size().width, 640);
    assert_eq!(scene.size().height, 480);
    assert_eq!(scene.text_of(editor), "", "a freshly opened editor starts empty");

    // ── Open ────────────────────────────────────────────────────────────────
    // A 46-line Rust-ish document: one foldable top-level block, two occurrences of "Ada", and
    // a trailing empty line so the caret can sit at the very end while typing.
    let mut document = String::from("fn main() {\n");
    document.push_str("    let name = \"Ada\";\n");
    document.push_str("    let total = 1;\n");
    for index in 0..40 {
        document.push_str(&format!("    let value_{index:02} = {index};\n"));
    }
    document.push_str("    let name = \"Ada\";\n");
    document.push_str("}\n");

    let empty = scene.snapshot("uat-editor-opened");
    scene.assert_repaint_is_stable("uat-editor-opened-stable");

    editor_mut(editor, |open| open.load_document(document.clone()));
    assert_eq!(
        scene.text_of(editor),
        document,
        "the opened document must reach the published `text` property"
    );
    assert_eq!(
        published(&scene, editor, "line_count"),
        CapabilityValue::UInt(46),
        "the published line count must describe the opened document"
    );
    scene.assert_changed_since(&empty, "uat-editor-loaded");

    // ── Edit, undo, redo ────────────────────────────────────────────────────
    scene.focus(editor);
    editor_mut(editor, |open| open.move_to_document_edge(1, false));
    let before_typing = scene.snapshot("uat-editor-before-typing");
    scene.assert_repaint_is_stable("uat-editor-before-typing-stable");

    const TYPED: &str = "let tau = 6;";
    scene.type_text(editor, TYPED);
    let typed_text = scene.text_of(editor);
    assert!(
        typed_text.ends_with(TYPED),
        "typed characters must be appended at the caret; got {typed_text:?}"
    );
    scene.assert_changed_since(&before_typing, "uat-editor-typed");
    assert_eq!(
        published(&scene, editor, "undo_depth"),
        CapabilityValue::UInt(1),
        "a contiguous single-line typing run is one undo checkpoint"
    );

    assert!(editor_mut(editor, |open| open.undo()), "undo must revert the typed run");
    assert_eq!(scene.text_of(editor), document, "undo must restore the opened document");
    assert_eq!(published(&scene, editor, "undo_depth"), CapabilityValue::UInt(0));
    assert!(editor_mut(editor, |open| open.can_redo()));

    assert!(editor_mut(editor, |open| open.redo()), "redo must reapply the typed run");
    assert_eq!(scene.text_of(editor), typed_text, "redo must restore the typed text");
    assert_eq!(published(&scene, editor, "undo_depth"), CapabilityValue::UInt(1));

    // ── Find ────────────────────────────────────────────────────────────────
    let before_find = scene.snapshot("uat-editor-before-find");
    editor_mut(editor, |open| open.open_find(false));
    assert!(
        editor_ref(editor, |open| open.find_visible()),
        "the in-editor find bar must be visible after `open_find`"
    );
    scene.assert_changed_since(&before_find, "uat-editor-find-open");

    let (hits, first_index, second_index, wrapped) = editor_mut(editor, |open| {
        open.set_search_query("Ada");
        let hits = open.search_matches().len();
        assert!(open.find_next(false));
        let first_index = open.find_state().display_index();
        assert!(open.find_next(false));
        let second_index = open.find_state().display_index();
        (hits, first_index, second_index, open.find_wrapped())
    });
    assert_eq!(hits, 2, "both `Ada` literals must be found");
    assert_eq!(first_index, 2, "the first request advances to the second hit");
    assert_eq!(second_index, 1, "the next request wraps to the first hit");
    assert!(wrapped, "wrapping past the last hit must be reported");

    editor_mut(editor, |open| open.close_find());
    assert!(!editor_ref(editor, |open| open.find_visible()));

    // The standalone companion bar has its own document snapshot and published properties.
    let text_after_redo = scene.text_of(editor);
    let bar_searches = scene.count_signal(find_bar, "search_changed");
    with_widget_mut(find_bar, |widget| {
        let bar = (widget as &mut dyn Any)
            .downcast_mut::<FindBar>()
            .expect("the mounted companion must be a FindBar");
        bar.open();
        bar.set_text(&text_after_redo);
        bar.set_query("Ada");
        assert_eq!(bar.match_count(), 2, "the companion must find both `Ada` literals");
        assert!(bar.find_next(), "the companion must select a hit");
        let (start, end) = bar.current_range().expect("a selected hit must have a byte range");
        assert_eq!(&text_after_redo[start..end], "Ada", "the selected range must be the match");
    })
    .expect("the companion find bar must be mounted");
    assert!(
        bar_searches.load(Ordering::SeqCst) >= 1,
        "selecting a hit must emit the companion's `search_changed` signal"
    );
    assert_eq!(
        published(&scene, find_bar, "match_count"),
        CapabilityValue::UInt(2),
        "the companion publishes its hit count"
    );
    assert_eq!(
        published(&scene, find_bar, "query"),
        CapabilityValue::String("Ada".to_string())
    );
    assert_eq!(published(&scene, find_bar, "visible"), CapabilityValue::Bool(true));

    // ── Fold ────────────────────────────────────────────────────────────────
    let before_fold = scene.snapshot("uat-editor-before-fold");
    assert!(
        editor_mut(editor, |open| open.fold_block_at(0)),
        "the top-level brace block must be foldable"
    );
    let (regions, folded_lines, start_folded, child_hidden) = editor_ref(editor, |open| {
        (
            open.fold_regions().len(),
            open.folded_line_count(),
            open.is_line_folded(0),
            open.is_line_hidden(1),
        )
    });
    assert_eq!(regions, 1, "the document has exactly one foldable block");
    assert_eq!(folded_lines, 44, "folding lines 0..=44 hides the 44 inner lines");
    assert!(start_folded, "the block's opening line stays visible as the fold row");
    assert!(child_hidden, "a line inside the block must be hidden");
    scene.assert_changed_since(&before_fold, "uat-editor-folded");

    editor_mut(editor, |open| open.unfold_all());
    assert_eq!(
        editor_ref(editor, |open| open.folded_line_count()),
        0,
        "unfold-all must restore every hidden line"
    );

    // ── Save state / restore ────────────────────────────────────────────────
    // The editor has no `SaveState` blob; its published session contract is the viewport
    // snapshot. Scroll away, then put the snapshot back and prove the view round-tripped.
    editor_mut(editor, |open| {
        open.apply_viewport(ViewportSnapshot {
            first_visual_row: 0,
            scroll_column: 0,
            caret: TextPosition::new(0, 0),
        });
        open.scroll_by(12);
    });
    let saved = editor_ref(editor, |open| open.viewport_snapshot());
    assert_eq!(saved.first_visual_row, 12, "the viewport must scroll to the requested row");

    editor_mut(editor, |open| open.scroll_by(-100));
    assert_eq!(
        editor_ref(editor, |open| open.first_visual_row()),
        0,
        "scrolling back must return to the document start"
    );
    editor_mut(editor, |open| open.apply_viewport(saved));
    assert_eq!(
        editor_ref(editor, |open| open.viewport_snapshot()),
        saved,
        "applying the captured viewport must restore the exact scroll and caret"
    );

    // ── Theme switch ────────────────────────────────────────────────────────
    // Serialise the process-wide theme with the guard integration tests are meant to use.
    let theme_guard = theme_test_guard();
    let original_theme = theme_snapshot().name().to_string();
    {
        let mut manager = global_theme_manager();
        assert!(
            manager.set_appearance(AppearanceMode::Light),
            "the light preset must be registered"
        );
    }
    rust_widgets::reapply_active_theme();
    editor_mut(editor, |open| open.set_state_theme_hook());
    assert_eq!(
        editor_ref(editor, |open| open.palette().clone()),
        SyntaxPalette::light(),
        "the editor must resolve the light syntax palette"
    );

    let before_theme = scene.snapshot("uat-editor-before-theme");
    {
        let mut manager = global_theme_manager();
        assert!(
            manager.set_appearance(AppearanceMode::Dark),
            "the dark preset must be registered"
        );
    }
    rust_widgets::reapply_active_theme();
    editor_mut(editor, |open| open.set_state_theme_hook());
    assert_eq!(theme_snapshot().name(), "dark", "the global theme must be dark");
    assert_eq!(
        editor_ref(editor, |open| open.palette().clone()),
        SyntaxPalette::dark(),
        "the editor must resolve the dark syntax palette from the active appearance"
    );
    scene.assert_changed_since(&before_theme, "uat-editor-dark-theme");

    {
        let mut manager = global_theme_manager();
        assert!(manager.set_theme(&original_theme), "the original theme must be restorable");
    }
    rust_widgets::reapply_active_theme();
    editor_mut(editor, |open| open.set_state_theme_hook());
    assert_eq!(theme_snapshot().name(), original_theme, "the theme must be restored");
    assert_eq!(
        editor_ref(editor, |open| open.palette().clone()),
        SyntaxPalette::for_active_appearance(),
        "the palette must follow the restored appearance"
    );
    drop(theme_guard);

    scene.assert_repaint_is_stable("uat-editor-final-stable");
    scene.close();
}
