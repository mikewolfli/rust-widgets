// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S7-02: the data-table journey over the headless UAT channel.
//!
//! # The journey
//!
//! A user opens a table, sorts it, narrows it with a filter, scrolls the virtual window,
//! multi-selects a run of rows, and then invokes an action button. Each step is asserted against
//! state the control actually publishes, so the story cannot pass on a private accessor that
//! disagrees with the contract the designer/view layer sees.
//!
//! # Control choice
//!
//! [`DataGrid`] (`src/widget/view_widgets/data_grid/`) is the repository's virtualized, sortable,
//! filterable table with multi-row selection, so one control covers every step of the journey:
//!
//! * load — `set_data_source` binds an in-memory `VecTableModel` through the public
//!   `TableModelDataSource` adapter;
//! * sort — `set_sort_specs`, the same published `sort_specs` state a header click writes;
//! * filter — `set_filters`, the same projection state an attached filter-row companion writes;
//! * scroll — a wheel event delivered through the runtime moves the virtual window
//!   (V-001/V-002: only the window is fetched, never the whole model);
//! * multi-select — Shift+Down keyboard navigation under `SelectionMode::Extended`;
//! * action — a real `Button` click through the full pointer chain.
//!
//! # Public-API boundaries recorded honestly
//!
//! Two steps have no *interaction-shaped* public seam from an integration test, so the closest
//! honest public action is used and the boundary is stated rather than faked:
//!
//! 1. **Header-click sorting.** `DataGrid`'s header strip height (`GRID_HEADER_HEIGHT`),
//!    `header_band()` and `cell_rect()` are `pub(crate)`, so an integration test cannot derive a
//!    header-cell coordinate from a public API. The journey drives `set_sort_specs` instead, which
//!    is the exact state the header click cycles and the state published as `sort_specs`.
//! 2. **Modifier-click multi-select.** `HeadlessScene::click`/`click_with_move` send pointer events
//!    with `modifiers: 0`, so a Ctrl/Cmd-click toggle cannot be expressed through the harness's
//!    pointer helpers. The journey uses the keyboard extend path (Shift+Down in
//!    `SelectionMode::Extended`), which is a real user gesture and the same selection model a
//!    modifier-click uses.
//!
//! Loading is programmatic by nature — a table is bound to a data source; there is no file/paste
//! "load" method on the control — so `set_data_source` is the public load seam.
//!
//! `#![cfg(full_widgets)]`: the stub platform, the runtime mount/flush APIs and the data-grid
//! family exist only on a real, unstripped device profile.

#![cfg(full_widgets)]

mod uat_headless;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use rust_widgets::core::{ObjectId, Point, Rect};
use rust_widgets::event::{key_codes, Event};
use rust_widgets::shortcut::Modifiers;
use rust_widgets::widget::capability::{read_widget_property_by_id, CapabilityValue};
use rust_widgets::widget::runtime::{with_widget, with_widget_mut};
use rust_widgets::widget::view_widgets::list_view::SelectionMode;
use rust_widgets::widget::view_widgets::{
    ColumnFilter, DataGrid, SortSpec, TableModelDataSource, VecTableModel,
};
use rust_widgets::widget::Button;

use uat_headless::HeadlessScene;

/// The journey's rows: 30 named records, laid out in *reverse* source order so a sort has a
/// visible effect, with every third record carrying the `keep` status the filter selects.
fn journey_rows() -> Vec<Vec<String>> {
    (0..30)
        .rev()
        .map(|index| {
            let status = if index % 3 == 0 { "keep" } else { "drop" };
            vec![format!("Item {index:02}"), status.to_string(), index.to_string()]
        })
        .collect()
}

/// Runs `f` against the mounted `DataGrid` behind `id`.
fn with_grid<R>(id: ObjectId, f: impl FnOnce(&DataGrid) -> R) -> R {
    with_widget(id, |widget| {
        let any: &dyn std::any::Any = widget;
        f(any.downcast_ref::<DataGrid>().expect("the mounted control is a DataGrid"))
    })
    .expect("the data grid is mounted")
}

