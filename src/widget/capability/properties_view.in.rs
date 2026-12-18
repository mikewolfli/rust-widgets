// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

// Hand-maintained const arrays for widget properties.
//
// This header used to claim the file was auto-generated from `properties.rs` with a
// "DO NOT EDIT DIRECTLY" instruction, but no generator exists in `tools/` or
// `scripts/` that writes `.in.rs` files. The only script that touches them
// (`generate_control_route_matrix.py`) *reads* the `create_widgets_*.in.rs` set to
// emit a report, which is a different family. Edit these directly.

macro_rules! impl_properties_view {
    () => {
        #[cfg(not(alloc_frugal))]
        pub(crate) const LIST_VIEW_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("has_model", PropertyValueKind::Bool, true, false),
            PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
            // RW-58: the first visible row, in rows (not pixels). The generic property route
            // answers it through the control's `ScrollableRows` implementation.
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            PropertySchema::new("focused_row", PropertyValueKind::UInt, true, true),
            PropertySchema::enumerated(
                "selection_mode",
                true,
                true,
                // `none` is a real, publicly reachable state (`SelectionMode::None`: the view
                // accepts no selection at all, which is distinct from an empty selection).
                // Omitting it made the reader report a token the schema never published *and*
                // the writer refuse that same token — so a `none` view could not be round-tripped
                // through its own contract.
                &["none", "single", "multi", "extended"],
            ),
            PropertySchema::enumerated(
                "view_mode",
                true,
                true,
                &["list", "icon", "details", "thumbnails"],
            ),
            PropertySchema::enumerated("alignment", true, true, &["left", "centre", "right"]),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("icon_visible_in_list_mode", PropertyValueKind::Bool, true, true),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const TREE_VIEW_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("has_model", PropertyValueKind::Bool, true, false),
            PropertySchema::new("node_count", PropertyValueKind::UInt, true, false),
            // RW-58: the first visible projection row, in rows.
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            PropertySchema::new("focused_node", PropertyValueKind::UInt, true, true),
            PropertySchema::new("selected_node", PropertyValueKind::UInt, true, false),
            // Whether an in-place edit delegate is bound. Published so a designer can tell "this
            // tree can be renamed in place" from "the host left the seam empty" before offering
            // the gesture — the same reason `TableWidget` publishes `has_delegate`.
            PropertySchema::new("has_delegate", PropertyValueKind::Bool, true, false),
            // The focused node's expansion state. Optional by construction: `Null` means the
            // focused node is not a visible branch.
            PropertySchema::new("expanded_focused_node", PropertyValueKind::Bool, true, false),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("expansion_animated", PropertyValueKind::Bool, true, true),
            PropertySchema::new("lazy_loading", PropertyValueKind::Bool, true, true),
            PropertySchema::new("loading_indicator_visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("fetch_timeout_ms", PropertyValueKind::UInt, true, true),
            PropertySchema::new("animated", PropertyValueKind::Bool, true, true),
            PropertySchema::new("auto_scroll_to_expanded", PropertyValueKind::Bool, true, true),
            PropertySchema::new("header_visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("indent_lines", PropertyValueKind::Bool, true, true),
            PropertySchema::new("show_scrollbar", PropertyValueKind::Bool, true, true),
            PropertySchema::new("source_list", PropertyValueKind::Bool, true, true),
            PropertySchema::new("sort_column", PropertyValueKind::UInt, true, true),
            PropertySchema::enumerated(
                "selection_mode",
                true,
                true,
                &["none", "single", "multi", "extended"],
            ),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const TABLE_WIDGET_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("has_model", PropertyValueKind::Bool, true, false),
            PropertySchema::new("has_delegate", PropertyValueKind::Bool, true, false),
            PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("column_count", PropertyValueKind::UInt, true, false),
            // RW-58: the first visible row, in rows.
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            // `none` is published here for the same reason it is on `LIST_VIEW_PROPERTIES`:
            // both controls share `SelectionMode`, so both must publish its whole vocabulary.
            PropertySchema::enumerated(
                "selection_mode",
                true,
                true,
                &["none", "single", "multi", "extended"],
            ),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("header_visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("editable", PropertyValueKind::Bool, true, true),
            // A bitset of gestures; the published tokens are `none`, `double_clicked`,
            // `edit_key` and the union `all` (or any `+`-joined combination).
            PropertySchema::new("edit_triggers", PropertyValueKind::String, true, true),
            PropertySchema::new("scroll_column", PropertyValueKind::UInt, true, true),
        ];

        // `GridTableWidget` is the feature-rich virtualised table (grid lines,
        // headers, per-column widths, sorting). It was implemented and exported but
        // had no capability at all, so it could not be created by name. It shares
        // `WidgetKind::GridTable` with nothing else, hence its own row in the
        // type-based tie-break table is only needed once the kind has a second entry.
        // `NumberPicker` is a scrolling digit wheel: `value` is snapped to a grid
        // anchored at `minimum`, so both bounds stay selectable.
        // `OtpInput` is a fixed-length code entry: `length` and `masked` describe
        // the display, `value` is the real code, and the two derived names let a
        // caller drive a "verify" button without re-deriving them.
        #[cfg(not(alloc_frugal))]
        pub(crate) const OTP_INPUT_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("value", PropertyValueKind::String, true, true),
            PropertySchema::new("length", PropertyValueKind::UInt, true, true),
            PropertySchema::new("masked", PropertyValueKind::Bool, true, true),
            // I-106: read-only and the character class are part of the published contract.
            PropertySchema::new("read_only", PropertyValueKind::Bool, true, true),
            PropertySchema::new("digits_only", PropertyValueKind::Bool, true, true),
            PropertySchema::new("separator", PropertyValueKind::String, true, true),
            PropertySchema::new("focused_index", PropertyValueKind::UInt, true, false),
            PropertySchema::new("is_complete", PropertyValueKind::Bool, true, false),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
        ];

        // `Banner` is a persistent notice: unlike a snackbar it has no timer, so
        // `dismissed` is read-only state the user drives by clicking.
        #[cfg(not(alloc_frugal))]
        pub(crate) const BANNER_PROPERTIES: &[PropertySchema] = &[
            // The action labels as a `StringList` (BLUE26 B26.09): `set_actions` takes a list the
            // property API cannot carry, so the list itself is the property.
            PropertySchema::new("actions", PropertyValueKind::StringList, true, true),
            PropertySchema::new("text", PropertyValueKind::String, true, true),
            PropertySchema::enumerated(
                "severity",
                true,
                true,
                &["info", "success", "warning", "error"],
            ),
            PropertySchema::new("dismissible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("dismissed", PropertyValueKind::Bool, true, false),
            PropertySchema::new("action_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("max_text_lines", PropertyValueKind::UInt, true, true),
        ];

        // `Pagination` holds no content, only the index into somebody else's data:
        // every number that defines that index is writable, and the two derived from
        // it are read-only.
        #[cfg(not(alloc_frugal))]
        pub(crate) const PAGINATION_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("total", PropertyValueKind::UInt, true, true),
            PropertySchema::new("page_size", PropertyValueKind::UInt, true, true),
            PropertySchema::new("page", PropertyValueKind::UInt, true, true),
            PropertySchema::new("page_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("last_page", PropertyValueKind::UInt, true, false),
            PropertySchema::new("sibling_count", PropertyValueKind::UInt, true, true),
            PropertySchema::new("show_nav_buttons", PropertyValueKind::Bool, true, true),
            // The two optional cells the demo drives: a jump-to-page field and a page-size
            // selector. Both are off by default, which keeps the historical index-plus-arrows
            // bar unchanged.
            PropertySchema::new("show_jump_input", PropertyValueKind::Bool, true, true),
            PropertySchema::new("show_page_size_selector", PropertyValueKind::Bool, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("wheel_paging_enabled", PropertyValueKind::Bool, true, true),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const NUMBER_PICKER_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("value", PropertyValueKind::Int, true, true),
            PropertySchema::new("minimum", PropertyValueKind::Int, true, true),
            PropertySchema::new("maximum", PropertyValueKind::Int, true, true),
            PropertySchema::new("step", PropertyValueKind::Int, true, true),
            PropertySchema::new("wrap", PropertyValueKind::Bool, true, true),
            PropertySchema::new("suffix", PropertyValueKind::String, true, true),
            // I-105: the prefix, the displayed decimal count and the special-value text.
            PropertySchema::new("prefix", PropertyValueKind::String, true, true),
            PropertySchema::new("decimals", PropertyValueKind::UInt, true, true),
            PropertySchema::new("special_value_text", PropertyValueKind::String, true, true),
            PropertySchema::new("special_value", PropertyValueKind::Int, true, true),
            PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("selected_row", PropertyValueKind::UInt, true, false),
            PropertySchema::new("row_height", PropertyValueKind::UInt, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const GRID_TABLE_WIDGET_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("has_data_source", PropertyValueKind::Bool, true, false),
            PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("column_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            PropertySchema::new("scroll_column", PropertyValueKind::UInt, true, true),
            PropertySchema::new("row_height", PropertyValueKind::UInt, true, true),
            // `GridTable` selects *cells*, not rows, so its tokens are a different set
            // from the list/table `selection_mode` despite sharing the property name.
            PropertySchema::enumerated(
                "selection_mode",
                true,
                true,
                &["none", "cell", "row", "column"],
            ),
            PropertySchema::new("sort_spec_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("selected_cell", PropertyValueKind::String, true, false),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("sorting_enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("sort_role", PropertyValueKind::String, true, true),
            PropertySchema::new("auto_refresh", PropertyValueKind::Bool, true, true),
            // A bitset of edit gestures (`none`, `double_clicked`, `edit_key`, `all` or a
            // `+`-joined combination), matching the table family's published spelling.
            PropertySchema::new("edit_triggers", PropertyValueKind::String, true, true),
            // R-23: the appearance and sizing knobs the control already publishes as
            // setters. The four colours are authored explicitly (a caller-chosen value equal to
            // the constructor literal still renders), which is what makes them safe to publish.
            PropertySchema::new("header_height", PropertyValueKind::UInt, true, true),
            PropertySchema::new("alternating_rows", PropertyValueKind::Bool, true, true),
            PropertySchema::new("multi_select", PropertyValueKind::Bool, true, true),
            PropertySchema::new("show_scrollbar", PropertyValueKind::Bool, true, true),
            PropertySchema::enumerated(
                "section_resize_mode",
                true,
                true,
                &["interactive", "stretch", "fixed", "resize_to_contents"],
            ),
            PropertySchema::new("grid_color", PropertyValueKind::Color, true, true),
            PropertySchema::new("header_bg", PropertyValueKind::Color, true, true),
            PropertySchema::new("header_text_color", PropertyValueKind::Color, true, true),
            PropertySchema::new("selected_bg", PropertyValueKind::Color, true, true),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const DATA_GRID_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("has_data_source", PropertyValueKind::Bool, true, false),
            PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("column_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            PropertySchema::new("scroll_column", PropertyValueKind::UInt, true, true),
            PropertySchema::new("row_height", PropertyValueKind::UInt, true, true),
            PropertySchema::new("column_width", PropertyValueKind::UInt, true, true),
            PropertySchema::new("frozen_columns", PropertyValueKind::UInt, true, true),
            PropertySchema::new("sort_spec_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("filter_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("sort_specs", PropertyValueKind::String, true, true),
            PropertySchema::new("filters", PropertyValueKind::String, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::enumerated(
                "selection_mode",
                true,
                true,
                &["single", "multi", "extended", "none"],
            ),
            PropertySchema::enumerated(
                "selection_behavior",
                true,
                true,
                &["cells", "rows", "columns"],
            ),
            PropertySchema::new("sort_indicator_visible", PropertyValueKind::Bool, true, true),
            // The grid-family spelling of `column_width_mode`; both name the same field.
            PropertySchema::enumerated(
                "section_resize_mode",
                true,
                true,
                &["fixed", "stretch", "interactive"],
            ),
            PropertySchema::new("current_cell", PropertyValueKind::String, true, false),
            PropertySchema::new("summary_text", PropertyValueKind::String, true, false),
            PropertySchema::new("alternating_rows", PropertyValueKind::Bool, true, true),
            PropertySchema::new("default_column_width", PropertyValueKind::UInt, true, true),
            PropertySchema::new("full_model_projection", PropertyValueKind::Bool, true, true),
            PropertySchema::new("show_scrollbars", PropertyValueKind::Bool, true, true),
            // A bitset of edit gestures (`none`, `double_clicked`, `edit_key`, `all` or a
            // `+`-joined combination), matching the table family's published spelling.
            PropertySchema::new("edit_triggers", PropertyValueKind::String, true, true),
            PropertySchema::enumerated(
                "column_width_mode",
                true,
                true,
                &["fixed", "stretch", "stretch_last", "interactive"],
            ),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const TREE_TABLE_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("has_model", PropertyValueKind::Bool, true, false),
            PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("column_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("selected_row", PropertyValueKind::UInt, true, true),
            // RW-58: the first visible row, in rows.
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            PropertySchema::new("row_height", PropertyValueKind::UInt, true, true),
            PropertySchema::new("column_width", PropertyValueKind::UInt, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("header_visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("expands_on_double_click", PropertyValueKind::Bool, true, true),
            PropertySchema::new("middle_click_expands", PropertyValueKind::Bool, true, true),
            PropertySchema::enumerated("sort_role", true, true, &["text", "number"]),
            PropertySchema::new("case_sensitive", PropertyValueKind::Bool, true, true),
            PropertySchema::enumerated("projection_strategy", true, true, &["windowed", "eager"]),
            PropertySchema::new("lazy_loading", PropertyValueKind::Bool, true, true),
            PropertySchema::new("loading_indicator_visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("fetch_timeout_ms", PropertyValueKind::UInt, true, true),
            PropertySchema::new("indent", PropertyValueKind::UInt, true, true),
            PropertySchema::new("scroll_column", PropertyValueKind::UInt, true, true),
            PropertySchema::new("show_header", PropertyValueKind::Bool, true, true),
            PropertySchema::new("windowed_projection", PropertyValueKind::Bool, true, true),
            PropertySchema::new("sort_column", PropertyValueKind::UInt, true, true),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const VIRTUAL_TABLE_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("has_data_source", PropertyValueKind::Bool, true, false),
            PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("column_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            PropertySchema::new("scroll_column", PropertyValueKind::UInt, true, true),
            PropertySchema::new("row_height", PropertyValueKind::UInt, true, true),
            PropertySchema::new("column_width", PropertyValueKind::UInt, true, true),
            PropertySchema::new("overscan_rows", PropertyValueKind::UInt, true, true),
            PropertySchema::new("overscan_columns", PropertyValueKind::UInt, true, true),
            PropertySchema::new("visible_window", PropertyValueKind::String, true, false),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::enumerated("wheel_scroll_mode", true, true, &["per_row", "per_page"]),
            PropertySchema::new("header_visible", PropertyValueKind::Bool, true, true),
            PropertySchema::enumerated(
                "selection_mode",
                true,
                true,
                // The tokens `list_view` publishes for the same `SelectionMode`
                // type; `none` is a real, reachable state (no selection at all).
                &["none", "single", "multi", "extended"],
            ),
            // Row-major `(row, column)` pairs of the live selection, flattened
            // into one number list; read-only, written by the pointer/keyboard.
            PropertySchema::new("selected_cells", PropertyValueKind::NumberList, true, false),
            PropertySchema::new("alternating_rows", PropertyValueKind::Bool, true, true),
            PropertySchema::new("show_header", PropertyValueKind::Bool, true, true),
            PropertySchema::new("show_scrollbar", PropertyValueKind::Bool, true, true),
            PropertySchema::new("sorting_enabled", PropertyValueKind::Bool, true, true),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const VIRTUAL_LIST_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("has_data_source", PropertyValueKind::Bool, true, false),
            PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            PropertySchema::new("row_height", PropertyValueKind::UInt, true, true),
            PropertySchema::new("overscan", PropertyValueKind::UInt, true, true),
            PropertySchema::new("selected_row", PropertyValueKind::UInt, true, false),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("selected_rows", PropertyValueKind::NumberList, true, false),
            PropertySchema::enumerated(
                "selection_mode",
                true,
                true,
                &["single", "multi", "extended", "none"],
            ),
            PropertySchema::new("selection_scrolls_into_view", PropertyValueKind::Bool, true, true),
            PropertySchema::new("show_scrollbar", PropertyValueKind::Bool, true, true),
        ];

        pub(crate) const IMAGE_VIEW_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("scaled", PropertyValueKind::Bool, true, true),
            // D-07/D-08: orientation, zoom and pan are part of the published view state.
            PropertySchema::enumerated("rotation", true, true, &["0", "90", "180", "270"]),
            PropertySchema::new("flip_horizontal", PropertyValueKind::Bool, true, true),
            PropertySchema::new("flip_vertical", PropertyValueKind::Bool, true, true),
            PropertySchema::new("zoom_level", PropertyValueKind::Float, true, true),
            PropertySchema::new("pan_offset", PropertyValueKind::String, true, true),
            // D2-004: the three layout knobs the draw path already honours; the token tables
            // existed, only the publish rows were missing.
            PropertySchema::enumerated("aspect", true, true, &["stretch", "fit", "fill", "tile"]),
            PropertySchema::enumerated(
                "image_alignment",
                true,
                true,
                &[
                    "top_left",
                    "top",
                    "top_right",
                    "left",
                    "center",
                    "right",
                    "bottom_left",
                    "bottom",
                    "bottom_right",
                ],
            ),
            PropertySchema::new("margin", PropertyValueKind::UInt, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const PROPERTIES_PANEL_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("property_count", PropertyValueKind::UInt, true, false),
            // RW-58: the first visible row, in rows.
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::enumerated(
                "description_mode",
                true,
                true,
                &["tooltip", "status_bar", "hidden"],
            ),
            PropertySchema::enumerated(
                "edit_trigger",
                true,
                true,
                &["single_click", "double_click"],
            ),
            PropertySchema::new("scroll_offset", PropertyValueKind::Int, true, true),
            PropertySchema::new("filter_text", PropertyValueKind::String, true, true),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const IMAGE_GALLERY_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("current_index", PropertyValueKind::UInt, true, true),
            // The image list is a *property*, not only the `add_image` / `set_images` methods, so a
            // document can spell the gallery. Each row is a record because an image carries its own
            // dimensions and optional label as well as its path.
            PropertySchema::records(
                "images",
                true,
                true,
                &crate::widget::view_widgets::image_gallery::GALLERY_IMAGE_SCHEMA,
            ),
            PropertySchema::new("thumbnail_size", PropertyValueKind::UInt, true, true),
            PropertySchema::new("show_thumbnails", PropertyValueKind::Bool, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("strip_offset", PropertyValueKind::UInt, true, true),
            PropertySchema::new("strip_scroll_enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::enumerated("wheel_mode", true, true, &["strip", "navigate", "zoom"]),
            PropertySchema::new(
                "arrow_key_navigation_enabled",
                PropertyValueKind::Bool,
                true,
                true,
            ),
            PropertySchema::new("multi_select", PropertyValueKind::Bool, true, true),
            PropertySchema::new("zoom", PropertyValueKind::Float, true, true),
        ];

        #[cfg(not(alloc_frugal))]
        pub(crate) const PROPERTY_GRID_PROPERTIES: &[PropertySchema] = &[
            // The rows as records (BLUE26 B26.09): `add_property` and `set_value` take arguments
            // the property API cannot carry, so the list itself is the property.
            PropertySchema::records(
                "properties",
                true,
                true,
                &crate::widget::view_widgets::property_grid::PROPERTY_ITEM_SCHEMA,
            ),
            // RW-58: the first visible row, in rows.
            PropertySchema::new("scroll_row", PropertyValueKind::UInt, true, true),
            PropertySchema::new("property_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("selected_index", PropertyValueKind::UInt, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
        ];

        // `Toast` is one transient message. `ToastStack` is the container that
        // queues them, so the properties here describe a single notification rather
        // than a collection: there is no count and no selection.
        #[cfg(not(alloc_frugal))]
        pub(crate) const TOAST_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("message", PropertyValueKind::String, true, true),
            PropertySchema::enumerated(
                "level",
                true,
                true,
                &["info", "success", "warning", "error"],
            ),
            // A ttl here is a *hint for the host*: this control does not schedule
            // its own expiry, so the value is data the host reads, not behaviour it
            // triggers. That is why it is writable but has no `expired` sibling.
            PropertySchema::new("ttl_ms", PropertyValueKind::UInt, true, true),
            PropertySchema::new("dismissible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("action_label", PropertyValueKind::String, true, true),
        ];

        // `SplashScreen` is dismissed by the program, not the user, so it publishes
        // no `dismissed` state: `progress` is the only live value, and `Null` is the
        // documented way to return it to indeterminate.
        #[cfg(not(alloc_frugal))]
        pub(crate) const SPLASH_SCREEN_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("title", PropertyValueKind::String, true, true),
            PropertySchema::new("subtitle", PropertyValueKind::String, true, true),
            PropertySchema::new("progress", PropertyValueKind::Float, true, true),
            PropertySchema::new("skippable", PropertyValueKind::Bool, true, true),
            // The optional logo descriptor; `Null` restores the default accent block.
            PropertySchema::new("logo", PropertyValueKind::IconSpec, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("auto_hide_on_finish", PropertyValueKind::Bool, true, true),
            PropertySchema::new("min_display_ms", PropertyValueKind::UInt, true, true),
            PropertySchema::new("skip_text", PropertyValueKind::String, true, true),
        ];

        // `ColorPicker` split out of `ColorDialog` in BLUE16 phase E-6. The property
        // set is identical to the dialog's because it describes the same picker; what
        // differs is the host, so the schemas stay in step deliberately.
        #[cfg(not(alloc_frugal))]
        pub(crate) const COLOR_DIALOG_PROPERTIES: &[PropertySchema] = &[
            PropertySchema::new("current_color", PropertyValueKind::String, true, false),
            // The dialog edits a colour through the same picker surface as `color_picker`, so it
            // publishes the same fields: the hex value and the preset selection are writable,
            // the three display switches are option bits, and the custom-colour count is derived
            // from the palette and therefore read-only.
            PropertySchema::new("hex_rgba", PropertyValueKind::String, true, true),
            PropertySchema::new("preset_index", PropertyValueKind::UInt, true, true),
            PropertySchema::new("show_hex_input", PropertyValueKind::Bool, true, true),
            PropertySchema::new("show_presets", PropertyValueKind::Bool, true, true),
            PropertySchema::new("show_hue_rail", PropertyValueKind::Bool, true, true),
            PropertySchema::new("custom_color_count", PropertyValueKind::UInt, true, false),
            PropertySchema::new("modal", PropertyValueKind::Bool, true, true),
            PropertySchema::new("options_alpha", PropertyValueKind::Bool, true, true),
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
            PropertySchema::new("show_screen_picker", PropertyValueKind::Bool, true, true),
            PropertySchema::new("initial_color", PropertyValueKind::Color, true, true),
        ];
    };
}
