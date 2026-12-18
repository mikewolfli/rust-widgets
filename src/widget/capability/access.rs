// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Id-level property access and the value/name codecs the schema layer publishes.
//!
//! Backends hold widget **ids**, not `&dyn Widget`, so [`read_widget_property_by_id`]
//! and [`write_widget_property_by_id`] are the entry points they use. Resolving the
//! id through `crate::widget::runtime` means the answer always describes the live
//! control rather than a copy (BLUE15 §10.3).
//!
//! # History
//!
//! This module used to also host `read_widget_property_legacy` /
//! `write_widget_property_legacy`: two large match-on-`widget.kind()` functions that
//! downcast the trait object and call native getters and setters, as a fallback for
//! controls whose readers had not yet moved onto their own `WidgetProperties`
//! impl (BLUE15 Phase C-1). Every registered control now implements the contract and
//! a test asserts it, so those two functions — and the nine `access_read_*.in.rs` /
//! `access_write_*.in.rs` arms they dispatched over — duplicated the contract for
//! 39 controls and have been deleted rather than left as dead code.
//!
//! What remains are the shared codecs below: they convert the enum-backed property
//! values to and from the strings the schema publishes, and several controls call
//! them directly from their own `set` / `get` arms.

/// The reflection entry points, re-exported so the id-level accessors in this module
/// resolve them from one place.
pub use super::properties_trait::{read_widget_property_by_name, write_widget_property_by_name};

#[cfg(full_widgets)]
use chrono::Weekday;

use crate::core::ObjectId;

#[cfg(full_widgets)]
use crate::widget::advanced_widgets::date_edit::Date;
#[cfg(full_widgets)]
use crate::widget::advanced_widgets::time_edit::Time;
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::container_widgets::scrollarea::ScrollBarPolicy;
use crate::widget::input_widgets::listbox::SelectionMode as ListBoxSelectionMode;
#[cfg(full_widgets)]
use crate::widget::media_widgets::animated_image::MAX_PROVIDER_CACHE_FRAMES;
#[cfg(full_widgets)]
use crate::widget::menu_toolbar::tool_bar::ToolBarOrientation;
#[cfg(full_widgets)]
use crate::widget::view_widgets::data_grid::{ColumnFilter, SortSpec};
#[cfg(full_widgets)]
use crate::widget::view_widgets::list_view::{SelectionMode, ViewMode};
#[cfg(full_widgets)]
use crate::widget::WidgetKind;

/// Reads a property from the widget registered under `widget_id`.
///
/// The id-level counterpart to [`read_widget_property_by_name`]. Backends hold
/// widget **ids**, not `&dyn Widget`, so they need this shape; resolving the id
/// through `crate::widget::runtime` also means the answer always describes the
/// live control rather than a copy (BLUE15 §10.3).
///
/// Returns [`CapabilityAccessError::UnknownWidget`] when the id addresses nothing.
pub fn read_widget_property_by_id(
    widget_id: ObjectId,
    property_name: &str,
) -> Result<CapabilityValue, CapabilityAccessError> {
    crate::widget::runtime::with_widget(widget_id, |widget| {
        read_widget_property_by_name(widget, property_name)
    })
    .unwrap_or(Err(CapabilityAccessError::UnknownWidget))
}

/// Writes a property to the widget registered under `widget_id`.
///
/// See [`read_widget_property_by_id`]. Asks the platform to repaint on success,
/// because a property write that changes what the control looks like must not
/// leave a stale frame on screen.
pub fn write_widget_property_by_id(
    widget_id: ObjectId,
    property_name: &str,
    value: CapabilityValue,
) -> Result<(), CapabilityAccessError> {
    let written = crate::widget::runtime::with_widget_mut(widget_id, |widget| {
        write_widget_property_by_name(widget, property_name, value)
    })
    .unwrap_or(Err(CapabilityAccessError::UnknownWidget));
    if written.is_ok() {
        crate::widget::runtime::request_repaint(widget_id);
    }
    written
}

// ---------------------------------------------------------------------------
// Helper to-str / to-string conversions
// ---------------------------------------------------------------------------

#[cfg(full_widgets)]
/// Encodes a data-grid sort specification as a single string for the property
/// layer.
///
/// Each entry becomes `"<column>:asc"` or `"<column>:desc"`, joined with `,`.
/// The column *name* is written verbatim, so a name containing `:` or `,`
/// produces an ambiguous encoding that a reader cannot reliably split.
/// Empty input yields an empty string.
pub fn sort_specs_to_string(sort_specs: &[SortSpec]) -> String {
    sort_specs
        .iter()
        .map(|spec| format!("{}:{}", spec.column, if spec.descending { "desc" } else { "asc" }))
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(full_widgets)]
/// Encodes data-grid column filters as a single `"<column>=<query>"` string,
/// joined with `,`.
///
/// As with [`sort_specs_to_string`], `=` and `,` inside a column name or query
/// make the result ambiguous. Empty input yields an empty string.
pub fn column_filters_to_string(filters: &[ColumnFilter]) -> String {
    filters
        .iter()
        .map(|filter| format!("{}={}", filter.column, filter.query))
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(full_widgets)]
/// Returns the published token for a list-view selection mode: one of
/// `"single"`, `"multi"`, `"extended"`, or `"none"`.
///
/// These strings are part of the property schema and are matched by consumers,
/// so they must not be reworded.
pub fn selection_mode_to_str(mode: SelectionMode) -> &'static str {
    match mode {
        SelectionMode::Single => "single",
        SelectionMode::Multi => "multi",
        SelectionMode::Extended => "extended",
        SelectionMode::None => "none",
    }
}

/// The published token for a list-box selection mode.
///
/// `ListBox`'s `SelectionMode` is a type alias of the list view's, so this is a
/// spelling of the same mapping, not a second one — it delegates rather than
/// repeating the match (principle #54). It is available wherever `ListBox` is,
/// which is why it is not gated with the list-view-only converters above.
pub fn list_box_selection_mode_to_str(mode: ListBoxSelectionMode) -> &'static str {
    match mode {
        ListBoxSelectionMode::Single => "single",
        ListBoxSelectionMode::Multi => "multi",
        ListBoxSelectionMode::Extended => "extended",
        ListBoxSelectionMode::None => "none",
    }
}

#[cfg(full_widgets)]
/// Returns the published token for a list-view display mode: one of `"list"`,
/// `"icon"`, `"details"`, or `"thumbnails"`.
///
/// `thumbnails` exists in the codec even though the icon view may not render a
/// distinct thumbnail layout; the token is still valid to round-trip.
pub fn view_mode_to_str(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::List => "list",
        ViewMode::Icon => "icon",
        ViewMode::Details => "details",
        ViewMode::Thumbnails => "thumbnails",
    }
}

#[cfg(full_widgets)]
/// Returns the published token for a toolbar orientation: `"horizontal"` or
/// `"vertical"`.
pub fn tool_bar_orientation_to_str(orientation: ToolBarOrientation) -> &'static str {
    match orientation {
        ToolBarOrientation::Horizontal => "horizontal",
        ToolBarOrientation::Vertical => "vertical",
    }
}

/// Returns the published token for a scroll bar policy: `"always_on"`,
/// `"always_off"`, or `"as_needed"`.
///
/// Note the underscore spelling, unlike the other codecs in this module which
/// use single words — these tokens are the schema's, not a convention.
pub fn scroll_bar_policy_to_str(policy: ScrollBarPolicy) -> &'static str {
    match policy {
        ScrollBarPolicy::AlwaysOn => "always_on",
        ScrollBarPolicy::AlwaysOff => "always_off",
        ScrollBarPolicy::AsNeeded => "as_needed",
    }
}

pub use super::coercion::{
    alignment_to_str, check_state_to_str, lcd_mode_to_str, orientation_to_str,
    segment_style_to_str, tick_position_to_str,
};

#[cfg(full_widgets)]
/// Returns the published three-letter token for a weekday: `"mon"` through
/// `"sun"`.
///
/// Lowercase and fixed-length; unlike locale-aware day names, these are stable
/// identifiers suitable for storing and matching.
pub fn weekday_to_str(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Mon => "mon",
        Weekday::Tue => "tue",
        Weekday::Wed => "wed",
        Weekday::Thu => "thu",
        Weekday::Fri => "fri",
        Weekday::Sat => "sat",
        Weekday::Sun => "sun",
    }
}

#[cfg(full_widgets)]
/// Formats a [`Date`] as its `Display` representation for the property layer.
/// The exact layout is the date type's, not fixed here.
pub fn date_to_string(date: Date) -> String {
    date.to_string()
}

#[cfg(full_widgets)]
/// Formats a [`Time`] as its `Display` representation for the property layer.
/// The exact layout is the time type's, not fixed here.
pub fn time_to_string(time: Time) -> String {
    time.to_string()
}

// ---------------------------------------------------------------------------
// Default property value lookup
// ---------------------------------------------------------------------------

/// A canonical-name override for a default that a shared `WidgetKind` cannot answer.
///
/// Defaults are normally keyed by kind, because a kind names one visual role. Two of the new
/// companions share a kind with a control whose record schema is different (`command_palette_host`
/// with `ListView`, `drop_down_popup_host` with `Panel`), so the record default is answered here
/// by canonical name first.
#[cfg(full_widgets)]
pub fn default_named_property_value(
    canonical_name: &str,
    property_name: &str,
) -> Option<CapabilityValue> {
    // R-18: the code editor shares `WidgetKind::RichEdit`, whose default table was written for
    // the rich-text control. Its display switches are answered here, by canonical name, with the
    // values `CodeEditorConfig::default()` starts from — the same state a live editor reports.
    #[cfg(feature = "code-editor")]
    if canonical_name == "code_editor" {
        use crate::widget::special_widgets::code_editor::DEFAULT_TAB_WIDTH;
        return match property_name {
            "show_line_numbers" => Some(CapabilityValue::Bool(true)),
            "show_minimap" => Some(CapabilityValue::Bool(true)),
            "word_wrap" => Some(CapabilityValue::Bool(false)),
            "show_whitespace" => Some(CapabilityValue::Bool(false)),
            "tab_width" => Some(CapabilityValue::UInt(DEFAULT_TAB_WIDTH as u64)),
            "placeholder_text" => Some(CapabilityValue::String(String::new())),
            // `CaretStyle::default()` is `Line`; `language_token(PlainText)` is `plain_text`.
            "caret_style" => Some(CapabilityValue::String("line".to_string())),
            "overwrite_mode" => Some(CapabilityValue::Bool(false)),
            "language" => Some(CapabilityValue::String("plain_text".to_string())),
            "diff_baseline" => Some(CapabilityValue::Null),
            "inline_suggestion" => Some(CapabilityValue::Null),
            "title" => Some(CapabilityValue::String(String::new())),
            "line_ending" => Some(CapabilityValue::String(String::from("lf"))),
            // Every other code-editor property keeps the shared/kind default path below.
            _ => None,
        };
    }
    match (canonical_name, property_name) {
        ("drop_down_popup_host", "items") => {
            Some(CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::companions::POPUP_ITEM_SCHEMA,
            )))
        }
        ("command_palette_host", "entries") => {
            Some(CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::companions::PALETTE_ENTRY_SCHEMA,
            )))
        }
        ("command_palette", "empty_text") => {
            Some(CapabilityValue::String(String::from("No matching commands")))
        }
        ("command_palette", "hint_text") => Some(CapabilityValue::String(String::new())),
        ("color_history", "selected_index") => Some(CapabilityValue::Null),
        ("tooltip", "show_delay") => Some(CapabilityValue::UInt(500)),
        ("tooltip", "hide_delay") => Some(CapabilityValue::UInt(200)),
        ("snackbar", "progress") => Some(CapabilityValue::Null),
        ("swipe_to_dismiss", "leading_action_text") => Some(CapabilityValue::Null),
        ("swipe_to_dismiss", "trailing_action_text") => Some(CapabilityValue::Null),
        ("date_range_picker", "first_day_of_week") => {
            Some(CapabilityValue::String(String::from("sun")))
        }
        ("date_range_picker", "minimum_date") => Some(CapabilityValue::Null),
        ("date_range_picker", "maximum_date") => Some(CapabilityValue::Null),
        ("number_picker", "special_value") => Some(CapabilityValue::Null),
        ("timeline_widget", "now") => Some(CapabilityValue::Null),
        // COMP-A1..A7. Each of these companions declares role-specific names on a kind whose
        // default table was written for its owner, so the constructor defaults live here, keyed by
        // canonical name. Every value below is the one the control's own `new` reports; a wrong
        // one is a wrong value reaching a live control through `resolve_null_reset`.
        // D2-001: `tag_group` is its own kind now, so its defaults are keyed by canonical name.
        // Every value is the one `TagGroup::new` reports: no tags, closable off, no selection
        // model, wrapping on, and the toolbar gap the constructor starts from.
        ("tag_group", "tags") => Some(CapabilityValue::Tuple(crate::compat::Vec::new())),
        ("tag_group", "closable") => Some(CapabilityValue::Bool(false)),
        ("tag_group", "selection_mode") => Some(CapabilityValue::String("none".to_string())),
        ("tag_group", "wrap") => Some(CapabilityValue::Bool(true)),
        ("tag_group", "spacing") => Some(CapabilityValue::UInt(u64::from(
            crate::widget::metrics::dimensions::TOOLBAR_SPACING,
        ))),
        ("tag_group", "selected_indices") => {
            Some(CapabilityValue::Tuple(crate::compat::Vec::new()))
        }
        ("chart_reference_line", "line_count") => Some(CapabilityValue::UInt(0)),
        ("chart_reference_line", "label_visible") => Some(CapabilityValue::Bool(true)),
        ("chart_reference_line", "hit_target") => Some(CapabilityValue::UInt(8)),
        ("web_history_panel", "max_entries") => Some(CapabilityValue::UInt(8)),
        ("web_history_panel", "show_timestamps") => Some(CapabilityValue::Bool(false)),
        ("web_history_panel", "group_by_day") => Some(CapabilityValue::Bool(false)),
        ("web_history_panel", "row_height") => Some(CapabilityValue::UInt(44)),
        ("web_history_panel", "filter_prefix") => Some(CapabilityValue::String(String::new())),
        ("web_history_panel", "visible_count") => Some(CapabilityValue::UInt(0)),
        ("chart_crosshair", "position") => Some(CapabilityValue::Null),
        ("chart_crosshair", "snap_to_data_point") => Some(CapabilityValue::Bool(false)),
        ("chart_crosshair", "show_x") => Some(CapabilityValue::Bool(true)),
        ("chart_crosshair", "show_y") => Some(CapabilityValue::Bool(true)),
        ("chart_crosshair", "follow_pointer") => Some(CapabilityValue::Bool(false)),
        ("drum_column", "items") => Some(CapabilityValue::Tuple(crate::compat::Vec::new())),
        ("drum_column", "selected_index") => Some(CapabilityValue::UInt(0)),
        ("drum_column", "item_count") => Some(CapabilityValue::UInt(0)),
        ("drum_column", "loop_wrap") => Some(CapabilityValue::Bool(false)),
        ("drum_column", "row_height") => Some(CapabilityValue::UInt(u64::from(
            crate::widget::metrics::dimensions::PICKER_ROW_HEIGHT,
        ))),
        ("drum_column", "divider_color") => Some(CapabilityValue::Null),
        ("drum_column", "highlight_color") => Some(CapabilityValue::Null),
        ("drum_column", "ink") => Some(CapabilityValue::Null),
        ("preset_chip_bar", "selected_preset") => Some(CapabilityValue::Null),
        ("preset_chip_bar", "preset_count") => Some(CapabilityValue::UInt(0)),
        ("preset_chip_bar", "orientation") => {
            Some(CapabilityValue::String("horizontal".to_string()))
        }
        ("preset_chip_bar", "chip_height") => Some(CapabilityValue::UInt(24)),
        ("preset_chip_bar", "chip_padding") => Some(CapabilityValue::UInt(10)),
        ("preset_chip_bar", "spacing") => Some(CapabilityValue::UInt(6)),
        // CMP4-01: the tree find bar borrows the `Panel` kind, so its role-specific defaults
        // are keyed by canonical name. Each mirrors `TreeFindBar::new`.
        ("tree_find_bar", "query") => Some(CapabilityValue::String(String::new())),
        ("tree_find_bar", "case_sensitive") => Some(CapabilityValue::Bool(false)),
        ("tree_find_bar", "match_mode") => Some(CapabilityValue::String("contains".to_string())),
        ("tree_find_bar", "current_match") => Some(CapabilityValue::UInt(0)),
        ("tree_find_bar", "match_count") => Some(CapabilityValue::UInt(0)),
        ("tree_find_bar", "auto_scroll") => Some(CapabilityValue::Bool(true)),
        // COMP-F02/F03: the grid find bar and column chooser borrow the `Panel` kind, so their
        // role-specific defaults are keyed by canonical name and mirror their constructors.
        ("grid_find_bar", "query") => Some(CapabilityValue::String(String::new())),
        ("grid_find_bar", "case_sensitive") => Some(CapabilityValue::Bool(false)),
        ("grid_find_bar", "match_mode") => Some(CapabilityValue::String("contains".to_string())),
        ("grid_find_bar", "auto_wrap") => Some(CapabilityValue::Bool(true)),
        ("grid_find_bar", "searchable_columns") => {
            Some(CapabilityValue::Tuple(crate::compat::Vec::new()))
        }
        ("grid_find_bar", "current_match") => Some(CapabilityValue::UInt(0)),
        ("column_chooser", "search_text") => Some(CapabilityValue::String(String::new())),
        ("column_chooser", "allow_reorder") => Some(CapabilityValue::Bool(true)),
        // `thumbnail_cache` is an internal, non-factory companion a gallery borrows; its
        // orphan default rows were removed so the capability defaults table describes only
        // constructible controls.
        ("barcode_scanner", "scan_interval") => Some(CapabilityValue::UInt(100)),
        ("bottom_navigation_bar", "max_items") => Some(CapabilityValue::Null),
        ("bottom_navigation_bar", "label_behavior") => {
            Some(CapabilityValue::String(String::from("always")))
        }
        ("date_edit", "special_value_text") => Some(CapabilityValue::Null),
        ("date_time_edit", "special_value_text") => Some(CapabilityValue::Null),
        ("dialog", "cancel_button") => Some(CapabilityValue::Null),
        ("dropdown_menu", "placeholder_text") => {
            Some(CapabilityValue::String(String::from("Select...")))
        }
        ("fab", "extended_label") => Some(CapabilityValue::Null),
        ("font_dialog", "preview_text") => {
            Some(CapabilityValue::String(String::from("AaBbYyZz 0123")))
        }
        ("grid", "page_rows") => Some(CapabilityValue::Null),
        ("hero_animation", "duration") => Some(CapabilityValue::UInt(300)),
        ("input_dialog", "double_decimals") => Some(CapabilityValue::UInt(1)),
        ("line_edit", "input_mask") => Some(CapabilityValue::Null),
        ("password_edit", "input_mask") => Some(CapabilityValue::Null),
        ("phone_input", "input_mask") => Some(CapabilityValue::Null),
        ("email_input", "input_mask") => Some(CapabilityValue::Null),
        ("modal_bottom_sheet", "title") => Some(CapabilityValue::String(String::new())),
        ("multi_select_combo_box", "max_visible") => Some(CapabilityValue::Null),
        ("progress_dialog", "cancel_button_text") => {
            Some(CapabilityValue::String(String::from("Cancel")))
        }
        ("ribbon_bar", "application_button") => Some(CapabilityValue::Null),
        ("skeleton_loader", "animated") => Some(CapabilityValue::Bool(true)),
        ("splash_screen", "skip_text") => Some(CapabilityValue::String(String::from("Skip"))),
        ("status_bar", "permanent_message") => Some(CapabilityValue::String(String::new())),
        ("tag_input", "max_tags") => Some(CapabilityValue::Null),
        ("toast", "action_label") => Some(CapabilityValue::Null),
        ("tree_table", "sort_column") => Some(CapabilityValue::Null),
        ("tree_view", "sort_column") => Some(CapabilityValue::Null),
        ("tree_view", "selection_mode") => Some(CapabilityValue::String(String::from("single"))),
        ("zoom_pan_controller", "step") => Some(CapabilityValue::Float(1.25)),
        ("animated_image", "fit") => Some(CapabilityValue::String(String::from("original"))),
        ("carousel", "orientation") => Some(CapabilityValue::String(String::from("horizontal"))),
        ("clock", "hour_format") => Some(CapabilityValue::String(String::from("h24"))),
        ("cupertino_navigation_bar", "title_mode") => {
            Some(CapabilityValue::String(String::from("text")))
        }
        ("cupertino_segmented_control", "tint") => {
            Some(CapabilityValue::String(String::from("white_thumb")))
        }
        ("data_grid", "column_width_mode") => Some(CapabilityValue::String(String::from("fixed"))),
        ("group_box", "material") => Some(CapabilityValue::String(String::from("none"))),
        ("panel", "material") => Some(CapabilityValue::String(String::from("none"))),
        ("icon", "state") => Some(CapabilityValue::String(String::from("normal"))),
        ("key_sequence_editor", "alignment") => Some(CapabilityValue::String(String::from("left"))),
        ("masonry_layout", "column_width_strategy") => {
            Some(CapabilityValue::String(String::from("equal")))
        }
        ("material_navigation_rail", "label_mode") => {
            Some(CapabilityValue::String(String::from("icon_and_label")))
        }
        ("menu_button", "arrow_type") => Some(CapabilityValue::String(String::from("down"))),
        ("menu_button", "popup_mode") => {
            Some(CapabilityValue::String(String::from("instant_popup")))
        }
        ("tool_button", "arrow_type") => Some(CapabilityValue::String(String::from("down"))),
        ("tool_button", "popup_mode") => {
            Some(CapabilityValue::String(String::from("delayed_popup")))
        }
        ("navigation_drawer", "side") => Some(CapabilityValue::String(String::from("start"))),
        ("spin_box", "step_type") => Some(CapabilityValue::String(String::from("single_step"))),
        ("tab_bar", "elide_mode") => Some(CapabilityValue::String(String::from("right"))),
        ("tab_bar", "selection_behavior_on_remove") => {
            Some(CapabilityValue::String(String::from("select_previous")))
        }
        ("tab_bar", "tab_position") => Some(CapabilityValue::String(String::from("north"))),
        ("tab_bar", "tab_shape") => Some(CapabilityValue::String(String::from("rounded"))),
        ("window", "material") => Some(CapabilityValue::String(String::from("none"))),
        _ => None,
    }
}