/// Runs `f` against the mounted `DataGrid` behind `id`, with mutable access.
fn with_grid_mut<R>(id: ObjectId, f: impl FnOnce(&mut DataGrid) -> R) -> R {
    with_widget_mut(id, |widget| {
        let any: &mut dyn std::any::Any = widget;
        f(any.downcast_mut::<DataGrid>().expect("the mounted control is a DataGrid"))
    })
    .expect("the data grid is mounted")
}

/// Reads a published capability property.
fn published(id: ObjectId, name: &str) -> CapabilityValue {
    read_widget_property_by_id(id, name)
        .unwrap_or_else(|error| panic!("the grid must publish `{name}`: {error:?}"))
}

/// Reads an unsigned published capability property.
fn published_uint(id: ObjectId, name: &str) -> u64 {
    match published(id, name) {
        CapabilityValue::UInt(value) => value,
        other => panic!("`{name}` must be an unsigned integer, got {other:?}"),
    }
}

/// Reads a string published capability property.
fn published_string(id: ObjectId, name: &str) -> String {
    match published(id, name) {
        CapabilityValue::String(value) => value,
        other => panic!("`{name}` must be a string, got {other:?}"),
    }
}

/// The cells the grid currently has in its virtual window, in display order.
fn visible_cells(id: ObjectId) -> Vec<Vec<Option<String>>> {
    with_grid_mut(id, DataGrid::fetch_visible_cells)
}

/// The first cell of the fetched window, if the window has any text there.
fn first_cell(cells: &[Vec<Option<String>>]) -> Option<&str> {
    cells.first()?.first()?.as_deref()
}

/// The distinct projected rows in the current selection.
fn selected_rows(id: ObjectId) -> Vec<usize> {
    with_grid(id, DataGrid::selected_indexes)
}

#[test]
fn a_data_table_journey_loads_sorts_filters_scrolls_multiselects_and_invokes_an_action() {
    let mut scene = HeadlessScene::open("UAT data table", 380, 320);

    // ── 1. Load: bind an in-memory model through the public data-source adapter. ──
    let mut grid = DataGrid::new(Rect::new(8, 8, 320, 220));
    grid.set_data_source(Arc::new(TableModelDataSource::new(Arc::new(VecTableModel::with_rows(
        vec!["Name".to_string(), "Status".to_string(), "Amount".to_string()],
        journey_rows(),
    )))));
    grid.set_header_labels(&["Name", "Status", "Amount"]);
    let table = scene.mount(grid);

    assert_eq!(published_uint(table, "row_count"), 30, "the source has 30 rows");
    assert_eq!(published_uint(table, "column_count"), 3, "the source has 3 columns");
    assert_eq!(published_uint(table, "sort_spec_count"), 0, "a fresh table is unsorted");
    assert_eq!(published_uint(table, "filter_count"), 0, "a fresh table is unfiltered");

    // Nothing has been touched yet, so the same tree must paint the same frame twice; without
    // this precondition the before/after comparisons below could pass on paint noise.
    let loaded = scene.snapshot("uat-data-table-loaded");
    scene.assert_repaint_is_stable("uat-data-table-loaded-stable");

    // A scroll is the only interaction expected to move the virtual window.
    let window_changes = scene.count_signal(table, "visible_window_changed");

    // ── 2. Sort: the state a header click writes, read back through the published property. ──
    with_grid_mut(table, |grid| {
        grid.set_sort_specs(vec![SortSpec { column: 0, descending: false }]);
    });
    assert_eq!(published_uint(table, "sort_spec_count"), 1, "one sort spec is published");
    assert_eq!(published_string(table, "sort_specs"), "0:asc", "the sort is published in order");

    let sorted = visible_cells(table);
    assert_eq!(
        first_cell(&sorted),
        Some("Item 00"),
        "an ascending sort by name must put the lowest name first"
    );

    // ── 3. Filter: an implicit AND of case-insensitive `contains` conditions. ──
    with_grid_mut(table, |grid| {
        grid.set_filters(vec![ColumnFilter { column: 1, query: "keep".to_string() }]);
    });
    assert_eq!(published_uint(table, "filter_count"), 1, "one filter condition is published");
    assert_eq!(published_string(table, "filters"), "1=keep", "the filter is published");
    assert_eq!(
        published_uint(table, "row_count"),
        30,
        "filtering is a projection, so the source row count is unchanged"
    );

    let filtered = visible_cells(table);
    assert_eq!(filtered.len(), 10, "ten of the thirty rows carry the `keep` status");
    assert!(
        filtered.iter().all(|row| row.get(1).and_then(|cell| cell.as_deref()) == Some("keep")),
        "every projected row must match the filter"
    );
    assert_eq!(first_cell(&filtered), Some("Item 00"), "the sort survives the filter");
    assert_eq!(
        filtered.last().and_then(|row| row.first()).and_then(|cell| cell.as_deref()),
        Some("Item 27"),
        "the filtered, sorted projection ends on the greatest kept name"
    );

    scene.assert_changed_since(&loaded, "uat-data-table-filtered");

    // ── 4. Scroll: one wheel gesture moves the virtual window by five rows. ──
    scene.key(table, &Event::Wheel { delta: Point::new(0, -600), modifiers: 0 });
    assert_eq!(published_uint(table, "scroll_row"), 5, "the wheel moved the viewport by five rows");
    assert_eq!(
        window_changes.load(Ordering::SeqCst),
        1,
        "one scroll step must announce exactly one visible-window change"
    );

    let scrolled = visible_cells(table);
    assert_eq!(
        first_cell(&scrolled),
        Some("Item 09"),
        "the virtual window starts at projected row 3 (scroll row 5 minus the 2-row overscan), \
         so only the window is fetched, not the whole model"
    );

    // ── 5. Multi-select: Shift+Down extends a run under the extended selection model. ──
    scene.focus(table);
    with_grid_mut(table, |grid| grid.set_selection_mode(SelectionMode::Extended));
    assert_eq!(
        published_string(table, "selection_mode"),
        "extended",
        "the control publishes the mode the journey selected in"
    );

    let before_selection = scene.snapshot("uat-data-table-before-selection");
    let selection_changes = scene.count_signal(table, "selection_changed");
    let shift = u32::from(Modifiers::SHIFT.bits());
    for _ in 0..3 {
        scene.key(table, &Event::KeyPress { key: key_codes::DOWN, modifiers: shift });
    }

    assert_eq!(
        selected_rows(table),
        vec![6, 7, 8],
        "three Shift+Down steps select the three projected rows below the scrolled viewport"
    );
    assert_eq!(
        published_string(table, "current_cell"),
        "8,0",
        "the current cell follows the keyboard selection"
    );
    assert_eq!(
        selection_changes.load(Ordering::SeqCst),
        3,
        "each extending keystroke must emit one selection change"
    );
    scene.assert_changed_since(&before_selection, "uat-data-table-selected");

    // ── 6. Action: the button under the table receives a real click exactly once. ──
    let action = scene.mount(Button::new("Archive".to_string(), Rect::new(8, 240, 140, 32)));
    let action_clicks = scene.count_signal(action, "clicked");
    // The button is 140x32 at (8, 240): its centre is (78, 256).
    scene.click(Point::new(78, 256));
    assert_eq!(action_clicks.load(Ordering::SeqCst), 1, "the action button must fire exactly once");
    assert_eq!(
        selected_rows(table),
        vec![6, 7, 8],
        "invoking the action must not disturb the selection it acts on"
    );

    scene.close();
}