#[cfg(full_widgets)]
/// Looks up the value a property reports before anything has written it.
///
/// Returns `None` when the kind/property pair is unknown to the schema, so a
/// `None` here means "no default is declared", not "the default is null".
/// Values are produced fresh on each call; enum-backed properties are returned
/// in their published string form.
pub fn default_widget_property_default_value(
    kind: WidgetKind,
    property_name: &str,
) -> Option<CapabilityValue> {
    // The properties every control inherits from `BaseWidget` get their defaults
    // here, once, rather than being repeated in every kind's arm below. Every
    // schema declares them (they are part of each control's published contract),
    // so a per-kind arm could only ever be a copy of these values.
    match property_name {
        "enabled" => return Some(CapabilityValue::Bool(true)),
        "tooltip" => return Some(CapabilityValue::String(String::new())),
        "geometry" => {
            return Some(CapabilityValue::String("0,0,0,0".to_string()));
        }
        // RW-35: a fresh control has no explicit role override; the empty spelling means "derive
        // the role from the control's kind", which is what the a11y tree does when the registry
        // has no entry.
        "a11y_role" => return Some(CapabilityValue::String(String::new())),
        // `visible` is shared by every control and declared by every schema. It
        // always means the base widget's visibility, which defaults to shown —
        // including for the popup kinds. Those publish their own popup state under a
        // *different* name (`shown` for `Tooltip`/`Popover`, `active` for
        // `ModalBottomSheet`, `message` plus this flag for `StatusBar`), precisely so
        // that bare `visible` keeps one meaning across the whole surface. The
        // widgets' own property tables say so explicitly (see `tooltip.rs`: "bare
        // `visible` keeps meaning what it means for every other control"), and the
        // live controls agree — a freshly constructed `Tooltip` reports
        // `visible == true` while `shown == false`.
        //
        // Those four kinds were excluded here and given a `false` arm further down,
        // which made the schema *disagree with the control it describes*. The value
        // is load-bearing: `view::apply::resolve_null_reset` substitutes this default
        // on every `CapabilityValue::Null` patch, so dropping a `visible` binding in a
        // view manifest would have hidden a `Tooltip` that the manifest never touched.
        // (`ModalBottomSheet` was the one genuine exception and is handled below,
        // together with `Menu`, whose constructor calls `hide()`.)
        // `Menu` is the one kind whose *base* visibility genuinely starts hidden:
        // its constructor ends with `base.hide()`, because a menu is opened rather
        // than displayed. `MaterialSnackbar` does the same, for the same reason and
        // with the same doc (see `cupertino/core.rs`: "The snackbar starts hidden.").
        //
        // `ModalBottomSheet` is excluded for the opposite reason: it overrides
        // `visible` in its own `WidgetProperties` (see `modal_bottom_sheet.rs`:
        // `"visible" => self.is_sheet_visible()`), so its arm below is the authority
        // for that name and this shared entry must not shadow it.
        "visible"
            if matches!(
                kind,
                WidgetKind::Menu
                    | WidgetKind::MaterialSnackbar
                    | WidgetKind::ModalBottomSheet
                    | WidgetKind::FindBar
                    | WidgetKind::WebFindBar
            ) =>
        {
            return Some(CapabilityValue::Bool(false));
        }
        "visible" => return Some(CapabilityValue::Bool(true)),
        _ => {}
    }

    // Properties published by the 2.9.2 contract round (issue-20261025). Each names exactly one
    // control (or two sharing one schema, for `thumb_color`), so they live here as one auditable
    // table instead of being spread across the per-kind arms below.
    let contract_default = match (kind, property_name) {
        // `virtual_table` shares `WidgetKind::Table`; `selected_cells` is declared only by its
        // schema, so this entry serves exactly that row. The value is the flattened row-major
        // `(row, column)` pairs of an empty selection grid.
        (WidgetKind::Table, "selected_cells") => {
            Some(CapabilityValue::Tuple(crate::compat::Vec::new()))
        }
        (WidgetKind::ScrollBar, "idle_delay_ms") => Some(CapabilityValue::UInt(600)),
        (WidgetKind::ScrollBar, "idle_opacity") => Some(CapabilityValue::Float(0.35)),
        (WidgetKind::Spinner, "track_color" | "arc_color") => Some(CapabilityValue::Null),
        // R-23: the four authored appearance colours of the grid table. The values are the
        // control's own constructor literals, referenced rather than repeated so a schema default
        // cannot drift from the state a fresh `GridTableWidget` reports.
        (WidgetKind::GridTable, "grid_color") => {
            Some(CapabilityValue::Color(crate::widget::GridTableWidget::DEFAULT_GRID_COLOR))
        }
        (WidgetKind::GridTable, "header_bg") => {
            Some(CapabilityValue::Color(crate::widget::GridTableWidget::DEFAULT_HEADER_BG))
        }
        (WidgetKind::GridTable, "header_text_color") => {
            Some(CapabilityValue::Color(crate::widget::GridTableWidget::DEFAULT_HEADER_TEXT_COLOR))
        }
        (WidgetKind::GridTable, "selected_bg") => {
            Some(CapabilityValue::Color(crate::widget::GridTableWidget::DEFAULT_SELECTED_BG))
        }
        (WidgetKind::Switch | WidgetKind::CupertinoSwitch, "thumb_color") => {
            Some(CapabilityValue::Null)
        }
        (WidgetKind::Arc, "value_format") => {
            Some(CapabilityValue::String("{percent}%".to_string()))
        }
        (WidgetKind::EmojiPicker, "recent_capacity") => Some(CapabilityValue::UInt(20)),
        (WidgetKind::ImageView, "rotation") => Some(CapabilityValue::String("0".to_string())),
        (WidgetKind::ImageView, "flip_horizontal" | "flip_vertical") => {
            Some(CapabilityValue::Bool(false))
        }
        (WidgetKind::ImageView, "zoom_level") => Some(CapabilityValue::Float(1.0)),
        (WidgetKind::ImageView, "pan_offset") => Some(CapabilityValue::String("0,0".to_string())),
        (WidgetKind::SkeletonLoader, "text_line_rows") => Some(CapabilityValue::UInt(3)),
        (WidgetKind::Divider, "line_style") => Some(CapabilityValue::String("plain".to_string())),
        // D2-009: the same vocabulary on the Line separator, whose default is the same plain rule.
        (WidgetKind::Line, "line_style") => Some(CapabilityValue::String("plain".to_string())),
        (WidgetKind::Rating, "allow_half_step") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Avatar, "square") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Avatar, "size") => Some(CapabilityValue::UInt(40)),
        (WidgetKind::EmptyState, "secondary_action_text") => {
            Some(CapabilityValue::String(String::new()))
        }
        // `Tag` reports the cleared state as the token `none`, so the schema default says the same.
        (WidgetKind::Tag, "icon") => Some(CapabilityValue::String("none".to_string())),
        // `key_sequence_editor` publishes `LineEdit`'s kind; its own schema adds these four names.
        (WidgetKind::LineEdit, "key_sequence") => Some(CapabilityValue::String(String::new())),
        (WidgetKind::LineEdit, "recording" | "can_undo" | "can_redo") => {
            Some(CapabilityValue::Bool(false))
        }
        (WidgetKind::BezierCurveEditor, "segments") => Some(CapabilityValue::UInt(1)),
        (WidgetKind::BezierCurveEditor, "curve_points") => Some(CapabilityValue::String(
            "0.0000,0.0000;0.2500,0.1000;0.7500,0.9000;1.0000,1.0000".to_string(),
        )),
        (WidgetKind::Dropdown, "placeholder") => {
            Some(CapabilityValue::String("(Select)".to_string()))
        }
        (WidgetKind::Cascader, "placeholder") => {
            Some(CapabilityValue::String("Select…".to_string()))
        }
        (WidgetKind::AutoCompleteEdit, "placeholder") => {
            Some(CapabilityValue::String(String::new()))
        }
        (WidgetKind::MultiSelectComboBox, "selected_items" | "placeholder") => {
            Some(CapabilityValue::String(String::new()))
        }
        (WidgetKind::MultiSelectComboBox, "items") => {
            Some(CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::input_widgets::multi_select_combo_box::MULTI_SELECT_ITEM_SCHEMA,
            )))
        }
        (WidgetKind::RangeSlider, "step") => Some(CapabilityValue::Float(1.0)),
        (WidgetKind::RangeSlider, "min_range") => Some(CapabilityValue::Float(0.0)),
        (WidgetKind::RangeSlider, "tick_interval") => Some(CapabilityValue::Null),
        (WidgetKind::RangeSlider, "tick_labels" | "value_hint_enabled") => {
            Some(CapabilityValue::Bool(false))
        }
        (WidgetKind::OtpInput, "read_only") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::OtpInput, "digits_only") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::TagInput, "multiline") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::NumberPicker, "prefix") => Some(CapabilityValue::String(String::new())),
        // `special_value_text` is an `Option<String>`: a fresh picker has no special value, so the
        // property route reports `Null` and writes an empty string back as `Null` too.
        (WidgetKind::NumberPicker, "special_value_text") => Some(CapabilityValue::Null),
        (WidgetKind::NumberPicker, "decimals") => Some(CapabilityValue::UInt(0)),
        // The dock's stored state, mirroring `DockWidget::new`: undocked, the three default
        // features, and every edge permitted.
        (WidgetKind::DockWidget, "dock_location") => {
            Some(CapabilityValue::String("none".to_string()))
        }
        (WidgetKind::DockWidget, "features") => {
            Some(CapabilityValue::Tuple(crate::compat::Vec::from([
                CapabilityValue::String("closable".to_string()),
                CapabilityValue::String("movable".to_string()),
                CapabilityValue::String("floatable".to_string()),
            ])))
        }
        (WidgetKind::DockWidget, "allowed_areas") => Some(CapabilityValue::Tuple(
            crate::compat::Vec::from([CapabilityValue::String("all".to_string())]),
        )),
        (WidgetKind::Panel, "marks") => {
            Some(CapabilityValue::Records(crate::widget::capability::RecordList::from_items(
                &crate::widget::companions::CALENDAR_MARK_SCHEMA,
                crate::compat::Vec::new(),
            )))
        }
        (WidgetKind::Table, "values") => {
            Some(CapabilityValue::Records(crate::widget::capability::RecordList::from_items(
                &crate::widget::companions::SUMMARY_VALUE_SCHEMA,
                crate::compat::Vec::new(),
            )))
        }
        (WidgetKind::Button, "popup_delay_ms") => Some(CapabilityValue::UInt(300)),
        (WidgetKind::Slider, "animated_halo") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Slider, "tick_labels") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Slider, "track_highlight") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ScrollBar, "inertia") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::SpinBox, "entry_cursor_position") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::SpinBox, "maximum_f64") => Some(CapabilityValue::Float(99.0)),
        (WidgetKind::SpinBox, "minimum_f64") => Some(CapabilityValue::Float(0.0)),
        (WidgetKind::SpinBox, "single_step_f64") => Some(CapabilityValue::Float(1.0)),
        (WidgetKind::SpinBox, "value_f64") => Some(CapabilityValue::Float(0.0)),
        (WidgetKind::Window, "opacity") => Some(CapabilityValue::Float(1.0)),
        (WidgetKind::Arc, "signed_value") => Some(CapabilityValue::Int(0)),
        (WidgetKind::Arc, "true_arc") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::TextArea, "cursor_pos") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::TextArea, "first_visible_line") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Keyboard, "caps_lock") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Meter, "value_exact") => Some(CapabilityValue::Float(0.0)),
        (WidgetKind::Cascader, "change_on_any_level") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::QueryBuilder, "scroll_offset") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::MiniCanvas, "auto_flush") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::MiniCanvas, "max_commands") => Some(CapabilityValue::UInt(10000)),
        (WidgetKind::ToggleButton, "popup_delay_ms") => Some(CapabilityValue::UInt(300)),
        (WidgetKind::FreeformShape, "fill_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(200, 220, 255, 255)))
        }
        (WidgetKind::FreeformShape, "snap_step") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::FreeformShape, "z_index") => Some(CapabilityValue::Int(0)),
        (WidgetKind::LCDNumber, "bezel") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::CommandLink, "shield_visible") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::FontComboBox, "mru_enabled") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::FontComboBox, "scroll_offset") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Toolbox, "item_height") => Some(CapabilityValue::UInt(32)),
        (WidgetKind::Toolbox, "scroll_offset") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Toolbox, "smooth_scroll") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Table, "scroll_column") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::TreeView, "animated") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::TreeView, "auto_scroll_to_expanded") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::TreeView, "header_visible") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::TreeView, "indent_lines") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::TreeView, "show_scrollbar") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::TreeView, "source_list") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Table, "alternating_rows") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Table, "default_column_width") => Some(CapabilityValue::UInt(120)),
        (WidgetKind::Table, "full_model_projection") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Table, "show_scrollbars") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::TreeTable, "indent") => Some(CapabilityValue::UInt(14)),
        (WidgetKind::TreeTable, "scroll_column") => Some(CapabilityValue::UInt(1)),
        (WidgetKind::TreeTable, "show_header") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::TreeTable, "windowed_projection") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::Table, "show_header") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Table, "show_scrollbar") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Table, "sorting_enabled") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::DataView, "selection_scrolls_into_view") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::DataView, "show_scrollbar") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::FileDialog, "overwrite_confirmation") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::InputDialog, "double_step") => Some(CapabilityValue::Float(1.0)),
        (WidgetKind::InputDialog, "line_count") => Some(CapabilityValue::UInt(1)),
        (WidgetKind::TabBar, "auto_hide") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::TabBar, "expanding") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::DatePicker, "calendar_open") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::DatePicker, "spin_buttons") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::RibbonBar, "key_tips_visible") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ColorPicker, "color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(255, 0, 0, 255)))
        }
        (WidgetKind::ColorPicker, "recent_limit") => Some(CapabilityValue::UInt(8)),
        (WidgetKind::ColorPicker, "show_buttons") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ColorDialog, "initial_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(255, 255, 255, 255)))
        }
        (WidgetKind::RichEdit, "code_lenses_enabled") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::RichEdit, "inlay_hints_enabled") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::RichEdit, "show_inline_diff") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::RichEdit, "undo_redo_enabled") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::StatusBar, "duration") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::StatusBar, "overlay_offset") => Some(CapabilityValue::Int(0)),
        (WidgetKind::Breadcrumb, "caret_pos") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::SignaturePad, "smooth_strokes") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::SignaturePad, "tilt_affects_width") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Chip, "animate_selection") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Chip, "reorder_enabled") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Chip, "show_close") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Chip, "wrap") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Avatar, "max_visible") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Avatar, "spacing") => Some(CapabilityValue::Int(0)),
        (WidgetKind::Grid, "frozen_columns") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Grid, "frozen_rows") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Grid, "multi_select") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Grid, "scroll_column") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Grid, "cells") => {
            // A fresh grid is 1x1, so its `cells` list holds the one default text cell; the
            // static default matches what a freshly constructed control reports.
            Some(CapabilityValue::Records(crate::widget::capability::RecordList::from_items(
                &crate::widget::special_widgets::grid::GRID_CELL_SCHEMA,
                crate::compat::Vec::from([crate::widget::capability::RecordValue::new()
                    .with("row", CapabilityValue::UInt(0))
                    .with("column", CapabilityValue::UInt(0))
                    .with("kind", CapabilityValue::String(crate::compat::String::from("text")))
                    .with("text", CapabilityValue::String(crate::compat::String::new()))]),
            )))
        }
        (WidgetKind::Chart, "animate_entry") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Chart, "auto_time_step") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ListView, "show_hints") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::ListView, "do_not_disturb") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ListView, "group_by_day") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ListView, "show_clear_all") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ListView, "show_mark_all_read") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ListView, "show_timestamps") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::RichEdit, "show_outline") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::PopupWindow, "animate_exit") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::PopupWindow, "overlay_offset") => Some(CapabilityValue::Int(0)),
        (WidgetKind::PopupWindow, "scroll_offset") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Banner, "max_text_lines") => Some(CapabilityValue::UInt(2)),
        (WidgetKind::SplashScreen, "auto_hide_on_finish") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::SplashScreen, "min_display_ms") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::ProgressDialog, "auto_close") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::StackedWidget, "transition_duration") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::TextEdit, "cursor") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::PieMenu, "animation_progress") => Some(CapabilityValue::Float(0.0)),
        (WidgetKind::PieMenu, "hover_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(33, 150, 243, 255)))
        }
        (WidgetKind::PieMenu, "text_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(0, 0, 0, 255)))
        }
        (WidgetKind::DateTimePicker, "calendar_open") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::DateTimePicker, "spin_buttons") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Canvas, "command_limit") => Some(CapabilityValue::UInt(100000)),
        (WidgetKind::SearchBox, "cursor_position") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Badge, "max_count") => Some(CapabilityValue::UInt(999)),
        (WidgetKind::SkeletonLoader, "shimmer") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::FAB, "accent_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(72, 142, 246, 255)))
        }
        (WidgetKind::FAB, "elevation") => Some(CapabilityValue::Float(3.0)),
        (WidgetKind::FAB, "icon_text") => Some(CapabilityValue::String(String::from("+"))),
        (WidgetKind::NavigationDrawer, "auto_close_on_select") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::NavigationDrawer, "panel_width") => Some(CapabilityValue::UInt(280)),
        (WidgetKind::Divider, "inset") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Stepper, "auto_repeat") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::Stepper, "auto_repeat_delay") => Some(CapabilityValue::UInt(500)),
        (WidgetKind::Stepper, "auto_repeat_interval") => Some(CapabilityValue::UInt(100)),
        (WidgetKind::Stepper, "max") => Some(CapabilityValue::Int(100)),
        (WidgetKind::Stepper, "min") => Some(CapabilityValue::Int(0)),
        (WidgetKind::Stepper, "wrapping") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Rating, "max_rating") => Some(CapabilityValue::UInt(5)),
        (WidgetKind::Rating, "rating") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Rating, "rating_exact") => Some(CapabilityValue::Float(0.0)),
        (WidgetKind::Avatar, "bg_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(72, 142, 246, 255)))
        }
        (WidgetKind::Avatar, "text") => Some(CapabilityValue::String(String::from(""))),
        (WidgetKind::EmptyState, "title") => {
            Some(CapabilityValue::String(String::from("Nothing here")))
        }
        (WidgetKind::ColorHistory, "max_colors") => Some(CapabilityValue::UInt(20)),
        (WidgetKind::TagInput, "input_cursor_position") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::InplaceEditor, "font_size") => Some(CapabilityValue::Float(14.0)),
        (WidgetKind::InplaceEditor, "padding") => Some(CapabilityValue::Int(12)),
        (WidgetKind::QRCode, "module_size") => Some(CapabilityValue::UInt(4)),
        (WidgetKind::MasonryLayout, "columns") => Some(CapabilityValue::UInt(2)),
        (WidgetKind::MasonryLayout, "horizontal_gap") => Some(CapabilityValue::UInt(4)),
        (WidgetKind::MaterialSnackbar, "max_queued") => Some(CapabilityValue::UInt(4)),
        (WidgetKind::MaterialSnackbar, "queueing") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::AdaptiveScaffold, "action_text") => {
            Some(CapabilityValue::String(String::from("")))
        }
        (WidgetKind::AdaptiveScaffold, "selected_nav_index") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::AdaptiveScaffold, "show_back") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::FlowLayout, "wraps") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::Clock, "hand_shading") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Clock, "show_numerals") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::CupertinoAlertDialog, "cancel_text") => {
            Some(CapabilityValue::String(String::from("Cancel")))
        }
        (WidgetKind::CupertinoAlertDialog, "confirm_text") => {
            Some(CapabilityValue::String(String::from("OK")))
        }
        (WidgetKind::Tooltip, "background_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(40, 40, 40, 220)))
        }
        (WidgetKind::Tooltip, "text_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(255, 255, 255, 255)))
        }
        (WidgetKind::NavigationStack, "navigation_bar_title") => {
            Some(CapabilityValue::String(String::from("")))
        }
        (WidgetKind::ProgressCircle, "stroke_width") => Some(CapabilityValue::Float(4.0)),
        (WidgetKind::ProgressCircle, "track_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(243, 237, 247, 255)))
        }
        #[cfg(feature = "image")]
        (WidgetKind::Icon, "frame_interval_ms") => Some(CapabilityValue::UInt(100)),
        (WidgetKind::Icon, "icon") => Some(CapabilityValue::String(String::from("check"))),
        (WidgetKind::Icon, "rtl_mirror") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Icon, "scale_factor") => Some(CapabilityValue::Float(1.0)),
        (WidgetKind::MaskedEdit, "cursor_pos") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::MenuButton, "popup_delay_ms") => Some(CapabilityValue::UInt(300)),
        (WidgetKind::AutoCompleteEdit, "cursor_position") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::MultiSelectComboBox, "active_index") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::MultiSelectComboBox, "scroll_offset") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::MultiSelectComboBox, "summary_limit") => Some(CapabilityValue::UInt(2)),
        (WidgetKind::RangeSlider, "active_handle") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::RangeSlider, "lower_value") => Some(CapabilityValue::Float(25.0)),
        (WidgetKind::RangeSlider, "upper_value") => Some(CapabilityValue::Float(75.0)),
        (WidgetKind::FontPreview, "scroll_offset") => Some(CapabilityValue::Int(0)),
        (WidgetKind::FontPreview, "show_weights") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::CupertinoNavigationBar, "back_button_text") => {
            Some(CapabilityValue::String(String::from("Back")))
        }
        (WidgetKind::RefreshControl, "indicator_scale") => Some(CapabilityValue::Float(1.0)),
        (WidgetKind::RefreshControl, "is_refreshing") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::RefreshControl, "pull_distance") => Some(CapabilityValue::Float(0.0)),
        (WidgetKind::RefreshControl, "threshold") => Some(CapabilityValue::Float(60.0)),
        (WidgetKind::PropertiesPanel, "scroll_offset") => Some(CapabilityValue::Int(0)),
        (WidgetKind::CupertinoDatePicker, "selected_second") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::ListView, "scroll_offset") => Some(CapabilityValue::Int(0)),
        (WidgetKind::RichEdit, "first_visible_line") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Carousel, "current") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Carousel, "page_gap") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::Carousel, "page_transition") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::Carousel, "rubber_band") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::MaterialNavigationRail, "selected") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::TabView, "current_index") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::SearchBar, "cancel_button_visible") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::SearchBar, "cursor_position") => Some(CapabilityValue::UInt(0)),
        (WidgetKind::ShortcutEditor, "blur_commit") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::LineEdit, "max_chords") => Some(CapabilityValue::UInt(1)),
        (WidgetKind::SwipeToDismiss, "action_text") => {
            Some(CapabilityValue::String(String::from("Delete")))
        }
        (WidgetKind::SwipeToDismiss, "dismiss_threshold") => Some(CapabilityValue::Float(100.0)),
        (WidgetKind::AnimatedImage, "loop_count") => Some(CapabilityValue::Int(0)),
        (WidgetKind::AnimatedImage, "speed") => Some(CapabilityValue::Float(1.0)),
        (WidgetKind::HeroAnimation, "progress") => Some(CapabilityValue::Float(0.0)),
        (WidgetKind::BezierCurveEditor, "grid_size") => {
            Some(CapabilityValue::Float(0.20000000298023224))
        }
        (WidgetKind::BezierCurveEditor, "show_grid") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::BezierCurveEditor, "symmetric_handles") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ImageGallery, "multi_select") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ImageGallery, "zoom") => Some(CapabilityValue::Float(1.0)),
        (WidgetKind::BarcodeScanner, "show_viewfinder") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::ToolButton, "auto_raise") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::StatusBar, "size_grip_enabled") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::FindBar, "text") => Some(CapabilityValue::String(String::from(""))),
        (WidgetKind::MobileDatePicker, "visible_rows") => Some(CapabilityValue::UInt(5)),
        (WidgetKind::Slider, "inverted_appearance") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Meter, "discrete") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::FreeformShape, "editable") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Action, "icon_visible_in_menu") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::Action, "menu_role") => Some(CapabilityValue::String(String::from("none"))),
        (WidgetKind::Action, "status_tip") => Some(CapabilityValue::String(String::new())),
        (WidgetKind::Action, "whats_this") => Some(CapabilityValue::String(String::new())),
        (WidgetKind::Menu, "show_mnemonics") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Menu, "tearoff") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::MenuBar, "native") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ToolBar, "collapsed") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ToolBar, "editable") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ToolBar, "top_level") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::InputDialog, "modal") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::TabBar, "scroll_buttons") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Calendar, "dropdown_navigation") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Calendar, "page_animation") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Calendar, "today_button_visible") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ColorPicker, "hex_editing") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ColorPicker, "recent_colors_enabled") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::StatusBar, "indeterminate") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::StatusBar, "queueing") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::StatusBar, "swipe_to_dismiss") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::PopupWindow, "translucent") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ProgressDialog, "busy") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ProgressDialog, "modal") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::Dialog, "resizable") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Canvas, "pan_enabled") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Canvas, "zoom_enabled") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::FAB, "mini") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::FAB, "hide_on_scroll") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::NavigationDrawer, "modal") => Some(CapabilityValue::Bool(true)),
        (WidgetKind::WizardDialog, "sidebar_visible") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::WizardDialog, "banner_color") => Some(CapabilityValue::Null),
        (WidgetKind::WizardDialog, "watermark_color") => Some(CapabilityValue::Null),
        (WidgetKind::SafeArea, "margin_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(255, 255, 255, 255)))
        }
        (WidgetKind::RefreshControl, "elastic_indicator") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::RefreshControl, "elastic_pull") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::RefreshControl, "accent_color") => Some(CapabilityValue::Null),
        (WidgetKind::RefreshControl, "direction") => {
            Some(CapabilityValue::String(String::from("top")))
        }
        (WidgetKind::RefreshControl, "loading_text") => {
            Some(CapabilityValue::String(String::from("Loading...")))
        }
        (WidgetKind::RefreshControl, "release_text") => {
            Some(CapabilityValue::String(String::from("Release to refresh")))
        }
        (WidgetKind::PropertiesPanel, "filter_text") => {
            Some(CapabilityValue::String(String::new()))
        }
        (WidgetKind::SearchBar, "active") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::SearchBar, "tokenizing") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::ToolButton, "checkable") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Window, "modal") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Window, "always_on_top") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Window, "decorated") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::Window, "icon") => Some(CapabilityValue::Null),
        (WidgetKind::SignaturePad, "stroke_limit") => Some(CapabilityValue::UInt(1024)),
        (WidgetKind::ImePreedit, "text_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(0, 0, 0, 255)))
        }
        (WidgetKind::ImePreedit, "underline_color") => {
            Some(CapabilityValue::Color(crate::core::Color::rgba(0, 0, 0, 255)))
        }
        (WidgetKind::ImePreedit, "underline_thickness") => Some(CapabilityValue::UInt(1)),
        (WidgetKind::FileDialog, "sort_direction") => Some(CapabilityValue::Bool(false)),
        (WidgetKind::FileDialog, "current_filter") => Some(CapabilityValue::Null),
        (WidgetKind::FileDialog, "name_filters") => {
            let filter = crate::widget::dialog::file_dialog::FileFilter::all_files();
            Some(CapabilityValue::Records(crate::widget::capability::RecordList::from_items(
                &crate::widget::dialog::file_dialog::FILE_FILTER_SCHEMA,
                crate::compat::Vec::from([crate::widget::capability::RecordValue::new()
                    .with("description", CapabilityValue::String(filter.description))
                    .with(
                        "extensions",
                        CapabilityValue::Tuple(
                            filter.extensions.into_iter().map(CapabilityValue::String).collect(),
                        ),
                    )]),
            )))
        }
        _ => None,
    };
    if let Some(value) = contract_default {
        return Some(value);
    }

    let value = match kind {
        WidgetKind::Button => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "pressed" => CapabilityValue::Bool(false),
            "default" => CapabilityValue::Bool(false),
            "icon_source" => CapabilityValue::Null,
            // No tint: the icon follows the label's ink, the pre-existing behaviour.
            "icon_tint" => CapabilityValue::Null,
            // Mirrors `Button::new`'s field initialisers, so a fresh button and the
            // schema's defaults agree.
            "icon_size" => {
                CapabilityValue::UInt(crate::widget::metrics::dimensions::BUTTON_ICON_SIZE as u64)
            }
            // `IconPosition::Leading` is the enum's own default, so a fresh button and the
            // schema's default agree (WC6-05).
            "icon_position" => CapabilityValue::String("leading".to_string()),
            "shortcut" => CapabilityValue::Null,
            "auto_default" => CapabilityValue::Bool(false),
            "auto_exclusive" => CapabilityValue::Bool(false),
            "flat" => CapabilityValue::Bool(false),
            "elide" => CapabilityValue::String("right".to_string()),
            "drag_enabled" => CapabilityValue::Bool(false),
            "accepts_drops" => CapabilityValue::Bool(false),
            "auto_repeat" => CapabilityValue::Bool(false),
            "auto_repeat_delay" => CapabilityValue::UInt(500),
            "auto_repeat_interval" => CapabilityValue::UInt(100),
            "menu_open" => CapabilityValue::Bool(false),
            "menu_item_count" => CapabilityValue::UInt(0),
            "enabled" => CapabilityValue::Bool(true),
            "tooltip" => CapabilityValue::String(String::new()),
            _ => return None,
        },
        WidgetKind::Label => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "alignment" => CapabilityValue::String("left".to_string()),
            "word_wrap" => CapabilityValue::Bool(false),
            "elide" => CapabilityValue::String("none".to_string()),
            "margin" => CapabilityValue::UInt(0),
            "scaled_contents" => CapabilityValue::Bool(false),
            "indent" => CapabilityValue::UInt(0),
            "text_format" => CapabilityValue::String("plain".to_string()),
            "open_external_links" => CapabilityValue::Bool(false),
            "link_count" => CapabilityValue::UInt(0),
            // R-23: the mnemonic is an empty string when unset, and a buddy is absent (`Null`)
            // until bound. Both match the control's `get` answers.
            "mnemonic" => CapabilityValue::String(String::new()),
            "buddy" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::CheckBox => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "word_wrap" => CapabilityValue::Bool(false),
            "state" => CapabilityValue::String("unchecked".to_string()),
            "checked" => CapabilityValue::Bool(false),
            "tristate_enabled" => CapabilityValue::Bool(false),
            "auto_exclusive" => CapabilityValue::Bool(false),
            "auto_repeat" => CapabilityValue::Bool(false),
            "auto_repeat_delay" => CapabilityValue::UInt(500),
            "auto_repeat_interval" => CapabilityValue::UInt(100),
            _ => return None,
        },
        WidgetKind::RadioButton => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "word_wrap" => CapabilityValue::Bool(false),
            "checked" => CapabilityValue::Bool(false),
            "group_id" => CapabilityValue::Null,
            // A radio is exclusive by construction; see `RadioButton::new`.
            "auto_exclusive" => CapabilityValue::Bool(true),
            "auto_repeat" => CapabilityValue::Bool(false),
            "auto_repeat_delay" => CapabilityValue::UInt(500),
            "auto_repeat_interval" => CapabilityValue::UInt(100),
            _ => return None,
        },
        WidgetKind::Slider => match property_name {
            "minimum" => CapabilityValue::Int(0),
            "maximum" => CapabilityValue::Int(100),
            "value" => CapabilityValue::Int(0),
            "single_step" => CapabilityValue::Int(1),
            "page_step" => CapabilityValue::Int(10),
            "orientation" => CapabilityValue::String("horizontal".to_string()),
            "tick_position" => CapabilityValue::String("none".to_string()),
            "tick_interval" => CapabilityValue::Int(0),
            "tracking" => CapabilityValue::Bool(true),
            "track_click" => CapabilityValue::String("page".to_string()),
            "slider_position" => CapabilityValue::Int(0),
            // `zoom_strip` shares this kind. Its constructor starts at 100% over `0.1..=8.0`,
            // stepping by 0.25 with the Fit segment enabled, so the schema's defaults mirror it.
            "zoom_level" => CapabilityValue::Float(1.0),
            "min" => CapabilityValue::Float(0.1),
            "max" => CapabilityValue::Float(8.0),
            "step" => CapabilityValue::Float(0.25),
            "show_percentage" => CapabilityValue::Bool(true),
            "fit_actions" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::ProgressBar => match property_name {
            "minimum" => CapabilityValue::Int(0),
            "maximum" => CapabilityValue::Int(100),
            "value" => CapabilityValue::Int(0),
            "text_visible" => CapabilityValue::Bool(true),
            "orientation" => CapabilityValue::String("horizontal".to_string()),
            "inverted_appearance" => CapabilityValue::Bool(false),
            "indeterminate" => CapabilityValue::Bool(false),
            "format" => CapabilityValue::String("{}%".to_string()),
            "busy_text" => CapabilityValue::String("Busy".to_string()),
            "direction" => CapabilityValue::String("ltr".to_string()),
            "progress" => CapabilityValue::Float(0.0),
            _ => return None,
        },
        WidgetKind::ScrollBar => match property_name {
            "minimum" => CapabilityValue::Int(0),
            "maximum" => CapabilityValue::Int(100),
            "value" => CapabilityValue::Int(0),
            "single_step" => CapabilityValue::Int(1),
            "page_step" => CapabilityValue::Int(10),
            "orientation" => CapabilityValue::String("horizontal".to_string()),
            "direction" => CapabilityValue::String("ltr".to_string()),
            "slider_size" => CapabilityValue::Float(0.1),
            "slider_position" => CapabilityValue::Float(0.0),
            _ => return None,
        },
        WidgetKind::ListBox => match property_name {
            // A fresh list box has no rows; the empty list is what a dropped binding resets to.
            "items" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "item_count" => CapabilityValue::UInt(0),
            "selection_mode" => CapabilityValue::String("single".to_string()),
            "current_row" => CapabilityValue::Null,
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            "item_height" => CapabilityValue::Float(20.0),
            // One column is a plain list, matching `ListBox::new`.
            "columns" => CapabilityValue::UInt(1),
            "selected_count" => CapabilityValue::UInt(0),
            "selected_indices" => CapabilityValue::String(String::new()),
            "hovered_row" => CapabilityValue::Null,
            "font_size" => CapabilityValue::Float(14.0),
            "alignment" => CapabilityValue::String("left".to_string()),
            "empty_text" => CapabilityValue::String(String::new()),
            "edit_triggers" => CapabilityValue::String("none".to_string()),
            _ => return None,
        },
        WidgetKind::SpinBox => match property_name {
            // Integer-shaped by default, matching `SpinBox::new`: `decimals == 0` is the
            // default precision, so the default value of these four is an `Int` like it
            // always was. A decimal-mode spin box reports `Float` through `get` instead;
            // the declared kind is `Number`, which is exactly this two-carrier promise.
            "minimum" => CapabilityValue::Int(0),
            "maximum" => CapabilityValue::Int(99),
            "value" => CapabilityValue::Int(0),
            "single_step" => CapabilityValue::Int(1),
            "decimals" => CapabilityValue::UInt(0),
            "prefix" => CapabilityValue::String(String::new()),
            "suffix" => CapabilityValue::String(String::new()),
            // A fresh box holds its minimum with no decimals, no unit marks and no special text, so the
            // two derived strings are both `"0"` — the same answer `formatted_value` gives.
            "display_text" | "value_text" => CapabilityValue::String("0".to_string()),
            "special_value_text" => CapabilityValue::Null,
            "wrapping" => CapabilityValue::Bool(false),
            "thousands_grouping" => CapabilityValue::Bool(false),
            "keyboard_tracking" => CapabilityValue::Bool(true),
            // A fresh spin box is left-to-right, the same default `SpinBox::new` sets. Declared here as
            // well as in the schema because `schema_defaults_are_readable_and_writable_when_declared`
            // requires every declared property to answer its own default — a name the designer offers
            // and the control cannot answer is the defect that gate exists to find.
            "direction" => CapabilityValue::String("ltr".to_string()),
            "alignment" => CapabilityValue::String("left".to_string()),
            _ => return None,
        },
        WidgetKind::ComboBox => match property_name {
            "item_count" => CapabilityValue::UInt(0),
            // An empty list rather than `Null`: a dropped binding resolves to this default, and
            // `Null` is a value the `StringList` schema check refuses.
            "items" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "current_index" => CapabilityValue::Null,
            "current_text" => CapabilityValue::String(String::new()),
            "placeholder_text" => CapabilityValue::String(String::new()),
            "minimum_contents_length" => CapabilityValue::UInt(0),
            "editable" => CapabilityValue::Bool(false),
            "max_visible_items" => CapabilityValue::UInt(10),
            "insert_policy" => CapabilityValue::String("insert_at_bottom".to_string()),
            "size_adjust_policy" => CapabilityValue::String("adjust_to_contents".to_string()),
            "open" => CapabilityValue::Bool(false),
            // The direction the field runs in. `ComboBox::new` starts left-to-right, so the schema's
            // default has to say the same thing or a manifest reset would silently mirror a field
            // the caller had never asked to change.
            "direction" => CapabilityValue::String("ltr".to_string()),
            "alignment" => CapabilityValue::String("left".to_string()),
            _ => return None,
        },
        WidgetKind::Window => match property_name {
            "title" => CapabilityValue::String("Window".to_string()),
            "title_bar_height" => CapabilityValue::UInt(32),
            "close_button_size" => CapabilityValue::UInt(14),
            "button_spacing" => CapabilityValue::UInt(40),
            // The macOS title bar's own names. `chrome_height` is the height the desktop bar
            // actually paints (28) rather than the generic window row's 32, because a default
            // that disagreed with the control would make a dropped binding silently resize it.
            "chrome_height" => CapabilityValue::UInt(28),
            "buttons_visible" => CapabilityValue::Bool(true),
            "draggable" => CapabilityValue::Bool(true),
            "fullscreen" => CapabilityValue::Bool(false),
            "document_edited" => CapabilityValue::Bool(false),
            "focused" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::GroupBox => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "alignment" => CapabilityValue::String("left".to_string()),
            "checkable" => CapabilityValue::Bool(false),
            "checked" => CapabilityValue::Bool(true),
            // C-08: a fresh group is neither collapsible nor collapsed and paints its frame.
            "collapsible" | "collapsed" | "flat" => CapabilityValue::Bool(false),
            _ => return None,
        },
        // COMP-21 / COMP-26 / COMP-28 / COMP-29: the four companion overlays that report the
        // plain container kind. `panel` itself is a `GroupBox` row, so this arm serves only the
        // overlays; each default mirrors its control's constructor.
        WidgetKind::Panel => match property_name {
            "first_line" => CapabilityValue::UInt(1),
            "line_count" => CapabilityValue::UInt(0),
            "current_line" => CapabilityValue::UInt(0),
            "align" => CapabilityValue::String("right".to_string()),
            "marker_lines" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "series_names" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "assignments" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            // A fresh picker describes all four edges, each labelled by its token with auto-range
            // on, which is exactly `AxisPicker::new`'s list.
            "edges" => {
                let mut edges = crate::compat::Vec::new();
                for edge in ["left", "right", "top", "bottom"] {
                    // One spec per edge, built in place: a vector created and then pushed into is
                    // the shape `clippy::vec_init_then_push` flags.
                    let spec = crate::compat::Vec::from([
                        CapabilityValue::String(String::from(edge)),
                        CapabilityValue::String(String::from(edge)),
                        CapabilityValue::Bool(true),
                    ]);
                    edges.push(CapabilityValue::Tuple(spec));
                }
                CapabilityValue::Tuple(edges)
            }
            "year" => CapabilityValue::Int(2026),
            "month" => CapabilityValue::UInt(1),
            "max_per_cell" => CapabilityValue::UInt(3),
            "mark_count" => CapabilityValue::UInt(0),
            "title" => CapabilityValue::String(String::new()),
            "active" => CapabilityValue::Bool(false),
            "snap_back" => CapabilityValue::Bool(true),
            "opacity" => CapabilityValue::Float(0.82),
            "drop_bounds" => CapabilityValue::Null,
            "ghost_rect" | "origin_rect" => {
                CapabilityValue::Rect(crate::core::Rect::new(0, 0, 0, 0))
            }
            // COMP-A21 popup host (shares `Panel`).
            "open" => CapabilityValue::Bool(false),
            "highlighted_index" => CapabilityValue::Null,
            "scroll_offset" => CapabilityValue::Float(0.0),
            "max_visible_rows" => CapabilityValue::UInt(8),
            "anchor_rect" => CapabilityValue::Rect(crate::core::Rect::new(0, 0, 0, 0)),
            "placement" => CapabilityValue::String("automatic".to_string()),
            _ => return None,
        },
        WidgetKind::Splitter => match property_name {
            "orientation" => CapabilityValue::String("horizontal".to_string()),
            "pane_count" => CapabilityValue::UInt(0),
            // `HANDLE_WIDTH` in `splitter.rs`.
            "handle_width" => CapabilityValue::UInt(5),
            _ => return None,
        },
        WidgetKind::Frame => match property_name {
            // Mirrors `Frame::new`'s field initialisers, so a freshly constructed
            // frame and the schema's defaults agree.
            "frame_shape" => CapabilityValue::String("box".to_string()),
            "frame_shadow" => CapabilityValue::String("plain".to_string()),
            "line_width" => CapabilityValue::Float(1.0),
            "mid_line_width" => CapabilityValue::Float(0.0),
            "frame_width" => CapabilityValue::Float(1.0),
            "contents_margins" => CapabilityValue::String("0,0,0,0".to_string()),
            "theme_bevel" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::LCDNumber => match property_name {
            "value" => CapabilityValue::Float(0.0),
            "min_value" => CapabilityValue::Float(-999999.0),
            "max_value" => CapabilityValue::Float(999999.0),
            "num_digits" => CapabilityValue::Int(6),
            "small_decimal_point" => CapabilityValue::Bool(false),
            "mode" => CapabilityValue::String("dec".to_string()),
            "segment_style" => CapabilityValue::String("filled".to_string()),
            _ => return None,
        },
        WidgetKind::CommandLink => match property_name {
            "text" => CapabilityValue::String("Command".to_string()),
            "description" => CapabilityValue::String(String::new()),
            "shield" => CapabilityValue::Bool(false),
            "enabled" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::FontComboBox => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            "current_font_family" => CapabilityValue::String("Arial".to_string()),
            "item_count" => CapabilityValue::Int(0),
            "current_index" => CapabilityValue::Int(-1),
            "editable" => CapabilityValue::Bool(false),
            "max_visible_items" => CapabilityValue::Int(10),
            "alignment" => CapabilityValue::String("left".to_string()),
            "font_filters" => CapabilityValue::String(String::new()),
            "writing_system_filter" => CapabilityValue::Null,
            "sample_text" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::Action => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "icon_text" => CapabilityValue::String(String::new()),
            "icon_source" => CapabilityValue::Null,
            "shortcut" => CapabilityValue::String(String::new()),
            "checkable" => CapabilityValue::Bool(false),
            "checked" => CapabilityValue::Bool(false),
            "separator" => CapabilityValue::Bool(false),
            "command_id" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::Toolbox => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            "mode" => CapabilityValue::String("exclusive".to_string()),
            "item_count" => CapabilityValue::UInt(0),
            "current_index" => CapabilityValue::UInt(0),
            "orientation" => CapabilityValue::String("vertical".to_string()),
            _ => return None,
        },
        WidgetKind::TabBar => match property_name {
            // A fresh strip has no tabs; the empty list of the declared schema is what a dropped
            // binding resets to (`Null` would be a value the property's schema refuses).
            "tabs" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::advanced_widgets::tab_bar::TAB_BAR_TAB_SCHEMA,
            )),
            "tab_count" => CapabilityValue::UInt(0),
            // A freshly built strip has no tabs, so no tab is selected: `Null` is the honest
            // default, and writing it clears the index.
            "current_index" => CapabilityValue::Null,
            "closable" => CapabilityValue::Bool(false),
            "movable" => CapabilityValue::Bool(false),
            "tab_min_width" => CapabilityValue::UInt(40),
            "tab_max_width" => CapabilityValue::UInt(200),
            "direction" => CapabilityValue::String("ltr".to_string()),
            _ => return None,
        },
        WidgetKind::Calendar => match property_name {
            // `Calendar::new` opens on today, which is a *constructor* decision. Publishing the
            // wall clock as the schema default made every artifact that carries it rotate at
            // midnight: `docs/capability_schema.json` held one day's date, so
            // `check_capability_schema_is_current` failed on the day after the export with a diff
            // no edit could explain — the same nightly-rotation class the calendar snapshot fixed
            // by pinning its sample day. `Null` is this table's declared "materialised at
            // construction" answer (see `schema_defaults_write_back_through_the_property_route`),
            // and it is what the write-back route already skips.
            "selected_date" => CapabilityValue::Null,
            "minimum_date" => CapabilityValue::String("1900-01-01".to_string()),
            "maximum_date" => CapabilityValue::String("3000-12-31".to_string()),
            "first_day_of_week" => CapabilityValue::String("mon".to_string()),
            "grid_visible" => CapabilityValue::Bool(true),
            "navigation_bar_visible" => CapabilityValue::Bool(true),
            "horizontal_header_visible" => CapabilityValue::Bool(true),
            "vertical_header_visible" => CapabilityValue::Bool(false),
            "date_format" => CapabilityValue::String("%Y-%m-%d".to_string()),
            "show_week_numbers" => CapabilityValue::Bool(false),
            "selection_mode" => CapabilityValue::String("single".to_string()),
            "selected_dates" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            _ => return None,
        },
        WidgetKind::DatePicker => match property_name {
            "date" => CapabilityValue::String("2024-01-01".to_string()),
            "minimum_date" => CapabilityValue::String("1752-09-14".to_string()),
            "maximum_date" => CapabilityValue::String("9999-12-31".to_string()),
            "display_format" => CapabilityValue::String("yyyy-MM-dd".to_string()),
            "calendar_popup" => CapabilityValue::Bool(false),
            "alignment" => CapabilityValue::String("left".to_string()),
            "calendar_first_day" => CapabilityValue::String("sun".to_string()),
            _ => return None,
        },
        WidgetKind::TimePicker => match property_name {
            "time" => CapabilityValue::String("00:00:00".to_string()),
            "minimum_time" => CapabilityValue::String("00:00:00".to_string()),
            "maximum_time" => CapabilityValue::String("23:59:59".to_string()),
            "display_format" => CapabilityValue::String("HH:mm:ss".to_string()),
            "clock_popup" => CapabilityValue::Bool(false),
            "alignment" => CapabilityValue::String("left".to_string()),
            "time_format" => CapabilityValue::String("24h".to_string()),
            _ => return None,
        },
        WidgetKind::LineEdit => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "placeholder_text" => CapabilityValue::String(String::new()),
            "max_length" => CapabilityValue::Null,
            "read_only" => CapabilityValue::Bool(false),
            // A fresh field allows the selection to be dragged out; see `LineEdit::new`.
            "drag_enabled" => CapabilityValue::Bool(true),
            // Mirrors `LineEdit::new`, which starts in `EchoMode::Normal`.
            "echo_mode" => CapabilityValue::String("normal".to_string()),
            "cursor_position" => CapabilityValue::UInt(0),
            // Nothing is selected in a fresh field (API-03).
            "selection" => CapabilityValue::Null,
            // A fresh field shows nothing but its value, so every decoration slot is empty and the
            // derived pair is "no counter" / "nothing refused".
            "prefix" | "suffix" | "helper" | "error" => CapabilityValue::String(String::new()),
            "counter" => CapabilityValue::Null,
            "over_limit" => CapabilityValue::Bool(false),
            // A field without a grammar (`line_edit`, `password_edit`) is valid and has no
            // message; `phone_input` / `email_input` start empty, which both grammars accept.
            "valid" => CapabilityValue::Bool(true),
            "validation_state" => CapabilityValue::String("acceptable".to_string()),
            "validation_message" => CapabilityValue::String(String::new()),
            "alignment" => CapabilityValue::String("left".to_string()),
            // Mirrors `LineEdit::new`: clean, with neither the clear affordance nor the
            // reveal-on-edit echo enabled, and the value scrolled to its leading edge.
            "modified" => CapabilityValue::Bool(false),
            "clear_button_enabled" => CapabilityValue::Bool(false),
            "password_echo_on_edit" => CapabilityValue::Bool(false),
            "scroll_x" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::ListView => match property_name {
            // `notification_center` is served by this kind; a fresh center has no rows. The empty
            // list of the declared schema is what a dropped binding resets to. (A plain `ListView`
            // has no `items` property, so this answer is never reached for it.)
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::special_widgets::notification_center::NOTIFICATION_ITEM_SCHEMA,
            )),
            "icon_visible_in_list_mode" => CapabilityValue::Bool(false),
            "has_model" => CapabilityValue::Bool(false),
            "row_count" => CapabilityValue::UInt(0),
            "scroll_row" => CapabilityValue::UInt(0),
            "focused_row" => CapabilityValue::Null,
            "selection_mode" => CapabilityValue::String("single".to_string()),
            "view_mode" => CapabilityValue::String("list".to_string()),
            // The names below belong to the capabilities that share this kind
            // (`command_palette`, `notification_center`). Defaults are keyed by
            // kind, so the arm must answer for every capability that reports it;
            // each control's own `get` answers its real value.
            // `command_palette` shares this kind; a fresh palette has no entries. The empty list
            // of the declared schema is what a dropped binding resets to.
            "entries" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::special_widgets::command_palette::COMMAND_ENTRY_SCHEMA,
            )),
            "query" => CapabilityValue::String(String::new()),
            "entry_count" => CapabilityValue::UInt(0),
            "filtered_count" => CapabilityValue::UInt(0),
            // COMP-A30 command palette host (shares `ListView`).
            "filter" => CapabilityValue::String(String::new()),
            "highlighted_index" => CapabilityValue::Null,
            "item_count" => CapabilityValue::UInt(0),
            "unread_count" => CapabilityValue::UInt(0),
            "selected_index" => CapabilityValue::Null,
            // The macOS source list's own names (see `MAC_SOURCE_LIST_PROPERTIES`): a fresh
            // sidebar has no sections and nothing selected.
            "section_count" => CapabilityValue::UInt(0),
            "selected_row" => CapabilityValue::Null,
            "row_height" => CapabilityValue::UInt(24),
            "alignment" => CapabilityValue::String("left".to_string()),
            "group_by_category" => CapabilityValue::Bool(false),
            "level_filter" => CapabilityValue::String("all".to_string()),
            "max_items" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::TreeView => match property_name {
            "expansion_animated" => CapabilityValue::Bool(false),
            "has_model" => CapabilityValue::Bool(false),
            "node_count" => CapabilityValue::UInt(0),
            "scroll_row" => CapabilityValue::UInt(0),
            "focused_node" => CapabilityValue::Null,
            "selected_node" => CapabilityValue::Null,
            "has_delegate" => CapabilityValue::Bool(false),
            // `Null` rather than `false`: a fresh tree has no focused branch, and "no branch" is not
            // the same fact as "the branch is collapsed".
            "expanded_focused_node" => CapabilityValue::Null,
            "lazy_loading" => CapabilityValue::Bool(false),
            "loading_indicator_visible" => CapabilityValue::Bool(false),
            "fetch_timeout_ms" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::TreeTable => match property_name {
            "header_visible" => CapabilityValue::Bool(true),
            "expands_on_double_click" => CapabilityValue::Bool(true),
            "middle_click_expands" => CapabilityValue::Bool(true),
            "sort_role" => CapabilityValue::String("text".to_string()),
            "case_sensitive" => CapabilityValue::Bool(false),
            "projection_strategy" => CapabilityValue::String("windowed".to_string()),
            "has_model" => CapabilityValue::Bool(false),
            "row_count" => CapabilityValue::UInt(0),
            "column_count" => CapabilityValue::UInt(0),
            "selected_row" => CapabilityValue::Null,
            "scroll_row" => CapabilityValue::UInt(0),
            "row_height" => CapabilityValue::UInt(20),
            "column_width" => CapabilityValue::UInt(140),
            "projection_state" => CapabilityValue::String("rows=0,selected=None".to_string()),
            "lazy_loading" => CapabilityValue::Bool(false),
            "loading_indicator_visible" => CapabilityValue::Bool(false),
            "fetch_timeout_ms" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::Table => match property_name {
            "header_visible" => CapabilityValue::Bool(true),
            "editable" => CapabilityValue::Bool(true),
            "edit_triggers" => CapabilityValue::String("none".to_string()),
            "section_resize_mode" => CapabilityValue::String("fixed".to_string()),
            "selection_behavior" => CapabilityValue::String("cells".to_string()),
            "sort_indicator_visible" => CapabilityValue::Bool(true),
            "current_cell" => CapabilityValue::Null,
            "wheel_scroll_mode" => CapabilityValue::String("per_row".to_string()),
            "has_model" => CapabilityValue::Bool(false),
            "has_delegate" => CapabilityValue::Bool(false),
            "row_count" => CapabilityValue::UInt(0),
            "column_count" => CapabilityValue::UInt(0),
            "selection_mode" => CapabilityValue::String("single".to_string()),
            "has_data_source" => CapabilityValue::Bool(false),
            "scroll_row" => CapabilityValue::UInt(0),
            "scroll_column" => CapabilityValue::UInt(0),
            "row_height" => CapabilityValue::UInt(20),
            "column_width" => CapabilityValue::UInt(120),
            "overscan_rows" => CapabilityValue::UInt(2),
            "overscan_columns" => CapabilityValue::UInt(1),
            "frozen_columns" => CapabilityValue::UInt(0),
            "sort_spec_count" => CapabilityValue::UInt(0),
            "filter_count" => CapabilityValue::UInt(0),
            "sort_specs" => CapabilityValue::String(String::new()),
            "filters" => CapabilityValue::String(String::new()),
            "visible_window" => CapabilityValue::String("0:0:0:0".to_string()),
            // `diff_viewer` shares this kind; see the `ListView` note above.
            "left_text" => CapabilityValue::String(String::new()),
            "right_text" => CapabilityValue::String(String::new()),
            "line_count" => CapabilityValue::UInt(0),
            "change_count" => CapabilityValue::UInt(0),
            "selected_index" => CapabilityValue::Null,
            "view_mode" => CapabilityValue::String("side_by_side".to_string()),
            "word_granularity" => CapabilityValue::Bool(false),
            "fold_unchanged" => CapabilityValue::Bool(false),
            "fold_threshold" => CapabilityValue::UInt(8),
            "fold_context_lines" => CapabilityValue::UInt(0),
            "unified_changed_pair" => CapabilityValue::Bool(true),
            "whitespace_mode" => CapabilityValue::String("show".to_string()),
            "lazy_loading" => CapabilityValue::Bool(false),
            "loading_indicator_visible" => CapabilityValue::Bool(false),
            "fetch_timeout_ms" => CapabilityValue::UInt(0),
            "summary_text" => CapabilityValue::String(String::new()),
            // COMP-24 / COMP-27: `summary_row` and `chart_data_table` share this kind. A fresh
            // summary row has no aggregates and is not sticky; a fresh data table has no headers
            // or rows, starts in preview mode and caps its preview at 100 rows.
            "aggregates" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "sticky" => CapabilityValue::Bool(false),
            "headers" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "rows" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "visible_series" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "mode" => CapabilityValue::String("preview".to_string()),
            "max_rows" => CapabilityValue::UInt(100),
            _ => return None,
        },
        WidgetKind::DataView => match property_name {
            "selected_rows" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "selection_mode" => CapabilityValue::String("single".to_string()),
            "has_data_source" => CapabilityValue::Bool(false),
            "row_count" => CapabilityValue::UInt(0),
            "scroll_row" => CapabilityValue::UInt(0),
            "row_height" => CapabilityValue::UInt(20),
            "overscan" => CapabilityValue::UInt(2),
            "selected_row" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::GridTable => match property_name {
            "sorting_enabled" => CapabilityValue::Bool(true),
            "sort_role" => CapabilityValue::String("display".to_string()),
            "auto_refresh" => CapabilityValue::Bool(true),
            "has_data_source" => CapabilityValue::Bool(false),
            "row_count" => CapabilityValue::UInt(0),
            "column_count" => CapabilityValue::UInt(0),
            "scroll_row" => CapabilityValue::UInt(0),
            "scroll_column" => CapabilityValue::UInt(0),
            "row_height" => CapabilityValue::UInt(24),
            "selection_mode" => CapabilityValue::String("cell".to_string()),
            "sort_spec_count" => CapabilityValue::UInt(0),
            "selected_cell" => CapabilityValue::Null,
            // R-23: the appearance/interaction knobs the control's constructor starts with.
            "header_height" => CapabilityValue::UInt(28),
            "alternating_rows" => CapabilityValue::Bool(false),
            "multi_select" => CapabilityValue::Bool(false),
            "show_scrollbar" => CapabilityValue::Bool(false),
            "section_resize_mode" => CapabilityValue::String("interactive".to_string()),
            "edit_triggers" => CapabilityValue::String("all".to_string()),
            _ => return None,
        },
        WidgetKind::NumberPicker => match property_name {
            "value" => CapabilityValue::Int(0),
            "minimum" => CapabilityValue::Int(0),
            "maximum" => CapabilityValue::Int(100),
            "step" => CapabilityValue::Int(1),
            "wrap" => CapabilityValue::Bool(false),
            "suffix" => CapabilityValue::String(String::new()),
            "row_count" => CapabilityValue::UInt(101),
            "selected_row" => CapabilityValue::UInt(0),
            "row_height" => CapabilityValue::UInt(28),
            _ => return None,
        },
        WidgetKind::OtpInput => match property_name {
            "value" => CapabilityValue::String(String::new()),
            "length" => CapabilityValue::UInt(6),
            "masked" => CapabilityValue::Bool(false),
            "separator" => CapabilityValue::String(String::new()),
            "focused_index" => CapabilityValue::UInt(0),
            "is_complete" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::Banner => match property_name {
            // A fresh banner has no action buttons; the empty list is what a dropped binding
            // resets to.
            "actions" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "text" => CapabilityValue::String(String::new()),
            "severity" => CapabilityValue::String("info".to_string()),
            "dismissible" => CapabilityValue::Bool(true),
            "dismissed" => CapabilityValue::Bool(false),
            "action_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::Toast => match property_name {
            "message" => CapabilityValue::String(String::new()),
            "level" => CapabilityValue::String("info".to_string()),
            // Matches `Toast::new`, which is the value a caller gets without asking:
            // a default that disagreed with the constructor would make a schema read
            // describe a control that cannot be built.
            "ttl_ms" => CapabilityValue::UInt(3000),
            "dismissible" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::SplashScreen => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "subtitle" => CapabilityValue::String(String::new()),
            // `Null` is the indeterminate state, matching `SplashScreen::new`.
            "progress" => CapabilityValue::Null,
            "skippable" => CapabilityValue::Bool(false),
            // No logo is the default accent block `SplashScreen::new` paints.
            "logo" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::Pagination => match property_name {
            "wheel_paging_enabled" => CapabilityValue::Bool(true),
            "total" => CapabilityValue::UInt(0),
            "page_size" => CapabilityValue::UInt(10),
            "page" => CapabilityValue::UInt(0),
            "page_count" => CapabilityValue::UInt(1),
            "last_page" => CapabilityValue::UInt(0),
            "sibling_count" => CapabilityValue::UInt(1),
            "show_nav_buttons" => CapabilityValue::Bool(true),
            // Both optional cells start hidden, matching `Pagination::new`.
            "show_jump_input" | "show_page_size_selector" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::Menu => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            // A fresh menu has no rows; the empty list of the declared schema is what a dropped
            // binding resets to (`Null` would be a value the property's schema refuses).
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::menu_toolbar::menu::MENU_ITEM_SCHEMA,
            )),
            "title" => CapabilityValue::String(String::new()),
            "item_count" => CapabilityValue::UInt(0),
            "hovered_index" => CapabilityValue::Null,
            "direction" => CapabilityValue::String("ltr".to_string()),
            // A freshly constructed menu is a standalone popup and paints its heading; the
            // menu-bar path clears the flag when it creates one (see `create_menu`).
            "show_heading" => CapabilityValue::Bool(true),
            "column_count" => CapabilityValue::UInt(1),
            // COMP-A32 header menu (shares `Menu`).
            "sortable" => CapabilityValue::Bool(true),
            "filterable" => CapabilityValue::Bool(true),
            "sort_state" => CapabilityValue::String("none".to_string()),
            "filter_text" => CapabilityValue::String(String::new()),
            _ => return None,
        },
        WidgetKind::MenuBar => match property_name {
            // A fresh bar has no entries; the empty list of the declared schema is what a dropped
            // binding resets to.
            "entries" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::menu_toolbar::menu_bar::MENU_BAR_ENTRY_SCHEMA,
            )),
            "entry_count" => CapabilityValue::UInt(0),
            "active_index" => CapabilityValue::Null,
            "hovered_index" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::ToolBar => match property_name {
            // A fresh strip has no items; the empty list of the declared schema is what a dropped
            // binding resets to.
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::menu_toolbar::tool_bar::TOOL_BAR_ITEM_SCHEMA,
            )),
            "orientation" => CapabilityValue::String("horizontal".to_string()),
            "icon_size" => CapabilityValue::Float(24.0),
            "movable" => CapabilityValue::Bool(true),
            "floatable" => CapabilityValue::Bool(true),
            "item_count" => CapabilityValue::UInt(0),
            // SP-022: `markdown_toolbar` shares this kind. Its defaults are the control's own
            // constructor defaults (the standard action set, icons on the left, labels hidden).
            #[cfg(feature = "markdown-editor")]
            "actions" => CapabilityValue::Tuple(
                crate::widget::special_widgets::markdown_editor::MARKDOWN_TOOLBAR_ACTIONS
                    .iter()
                    .map(|token| CapabilityValue::String((*token).to_string()))
                    .collect(),
            ),
            "icon_side" => CapabilityValue::String("left".to_string()),
            "show_labels" => CapabilityValue::Bool(false),
            // The macOS toolbar's own names: an action strip is not selectable and has no
            // selected slot until the host asks for one.
            "selectable" => CapabilityValue::Bool(false),
            "selected_index" => CapabilityValue::Null,
            "overflow_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::RibbonBar => match property_name {
            // A fresh ribbon has no tabs; the empty list is what a dropped binding resets to.
            "tabs" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "tab_count" => CapabilityValue::UInt(0),
            "current_tab" => CapabilityValue::UInt(0),
            "expanded" => CapabilityValue::Bool(true),
            "minimized" => CapabilityValue::Bool(false),
            "quick_access_items" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "quick_access_overflow_menu" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::ColorDialog => match property_name {
            "current_color" => CapabilityValue::String("#FFFFFFFF".to_string()),
            "modal" => CapabilityValue::Bool(true),
            "options_alpha" => CapabilityValue::Bool(false),
            // Mirrors `ColorDialog::new`: white is the second preset, and every picker section
            // starts hidden with an empty custom palette.
            "hex_rgba" => CapabilityValue::String("#FFFFFFFF".to_string()),
            "preset_index" => CapabilityValue::UInt(1),
            "show_hex_input" | "show_presets" | "show_hue_rail" => CapabilityValue::Bool(false),
            "custom_color_count" => CapabilityValue::UInt(0),
            "show_screen_picker" => CapabilityValue::Bool(false),
            _ => return None,
        },
        // `ColorPicker` declares its own kind since BLUE16 phase E-6. The defaults
        // match the dialog's picker because both describe the same picker geometry:
        // the difference between them is the host window, not the control.
        WidgetKind::ColorPicker => match property_name {
            "hex_rgba" => CapabilityValue::String("#FF0000FF".to_string()),
            "show_alpha" => CapabilityValue::Bool(true),
            "preset_count" => CapabilityValue::UInt(6),
            "presets" => CapabilityValue::Tuple(crate::compat::Vec::from([
                CapabilityValue::String("#F44336FF".to_string()),
                CapabilityValue::String("#2196F3FF".to_string()),
                CapabilityValue::String("#4CAF50FF".to_string()),
                CapabilityValue::String("#FFC107FF".to_string()),
                CapabilityValue::String("#9C27B0FF".to_string()),
                CapabilityValue::String("#607D8BFF".to_string()),
            ])),
            "hue_degrees" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::RichEdit => match property_name {
            // `rich_edit` and `code_editor` share this kind; a fresh editor has no diagnostic
            // markers, and the empty list of the declared schema is what a dropped binding resets
            // to. (A plain `RichEdit` has no `markers` property, so this answer is never reached
            // for it.)
            #[cfg(feature = "code-editor")]
            "markers" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::special_widgets::code_editor::DIAGNOSTIC_MARKER_SCHEMA,
            )),
            "text" => CapabilityValue::String(String::new()),
            "line_count" => CapabilityValue::UInt(0),
            "cursor_line" => CapabilityValue::UInt(0),
            "cursor_column" => CapabilityValue::UInt(0),
            "marker_count" => CapabilityValue::UInt(0),
            // `rich_edit` and `code_editor` share this kind; see the `ListView` note.
            "read_only" => CapabilityValue::Bool(false),
            "line_wrap" => CapabilityValue::Bool(false),
            "placeholder_text" => CapabilityValue::String(String::new()),
            // IN2-05: a fresh document holds its caret at the start and selects nothing. The
            // `Null` selection matches `LineEdit`'s "nothing is selected" answer.
            "cursor_position" => CapabilityValue::UInt(0),
            "selection" => CapabilityValue::Null,
            // `markdown_editor` shares this kind; see the `ListView` note above.
            "preview_mode" => CapabilityValue::Bool(false),
            "word_count" => CapabilityValue::UInt(0),
            "heading_count" => CapabilityValue::UInt(0),
            "undo_stack_limit" => CapabilityValue::UInt(100),
            "undo_depth" => CapabilityValue::UInt(0),
            "goto_bar_visible" => CapabilityValue::Bool(false),
            "breakpoint_gutter" => CapabilityValue::Bool(false),
            "show_scrollbar" => CapabilityValue::Bool(true),
            "gfm_extensions" => CapabilityValue::Bool(true),
            "code_highlight" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::Chart => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            // RW-67: `ChartWidget`'s primary series is empty on a fresh chart. The other Chart-kind
            // capabilities do not declare `data`, so this answer is never reached for them.
            "data" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "selected_marker_id" => CapabilityValue::Null,
            "viewport_start" => CapabilityValue::Int(0),
            "viewport_end" => CapabilityValue::Int(100),
            // `timeline_widget` shares this kind; its item list is records of the declared schema
            // and the empty list is what a dropped binding resets to. (No other Chart-kind
            // capability declares an `items` property, so this answer is never reached for them.)
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::special_widgets::timeline_widget::TIMELINE_ITEM_SCHEMA,
            )),
            // `timeline_widget` shares this kind; see the `ListView` note above.
            "item_count" => CapabilityValue::UInt(0),
            "selected_index" => CapabilityValue::Null,
            "row_height" => CapabilityValue::UInt(24),
            // `chart` shares this kind; see the `ListView` note above.
            "chart_type" => CapabilityValue::String("bar".to_string()),
            "point_count" => CapabilityValue::UInt(0),
            "label_count" => CapabilityValue::UInt(0),
            "series_count" => CapabilityValue::UInt(0),
            "show_time_labels" => CapabilityValue::Bool(false),
            "lane_mode" => CapabilityValue::String("row".to_string()),
            _ => return None,
        },
        WidgetKind::TextEdit => match property_name {
            "text" => CapabilityValue::String(String::new()),
            // SP-121: `chip_input` shares this kind. Its committed items are a chip record list,
            // and the four scalar settings are the control's documented defaults.
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::special_widgets::chip::CHIP_ITEM_SCHEMA,
            )),
            "item_count" => CapabilityValue::UInt(0),
            "separator" => CapabilityValue::String(",".to_string()),
            "max_count" => CapabilityValue::UInt(0),
            "allow_duplicates" => CapabilityValue::Bool(false),
            "placeholder" => CapabilityValue::String(String::new()),
            "placeholder_text" => CapabilityValue::String(String::new()),
            "max_length" => CapabilityValue::Null,
            "read_only" => CapabilityValue::Bool(false),
            "line_wrap" => CapabilityValue::Bool(true),
            // Nothing is selected in a fresh editor (API-03).
            "selection" => CapabilityValue::Null,
            "output_line_count" => CapabilityValue::UInt(0),
            "input_line" => CapabilityValue::String(String::new()),
            "alignment" => CapabilityValue::String("left".to_string()),
            "scrollback_lines" => CapabilityValue::UInt(5000),
            "wrap_output" => CapabilityValue::Bool(true),
            "show_scrollbar" => CapabilityValue::Bool(true),
            "caret_style" => CapabilityValue::String("line".to_string()),
            "caret_blink_enabled" => CapabilityValue::Bool(true),
            "prompt" => CapabilityValue::String("> ".to_string()),
            "selection_mode" => CapabilityValue::String("lines".to_string()),
            "ansi_palette" => CapabilityValue::Null,
            _ => return None,
        },

        // `Canvas` and `MapView` share `WidgetKind::Canvas`; defaults are keyed by
        // kind, so this arm answers for both controls.
        WidgetKind::Canvas => match property_name {
            "command_count" => CapabilityValue::UInt(0),
            "layer_count" => CapabilityValue::UInt(0),
            // Mirrors `Canvas::new`: anti-aliased, no grid, 20 px steps, 0.1..=16 zoom.
            "anti_alias" => CapabilityValue::Bool(true),
            "show_grid" => CapabilityValue::Bool(false),
            "grid_step" => CapabilityValue::UInt(20),
            "snap_to_grid" => CapabilityValue::Bool(false),
            "grid_space" => CapabilityValue::String("screen".to_string()),
            "rulers_visible" => CapabilityValue::Bool(false),
            "ruler_unit" => CapabilityValue::UInt(0),
            // The control stores these as `f32`, so the declared default is the same value
            // rounded through `f32`: a write of the default must read back byte-for-byte.
            "zoom_range" => CapabilityValue::Tuple(crate::compat::Vec::from([
                CapabilityValue::Float(0.1f32 as f64),
                CapabilityValue::Float(16.0),
            ])),
            "zoom_step" => CapabilityValue::Float(1.1f32 as f64),
            "cursor_icon" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::Carousel => match property_name {
            "current_index" => CapabilityValue::UInt(0),
            "item_count" => CapabilityValue::UInt(0),
            "current_page_title" => CapabilityValue::String(String::new()),
            // Mirrors `Carousel::new`: wrap and autoplay are off, the indicator is a
            // dot row at the bottom.
            "loop" => CapabilityValue::Bool(false),
            "autoplay_interval" => CapabilityValue::Null,
            "indicator_style" => CapabilityValue::String("dots".to_string()),
            "indicator_position" => CapabilityValue::String("bottom".to_string()),
            _ => return None,
        },
        WidgetKind::WebEngineView => match property_name {
            "url" => CapabilityValue::String("about:blank".to_string()),
            "loading" => CapabilityValue::Bool(false),
            "title" => CapabilityValue::String(String::new()),
            "can_go_back" => CapabilityValue::Bool(false),
            "can_go_forward" => CapabilityValue::Bool(false),
            "source" => CapabilityValue::Null,
            "playing" => CapabilityValue::Bool(false),
            "duration_ms" => CapabilityValue::UInt(0),
            "position_ms" => CapabilityValue::UInt(0),
            "volume" => CapabilityValue::UInt(80),
            "muted" => CapabilityValue::Bool(false),
            "fullscreen" => CapabilityValue::Bool(false),
            "playlist_index" => CapabilityValue::Null,
            "track_count" => CapabilityValue::UInt(0),
            "user_agent" => CapabilityValue::String(
                "Mozilla/5.0 (compatible; rust-widgets WebEngineView) AppleWebKit/605.1.15"
                    .to_string(),
            ),
            "background_transparent" => CapabilityValue::Bool(false),
            "cookie_persistence_enabled" => CapabilityValue::Bool(false),
            _ => return None,
        },

        // `Breadcrumb` previously reported `WidgetKind::Panel` (a shared kind), so
        // this arm served it. It now has its own `WidgetKind::Breadcrumb` kind, so
        // the `segment_count` / `selected_index` defaults are declared on the kind
        // that actually owns them.
        WidgetKind::Breadcrumb => match property_name {
            // A control starts with no path, so the default is an **empty list of the declared
            // schema** rather than `Null`: `view::apply::resolve_null_reset` substitutes this default
            // for a dropped binding, and `Null` would be a value the property's schema check refuses.
            "segments" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::special_widgets::breadcrumb::BREADCRUMB_SEGMENT_SCHEMA,
            )),
            "segment_count" => CapabilityValue::UInt(0),
            "selected_index" => CapabilityValue::Null,
            "collapsed_count" => CapabilityValue::UInt(0),
            "separator" => CapabilityValue::String("/".to_string()),
            _ => return None,
        },
        WidgetKind::SignaturePad => match property_name {
            "stroke_count" => CapabilityValue::UInt(0),
            "stroke_width" => CapabilityValue::UInt(2),
            "stroke_color" => CapabilityValue::Color(crate::core::Color::rgb(20, 20, 20)),
            "min_point_distance" => CapabilityValue::Float(1.5),
            "min_point_interval_ms" => CapabilityValue::UInt(10),
            // D09-POINTER-01: pressure-driven width is on by default, and the retained pen datum
            // starts neutral (full pressure, no tilt) until a pointer event reports otherwise.
            "pressure_affects_width" => CapabilityValue::Bool(true),
            "last_pressure" => CapabilityValue::Float(1.0),
            "last_tilt_x" | "last_tilt_y" => CapabilityValue::Float(0.0),
            _ => return None,
        },
        WidgetKind::DropZone => match property_name {
            "accepted_type" => CapabilityValue::String("text/plain".to_string()),
            "state" => CapabilityValue::String("idle".to_string()),
            "hovered" => CapabilityValue::Bool(false),
            "accepted_types" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "multi_file" => CapabilityValue::Bool(false),
            "hover_style" => CapabilityValue::String("highlight".to_string()),
            "show_count_badge" => CapabilityValue::Bool(false),
            "dropped_count" => CapabilityValue::UInt(0),
            _ => return None,
        },

        WidgetKind::ToggleButton => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "checked" => CapabilityValue::Bool(false),
            "state" => CapabilityValue::String("normal".to_string()),
            "auto_exclusive" => CapabilityValue::Bool(false),
            "auto_raise" => CapabilityValue::Bool(false),
            "group_id" => CapabilityValue::Null,
            "auto_repeat" => CapabilityValue::Bool(false),
            "auto_repeat_delay" => CapabilityValue::UInt(500),
            "auto_repeat_interval" => CapabilityValue::UInt(100),
            "icon_source" => CapabilityValue::Null,
            "arrow_type" => CapabilityValue::String("none".to_string()),
            "popup_mode" => CapabilityValue::String("instant".to_string()),
            "menu_open" => CapabilityValue::Bool(false),
            "menu_item_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        // `SegmentedControl` has its own kind and therefore its own arm. These two arms used to be
        // one, because the control reported `WidgetKind::ToggleButton`: a segmentation control
        // answering `selected_id` and a toggle answering `state` from the same match is how a kind
        // collision hides — neither control declares the other's properties, but the shared arm
        // made `capability_by_kind` unable to say which was which.
        WidgetKind::SegmentedControl => match property_name {
            // A fresh control has no segments, and the empty list of the declared schema is what a
            // dropped binding resets to (`Null` would be a value the property's schema refuses).
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::special_widgets::segmented_control::SEGMENT_ITEM_SCHEMA,
            )),
            "item_count" => CapabilityValue::UInt(0),
            "selected_index" => CapabilityValue::Null,
            "selected_id" => CapabilityValue::Null,
            // The macOS picker's own derived count (see `MAC_SEGMENTED_CONTROL_PROPERTIES`).
            "segment_count" => CapabilityValue::UInt(0),
            "size_to_fit" => CapabilityValue::Bool(false),
            "min_segment_width" => CapabilityValue::UInt(56),
            "multi_select" => CapabilityValue::Bool(false),
            _ => return None,
        },
        // A `Chip` declares these; `CheckListBox` is a *type alias for `ListBox`* and
        // is served by the `ListBox` arm below. The two were conflated before, which
        // left `WidgetKind::Chip` with no capability and made the list-box lookup
        // ambiguous.
        WidgetKind::Chip => match property_name {
            // A control starts with no chips, so the default is an **empty list of the declared
            // schema** rather than `Null`: `view::apply::resolve_null_reset` substitutes this default
            // for a dropped binding, and `Null` would be a value the property's schema check refuses
            // (B26.09).
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::special_widgets::chip::CHIP_ITEM_SCHEMA,
            )),
            "item_count" => CapabilityValue::UInt(0),
            "multi_select" => CapabilityValue::Bool(false),
            "focused_index" => CapabilityValue::Null,
            "selected_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::Grid => match property_name {
            "rows" => CapabilityValue::UInt(1),
            "columns" => CapabilityValue::UInt(1),
            "spacing" => CapabilityValue::UInt(0),
            "line_color" => CapabilityValue::String("#DCDCDCFF".to_string()),
            "cell_width" => CapabilityValue::UInt(0),
            "cell_height" => CapabilityValue::UInt(0),
            // `selected_count` and `page` follow the current selection/scroll position, so their
            // static default is the empty first page.
            "selected_count" => CapabilityValue::UInt(0),
            "page" => CapabilityValue::UInt(0),
            "selected_cell" => CapabilityValue::Null,
            "page_count" => CapabilityValue::UInt(1),
            "headers" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "row_headers" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "editable" => CapabilityValue::Bool(false),
            "cells" => CapabilityValue::Records(crate::widget::capability::RecordList::from_items(
                &crate::widget::special_widgets::grid::GRID_CELL_SCHEMA,
                crate::compat::Vec::from([crate::widget::capability::RecordValue::new()
                    .with("row", CapabilityValue::UInt(0))
                    .with("column", CapabilityValue::UInt(0))
                    .with("kind", CapabilityValue::String(crate::compat::String::from("text")))
                    .with("text", CapabilityValue::String(crate::compat::String::new()))]),
            )),
            _ => return None,
        },
        WidgetKind::FreeformShape => match property_name {
            "path_kind" => CapabilityValue::String("rounded_rect".to_string()),
            "fill_rgba" => CapabilityValue::String("#C8DCFFFF".to_string()),
            "stroke_rgba" => CapabilityValue::String("#5078C8FF".to_string()),
            "stroke_width" => CapabilityValue::UInt(2),
            "movable" => CapabilityValue::Bool(true),
            _ => return None,
        },
        // ── Always-available widget defaults (not mini-gated) ─────
        WidgetKind::Arc => match property_name {
            "value" => CapabilityValue::UInt(0),
            "minimum" => CapabilityValue::UInt(0),
            "maximum" => CapabilityValue::UInt(100),
            "thickness" => CapabilityValue::UInt(10),
            "sweep_angle" => CapabilityValue::UInt(360),
            // Mirrors `Arc::new`'s 12-o'clock origin.
            "start_angle" => CapabilityValue::Float(0.0),
            "indeterminate" => CapabilityValue::Bool(false),
            "rounded" => CapabilityValue::Bool(false),
            "show_value" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::Spinner => match property_name {
            "active" => CapabilityValue::Bool(true),
            "thickness" => CapabilityValue::UInt(4),
            "speed" => CapabilityValue::Float(1.0),
            "size_ratio" => CapabilityValue::Float(0.8),
            // Mirrors `SpinnerStyle::default()`.
            "style" => CapabilityValue::String("arc".to_string()),
            _ => return None,
        },
        WidgetKind::Roller => match property_name {
            "selected_index" => CapabilityValue::UInt(0),
            "visible_count" => CapabilityValue::UInt(5),
            "item_count" => CapabilityValue::UInt(0),
            "options" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "wrap" => CapabilityValue::Bool(false),
            "inertia" => CapabilityValue::Bool(false),
            "font_size" => CapabilityValue::Float(16.0),
            _ => return None,
        },
        WidgetKind::Dropdown => match property_name {
            // A fresh dropdown has no rows; the empty list is what a dropped binding resets to.
            "items" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "text" => CapabilityValue::String(String::new()),
            "selected_index" => CapabilityValue::UInt(0),
            "item_count" => CapabilityValue::UInt(0),
            "expanded" => CapabilityValue::Bool(false),
            "max_visible" => CapabilityValue::Null,
            "scroll_offset" => CapabilityValue::UInt(0),
            "alignment" => CapabilityValue::String("left".to_string()),
            _ => return None,
        },
        WidgetKind::TextArea => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "placeholder" => CapabilityValue::String(String::new()),
            "read_only" => CapabilityValue::Bool(false),
            // `0` is unlimited, matching `TextArea::new`.
            "max_length" => CapabilityValue::UInt(0),
            // Nothing is selected in a fresh area (API-03).
            "selection" => CapabilityValue::Null,
            // A fresh area starts unwrapped, flush with its inset, with no block budget and
            // no horizontal scroll.
            "soft_wrap" => CapabilityValue::Bool(false),
            "content_margin" => CapabilityValue::UInt(0),
            "max_block_count" => CapabilityValue::Null,
            "scroll_x" => CapabilityValue::Int(0),
            _ => return None,
        },
        WidgetKind::Keyboard => match property_name {
            "layout" => CapabilityValue::String("qwerty".to_string()),
            "lowercase" => CapabilityValue::Bool(true),
            "press_animation" => CapabilityValue::Bool(false),
            _ => return None,
        },
        // `CupertinoSwitch` publishes the same schema as `Switch` (it is the
        // iOS-styled sibling of the same control), so it shares this arm rather
        // than repeating the defaults. Registering the kind without adding it
        // here left `default_property_value("cupertino_switch", "checked")`
        // answering `None` while the schema declared the property readable,
        // which `schema_defaults_are_readable_and_writable_when_declared`
        // rejects.
        WidgetKind::Switch | WidgetKind::CupertinoSwitch => match property_name {
            "checked" => CapabilityValue::Bool(false),
            // The ON track takes the theme's accent unless the caller names a colour, so "not
            // set" is `Null` — the same optional-colour default the other override properties
            // use.
            "on_track_color" => CapabilityValue::Null,
            // Mirrors `SwitchGeometry::default()` (`Material`).
            "switch_geometry" => CapabilityValue::String("material".to_string()),
            _ => return None,
        },
        WidgetKind::Line => match property_name {
            "orientation" => CapabilityValue::String("horizontal".to_string()),
            // Mirrors `Line::new`'s default thickness and its literal fallback colour.
            "thickness" => CapabilityValue::UInt(2),
            "color" => CapabilityValue::Color(crate::core::Color::rgb(180, 180, 180)),
            _ => return None,
        },
        WidgetKind::Meter => match property_name {
            "value" => CapabilityValue::UInt(0),
            "minimum" => CapabilityValue::UInt(0),
            "maximum" => CapabilityValue::UInt(100),
            // Mirrors `Meter::new`.
            "tick_count" => CapabilityValue::UInt(5),
            "show_tick_labels" => CapabilityValue::Bool(false),
            "unit" => CapabilityValue::String(String::new()),
            "value_text" => CapabilityValue::String("0".to_string()),
            "threshold_count" => CapabilityValue::UInt(0),
            "interactive" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::Cascader => match property_name {
            // Nothing is selected on a fresh control; the empty index sequence is what a dropped
            // binding resets to.
            "selected_path" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "value" => CapabilityValue::String(String::new()),
            "depth" => CapabilityValue::UInt(0),
            // Mirrors `Cascader::new`.
            "expanded" => CapabilityValue::Bool(false),
            "separator" => CapabilityValue::String("/".to_string()),
            "filterable" => CapabilityValue::Bool(false),
            "filter" => CapabilityValue::String(String::new()),
            "max_visible" => CapabilityValue::Null,
            // IN2-06: single-select by default, and an empty selected set — the same empty
            // `NumberList` spelling `selected_path` uses.
            "multi_select" => CapabilityValue::Bool(false),
            "selected_paths" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            _ => return None,
        },
        WidgetKind::QueryBuilder => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            // A fresh builder has neither fields nor rows; the empty lists of the declared schemas
            // are what a dropped binding resets to.
            "fields" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::view_widgets::query_builder::FILTER_FIELD_SCHEMA,
            )),
            "rows" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::view_widgets::query_builder::QUERY_ROW_SCHEMA,
            )),
            "live_update" => CapabilityValue::Bool(true),
            "commit_delay_ms" => CapabilityValue::UInt(300),
            "has_pending_commit" => CapabilityValue::Bool(false),
            "row_count" => CapabilityValue::UInt(0),
            "incomplete_row_count" => CapabilityValue::UInt(0),
            "field_count" => CapabilityValue::UInt(0),
            // Mirrors `QueryBuilder::new`.
            "conjunction" => CapabilityValue::String("and".to_string()),
            "active_row" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::EmojiPicker => match property_name {
            // A fresh picker has no glyphs and no tabs; the empty values are what a dropped
            // binding resets to.
            "glyphs" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::display_widgets::emoji_picker::EMOJI_GLYPH_SCHEMA,
            )),
            "categories" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "glyph_count" => CapabilityValue::UInt(0),
            "visible_glyph_count" => CapabilityValue::UInt(0),
            "tab_count" => CapabilityValue::UInt(0),
            // Mirrors `EmojiPicker::new`.
            "active_tab" => CapabilityValue::UInt(0),
            "search" => CapabilityValue::String(String::new()),
            "recent_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::Mention => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            // A fresh control has no candidates; the empty list of the declared schema is what a
            // dropped binding resets to.
            "candidates" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::input_widgets::mention::MENTION_CANDIDATE_SCHEMA,
            )),
            "text" => CapabilityValue::String(String::new()),
            // Mirrors `Mention::new`.
            "trigger" => CapabilityValue::String("@".to_string()),
            "candidate_count" => CapabilityValue::UInt(0),
            "visible_candidate_count" => CapabilityValue::UInt(0),
            "mention_count" => CapabilityValue::UInt(0),
            "popup_open" => CapabilityValue::Bool(false),
            "caret" => CapabilityValue::UInt(0),
            // Mirrors `Mention::new` (`MAX_VISIBLE` = 6 rows of `ROW_HEIGHT` = 24).
            "max_visible" => CapabilityValue::UInt(6),
            "row_height" => CapabilityValue::UInt(24),
            _ => return None,
        },
        WidgetKind::ImageView => match property_name {
            "scaled" => CapabilityValue::Bool(false),
            "aspect" => CapabilityValue::String("stretch".to_string()),
            "image_alignment" => CapabilityValue::String("center".to_string()),
            "margin" => CapabilityValue::UInt(0),
            _ => return None,
        },
        // ── Dialog widgets ──────────────────────────────────
        WidgetKind::Dialog => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "modal" => CapabilityValue::Bool(true),
            "has_content" => CapabilityValue::Bool(false),
            // `Dialog::new` starts with no outcome recorded and no close affordance.
            "result" => CapabilityValue::Null,
            "accepted" => CapabilityValue::Bool(false),
            "rejected" => CapabilityValue::Bool(false),
            "closable" => CapabilityValue::Bool(false),
            "default_button" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::MessageBox => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "text" => CapabilityValue::String(String::new()),
            // Mirrors `MessageBox::new`, which starts at `MessageBoxIcon::NoIcon`.
            "icon" => CapabilityValue::String("none".to_string()),
            "modal" => CapabilityValue::Bool(true),
            // The supplementary text and the checkbox label start empty, the checkbox is
            // unchecked, Enter answers the OK button and Escape answers no button.
            "informative_text" | "detailed_text" | "check_box" => {
                CapabilityValue::String(String::new())
            }
            "detailed_text_expanded" => CapabilityValue::Bool(false),
            "check_box_checked" => CapabilityValue::Bool(false),
            "default_button" => CapabilityValue::String("ok".to_string()),
            "escape_button" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::FileDialog => match property_name {
            "title" => CapabilityValue::String("Open File".to_string()),
            "modal" => CapabilityValue::Bool(true),
            "directory" => CapabilityValue::String(String::new()),
            "selected_file" => CapabilityValue::Null,
            "mode" => CapabilityValue::String("open_file".to_string()),
            // No prompt or suffix is preset, the host has supplied no rows yet, and a fresh
            // dialog sits at the start of its history.
            "label_text" | "default_suffix" => CapabilityValue::String(String::new()),
            "file_count" => CapabilityValue::UInt(0),
            "can_go_back" | "can_go_forward" => CapabilityValue::Bool(false),
            "view_mode" => CapabilityValue::String("list".to_string()),
            "sidebar_urls" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            _ => return None,
        },
        WidgetKind::FontDialog => match property_name {
            "modal" => CapabilityValue::Bool(true),
            // Mirrors `FontDialog::new`: no face option is set and the preview is on.
            "underline" | "strikethrough" | "no_buttons" => CapabilityValue::Bool(false),
            "show_preview" => CapabilityValue::Bool(true),
            // The fresh dialog's selected font is the platform default; the family list is the
            // host's catalogue, of which the selected family is the one guaranteed member
            // (`sync_indices` keeps it offered). The schema default names exactly that member so a
            // write of the default reads back unchanged.
            "current_font" => {
                let font = crate::core::Font::default();
                CapabilityValue::String(format!("{} {}", font.family(), font.size()))
            }
            "font_families" => {
                let font = crate::core::Font::default();
                CapabilityValue::Tuple(crate::compat::vec![CapabilityValue::String(
                    font.family().to_string()
                )])
            }
            "font_sizes" => CapabilityValue::Tuple(
                crate::widget::dialog::font_dialog::SIZES
                    .iter()
                    .map(|size| CapabilityValue::UInt(u64::from(*size)))
                    .collect(),
            ),
            _ => return None,
        },
        WidgetKind::InputDialog => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "label_text" => CapabilityValue::String(String::new()),
            "mode" => CapabilityValue::String("text".to_string()),
            "text_value" => CapabilityValue::String(String::new()),
            "int_value" => CapabilityValue::Int(0),
            "double_value" => CapabilityValue::Float(0.0),
            "int_step" => CapabilityValue::Int(1),
            "current_item" => CapabilityValue::UInt(0),
            "dropdown_open" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::ProgressDialog => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "label_text" => CapabilityValue::String(String::new()),
            "value" => CapabilityValue::Int(0),
            "minimum" => CapabilityValue::Int(0),
            "maximum" => CapabilityValue::Int(100),
            // `cancel()` returns the value to the minimum, the button and the bar are
            // painted, and the bar neither eases nor takes the accent colour until asked.
            "auto_reset" | "show_cancel_button" | "show_bar" => CapabilityValue::Bool(true),
            "minimum_duration" => CapabilityValue::UInt(0),
            "animated" | "accent_fill" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::PopupWindow => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            "title" => CapabilityValue::String(String::new()),
            "has_content" => CapabilityValue::Bool(false),
            // A fresh popup is transient (`modal == false`), has no owner, and paints the
            // square frame; `0` in `transient_parent` means "no parent".
            "modal" | "floating_chrome" => CapabilityValue::Bool(false),
            "transient_parent" => CapabilityValue::UInt(0),
            // `toast_stack` shares this kind; see the `ListView` note above.
            "toast_count" => CapabilityValue::UInt(0),
            "selected_id" => CapabilityValue::Null,
            "row_height" => CapabilityValue::UInt(30),
            "resizable" => CapabilityValue::Bool(false),
            "max_visible" => CapabilityValue::UInt(5),
            "anchor" => CapabilityValue::String("bottom_left".to_string()),
            "stacking_direction" => CapabilityValue::String("newest_at_bottom".to_string()),
            _ => return None,
        },
        // ── Container widgets ───────────────────────────────
        WidgetKind::ScrollArea => match property_name {
            "widget_resizable" => CapabilityValue::Bool(true),
            "horizontal_scroll_bar_policy" => CapabilityValue::String("as_needed".to_string()),
            "vertical_scroll_bar_policy" => CapabilityValue::String("as_needed".to_string()),
            "scroll_position_x" => CapabilityValue::Int(0),
            "scroll_position_y" => CapabilityValue::Int(0),
            // The content extent is unknown until a caller states it; `ScrollArea::new`
            // starts at zero, so the schema's default is the control's own answer.
            "content_width" | "content_height" => CapabilityValue::UInt(0),
            "sticky_region_count" => CapabilityValue::UInt(0),
            // Mirrors `ScrollArea::new`: no fling momentum, centred placement and a full-bleed
            // content box.
            "inertia" => CapabilityValue::Bool(false),
            "alignment" => CapabilityValue::String("centre".to_string()),
            "content_margins" => CapabilityValue::String("0,0,0,0".to_string()),
            _ => return None,
        },
        WidgetKind::TabWidget => match property_name {
            "document_mode" => CapabilityValue::Bool(false),
            "tab_count" => CapabilityValue::UInt(0),
            "current_index" => CapabilityValue::UInt(0),
            // The first tab's title. A freshly constructed `TabWidget` has no tabs, so the
            // default is the empty string — the same answer `TabWidget::get` gives for that
            // state, which is what keeps the schema and the control in agreement.
            "text" | "title" => CapabilityValue::String(String::new()),
            "closable" => CapabilityValue::Bool(false),
            "movable" => CapabilityValue::Bool(false),
            "tab_position" => CapabilityValue::String("north".to_string()),
            // `TabShape::default()` is `Rounded`.
            "tab_shape" => CapabilityValue::String("rounded".to_string()),
            // `TabElideMode::default()` is `None`.
            "elide" => CapabilityValue::String("none".to_string()),
            // `show_overflow_buttons` starts off, so the historical proportional shrink is the
            // default picture.
            "show_overflow_buttons" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::StackedWidget => match property_name {
            "widget_count" => CapabilityValue::UInt(0),
            "current_index" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::CollapsiblePane => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "collapsed" => CapabilityValue::Bool(false),
            // `dimensions::COLLAPSIBLE_HEADER_HEIGHT` in `collapsible_pane.rs`.
            "header_height" => CapabilityValue::UInt(
                crate::widget::metrics::dimensions::COLLAPSIBLE_HEADER_HEIGHT as u64,
            ),
            _ => return None,
        },
        WidgetKind::DockWidget => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "floating" => CapabilityValue::Bool(false),
            "docked" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::MdiArea => match property_name {
            "subwindow_count" => CapabilityValue::UInt(0),
            "active_subwindow" => CapabilityValue::Null,
            "view_mode" => CapabilityValue::String("sub_window_view".to_string()),
            // `TabStripPosition::default()` and `ActivationOrder::default()`; no pan yet.
            "tab_strip_position" => CapabilityValue::String("north".to_string()),
            "activation_order" => CapabilityValue::String("stacking_order".to_string()),
            "scroll_offset" => CapabilityValue::String("0,0".to_string()),
            _ => return None,
        },

        // ── Advanced widgets ────────────────────────────────
        WidgetKind::PieMenu => match property_name {
            // An empty list of the declared schema, not `Null`: a dropped binding resets through the
            // default, and `Null` is a value the property's own schema check refuses (B26.09).
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::advanced_widgets::pie_menu::PIE_MENU_ITEM_SCHEMA,
            )),
            "item_count" => CapabilityValue::UInt(0),
            "radius" => CapabilityValue::Float(100.0),
            "inner_radius" => CapabilityValue::Float(35.0),
            "current_index" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::DateTimePicker => match property_name {
            "datetime" => CapabilityValue::Null,
            "display_format" => CapabilityValue::String("yyyy-MM-dd HH:mm:ss".to_string()),
            "calendar_popup" => CapabilityValue::Bool(false),
            "minimum" => CapabilityValue::Null,
            "maximum" => CapabilityValue::Null,
            "alignment" => CapabilityValue::String("left".to_string()),
            "calendar_first_day" => CapabilityValue::String("sun".to_string()),
            _ => return None,
        },
        // ── Group A widgets (non-mini) ─────────────────────
        WidgetKind::SearchBox => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "placeholder" => CapabilityValue::String("Search...".to_string()),
            "alignment" => CapabilityValue::String("left".to_string()),
            _ => return None,
        },
        WidgetKind::Badge => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "count" => CapabilityValue::Int(0),
            "dot_mode" => CapabilityValue::Bool(false),
            // Mirrors `BadgeLevel::default()`, which is `Info`.
            "level" => CapabilityValue::String("info".to_string()),
            _ => return None,
        },
        WidgetKind::SkeletonLoader => match property_name {
            "active" => CapabilityValue::Bool(true),
            "shape" => CapabilityValue::String("rect".to_string()),
            _ => return None,
        },
        WidgetKind::FAB => match property_name {
            "icon" => CapabilityValue::String("+".to_string()),
            "icon_source" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::BottomSheet => match property_name {
            "expanded" => CapabilityValue::Bool(false),
            "peek_height" => CapabilityValue::Float(100.0),
            "attachment" => CapabilityValue::String("overlay".to_string()),
            "content_height" => CapabilityValue::UInt(100),
            _ => return None,
        },
        WidgetKind::BottomNavigationBar => match property_name {
            "item_count" => CapabilityValue::UInt(0),
            "selected_index" => CapabilityValue::UInt(0),
            // The bar is pinned by default and names every destination (`NavLabelBehavior::Always`).
            "hide_on_scroll" => CapabilityValue::Bool(false),
            "show_unselected_labels" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::NavigationDrawer => match property_name {
            "section_separator_visible" => CapabilityValue::Bool(true),
            "open" => CapabilityValue::Bool(false),
            "selected_index" => CapabilityValue::Null,
            "width" => CapabilityValue::Float(250.0),
            // `NavigationDrawer::new` names the drawer "Navigation".
            "title" => CapabilityValue::String("Navigation".to_string()),
            _ => return None,
        },
        WidgetKind::AppBar => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "direction" => CapabilityValue::String("ltr".to_string()),
            // No second line, no back arrow and no action until a host sets one.
            "subtitle" => CapabilityValue::Null,
            "show_back" => CapabilityValue::Bool(false),
            "action_text" => CapabilityValue::String(String::new()),
            _ => return None,
        },
        WidgetKind::MobileDatePicker => match property_name {
            // Matches `MobileDatePicker::new`, which starts at 2025-01-01. The table used
            // to claim the empty string, which the property route cannot write back
            // (`parse_iso_date("")` is malformed) — a default no instance can hold.
            "selected_date" => CapabilityValue::String("2025-01-01".to_string()),
            "year_span" => CapabilityValue::UInt(50),
            _ => return None,
        },
        WidgetKind::Divider => match property_name {
            "orientation" => CapabilityValue::String("horizontal".to_string()),
            "thickness" => CapabilityValue::Float(1.0),
            // The constructor's neutral grey, which is also the fallback the line uses when no
            // theme is installed.
            "color" => CapabilityValue::Color(crate::core::Color::rgba(180, 180, 180, 200)),
            _ => return None,
        },
        WidgetKind::Stepper => match property_name {
            "value" => CapabilityValue::Int(0),
            "minimum" => CapabilityValue::Int(0),
            "maximum" => CapabilityValue::Int(100),
            "step" => CapabilityValue::Int(1),
            // The macOS stepper's own flag (see `MAC_STEPPER_PROPERTIES`).
            "wraps" => CapabilityValue::Bool(false),
            "repeat_delay_ms" => CapabilityValue::UInt(400),
            "repeat_interval_ms" => CapabilityValue::UInt(80),
            // `step_strip` borrows this kind (W7-06). A fresh strip has no steps, so the active
            // index and the derived count are both 0 and the model is the empty list — the same
            // shape `layer_panel` answers for a fresh panel.
            "steps" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::companions::STEP_ENTRY_SCHEMA,
            )),
            "current" => CapabilityValue::UInt(0),
            "step_count" => CapabilityValue::UInt(0),
            "style" => CapabilityValue::String("top_strip".to_string()),
            "clickable" => CapabilityValue::Bool(false),
            // No explicit band tint, so the fill follows the theme surface.
            "band_color" => CapabilityValue::Null,
            "inset" => CapabilityValue::UInt(12),
            _ => return None,
        },
        WidgetKind::Rating => match property_name {
            "value" => CapabilityValue::Float(0.0),
            "max" => CapabilityValue::UInt(5),
            "star_size" => {
                CapabilityValue::UInt(crate::widget::metrics::dimensions::RATING_STAR_SIZE as u64)
            }
            // Unrated, so nothing is filled — and the text says so rather than claiming "0 of 5".
            "fill" => CapabilityValue::Float(0.0),
            "display_text" => CapabilityValue::String("no rating".to_string()),
            "read_only" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::Avatar => match property_name {
            "initials" => CapabilityValue::String(String::new()),
            "image_source" => CapabilityValue::String(String::new()),
            "badge" => CapabilityValue::Null,
            "ring_color" => CapabilityValue::Null,
            "ring_width" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::EmptyState => match property_name {
            "message" => CapabilityValue::String("No data".to_string()),
            "description" => CapabilityValue::String(String::new()),
            "icon" => CapabilityValue::String(String::new()),
            "action_text" => CapabilityValue::String(String::new()),
            // COMP-23: `list_state_host` shares this kind. A fresh host is idle, has no empty or
            // error content and no pull gesture in progress.
            "state" => CapabilityValue::String("idle".to_string()),
            "empty_icon" => CapabilityValue::Null,
            "empty_title" | "empty_hint" | "error_text" => CapabilityValue::String(String::new()),
            "loading_rows" => CapabilityValue::UInt(0),
            "pull_progress" => CapabilityValue::Float(0.0),
            _ => return None,
        },
        WidgetKind::ColorHistory => match property_name {
            "color_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::ColorWell => match property_name {
            // A fresh well starts on red, and the declared kind is `Color` — so the default is
            // carried as one rather than as a hex string the schema never promised.
            "color" => CapabilityValue::Color(crate::core::Color::rgb(255, 0, 0)),
            "show_border" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::TagInput => match property_name {
            "tags" => CapabilityValue::String(String::new()),
            "placeholder" => CapabilityValue::String("Add tag...".to_string()),
            "alignment" => CapabilityValue::String("left".to_string()),
            _ => return None,
        },
        WidgetKind::ImePreedit => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "cursor_position" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::InplaceEditor => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "editing" => CapabilityValue::Bool(false),
            // Mirrors `EditTriggers::default()` (`DOUBLE_CLICK`).
            "edit_triggers" => CapabilityValue::String("double_click".to_string()),
            _ => return None,
        },
        WidgetKind::QRCode => match property_name {
            "data" => CapabilityValue::String(String::new()),
            // The constructor's own size: `(MATRIX_SIZE + 2 * quiet_zone) * module_size`
            // = `(21 + 4) * 4` = 100. The table used to claim 256, which is not
            // representable at all (the control quantises size to whole modules of the
            // 25-module symbol) — a write of 256 therefore read back 250.
            "size" => CapabilityValue::UInt(100),
            // The constructor's own default.
            "quiet_zone" => CapabilityValue::UInt(2),
            "ec_level" => CapabilityValue::String("L".to_string()),
            "min_version" => CapabilityValue::UInt(1),
            "max_version" => CapabilityValue::UInt(40),
            "foreground_color" => CapabilityValue::Null,
            "background_color" => CapabilityValue::Null,
            "logo" => CapabilityValue::Null,
            "logo_size_modules" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::MasonryLayout => match property_name {
            "item_spacing" => CapabilityValue::UInt(4),
            "column_count" => CapabilityValue::UInt(2),
            "item_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::MaterialSnackbar => match property_name {
            "message" => CapabilityValue::String(String::new()),
            "action_text" => CapabilityValue::String(String::new()),
            "duration_ms" => CapabilityValue::UInt(4000),
            "slide_progress" => CapabilityValue::Float(0.0),
            _ => return None,
        },
        WidgetKind::AdaptiveScaffold => match property_name {
            "badge_style" => CapabilityValue::String("text".to_string()),
            "drawer_animated" => CapabilityValue::Bool(true),
            "scrim_opacity" => CapabilityValue::Float(0.32),
            "page_transition" => CapabilityValue::Bool(true),
            "title" => CapabilityValue::String(String::new()),
            // The band is opt-in and starts as the scaffold's own classic strip.
            "show_bottom_nav" => CapabilityValue::Bool(false),
            "bottom_nav_style" => CapabilityValue::String("classic".to_string()),
            _ => return None,
        },
        WidgetKind::WizardDialog => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "subtitle" => CapabilityValue::String(String::new()),
            "current_step" => CapabilityValue::UInt(0),
            "step_count" => CapabilityValue::UInt(0),
            "can_go_back" => CapabilityValue::Bool(false),
            "can_go_forward" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::SafeArea => match property_name {
            "top_inset" => CapabilityValue::Float(0.0),
            "bottom_inset" => CapabilityValue::Float(0.0),
            "left_inset" => CapabilityValue::Float(0.0),
            "right_inset" => CapabilityValue::Float(0.0),
            _ => return None,
        },
        WidgetKind::CupertinoAlertDialog => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "message" => CapabilityValue::String(String::new()),
            _ => return None,
        },
        WidgetKind::CupertinoSlider => match property_name {
            "value" => CapabilityValue::Float(0.0),
            "min" => CapabilityValue::Float(0.0),
            "max" => CapabilityValue::Float(1.0),
            _ => return None,
        },
        WidgetKind::Tooltip => match property_name {
            "text" => CapabilityValue::String(String::new()),
            // The popup state, published under its own name so bare `visible` can keep
            // meaning the base widget's visibility (served by the shared entry above).
            "shown" => CapabilityValue::Bool(false),
            // A fresh tooltip is one eliding line; wrapping is the caller's opt-in.
            "wrap" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::SegmentedButton => match property_name {
            // A fresh button has no segments and no selection, so `Null` is the only
            // default it can report — `0` would name a segment that does not exist and
            // that the setter rejects on an empty control.
            "selected_index" => CapabilityValue::Null,
            "selected_indices" => CapabilityValue::String(String::new()),
            "allows_multiple" => CapabilityValue::Bool(false),
            "segment_count" => CapabilityValue::UInt(0),
            "group_id" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::NavigationStack => match property_name {
            "back_visible" => CapabilityValue::Bool(true),
            "page_count" => CapabilityValue::UInt(0),
            // A fresh stack is empty, so it has no current page (and page 0 is not
            // reachable until something is pushed).
            "current_page" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::ProgressCircle => match property_name {
            "value" => CapabilityValue::Float(0.0),
            "thickness" => CapabilityValue::Float(4.0),
            // The constructor derives `diameter` from the initial bounds, so a fresh control's
            // answer depends on its geometry; this is the declared default diameter the size hint
            // uses, which is the value a document can rely on when it does not set one.
            "diameter" => CapabilityValue::UInt(u64::from(
                crate::widget::metrics::dimensions::PROGRESS_CIRCLE_DEFAULT_DIAMETER,
            )),
            "progress_color" => CapabilityValue::Color(
                crate::style::resolved_theme_style_shared("progress_bar")
                    .and_then(|resolved| resolved.background_color)
                    .unwrap_or(crate::core::Color::PRIMARY),
            ),
            "indeterminate" => CapabilityValue::Bool(false),
            // The centre reading is opt-in, and its template is the documented default.
            "show_center_text" => CapabilityValue::Bool(false),
            "center_text_format" => CapabilityValue::String("{percent}%".to_string()),
            _ => return None,
        },
        WidgetKind::Icon => match property_name {
            "icon_name" => CapabilityValue::String(String::new()),
            // A control starts with no typed source, so the default is `Null` — the same "no icon
            // set" answer the other `icon_source` owners publish.
            "icon_source" => CapabilityValue::Null,
            "size" => CapabilityValue::Float(24.0),
            // An icon with no explicit colour follows the theme, so the schema
            // default is `Null` rather than a colour literal: "unset" is the honest
            // default, `Icon::color` resolves what will be drawn, and a `Null` write
            // clears the explicit colour again. (The empty string this used to
            // declare was neither readable back nor writable: `Color::parse_hex("")`
            // is a type mismatch.)
            "color" => CapabilityValue::Null,
            "icon_rotation" => CapabilityValue::Float(0.0),
            "icon_flip" => CapabilityValue::String("none".to_string()),
            _ => return None,
        },
        WidgetKind::DropdownMenu => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            // An empty list of the declared schema, not `Null`: a dropped binding resets through the
            // default, and `Null` is a value the property's own schema check refuses (B26.09).
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::menu_toolbar::dropdown_menu::DROPDOWN_ITEM_SCHEMA,
            )),
            "item_count" => CapabilityValue::UInt(0),
            // A fresh menu has no items, so there is no item 0 to select; `Null` is the
            // state the control actually starts in (and the setter's clear value).
            "selected_index" => CapabilityValue::Null,
            "max_visible_rows" => CapabilityValue::Null,
            "expanded" => CapabilityValue::Bool(false),
            "alignment" => CapabilityValue::String("left".to_string()),
            _ => return None,
        },
        WidgetKind::MaskedEdit => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "mask" => CapabilityValue::String(String::new()),
            "alignment" => CapabilityValue::String("left".to_string()),
            // WC6-06: a fresh field is editable and its caret sits at display position 0.
            "read_only" => CapabilityValue::Bool(false),
            "cursor_position" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::MenuButton => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            "text" => CapabilityValue::String("Menu".to_string()),
            "icon" => CapabilityValue::Null,
            "icon_source" => CapabilityValue::Null,
            // An empty list of the declared schema, not `Null`: a dropped binding resets through the
            // default, and `Null` is a value the property's schema check refuses (B26.09).
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::menu_toolbar::menu_button::MENU_BUTTON_ITEM_SCHEMA,
            )),
            "item_count" => CapabilityValue::UInt(0),
            "expanded" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::Popover => match property_name {
            "shown" => CapabilityValue::Bool(false),
            "text" => CapabilityValue::String(String::new()),
            // A fresh popover is transient, auto-places its arrow, uses the built-in
            // placeholder and paints an opaque card.
            "behavior" => CapabilityValue::String("transient".to_string()),
            "arrow_direction" => CapabilityValue::String("auto".to_string()),
            "placeholder_text" => CapabilityValue::String(String::new()),
            "translucent" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::AutoCompleteEdit => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "suggestion_count" => CapabilityValue::UInt(0),
            // `Null` is the default for "nothing highlighted", matching what `get` publishes.
            "selected_index" => CapabilityValue::Null,
            "selected_suggestion" => CapabilityValue::Null,
            "dropdown_visible" => CapabilityValue::Bool(false),
            // `AutoCompleteEdit::new` seeds `max_visible` with 5, so that is the default a fresh
            // control reports and therefore the one the schema must publish.
            "max_visible" => CapabilityValue::UInt(5),
            "can_undo" => CapabilityValue::Bool(false),
            "can_redo" => CapabilityValue::Bool(false),
            "match_mode" => CapabilityValue::String("contains".to_string()),
            "case_sensitive" => CapabilityValue::Bool(false),
            "inline_completion" => CapabilityValue::Bool(false),
            "close_policy" => CapabilityValue::String("always".to_string()),
            "completion_prefix" => CapabilityValue::String(String::new()),
            "alignment" => CapabilityValue::String("left".to_string()),
            _ => return None,
        },
        WidgetKind::MultiSelectComboBox => match property_name {
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::input_widgets::multi_select_combo_box::MULTI_SELECT_ITEM_SCHEMA,
            )),
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            "selected_count" => CapabilityValue::UInt(0),
            "expanded" => CapabilityValue::Bool(false),
            "alignment" => CapabilityValue::String("left".to_string()),
            _ => return None,
        },
        WidgetKind::RangeSlider => match property_name {
            "min_value" => CapabilityValue::Float(0.0),
            "max_value" => CapabilityValue::Float(100.0),
            "lower" => CapabilityValue::Float(25.0),
            "upper" => CapabilityValue::Float(75.0),
            // The control's own default is `Horizontal`; publishing the matching token is what lets
            // the schema-driven property API round-trip it.
            "orientation" => CapabilityValue::String("horizontal".to_string()),
            "direction" => CapabilityValue::String("ltr".to_string()),
            _ => return None,
        },
        WidgetKind::FloatingLabel => match property_name {
            "text" => CapabilityValue::String(String::new()),
            // The caption the control floats. Its default is empty, the same as `text`:
            // a field with no caption has no label, and inventing one would put words the
            // caller never wrote into their UI.
            "label" => CapabilityValue::String(String::new()),
            "placeholder" => CapabilityValue::String(String::new()),
            "focused" => CapabilityValue::Bool(false),
            // Material's own default behaviour, and the one the `Default` impl picks.
            "floating_label_behavior" => CapabilityValue::String("auto".to_string()),
            _ => return None,
        },
        WidgetKind::FontPreview => match property_name {
            "font_family" => CapabilityValue::String("Arial".to_string()),
            "font_size" => CapabilityValue::Float(16.0),
            "preview_text" => CapabilityValue::String("The quick brown fox...".to_string()),
            "bold" => CapabilityValue::Bool(false),
            "italic" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::CupertinoNavigationBar => match property_name {
            "title" => CapabilityValue::String(String::new()),
            "large_title" => CapabilityValue::Bool(true),
            "prompt" => CapabilityValue::String("".to_string()),
            "collapse_offset" => CapabilityValue::Float(0.0),
            _ => return None,
        },
        WidgetKind::CupertinoSegmentedControl => match property_name {
            "selected_index" => CapabilityValue::UInt(0),
            "segment_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::RefreshControl => match property_name {
            "refreshing" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::ModalBottomSheet => match property_name {
            "visible" => CapabilityValue::Bool(false),
            // `0` is the documented "derive the height from the control" value, so it is
            // the round-trippable default; the accessor reports the effective height.
            "sheet_height" => CapabilityValue::UInt(0),
            "animated" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::FindReplaceDialog => match property_name {
            "find_text" => CapabilityValue::String(String::new()),
            "replace_text" => CapabilityValue::String(String::new()),
            "match_case" => CapabilityValue::Bool(false),
            "whole_word" => CapabilityValue::Bool(false),
            "use_regex" => CapabilityValue::Bool(false),
            "highlight_all" => CapabilityValue::Bool(false),
            "wrap_around" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::PropertiesPanel => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            "description_mode" => CapabilityValue::String("tooltip".to_string()),
            "edit_trigger" => CapabilityValue::String("single_click".to_string()),
            "property_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::CupertinoDatePicker => match property_name {
            "selected_date" => CapabilityValue::String("2025-01-01".to_string()),
            "mode" => CapabilityValue::String("date".to_string()),
            "use_24_hour" => CapabilityValue::Bool(true),
            "minute_interval" => CapabilityValue::UInt(1),
            _ => return None,
        },
        WidgetKind::EditableComboBox => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "item_count" => CapabilityValue::UInt(0),
            "cursor_position" => CapabilityValue::UInt(0),
            "max_visible_items" => CapabilityValue::Null,
            "scroll_offset" => CapabilityValue::UInt(0),
            "alignment" => CapabilityValue::String("left".to_string()),
            _ => return None,
        },
        WidgetKind::DateRangePicker => match property_name {
            // A fresh range is unselected on both ends, which is `Null` — the getter's
            // answer and the setter's clear value. `""` is neither readable back nor
            // writable (`parse_iso_date("")` is malformed).
            "start_date" => CapabilityValue::Null,
            "end_date" => CapabilityValue::Null,
            "presets" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "double_month" => CapabilityValue::Bool(false),
            "min_nights" => CapabilityValue::UInt(0),
            "max_nights" => CapabilityValue::UInt(0),
            _ => return None,
        },

        // ── New widgets (menu/toolbar) ───────────────────────────
        WidgetKind::ToolButton => match property_name {
            // A fresh split button has no actions; the empty list of the declared schema is what a
            // dropped binding resets to.
            "actions" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::special_widgets::split_button::SPLIT_ACTION_SCHEMA,
            )),
            "text" => CapabilityValue::String(String::new()),
            "checked" => CapabilityValue::Bool(false),
            "icon_source" => CapabilityValue::Null,
            // No tint: the icon follows the label's ink, the pre-existing behaviour.
            "icon_tint" => CapabilityValue::Null,
            "menu_open" => CapabilityValue::Bool(false),
            "action_count" => CapabilityValue::UInt(0),
            "row_height" => CapabilityValue::UInt(24),
            "popup_direction" => CapabilityValue::String("down".to_string()),
            "max_menu_height" => CapabilityValue::Null,
            "menu_scroll" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::StatusBar => match property_name {
            "message" => CapabilityValue::String(String::new()),
            "action_label" => CapabilityValue::Null,
            "queued_count" => CapabilityValue::UInt(0),
            "max_queued" => CapabilityValue::UInt(4),
            "anchor" => CapabilityValue::String("center".to_string()),
            // COMP-A23: `grid_status_bar` shares this kind. A new strip has no rows, no
            // selection, no filter, and therefore an empty explicit text and summary.
            "row_count" | "selected_count" => CapabilityValue::UInt(0),
            "filter_active" => CapabilityValue::Bool(false),
            "text" => CapabilityValue::String(String::new()),
            "summary" => CapabilityValue::String(String::new()),
            _ => return None,
        },

        // ── New widgets (input) ────────────────────────────────────
        WidgetKind::SearchBar => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "placeholder" => CapabilityValue::String("Search...".to_string()),
            "alignment" => CapabilityValue::String("left".to_string()),
            // COMP-22: `find_replace_bar` shares this kind. A fresh strip is closed, with empty
            // query and replacement text, both flags off and no matches.
            "query" | "replacement" => CapabilityValue::String(String::new()),
            "match_case" | "use_regex" => CapabilityValue::Bool(false),
            "match_count" | "current_match" => CapabilityValue::UInt(0),
            "replace_visible" | "open" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::ShortcutEditor => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            "filter_text" => CapabilityValue::String(String::new()),
            // A freshly constructed editor has an empty table, so every derived count is zero and the
            // empty-state flag is true. The control's own accessors are the authority; these mirror them.
            "shortcut_count" | "visible_count" | "category_count" => CapabilityValue::UInt(0),
            "categories" => CapabilityValue::String(String::new()),
            "empty" => CapabilityValue::Bool(true),
            "can_undo" | "can_redo" => CapabilityValue::Bool(false),
            _ => return None,
        },

        // ── New widgets (navigation) ───────────────────────────────
        WidgetKind::TabView => match property_name {
            "keyboard_navigation_enabled" => CapabilityValue::Bool(true),
            "tab_count" => CapabilityValue::UInt(0),
            "selected_index" => CapabilityValue::UInt(0),
            // A fresh strip neither closes, reorders nor scrolls its tabs.
            "closable" | "movable" | "strip_scrollable" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::MaterialNavigationRail => match property_name {
            "selected_index" => CapabilityValue::UInt(0),
            _ => return None,
        },

        // ── New widgets (overlay) ───────────────────────────────────
        WidgetKind::SwipeToDismiss => match property_name {
            "is_dismissed" => CapabilityValue::Bool(false),
            _ => return None,
        },

        // ── New widgets (chart) ─────────────────────────────────────

        // ── New widgets (media/animation) ───────────────────────────
        WidgetKind::AnimatedImage => match property_name {
            "playing" => CapabilityValue::Bool(false),
            "direction" => CapabilityValue::String("forward".to_string()),
            "frame_cache_limit" => CapabilityValue::UInt(MAX_PROVIDER_CACHE_FRAMES as u64),
            // RW-83: an empty sequence shows frame 0.
            "current_frame" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::HeroAnimation => match property_name {
            "animation_progress" => CapabilityValue::Float(0.0),
            _ => return None,
        },
        WidgetKind::LottieWidget => match property_name {
            "playing" => CapabilityValue::Bool(false),
            "loop_count" => CapabilityValue::Int(0),
            "loops_completed" => CapabilityValue::Int(0),
            "direction" => CapabilityValue::String("forward".to_string()),
            "speed" => CapabilityValue::Float(1.0),
            // RW-83: an unloaded animation shows frame 0.
            "current_frame" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::RiveWidget => match property_name {
            "is_playing" => CapabilityValue::Bool(false),
            "loop_count" => CapabilityValue::Int(0),
            "loops_completed" => CapabilityValue::Int(0),
            "state" => CapabilityValue::String("idle".to_string()),
            _ => return None,
        },
        WidgetKind::VideoPlayer => match property_name {
            // RW-82: no source loaded and the clock at zero. `media_transport_bar` answers its own
            // rows by canonical name before this table is read.
            "source" => CapabilityValue::String(String::new()),
            "position" | "duration" => CapabilityValue::Float(0.0),
            "is_playing" => CapabilityValue::Bool(false),
            "volume" => CapabilityValue::Float(0.8),
            "muted" => CapabilityValue::Bool(false),
            "playback_rate" => CapabilityValue::Float(1.0),
            "controls_visible" => CapabilityValue::Bool(true),
            "looping" => CapabilityValue::Bool(false),
            // A freshly loaded player is not stalled; the host raises this with the `buffering`
            // property when it has no data (MW-003).
            "buffering" => CapabilityValue::Bool(false),
            "pipeline" => CapabilityValue::String("Idle".to_string()),
            _ => return None,
        },

        // ── New widgets (view) ──────────────────────────────────────
        WidgetKind::ImageGallery => match property_name {
            "strip_offset" => CapabilityValue::UInt(0),
            "strip_scroll_enabled" => CapabilityValue::Bool(true),
            "wheel_mode" => CapabilityValue::String("strip".to_string()),
            "arrow_key_navigation_enabled" => CapabilityValue::Bool(true),
            "current_index" => CapabilityValue::UInt(0),
            // An empty list of the declared schema rather than `Null`: a dropped binding resolves to
            // this default, and `Null` is a value the `Records` schema check refuses.
            "images" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::view_widgets::image_gallery::GALLERY_IMAGE_SCHEMA,
            )),
            "thumbnail_size" => CapabilityValue::UInt(64),
            "show_thumbnails" => CapabilityValue::Bool(true),
            _ => return None,
        },

        // ── New widgets (view / property) ───────────────────────────
        WidgetKind::PropertyGrid => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            // A fresh grid has no rows; the empty list of the declared schema is what a dropped
            // binding resets to.
            "properties" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::view_widgets::property_grid::PROPERTY_ITEM_SCHEMA,
            )),
            "property_count" => CapabilityValue::UInt(0),
            "selected_index" => CapabilityValue::Null,
            _ => return None,
        },

        // ── New widgets (misc) ──────────────────────────────────────
        WidgetKind::AudioVisualizer => match property_name {
            // RW-86: no samples on a fresh visualiser.
            "sample_data" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "bar_count" => CapabilityValue::UInt(64),
            "peak_threshold" => CapabilityValue::Float(0.9),
            "mode" => CapabilityValue::String("waveform".to_string()),
            "level_report_interval" => CapabilityValue::UInt(50),
            _ => return None,
        },
        WidgetKind::CameraPreview => match property_name {
            "is_active" => CapabilityValue::Bool(false),
            "pixel_format" => CapabilityValue::String("Rgba8888".to_string()),
            "target_fps" => CapabilityValue::UInt(30),
            "camera_id" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::BarcodeScanner => match property_name {
            "is_scanning" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::BezierCurveEditor => match property_name {
            "snap_to_grid" => CapabilityValue::Bool(false),
            _ => return None,
        },

        // ── Layout family ───────────────────────────────────────────
        //
        // These mirror the constructors' own initial state. A wrapper's content box starts empty
        // at zero size, so both content setters are writable from the schema default; the
        // distribution controls start with no items, which is why their counts are zero.
        WidgetKind::Spacer => match property_name {
            "widget" => CapabilityValue::Null,
            "flex" => CapabilityValue::UInt(1),
            "base_size" => CapabilityValue::UInt(0),
            "paint_hint" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::Center => match property_name {
            "widget" => CapabilityValue::Null,
            "content" => CapabilityValue::String(String::new()),
            "content_width" | "content_height" => CapabilityValue::UInt(0),
            "width_factor" | "height_factor" => CapabilityValue::Float(1.0),
            _ => return None,
        },
        WidgetKind::Align => match property_name {
            "widget" => CapabilityValue::Null,
            "content" => CapabilityValue::String(String::new()),
            "content_width" | "content_height" => CapabilityValue::UInt(0),
            "alignment" => CapabilityValue::String("centre".to_string()),
            _ => return None,
        },
        WidgetKind::SizedBox | WidgetKind::IntrinsicWidth => match property_name {
            "widget" => CapabilityValue::Null,
            "content" => CapabilityValue::String(String::new()),
            "content_width" | "content_height" => CapabilityValue::UInt(0),
            // `SizedBox` also publishes the fixed box it asks its parent for. A freshly built box
            // starts at its own geometry, which the schema cannot know; the honest default is the
            // one value the constructor can produce for any geometry.
            "box_width" | "box_height" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::Padding => match property_name {
            "widget" => CapabilityValue::Null,
            "content" => CapabilityValue::String(String::new()),
            "content_width" | "content_height" => CapabilityValue::UInt(0),
            "padding_top" | "padding_right" | "padding_bottom" | "padding_left" => {
                CapabilityValue::UInt(0)
            }
            _ => return None,
        },
        WidgetKind::Expanded => match property_name {
            "widget" => CapabilityValue::Null,
            "content" => CapabilityValue::String(String::new()),
            "content_width" | "content_height" => CapabilityValue::UInt(0),
            "flex" => CapabilityValue::UInt(1),
            _ => return None,
        },
        WidgetKind::Flexible => match property_name {
            "widget" => CapabilityValue::Null,
            "content" => CapabilityValue::String(String::new()),
            "content_width" | "content_height" => CapabilityValue::UInt(0),
            "flex" => CapabilityValue::UInt(1),
            "fit" => CapabilityValue::String("loose".to_string()),
            _ => return None,
        },
        WidgetKind::AspectRatio => match property_name {
            "widget" => CapabilityValue::Null,
            "content" => CapabilityValue::String(String::new()),
            "content_width" | "content_height" => CapabilityValue::UInt(0),
            // The constructor's own default, so the schema and the control agree.
            "ratio" => CapabilityValue::Float(f64::from(16.0_f32 / 9.0)),
            "respect_parent" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::Flex => match property_name {
            "item_count" => CapabilityValue::UInt(0),
            "direction" => CapabilityValue::String("row".to_string()),
            "wrap" => CapabilityValue::String("no_wrap".to_string()),
            "justify_content" => CapabilityValue::String("flex_start".to_string()),
            "align_items" => CapabilityValue::String("stretch".to_string()),
            "gap" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::FlowLayout => match property_name {
            "item_count" => CapabilityValue::UInt(0),
            "direction" => CapabilityValue::String("horizontal".to_string()),
            "alignment" => CapabilityValue::String("start".to_string()),
            "spacing" | "padding" => CapabilityValue::UInt(8),
            "wrap" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::WrapLayout => match property_name {
            "item_count" => CapabilityValue::UInt(0),
            "direction" => CapabilityValue::String("horizontal".to_string()),
            "alignment" => CapabilityValue::String("start".to_string()),
            "spacing" | "padding" => CapabilityValue::UInt(8),
            // `null` is the documented "follow the item spacing" state.
            "run_spacing" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::Accordion => match property_name {
            "section_count" | "expanded_count" => CapabilityValue::UInt(0),
            "single_expand" => CapabilityValue::Bool(true),
            // `Accordion::new` starts with the open/close animation off.
            "animated" => CapabilityValue::Bool(false),
            // R-23: a fresh accordion has no open section.
            "expanded_sections" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            _ => return None,
        },

        // ── Small display controls ──────────────────────────────────
        WidgetKind::Tag => match property_name {
            "text" => CapabilityValue::String(String::new()),
            "tone" => CapabilityValue::String("neutral".to_string()),
            "selected" | "closable" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::Clock => match property_name {
            "hour" | "minute" | "second" => CapabilityValue::UInt(0),
            "show_seconds" => CapabilityValue::Bool(false),
            // Mirrors `ClockTimeSource::default()` (`Manual`).
            "time_source" => CapabilityValue::String("manual".to_string()),
            "display" => CapabilityValue::String("dial".to_string()),
            "utc_offset" => CapabilityValue::Null,
            _ => return None,
        },

        // ── Menus and modal notices ────────────────────────────────
        WidgetKind::ContextMenu => match property_name {
            "item_count" => CapabilityValue::UInt(0),
            "open" => CapabilityValue::Bool(false),
            "highlighted_index" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::AlertDialog => match property_name {
            "title" | "message" => CapabilityValue::String(String::new()),
            "button_text" => CapabilityValue::String("OK".to_string()),
            // The shared notice card starts with empty supplementary text and checkbox label,
            // no icon, the first button as default, and modality on.
            "informative_text" | "detailed_text" | "check_box" | "icon" => {
                CapabilityValue::String(String::new())
            }
            "modal" => CapabilityValue::Bool(true),
            "default_button" => CapabilityValue::UInt(0),
            "check_box_checked" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::ConfirmDialog => match property_name {
            "title" | "message" => CapabilityValue::String(String::new()),
            "accept_text" => CapabilityValue::String("OK".to_string()),
            "reject_text" => CapabilityValue::String("Cancel".to_string()),
            "informative_text" | "detailed_text" | "check_box" | "icon" => {
                CapabilityValue::String(String::new())
            }
            "modal" => CapabilityValue::Bool(true),
            "default_button" => CapabilityValue::UInt(0),
            "check_box_checked" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::AboutDialog => match property_name {
            "title" => CapabilityValue::String("About".to_string()),
            "application_name" | "version" | "message" => CapabilityValue::String(String::new()),
            "informative_text" | "detailed_text" | "check_box" | "icon" => {
                CapabilityValue::String(String::new())
            }
            "modal" => CapabilityValue::Bool(true),
            "default_button" => CapabilityValue::UInt(0),
            "check_box_checked" => CapabilityValue::Bool(false),
            _ => return None,
        },

        // ── Companion controls (COMP-01/05/07/08/09/10/12/13/14/15/16/17/18/19/20) ──
        //
        // Each default mirrors the control's own `new`/
        // `Default` initialiser, so a designer's "untouched" value and a freshly
        // constructed control agree.
        WidgetKind::Swatch => match property_name {
            "colors" => CapabilityValue::Tuple(crate::compat::Vec::from([
                CapabilityValue::Color(crate::core::Color::ERROR),
                CapabilityValue::Color(crate::core::Color::WARNING),
                CapabilityValue::Color(crate::core::Color::SUCCESS),
                CapabilityValue::Color(crate::core::Color::PRIMARY),
                CapabilityValue::Color(crate::core::Color::rgb(156, 39, 176)),
                CapabilityValue::Color(crate::core::Color::SECONDARY),
                CapabilityValue::Color(crate::core::Color::BLACK),
                CapabilityValue::Color(crate::core::Color::WHITE),
            ])),
            "selected_index" => CapabilityValue::UInt(0),
            "cell_size" => CapabilityValue::UInt(24),
            "columns" => CapabilityValue::UInt(6),
            _ => return None,
        },
        WidgetKind::FilterRow => match property_name {
            "columns" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            // The empty list of the declared schema, so a dropped binding resets to a value the
            // property's record check accepts rather than `Null`.
            "conditions" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::capability::FILTER_CONDITION_SCHEMA,
            )),
            "operator" => CapabilityValue::String("contains".to_string()),
            "live" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::Legend => match property_name {
            "entries" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::capability::LEGEND_ENTRY_SCHEMA,
            )),
            "orientation" => CapabilityValue::String("vertical".to_string()),
            "checkable" => CapabilityValue::Bool(false),
            "position" => CapabilityValue::String("top".to_string()),
            _ => return None,
        },
        WidgetKind::ChartTooltip => match property_name {
            "anchor" => CapabilityValue::Tuple(crate::compat::Vec::from([
                CapabilityValue::Int(0),
                CapabilityValue::Int(0),
            ])),
            "offset" => CapabilityValue::Tuple(crate::compat::Vec::from([
                CapabilityValue::Int(12),
                CapabilityValue::Int(18),
            ])),
            "follow_pointer" => CapabilityValue::Bool(true),
            "content" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            _ => return None,
        },
        WidgetKind::TooltipManager => match property_name {
            "delay_ms" => CapabilityValue::UInt(500),
            "duration_ms" => CapabilityValue::UInt(3000),
            "enabled" => CapabilityValue::Bool(true),
            "follow_pointer" => CapabilityValue::Bool(true),
            "max_width" => CapabilityValue::UInt(260),
            _ => return None,
        },
        WidgetKind::ZoomPanController => match property_name {
            "zoom_level" => CapabilityValue::Float(1.0),
            "pan_offset" => CapabilityValue::Tuple(crate::compat::Vec::from([
                CapabilityValue::Int(0),
                CapabilityValue::Int(0),
            ])),
            "zoom_mode" => CapabilityValue::String("free".to_string()),
            "min_zoom" => CapabilityValue::Float(0.05),
            "max_zoom" => CapabilityValue::Float(32.0),
            "roi" => CapabilityValue::Null,
            // Mirrors `ZoomPanController::new`'s content extent.
            "content_width" => CapabilityValue::UInt(1024),
            "content_height" => CapabilityValue::UInt(768),
            _ => return None,
        },
        WidgetKind::ToastHost => match property_name {
            "max_visible" => CapabilityValue::UInt(5),
            "max_queued" => CapabilityValue::UInt(10),
            "overlay_offset" => CapabilityValue::Int(0),
            "default_duration_ms" => CapabilityValue::UInt(3000),
            "anchor" => CapabilityValue::String("bottom_left".to_string()),
            "stacking_direction" => CapabilityValue::String("newest_at_top".to_string()),
            "overflow_policy" => CapabilityValue::String("drop_oldest".to_string()),
            _ => return None,
        },
        WidgetKind::MarkdownOutlinePanel => match property_name {
            "entries" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "active_index" => CapabilityValue::Null,
            "width" => CapabilityValue::UInt(180),
            "entry_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::FindBar => match property_name {
            "query" | "replace_text" => CapabilityValue::String(String::new()),
            "case_sensitive" => CapabilityValue::Bool(false),
            "whole_word" => CapabilityValue::Bool(false),
            "visible" => CapabilityValue::Bool(false),
            "replace_visible" => CapabilityValue::Bool(false),
            "match_count" => CapabilityValue::UInt(0),
            "current_range" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::WebFindBar => match property_name {
            "query" => CapabilityValue::String(String::new()),
            "case_sensitive" => CapabilityValue::Bool(false),
            "visible" => CapabilityValue::Bool(false),
            "match_index" | "match_count" => CapabilityValue::UInt(0),
            _ => return None,
        },
        WidgetKind::MenuPanel => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            // A fresh panel has no rows; the empty list is what a dropped binding resets to.
            "items" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::companions::MENU_PANEL_ITEM_SCHEMA,
            )),
            "selected_index" | "highlighted_index" => CapabilityValue::Null,
            // `MENU_DEFAULT_MAX_ROWS` in `companions/menu_panel.rs`.
            "max_visible_rows" => CapabilityValue::UInt(8),
            "open" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::SpeedDial => match property_name {
            "actions" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::companions::SPEED_DIAL_ACTION_SCHEMA,
            )),
            "expanded" => CapabilityValue::Bool(false),
            "direction" => CapabilityValue::String("up".to_string()),
            "spacing" => CapabilityValue::UInt(12),
            "collapse_on_activate" => CapabilityValue::Bool(true),
            _ => return None,
        },
        WidgetKind::SwipeActions => match property_name {
            "leading_actions" | "trailing_actions" => {
                CapabilityValue::Records(crate::widget::capability::RecordList::new(
                    &crate::widget::companions::SWIPE_ACTION_SCHEMA,
                ))
            }
            "max_reveal_width" => CapabilityValue::UInt(240),
            "icon_side" => CapabilityValue::UInt(18),
            "offset" => CapabilityValue::Float(0.0),
            _ => return None,
        },
        WidgetKind::DrawerSectionHeader => match property_name {
            "label" => CapabilityValue::String(String::new()),
            "inset" => CapabilityValue::UInt(16),
            "uppercase" => CapabilityValue::Bool(false),
            _ => return None,
        },
        WidgetKind::LayerPanel => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            // A fresh panel mirrors no layers; the empty list is what a dropped binding resets
            // to (`Null` would be a value the schema refuses).
            "entries" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::companions::LAYER_ENTRY_SCHEMA,
            )),
            "entry_count" => CapabilityValue::UInt(0),
            "selected_layer" => CapabilityValue::Null,
            "show_visibility_checkboxes" => CapabilityValue::Bool(true),
            "show_reorder_handles" => CapabilityValue::Bool(true),
            "row_height" => CapabilityValue::UInt(22),
            _ => return None,
        },
        WidgetKind::PlaylistPanel => match property_name {
            // RW-58: a fresh container is at its first row.
            "scroll_row" => CapabilityValue::UInt(0),
            // A fresh panel mirrors an empty queue; the empty list is what a dropped binding
            // resets to (`Null` would be a value the schema refuses).
            "tracks" => CapabilityValue::Records(crate::widget::capability::RecordList::new(
                &crate::widget::companions::PLAYLIST_TRACK_SCHEMA,
            )),
            "track_count" => CapabilityValue::UInt(0),
            "current_index" => CapabilityValue::Null,
            "show_track_numbers" => CapabilityValue::Bool(true),
            "show_now_playing_badge" => CapabilityValue::Bool(true),
            "row_height" => CapabilityValue::UInt(22),
            "title_from_source" => CapabilityValue::Bool(true),
            "filter" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::ShapeCanvas => match property_name {
            "shapes" | "selection" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "shape_count" => CapabilityValue::UInt(0),
            "editable" => CapabilityValue::Bool(false),
            "snap_to_grid" => CapabilityValue::Bool(false),
            "grid_step" => CapabilityValue::UInt(8),
            _ => return None,
        },
        WidgetKind::RangePresetBar => match property_name {
            "presets" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "orientation" => CapabilityValue::String("horizontal".to_string()),
            "compact" => CapabilityValue::Bool(false),
            "selected_label" => CapabilityValue::Null,
            _ => return None,
        },
        WidgetKind::GridViewHeader => match property_name {
            "columns" => CapabilityValue::Tuple(crate::compat::Vec::new()),
            "column_count" => CapabilityValue::UInt(0),
            "sort_indicator_visible" => CapabilityValue::Bool(true),
            "resize_mode" => CapabilityValue::String("fixed".to_string()),
            "filter_icon_visible" => CapabilityValue::Bool(true),
            "sort_columns" => CapabilityValue::String(String::new()),
            _ => return None,
        },

        _ => return None,
    };

    Some(value)
}

#[cfg(stripped_widgets)]
/// Stripped-profile stub: always `None`.
///
/// With the concrete controls compiled out there is no schema to consult, so
/// no property has a declared default. Callers must treat `None` as "unknown"
/// rather than "unset", exactly as in the full profile.
pub fn default_widget_property_default_value(
    _kind: WidgetKind,
    _property_name: &str,
) -> Option<CapabilityValue> {
    None
}
