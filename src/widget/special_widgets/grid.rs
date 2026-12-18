// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Grid widget — a visual container that arranges children in a
//! fixed row/column matrix with optional spacing, grid-line rendering,
//! and per-cell hover/click detection.
//!
//! # JSON Example
//! ```json
//! {
//!     "grid": {
//!         "rows": 3,
//!         "columns": 4,
//!         "spacing": 4,
//!         "line_color": "#DCDCDC",
//!         "children": [
//!             ...children placed via layout row/col attrs...
//!         ]
//!     }
//! }
//! ```

use crate::core::{Color, Font, HorizontalAlignment};
use crate::core::{Point, Rect, Size};
use crate::event::{Event, EventHandler};
use crate::render::RenderContext;
use crate::signal::Signal1;
use crate::widget::capability::coercion::{expect_string_list, expect_u32};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
use core::fmt::Write as _;

/// The height reserved for the column-heading band, when headings are present.
const GRID_HEADER_HEIGHT: u32 = 22;

/// The width reserved for the row-heading column, when row headings are present.
const GRID_ROW_HEADER_WIDTH: u32 = 60;

/// The kind of content a grid cell holds.
///
/// The kind selects both how the value is aligned and which editor the cell opens:
/// text uses a text field, number a numeric field with step buttons, date/time/date-time a
/// picker with a calendar popup, and choice a combo box backed by the cell's own options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GridCellKind {
    /// Free text (a text input box).
    #[default]
    Text,
    /// A finite number (a numeric input box).
    Number,
    /// A calendar date `yyyy-MM-dd` (a date picker).
    Date,
    /// A time of day `HH:mm` (a time picker).
    Time,
    /// A combined date and time `yyyy-MM-dd HH:mm` (a date and time picker).
    DateTime,
    /// One of a fixed list of choices (a combo box).
    Choice,
}

impl GridCellKind {
    /// The token published for this kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Date => "date",
            Self::Time => "time",
            Self::DateTime => "datetime",
            Self::Choice => "choice",
        }
    }

    /// Parses a kind token; list/select tokens are accepted as aliases for [`Self::Choice`].
    pub fn from_token(token: &str) -> Option<Self> {
        if token.eq_ignore_ascii_case("text") {
            Some(Self::Text)
        } else if token.eq_ignore_ascii_case("number") {
            Some(Self::Number)
        } else if token.eq_ignore_ascii_case("date") {
            Some(Self::Date)
        } else if token.eq_ignore_ascii_case("time") {
            Some(Self::Time)
        } else if token.eq_ignore_ascii_case("datetime") || token.eq_ignore_ascii_case("date_time")
        {
            Some(Self::DateTime)
        } else if token.eq_ignore_ascii_case("choice")
            || token.eq_ignore_ascii_case("list")
            || token.eq_ignore_ascii_case("combo")
            || token.eq_ignore_ascii_case("select")
        {
            Some(Self::Choice)
        } else {
            None
        }
    }
}

/// The complete content property of one grid cell.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridCellContent {
    /// How the cell is rendered and which editor it opens.
    pub kind: GridCellKind,
    /// The cell's displayed value.
    pub text: String,
    /// The selectable options when `kind` is [`GridCellKind::Choice`].
    pub choices: Vec<String>,
}

/// The declared shape of one entry in the grid's `cells` record list.
///
/// A cell's identity is its composite `(row, column)` address. The schema's single `id_field`
/// names `row` because it must name one of its own fields, and `ids_unique` is deliberately off
/// because one row holds several cells; [`GridWidget`]'s property writer checks the composite
/// address for duplicates instead.
pub const GRID_CELL_SCHEMA: crate::widget::capability::RecordSchema =
    crate::widget::capability::RecordSchema {
        fields: &[
            crate::widget::capability::RecordField::required(
                "row",
                crate::widget::capability::PropertyValueKind::UInt,
            ),
            crate::widget::capability::RecordField::required(
                "column",
                crate::widget::capability::PropertyValueKind::UInt,
            ),
            crate::widget::capability::RecordField::optional(
                "kind",
                crate::widget::capability::PropertyValueKind::String,
            ),
            crate::widget::capability::RecordField::optional(
                "text",
                crate::widget::capability::PropertyValueKind::String,
            ),
            crate::widget::capability::RecordField::optional(
                "choices",
                crate::widget::capability::PropertyValueKind::StringList,
            ),
        ],
        id_field: "row",
        ids_unique: false,
        ids_required: false,
    };

/// Builds the `cells` record for one cell.
fn grid_cell_record(
    row: u32,
    column: u32,
    content: &GridCellContent,
) -> crate::widget::capability::RecordValue {
    let mut record = crate::widget::capability::RecordValue::new()
        .with("row", CapabilityValue::UInt(u64::from(row)))
        .with("column", CapabilityValue::UInt(u64::from(column)))
        .with("kind", CapabilityValue::String(String::from(content.kind.as_str())))
        .with("text", CapabilityValue::String(content.text.clone()));
    if !content.choices.is_empty() {
        record = record.with(
            "choices",
            CapabilityValue::Tuple(
                content.choices.iter().cloned().map(CapabilityValue::String).collect(),
            ),
        );
    }
    record
}

/// Reads one cell record into its address and content, refusing malformed values.
fn grid_cell_from_record(
    record: &crate::widget::capability::RecordValue,
) -> Result<((u32, u32), GridCellContent), CapabilityAccessError> {
    let row = match record.get("row") {
        Some(CapabilityValue::UInt(row)) => {
            u32::try_from(*row).map_err(|_| CapabilityAccessError::OutOfRange)?
        }
        _ => return Err(CapabilityAccessError::TypeMismatch),
    };
    let column = match record.get("column") {
        Some(CapabilityValue::UInt(column)) => {
            u32::try_from(*column).map_err(|_| CapabilityAccessError::OutOfRange)?
        }
        _ => return Err(CapabilityAccessError::TypeMismatch),
    };
    let kind = match record.get("kind") {
        None | Some(CapabilityValue::Null) => GridCellKind::Text,
        Some(CapabilityValue::String(token)) => {
            GridCellKind::from_token(token).ok_or(CapabilityAccessError::OutOfRange)?
        }
        Some(_) => return Err(CapabilityAccessError::TypeMismatch),
    };
    let text = match record.get("text") {
        None | Some(CapabilityValue::Null) => String::new(),
        Some(CapabilityValue::String(text)) => text.clone(),
        Some(_) => return Err(CapabilityAccessError::TypeMismatch),
    };
    let choices = match record.get("choices") {
        None | Some(CapabilityValue::Null) => Vec::new(),
        Some(CapabilityValue::Tuple(items)) => items
            .iter()
            .map(|item| match item {
                CapabilityValue::String(choice) => Ok(choice.clone()),
                _ => Err(CapabilityAccessError::TypeMismatch),
            })
            .collect::<Result<Vec<_>, CapabilityAccessError>>()?,
        Some(_) => return Err(CapabilityAccessError::TypeMismatch),
    };
    Ok(((row, column), GridCellContent { kind, text, choices }))
}

impl GridCellContent {
    /// Creates a text cell with the given value.
    pub fn new(kind: GridCellKind, text: impl Into<String>) -> Self {
        Self { kind, text: text.into(), choices: Vec::new() }
    }

    /// Attaches the options used by a [`GridCellKind::Choice`] cell.
    pub fn with_choices(mut self, choices: Vec<String>) -> Self {
        self.choices = choices;
        self
    }
}

/// The open popup of the in-cell editor, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum GridEditPopup {
    #[default]
    None,
    Calendar,
    Choices,
}

/// Inset editor field inside a cell, leaving the grid line visible around it.
fn editor_field_rect(cell: Rect) -> Rect {
    let inset_x = if cell.width > 2 { 1 } else { 0 };
    let inset_y = if cell.height > 2 { 1 } else { 0 };
    Rect::new(
        cell.x + inset_x as i32,
        cell.y + inset_y as i32,
        cell.width.saturating_sub(inset_x * 2).max(1),
        cell.height.saturating_sub(inset_y * 2).max(1),
    )
}

/// The trailing affordance zone of a typed editor (calendar, combo arrow or numeric spinner).
fn editor_button_rect(cell: Rect) -> Rect {
    let field = editor_field_rect(cell);
    let width = 16u32.min((field.width / 3).max(1)).max(1).min(field.width);
    Rect::new(field.x + field.width as i32 - width as i32, field.y, width, field.height)
}

/// The numeric editor's up/down spinner rectangles.
fn number_spin_rects(cell: Rect) -> (Rect, Rect) {
    let button = editor_button_rect(cell);
    let half = (button.height / 2).max(1);
    let up = Rect::new(button.x, button.y, button.width, half);
    let down = Rect::new(
        button.x,
        button.y + half as i32,
        button.width,
        button.height.saturating_sub(half).max(1),
    );
    (up, down)
}

/// The time editor's hour/minute segment boxes and its up/down spinner rectangles.
fn time_editor_rects(cell: Rect) -> (Rect, Rect, Rect, Rect) {
    let field = editor_field_rect(cell);
    let button = editor_button_rect(cell);
    let text_width = field.width.saturating_sub(button.width).max(1);
    let half = (text_width / 2).max(1);
    let hour = Rect::new(field.x, field.y, half, field.height);
    let minute = Rect::new(
        field.x + half as i32,
        field.y,
        text_width.saturating_sub(half).max(1),
        field.height,
    );
    let spin_half = (button.height / 2).max(1);
    let up = Rect::new(button.x, button.y, button.width, spin_half);
    let down = Rect::new(
        button.x,
        button.y + spin_half as i32,
        button.width,
        button.height.saturating_sub(spin_half).max(1),
    );
    (hour, minute, up, down)
}

/// Whether a cell's text looks like a number (optionally with a currency prefix or `%` suffix).
///
/// Spreadsheet conventions right-align numeric entries so places line up, while text stays left
/// aligned. This is a look-up on the text already in the model; no allocation is made while
/// checking.
fn is_numeric_cell_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let trimmed = trimmed.strip_prefix('$').unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix('%').unwrap_or(trimmed);
    trimmed.parse::<f64>().is_ok_and(f64::is_finite)
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn parse_date_text(text: &str) -> Option<(i32, u8, u8)> {
    let mut parts = text.trim().split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u8>().ok()?;
    let day = parts.next()?.parse::<u8>().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) {
        return None;
    }
    if day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

fn parse_time_text(text: &str) -> Option<(u8, u8)> {
    let mut parts = text.trim().split(':');
    let hour = parts.next()?.parse::<u8>().ok()?;
    let minute = parts.next()?.parse::<u8>().ok()?;
    if let Some(seconds) = parts.next() {
        let seconds = seconds.parse::<u8>().ok()?;
        if seconds > 59 {
            return None;
        }
    }
    if parts.next().is_some() || hour > 23 || minute > 59 {
        return None;
    }
    Some((hour, minute))
}

fn parse_datetime_text(text: &str) -> Option<((i32, u8, u8), (u8, u8))> {
    let (date_part, time_part) = text.trim().split_once(' ')?;
    Some((parse_date_text(date_part)?, parse_time_text(time_part)?))
}

fn format_date_text(date: (i32, u8, u8)) -> String {
    let mut out = String::new();
    let _ = write!(out, "{:04}-{:02}-{:02}", date.0, date.1, date.2);
    out
}

fn format_time_text(time: (u8, u8)) -> String {
    let mut out = String::new();
    let _ = write!(out, "{:02}:{:02}", time.0, time.1);
    out
}

fn format_datetime_text(date: (i32, u8, u8), time: (u8, u8)) -> String {
    let mut out = String::new();
    let _ = write!(out, "{:04}-{:02}-{:02} {:02}:{:02}", date.0, date.1, date.2, time.0, time.1);
    out
}

fn format_number_text(value: f64) -> String {
    let mut out = String::new();
    if !value.is_finite() {
        return out;
    }
    if (value - value.round()).abs() < 1e-9 {
        let _ = write!(out, "{}", value.round() as i64);
    } else {
        let _ = write!(out, "{}", value);
    }
    out
}

fn add_days_to_date(date: (i32, u8, u8), delta: i32) -> (i32, u8, u8) {
    let (mut year, mut month, mut day) = (date.0, date.1, date.2 as i32);
    let steps = delta.abs().min(36_600);
    let step = if delta < 0 { -1 } else { 1 };
    for _ in 0..steps {
        day += step;
        if day < 1 {
            if month == 1 {
                month = 12;
                year -= 1;
            } else {
                month -= 1;
            }
            day = i32::from(days_in_month(year, month));
        } else if day > i32::from(days_in_month(year, month)) {
            day = 1;
            if month == 12 {
                month = 1;
                year += 1;
            } else {
                month += 1;
            }
        }
    }
    (year, month, day.max(1) as u8)
}

fn add_months_to_date(date: (i32, u8, u8), delta: i32) -> (i32, u8, u8) {
    let total = date.0 * 12 + i32::from(date.1) - 1 + delta;
    let year = total.div_euclid(12);
    let month = (total.rem_euclid(12) + 1) as u8;
    let day = date.2.min(days_in_month(year, month));
    (year, month, day)
}

fn add_minutes_to_time(time: (u8, u8), delta: i32) -> (u8, u8) {
    let minutes = i32::from(time.0) * 60 + i32::from(time.1) + delta;
    let wrapped = minutes.rem_euclid(24 * 60);
    ((wrapped / 60) as u8, (wrapped % 60) as u8)
}

/// Weekday of the first day of `year-month`, `0 = Sunday` (Sakamoto's method).
fn weekday_of_date(year: i32, month: u8, day: u8) -> u32 {
    const TABLE: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut y = year;
    if month < 3 {
        y -= 1;
    }
    (y + y / 4 - y / 100
        + y / 400
        + TABLE[(month.saturating_sub(1) as usize).min(11)]
        + i32::from(day))
    .rem_euclid(7) as u32
}

fn step_number_text(text: &str, delta: f64) -> String {
    let value = text.trim().parse::<f64>().unwrap_or(0.0);
    format_number_text(value + delta)
}

fn normalize_cell_edit(
    kind: GridCellKind,
    raw: &str,
    previous: &str,
    choices: &[String],
) -> String {
    match kind {
        GridCellKind::Text => String::from(raw),
        GridCellKind::Number => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return String::new();
            }
            if trimmed.parse::<f64>().is_ok_and(f64::is_finite) {
                String::from(trimmed)
            } else {
                String::from(previous)
            }
        }
        GridCellKind::Date => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return String::new();
            }
            match parse_date_text(trimmed) {
                Some(date) => format_date_text(date),
                None => String::from(previous),
            }
        }
        GridCellKind::Time => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return String::new();
            }
            match parse_time_text(trimmed) {
                Some(time) => format_time_text(time),
                None => String::from(previous),
            }
        }
        GridCellKind::DateTime => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return String::new();
            }
            match parse_datetime_text(trimmed) {
                Some((date, time)) => format_datetime_text(date, time),
                None => String::from(previous),
            }
        }
        GridCellKind::Choice => {
            if choices.is_empty() || choices.iter().any(|choice| choice == raw) {
                String::from(raw)
            } else {
                String::from(previous)
            }
        }
    }
}

fn choice_popup_layout(grid_rect: Rect, cell: Rect, count: usize) -> (Rect, u32) {
    let grid_h = grid_rect.height.max(1);
    let row_h = 18u32.min(grid_h).max(1);
    let desired_h = (count.max(1) as u32).saturating_mul(row_h).min(grid_h).max(row_h.min(grid_h));
    let width = cell.width.max(120).min(grid_rect.width.max(1));
    let bottom = grid_rect.y + grid_rect.height as i32;
    let below = cell.y + cell.height as i32;
    let y = if below + desired_h as i32 <= bottom {
        below
    } else if cell.y - desired_h as i32 >= grid_rect.y {
        cell.y - desired_h as i32
    } else {
        (bottom - desired_h as i32).max(grid_rect.y)
    };
    let max_x = (grid_rect.x + grid_rect.width as i32 - width as i32).max(grid_rect.x);
    let x = cell.x.clamp(grid_rect.x, max_x);
    (Rect::new(x, y, width, desired_h), row_h)
}

fn calendar_popup_rect(grid_rect: Rect, cell: Rect) -> Rect {
    let width = 154u32.min(grid_rect.width.max(1));
    let height = 132u32.min(grid_rect.height.max(1));
    let max_x = (grid_rect.x + grid_rect.width as i32 - width as i32).max(grid_rect.x);
    let x = cell.x.clamp(grid_rect.x, max_x);
    let bottom = grid_rect.y + grid_rect.height as i32;
    let below = cell.y + cell.height as i32;
    let y = if below + height as i32 <= bottom {
        below
    } else if cell.y - height as i32 >= grid_rect.y {
        cell.y - height as i32
    } else {
        (bottom - height as i32).max(grid_rect.y)
    };
    Rect::new(x, y, width, height)
}

fn calendar_geometry(popup: Rect) -> (Rect, Rect, Rect, Rect, Rect, u32, u32) {
    let header_h = 18u32.min(popup.height).max(1);
    let weekday_h = 14u32.min(popup.height.saturating_sub(header_h));
    let header = Rect::new(popup.x, popup.y, popup.width, header_h);
    let arrow_w = 16u32.min((popup.width / 3).max(1)).max(1).min(popup.width);
    let prev = Rect::new(header.x, header.y, arrow_w, header.height);
    let next = Rect::new(
        header.x + header.width as i32 - arrow_w as i32,
        header.y,
        arrow_w,
        header.height,
    );
    let weekday = Rect::new(popup.x, popup.y + header_h as i32, popup.width, weekday_h);
    let grid_y = popup.y + (header_h + weekday_h) as i32;
    let grid_h = popup.y + popup.height as i32 - grid_y;
    let grid = Rect::new(popup.x, grid_y, popup.width, grid_h.max(0) as u32);
    let col_w = (grid.width / 7).max(1);
    let row_h = (grid.height / 6).max(1);
    (header, prev, next, weekday, grid, col_w, row_h)
}

/// The frame tables derived from the model and the viewport (SP-114).
///
/// They are a pure function of the span list, the selection, the column widths, the page and the
/// geometry, so a frame that changes none of them reuses the previous tables instead of allocating
/// three new ones.
struct GridFrameTables {
    /// The model revision the tables were built from.
    revision: u64,
    /// The geometry the tables were built for.
    geometry: Rect,
    /// Cell spans keyed by `(row, column)`.
    spans: crate::compat::HashMap<(u32, u32), (u32, u32)>,
    /// Selected cells as a lookup set.
    selected: crate::compat::HashMap<(u32, u32), ()>,
    /// Every column's offset from the body's left edge.
    column_offsets: Vec<i32>,
}

/// Grid widget for layout management.
///
/// Displays a visual grid with configurable rows, columns, spacing,
/// and grid-line rendering. Children can be assigned to cells via
/// the parent's layout manager (typically a `GridLayout`), or
/// positioned absolutely within the grid area.
///
/// The control also owns the text each cell shows: use
/// [`GridWidget::set_cell_text`] for a cell and [`GridWidget::set_headers`] for the
/// heading band. A grid used purely as a layout guide simply leaves both empty.
pub struct GridWidget {
    base: BaseWidget,
    /// Number of rows in the grid (minimum 1).
    rows: u32,
    /// Number of columns in the grid (minimum 1).
    columns: u32,
    /// Spacing between cells in pixels.
    spacing: u32,
    /// Color of grid separator lines (`None` = no lines drawn).
    ///
    /// A caller that never sets this gets the **themed** separator, derived from the resolved border
    /// so it moves with the appearance. That used to be expressed as `Some(Color::rgb(220,220,220))`
    /// plus a sentinel comparison in the draw (`if line_color == that literal`), which had two
    /// defects: the value `#DCDCDC` was **impossible to ask for** — a caller who wanted exactly that
    /// grey silently got the themed border — and the getter reported `Some(…)` for a control whose
    /// caller had set nothing, so the property round-trip could not tell "unset" from "set to the
    /// default". `None` here means "follow the theme", and `Explicit` means the caller chose.
    line_color: Option<Option<Color>>,
    /// Cached cell dimensions computed during the last draw pass.
    cell_width: u32,
    cell_height: u32,
    hovered_cell: Option<(u32, u32)>,
    /// The cell keyboard focus is on.
    focused_cell: Option<(u32, u32)>,
    /// Selected cells; more than one when multi-select is enabled.
    selected_cells: Vec<(u32, u32)>,
    /// Whether a click adds to the selection instead of replacing it.
    multi_select: bool,
    /// Cell spans as `(row, column, row_span, column_span)`.
    spans: Vec<(u32, u32, u32, u32)>,
    /// Per-column widths, index-aligned with the columns; `None` uses the computed share (SP-69).
    column_widths: Vec<Option<u32>>,
    /// Rows shown per page, or `None` to show every row.
    page_rows: Option<u32>,
    /// The page currently drawn when paging is enabled.
    page: u32,
    /// The first column drawn in the scrolling band; frozen columns are painted before it
    /// (SP-115). `0` keeps the historical "every column is visible" behaviour.
    scroll_column: u32,
    /// Leading columns pinned to the left of the body and exempt from horizontal scrolling
    /// (SP-115). `0` keeps the historical behaviour.
    frozen_columns: u32,
    /// Leading rows pinned to the top of the body and exempt from vertical paging (SP-115).
    /// `0` keeps the historical behaviour.
    frozen_rows: u32,
    /// Per-cell text, indexed by `[row][column]`.
    cells: Vec<Vec<String>>,
    /// Per-cell content kind, index-aligned with [`Self::cells`].
    cell_kinds: Vec<Vec<GridCellKind>>,
    /// Per-cell combo-box choices, index-aligned with [`Self::cells`].
    cell_choices: Vec<Vec<Vec<String>>>,
    /// Optional column headings, one per column.
    headers: Vec<String>,
    /// Optional row headings, one per row. A non-empty list reserves a leading band (SP-115).
    row_headers: Vec<String>,
    /// Whether a cell edit is currently in progress (SP-115).
    editing_cell: Option<(u32, u32)>,
    /// The text being edited while [`Self::editing_cell`] is set.
    edit_buffer: String,
    /// The editor's insertion point, as a character index into `edit_buffer`.
    edit_caret: usize,
    /// The uncommitted IME composition drawn inline at the caret.
    preedit: String,
    /// The open popup of the active cell editor (calendar or choice list).
    edit_popup: GridEditPopup,
    /// The year shown by the open calendar popup.
    edit_calendar_year: i32,
    /// The month (`1..=12`) shown by the open calendar popup.
    edit_calendar_month: u8,
    /// The highlighted choice while a combo-box editor is open.
    edit_choice_index: Option<usize>,
    /// The active time segment: `0` hour, `1` minute.
    edit_time_section: u8,
    /// Whether a double-click or Enter starts an in-place edit. Off preserves the historical
    /// read-only grid.
    editable: bool,
    /// The model revision the frame tables are invalidated with (SP-114).
    frame_revision: u64,
    /// How many times the frame tables have been rebuilt, for the cache test.
    #[cfg_attr(not(test), allow(dead_code))]
    frame_builds: u64,
    /// The cached frame tables; `None` until the first draw after an invalidation.
    frame_cache: Option<GridFrameTables>,
    /// Emitted when an in-place edit starts, with the cell.
    pub edit_requested: Signal1<(u32, u32)>,
    /// Emitted with `(row, column, text)` when an edit is committed.
    pub cell_edited: Signal1<(u32, u32, String)>,
    /// Emitted when a cell is clicked.
    pub cell_clicked: Signal1<(u32, u32)>,
    /// Emitted when pointer hover changes to another cell.
    pub cell_hovered: Signal1<(u32, u32)>,
    /// Emitted with the cell the pointer left, so a host can withdraw its read-out (W7-21).
    pub cell_unhovered: Signal1<(u32, u32)>,
    /// Emitted when a context menu is requested over a cell.
    pub context_menu_requested: Signal1<(u32, u32)>,
    /// Emitted with the new page index when paging moves.
    pub page_changed: Signal1<u32>,
    /// Emitted with the column index when the heading band is clicked (SP-69).
    pub header_clicked: Signal1<u32>,
}

impl GridWidget {
    /// Creates a new grid widget with default 1x1 layout.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Grid, geometry, "GridWidget"),
            rows: 1,
            columns: 1,
            spacing: 0,
            // `Some(None)` is "follow the theme": the caller has not chosen a separator colour,
            // and the draw derives one from the resolved border. `None` would mean "draw no lines".
            line_color: Some(None),
            cell_width: geometry.width,
            cell_height: geometry.height,
            hovered_cell: None,
            focused_cell: None,
            selected_cells: Vec::new(),
            multi_select: false,
            spans: Vec::new(),
            column_widths: Vec::new(),
            page_rows: None,
            page: 0,
            scroll_column: 0,
            frozen_columns: 0,
            frozen_rows: 0,
            cells: Vec::new(),
            cell_kinds: Vec::new(),
            cell_choices: Vec::new(),
            headers: Vec::new(),
            row_headers: Vec::new(),
            editing_cell: None,
            edit_buffer: String::new(),
            edit_caret: 0,
            preedit: String::new(),
            edit_popup: GridEditPopup::None,
            edit_calendar_year: 2024,
            edit_calendar_month: 1,
            edit_choice_index: None,
            edit_time_section: 0,
            editable: false,
            frame_revision: 0,
            frame_builds: 0,
            frame_cache: None,
            edit_requested: Signal1::new(),
            cell_edited: Signal1::new(),
            cell_clicked: Signal1::new(),
            cell_hovered: Signal1::new(),
            cell_unhovered: Signal1::new(),
            context_menu_requested: Signal1::new(),
            page_changed: Signal1::new(),
            header_clicked: Signal1::new(),
        }
    }

    /// Creates a new grid widget with specified dimensions.
    pub fn with_dimensions(geometry: Rect, rows: u32, columns: u32) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::Grid, geometry, "GridWidget"),
            rows: rows.max(1),
            columns: columns.max(1),
            spacing: 0,
            // `Some(None)` is "follow the theme": the caller has not chosen a separator colour,
            // and the draw derives one from the resolved border. `None` would mean "draw no lines".
            line_color: Some(None),
            cell_width: geometry.width / columns.max(1),
            cell_height: geometry.height / rows.max(1),
            hovered_cell: None,
            focused_cell: None,
            selected_cells: Vec::new(),
            multi_select: false,
            spans: Vec::new(),
            column_widths: Vec::new(),
            page_rows: None,
            page: 0,
            scroll_column: 0,
            frozen_columns: 0,
            frozen_rows: 0,
            cells: Vec::new(),
            cell_kinds: Vec::new(),
            cell_choices: Vec::new(),
            headers: Vec::new(),
            row_headers: Vec::new(),
            editing_cell: None,
            edit_buffer: String::new(),
            edit_caret: 0,
            preedit: String::new(),
            edit_popup: GridEditPopup::None,
            edit_calendar_year: 2024,
            edit_calendar_month: 1,
            edit_choice_index: None,
            edit_time_section: 0,
            editable: false,
            frame_revision: 0,
            frame_builds: 0,
            frame_cache: None,
            edit_requested: Signal1::new(),
            cell_edited: Signal1::new(),
            cell_clicked: Signal1::new(),
            cell_hovered: Signal1::new(),
            cell_unhovered: Signal1::new(),
            context_menu_requested: Signal1::new(),
            page_changed: Signal1::new(),
            header_clicked: Signal1::new(),
        }
    }

    // ── Row / Column accessors ─────────────────────────────

    /// Returns the number of rows.
    pub fn rows(&self) -> u32 {
        self.rows
    }
    /// Sets the number of rows (minimum 1). Triggers a redraw request.
    pub fn set_rows(&mut self, rows: u32) {
        let rows = rows.max(1);
        if self.rows == rows {
            return;
        }
        self.rows = rows;
        // The page is an index into pages of `page_rows` rows; a shorter matrix may not have
        // the page that was showing, which left the grid blank with no way to page back.
        let pages = self.page_count();
        let page = self.page.min(pages.saturating_sub(1));
        let page_moved = page != self.page;
        self.page = page;
        self.sync_cells();
        self.prune_cell_state();
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        if page_moved {
            self.page_changed.emit(page);
        }
        self.base.request_layout();
        self.base.request_redraw();
    }
    /// Returns the number of columns.
    pub fn columns(&self) -> u32 {
        self.columns
    }
    /// Sets the number of columns (minimum 1). Triggers a redraw request.
    pub fn set_columns(&mut self, columns: u32) {
        let columns = columns.max(1);
        if self.columns == columns {
            return;
        }
        self.columns = columns;
        self.sync_cells();
        self.prune_cell_state();
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        // `size_hint` is derived from the column count, so an auto-layout parent has to be asked to
        // re-run its layout rather than only to repaint the old rectangle.
        self.base.request_layout();
        self.base.request_redraw();
    }

    // ── Spacing ────────────────────────────────────────────

    /// Returns spacing between cells in pixels.
    pub fn spacing(&self) -> u32 {
        self.spacing
    }
    /// Sets spacing between cells in pixels. Triggers a redraw request.
    pub fn set_spacing(&mut self, spacing: u32) {
        if self.spacing == spacing {
            return;
        }
        self.spacing = spacing;
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        // The spacing is part of `size_hint` as well as of the painted cells.
        self.base.request_layout();
        self.base.request_redraw();
    }

    // ── Grid line color ────────────────────────────────────

    /// Returns the grid line color, `None` if lines are disabled, or `Some(None)` when the caller
    /// has not chosen one and the separator follows the theme.
    ///
    /// The outer option is the enabled/disabled question and the inner is "did the caller pick a
    /// colour". Collapsing the two is what made the old default indistinguishable from an explicit
    /// `#DCDCDC`.
    pub fn line_color(&self) -> Option<Option<Color>> {
        self.line_color
    }
    /// Sets the grid line color. Pass `None` to disable grid lines, or `Some(None)` to follow the
    /// theme's border colour.
    pub fn set_line_color(&mut self, color: Option<Option<Color>>) {
        if self.line_color == color {
            return;
        }
        self.line_color = color;
        self.base.request_redraw();
    }

    // ── Cell content ───────────────────────────────────────

    /// Returns the text of `(row, column)`, or an empty string outside the grid.
    pub fn cell_text(&self, row: u32, column: u32) -> &str {
        self.cells
            .get(row as usize)
            .and_then(|cells| cells.get(column as usize))
            .map(String::as_str)
            .unwrap_or("")
    }

    /// Sets the text of `(row, column)`.
    ///
    /// The backing store is grown to the grid's dimensions on demand, so a caller can fill
    /// cells in any order. An out-of-range address is refused rather than silently stored,
    /// because a cell that the control will never paint is not a model.
    pub fn set_cell_text(&mut self, row: u32, column: u32, text: impl Into<String>) -> bool {
        if row >= self.rows || column >= self.columns {
            return false;
        }
        self.ensure_cell_storage();
        self.cells[row as usize][column as usize] = text.into();
        self.base.request_redraw();
        true
    }

    /// Returns the content kind of `(row, column)`; out-of-range cells answer
    /// [`GridCellKind::Text`].
    pub fn cell_kind(&self, row: u32, column: u32) -> GridCellKind {
        self.cell_kinds
            .get(row as usize)
            .and_then(|cells| cells.get(column as usize))
            .copied()
            .unwrap_or_default()
    }

    /// Sets the content kind of `(row, column)`, choosing the alignment and editor.
    pub fn set_cell_kind(&mut self, row: u32, column: u32, kind: GridCellKind) -> bool {
        if row >= self.rows || column >= self.columns {
            return false;
        }
        self.ensure_cell_storage();
        self.cell_kinds[row as usize][column as usize] = kind;
        if self.editing_cell == Some((row, column)) {
            self.begin_edit_state(row, column);
        }
        self.base.request_redraw();
        true
    }

    /// Returns the combo-box choices of `(row, column)`; empty outside the grid or when unset.
    pub fn cell_choices(&self, row: u32, column: u32) -> &[String] {
        self.cell_choices
            .get(row as usize)
            .and_then(|cells| cells.get(column as usize))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Sets the combo-box choices of `(row, column)`.
    pub fn set_cell_choices(&mut self, row: u32, column: u32, choices: Vec<String>) -> bool {
        if row >= self.rows || column >= self.columns {
            return false;
        }
        self.ensure_cell_storage();
        self.cell_choices[row as usize][column as usize] = choices;
        if self.editing_cell == Some((row, column)) {
            self.begin_edit_state(row, column);
        }
        self.base.request_redraw();
        true
    }

    /// Returns the complete content property of `(row, column)`.
    pub fn cell_content(&self, row: u32, column: u32) -> Option<GridCellContent> {
        if row >= self.rows || column >= self.columns {
            return None;
        }
        Some(GridCellContent {
            kind: self.cell_kind(row, column),
            text: String::from(self.cell_text(row, column)),
            choices: self.cell_choices(row, column).to_vec(),
        })
    }

    /// Replaces the complete content property of `(row, column)`.
    pub fn set_cell_content(&mut self, row: u32, column: u32, content: GridCellContent) -> bool {
        if row >= self.rows || column >= self.columns {
            return false;
        }
        self.ensure_cell_storage();
        self.cells[row as usize][column as usize] = content.text;
        self.cell_kinds[row as usize][column as usize] = content.kind;
        self.cell_choices[row as usize][column as usize] = content.choices;
        if self.editing_cell == Some((row, column)) {
            self.begin_edit_state(row, column);
        }
        self.base.request_redraw();
        true
    }

    // ── Cell editing (SP-115) ──────────────────────────────

    /// Whether a double-click or Enter starts an in-place edit.
    pub fn is_editable(&self) -> bool {
        self.editable
    }

    /// Enables or disables in-place cell editing.
    ///
    /// Editing is off by default, so a grid that was a read-only layout guide stays one.
    pub fn set_editable(&mut self, editable: bool) {
        if self.editable == editable {
            return;
        }
        self.editable = editable;
        if !editable {
            self.cancel_edit();
        }
        self.base.request_redraw();
    }

    /// The cell being edited, if any.
    pub fn editing_cell(&self) -> Option<(u32, u32)> {
        self.editing_cell
    }

    /// Seeds the edit buffer and popup state for the cell's current content.
    fn begin_edit_state(&mut self, row: u32, column: u32) {
        self.edit_buffer = String::from(self.cell_text(row, column));
        self.edit_caret = self.edit_buffer.chars().count();
        self.preedit.clear();
        self.edit_popup = GridEditPopup::None;
        self.edit_choice_index = None;
        self.edit_time_section = 0;
        match self.cell_kind(row, column) {
            GridCellKind::Date => {
                let date = parse_date_text(&self.edit_buffer).unwrap_or((2024, 1, 1));
                self.edit_calendar_year = date.0;
                self.edit_calendar_month = date.1;
            }
            GridCellKind::DateTime => {
                let date = parse_datetime_text(&self.edit_buffer)
                    .map(|(date, _)| date)
                    .unwrap_or((2024, 1, 1));
                self.edit_calendar_year = date.0;
                self.edit_calendar_month = date.1;
            }
            GridCellKind::Choice => {
                if self.edit_buffer.is_empty() {
                    if let Some(first) = self.cell_choices(row, column).first() {
                        self.edit_buffer = first.clone();
                        self.edit_caret = self.edit_buffer.chars().count();
                    }
                }
                self.edit_choice_index = self
                    .cell_choices(row, column)
                    .iter()
                    .position(|choice| choice == &self.edit_buffer);
            }
            _ => {}
        }
    }

    /// Starts editing `(row, column)`, seeding the buffer with the cell's current text.
    ///
    /// Returns `false` when editing is disabled or the address is outside the grid.
    pub fn begin_edit(&mut self, row: u32, column: u32) -> bool {
        if !self.editable || row >= self.rows || column >= self.columns {
            return false;
        }
        if self.editing_cell == Some((row, column)) {
            return true;
        }
        self.editing_cell = Some((row, column));
        self.focused_cell = Some((row, column));
        self.begin_edit_state(row, column);
        self.edit_requested.emit((row, column));
        self.base.request_redraw();
        true
    }

    /// Commits the text being edited into its cell and emits `cell_edited`.
    ///
    /// Typed cells normalise their value on commit (numbers, dates and times become canonical;
    /// a choice must be one of the cell's options), and an invalid draft leaves the old value in
    /// place rather than corrupting the model.
    pub fn commit_edit(&mut self) -> bool {
        let Some((row, column)) = self.editing_cell.take() else {
            return false;
        };
        let kind = self.cell_kind(row, column);
        let previous = String::from(self.cell_text(row, column));
        let choices = self.cell_choices(row, column).to_vec();
        let text = normalize_cell_edit(kind, &self.edit_buffer, &previous, &choices);
        self.edit_buffer.clear();
        self.edit_caret = 0;
        self.preedit.clear();
        self.edit_popup = GridEditPopup::None;
        self.edit_choice_index = None;
        self.edit_time_section = 0;
        if row < self.rows && column < self.columns {
            self.set_cell_text(row, column, text.clone());
            self.cell_edited.emit((row, column, text));
        }
        self.base.request_redraw();
        true
    }

    /// Abandons the edit without writing anything.
    pub fn cancel_edit(&mut self) {
        if self.editing_cell.is_none() {
            return;
        }
        self.editing_cell = None;
        self.edit_buffer.clear();
        self.edit_caret = 0;
        self.preedit.clear();
        self.edit_popup = GridEditPopup::None;
        self.edit_choice_index = None;
        self.edit_time_section = 0;
        self.base.request_redraw();
    }

    /// The text in the active edit buffer.
    pub fn edit_text(&self) -> &str {
        &self.edit_buffer
    }

    fn invalidate_frame_cache(&mut self) {
        self.frame_revision = self.frame_revision.wrapping_add(1);
        self.frame_cache = None;
    }

    /// Rebuilds the frame tables when the model or the geometry has moved (SP-114).
    fn ensure_frame_tables(&mut self) {
        let geometry = self.base.geometry();
        if self.frame_cache.as_ref().is_some_and(|cache| {
            cache.revision == self.frame_revision && cache.geometry == geometry
        }) {
            return;
        }
        self.update_cell_dimensions();
        let spans = self
            .spans
            .iter()
            .map(|(row, column, row_span, column_span)| {
                ((*row, *column), (*row_span, *column_span))
            })
            .collect();
        let selected = self.selected_cells.iter().map(|cell| (*cell, ())).collect();
        let column_offsets = self.column_offsets();
        self.frame_builds = self.frame_builds.wrapping_add(1);
        self.frame_cache = Some(GridFrameTables {
            revision: self.frame_revision,
            geometry,
            spans,
            selected,
            column_offsets,
        });
    }

    /// The column headings, one per column.
    pub fn headers(&self) -> &[String] {
        &self.headers
    }

    /// Replaces the column headings.
    ///
    /// Headings reserve a band above the matrix; an empty list removes that band and
    /// restores the previous cell geometry.
    pub fn set_headers(&mut self, headers: Vec<String>) {
        if self.headers == headers {
            return;
        }
        self.headers = headers;
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// The row headings, one per row; empty means no heading column.
    pub fn row_headers(&self) -> &[String] {
        &self.row_headers
    }

    /// Replaces the row headings.
    ///
    /// A non-empty list reserves a leading band the same way the column headings reserve a top
    /// band, so a row's title cannot be mistaken for a cell's data. Passing an empty list restores
    /// the previous geometry, which is the historical picture (SP-115).
    pub fn set_row_headers(&mut self, headers: Vec<String>) {
        if self.row_headers == headers {
            return;
        }
        self.row_headers = headers;
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// The width of the row-heading column, or zero when no row headings are set.
    pub fn row_header_width(&self) -> u32 {
        if self.row_headers.is_empty() {
            0
        } else {
            GRID_ROW_HEADER_WIDTH.min(self.base.geometry().width)
        }
    }

    /// Grows or shrinks the per-cell text, kind and choice stores to the matrix dimensions.
    fn ensure_cell_storage(&mut self) {
        let rows = self.rows as usize;
        let columns = self.columns as usize;
        self.cells.resize_with(rows, || vec![String::new(); columns]);
        for cells in &mut self.cells {
            cells.resize_with(columns, String::new);
        }
        self.cell_kinds.resize_with(rows, || vec![GridCellKind::Text; columns]);
        for kinds in &mut self.cell_kinds {
            kinds.resize_with(columns, || GridCellKind::Text);
        }
        self.cell_choices.resize_with(rows, || vec![Vec::new(); columns]);
        for choices in &mut self.cell_choices {
            choices.resize_with(columns, Vec::new);
        }
    }

    fn sync_cells(&mut self) {
        self.ensure_cell_storage();
    }

    /// Drops every cell reference that no longer names a cell after the matrix shrinks.
    ///
    /// The selection, focus, hover and edit target are indices into the grid. Resizing the model
    /// without pruning them left `selected_cells()` naming a cell that `set_cell_text` rejects
    /// with `OutOfRange`, and left the focus ring and hover wash pointing outside the matrix.
    fn prune_cell_state(&mut self) {
        let (rows, columns) = (self.rows, self.columns);
        let in_range = |cell: &(u32, u32)| cell.0 < rows && cell.1 < columns;

        self.selected_cells.retain(|cell| cell.0 < rows && cell.1 < columns);
        // Focus is relocated rather than cleared: the grid is never smaller than 1x1, so a
        // keyboard user still has a stop, and clamping is the same rule the arrow keys use.
        self.focused_cell =
            self.focused_cell.map(|(row, column)| (row.min(rows - 1), column.min(columns - 1)));
        // Hover is cleared: the pointer has not moved, so it is no longer over the old cell.
        if self.hovered_cell.is_some_and(|cell| !in_range(&cell)) {
            self.hovered_cell = None;
        }
        // An edit target that disappeared has nothing to write back to, so the edit is dropped
        // along with its buffer.
        if self.editing_cell.is_some_and(|cell| !in_range(&cell)) {
            self.editing_cell = None;
            self.edit_buffer.clear();
            self.edit_caret = 0;
            self.preedit.clear();
            self.edit_popup = GridEditPopup::None;
            self.edit_choice_index = None;
        }
    }

    /// The band the matrix itself occupies, below the heading row when one is present and right of
    /// the row-heading column when one is present.
    fn body_rect(&self) -> Rect {
        let rect = self.base.geometry();
        let header = if self.headers.is_empty() { 0 } else { GRID_HEADER_HEIGHT.min(rect.height) };
        let row_header = self.row_header_width();
        Rect::new(
            rect.x + row_header as i32,
            rect.y + header as i32,
            rect.width.saturating_sub(row_header),
            rect.height.saturating_sub(header),
        )
    }

    /// Whether `pos` lands in the column-heading band.
    fn hit_header(&self, pos: Point) -> bool {
        let rect = self.base.geometry();
        let body = self.body_rect();
        body.y > rect.y
            && pos.y >= rect.y
            && pos.y < body.y
            && pos.x >= body.x
            && pos.x < rect.x + rect.width as i32
    }

    // ── Cell info ──────────────────────────────────────────

    /// Returns the cached cell width computed during the last draw.
    pub fn cell_width(&self) -> u32 {
        self.cell_width
    }
    /// Returns the cached cell height computed during the last draw.
    pub fn cell_height(&self) -> u32 {
        self.cell_height
    }

    /// Returns the cell row for a given y-coordinate, or `None` if outside.
    fn cell_at_y(&self, y: i32) -> Option<u32> {
        let rect = self.body_rect();
        if y < rect.y || y >= rect.y + rect.height as i32 {
            return None;
        }
        if self.rows == 0 || self.cell_height == 0 {
            return None;
        }
        let local_y = (y - rect.y) as u32;
        let step = (self.cell_height + self.spacing).max(1);
        // Slot → row rather than `first_row() + slot`: a frozen band occupies the leading slots
        // (SP-115). With nothing frozen the two rules agree.
        self.row_at_slot(local_y / step)
    }

    /// Returns the cell column for a given x-coordinate, or `None` if outside.
    fn cell_at_x(&self, x: i32) -> Option<u32> {
        let rect = self.body_rect();
        if x < rect.x || x >= rect.x + rect.width as i32 {
            return None;
        }
        if self.columns == 0 || self.cell_width == 0 {
            return None;
        }
        // Per-column widths mean the column is no longer `local_x / step`; the walk is over the
        // column count, not over the cells, so it stays bounded by the grid's shape. The pinned
        // band is tested first because its columns are painted at their natural offsets while a
        // scrolling column may be shifted past them (SP-115).
        //
        // The walk applies the scroll shift on the fly rather than building the painted-offset
        // vector: this runs on every pointer motion, and an allocation per hover event is exactly
        // the kind of per-frame cost the cached frame tables exist to avoid.
        let frozen = self.frozen_column_count();
        let first = self.first_scrolling_column();
        let shift = if self.scrolls_columns() {
            self.raw_column_offset(frozen) - self.raw_column_offset(first)
        } else {
            0
        };
        let right = rect.x + rect.width as i32;
        let mut natural = 0i32;
        for column in 0..self.columns {
            // A column inside the frozen band keeps its natural offset; one at or past the scroll
            // position is shifted left; one between them is not painted at all.
            if column < frozen || column >= first {
                let left = rect.x + if column < frozen { natural } else { natural + shift };
                if left >= right {
                    break;
                }
                let width = self.column_width(column) as i32;
                if x >= left && x < left + width {
                    return Some(column);
                }
            }
            natural += self.column_width(column) as i32 + self.spacing as i32;
        }
        None
    }

    /// The painted width of column `column`: its configured width, or the computed share.
    pub fn column_width(&self, column: u32) -> u32 {
        self.column_widths.get(column as usize).copied().flatten().unwrap_or(self.cell_width).max(1)
    }

    /// Sets one column's width; `None` restores the computed share (SP-69).
    pub fn set_column_width(&mut self, column: u32, width: Option<u32>) -> bool {
        if column >= self.columns {
            return false;
        }
        if self.column_widths.len() <= column as usize {
            self.column_widths.resize(column as usize + 1, None);
        }
        self.column_widths[column as usize] = width.map(|width| width.max(1));
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        self.base.request_layout();
        self.base.request_redraw();
        true
    }

    /// Replaces the whole per-column width list.
    pub fn set_column_widths(&mut self, widths: Vec<Option<u32>>) {
        if self.column_widths == widths {
            return;
        }
        self.column_widths = widths;
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// The painted x offset of column `column` from the body's left edge, spacing included.
    ///
    /// A pinned column keeps its natural offset; a scrolling column is shifted left by the width of
    /// the columns the view scrolled past (SP-115). With nothing frozen and no scroll the rules
    /// agree with the natural offset, so an unconfigured grid is unchanged.
    fn column_offset(&self, column: u32) -> i32 {
        if !self.scrolls_columns() {
            return self.raw_column_offset(column);
        }
        let frozen = self.frozen_column_count();
        if column < frozen {
            return self.raw_column_offset(column);
        }
        let first = self.first_scrolling_column();
        self.raw_column_offset(frozen) + self.raw_column_offset(column)
            - self.raw_column_offset(first)
    }

    /// The natural x offset of column `column`, ignoring the frozen band and the scroll position.
    fn raw_column_offset(&self, column: u32) -> i32 {
        let mut offset = 0i32;
        for index in 0..column {
            offset += self.column_width(index) as i32 + self.spacing as i32;
        }
        offset
    }

    /// Every column's painted offset from the body's left edge, so a frame builds it once.
    fn column_offsets(&self) -> Vec<i32> {
        let mut raw = Vec::with_capacity(self.columns as usize);
        let mut offset = 0i32;
        for column in 0..self.columns {
            raw.push(offset);
            offset += self.column_width(column) as i32 + self.spacing as i32;
        }
        if !self.scrolls_columns() {
            return raw;
        }
        let frozen = self.frozen_column_count() as usize;
        let first = self.first_scrolling_column() as usize;
        let frozen_offset = raw.get(frozen).copied().unwrap_or(offset);
        let first_offset = raw.get(first).copied().unwrap_or(offset);
        raw.iter()
            .enumerate()
            .map(
                |(index, value)| {
                    if index < frozen {
                        *value
                    } else {
                        frozen_offset + *value - first_offset
                    }
                },
            )
            .collect()
    }

    /// Returns the cell position `(row, col)` for a given point, or `None`.
    pub fn cell_at(&self, point: Point) -> Option<(u32, u32)> {
        let row = self.cell_at_y(point.y)?;
        let col = self.cell_at_x(point.x)?;
        Some((row, col))
    }

    /// Returns the bounding rectangle of a specific cell, including any span.
    pub fn cell_rect(&self, row: u32, col: u32) -> Option<Rect> {
        self.cell_rect_in(row, col, None, None)
    }

    /// [`Self::cell_rect`], reading spans from a table the caller already built.
    ///
    /// The paint builds the span table once per frame instead of letting every cell run a linear
    /// scan of the whole span list, which made a spanned grid `O(cells × spans)` (SP-P74). The
    /// column offsets follow the same rule: one vector per frame rather than a cumulative walk per
    /// cell.
    fn cell_rect_in(
        &self,
        row: u32,
        col: u32,
        spans: Option<&crate::compat::HashMap<(u32, u32), (u32, u32)>>,
        offsets: Option<&[i32]>,
    ) -> Option<Rect> {
        if row >= self.rows || col >= self.columns {
            return None;
        }
        let rect = self.body_rect();
        // Slot → y rather than `row - first_row()`: the pinned band owns the leading slots
        // (SP-115). With nothing frozen the two rules agree.
        let slot = self.row_slot(row)?;
        // A column the view scrolled past is not painted, so it has no rectangle. Pinned columns
        // are never in that range.
        if col >= self.frozen_column_count() && col < self.first_scrolling_column() {
            return None;
        }
        let (row_span, column_span) = match spans {
            Some(spans) => spans.get(&(row, col)).copied().unwrap_or((1, 1)),
            None => self.cell_span(row, col),
        };
        let x = rect.x
            + match offsets {
                Some(offsets) => offsets.get(col as usize).copied().unwrap_or(0),
                None => self.column_offset(col),
            };
        let y = rect.y + (slot * (self.cell_height + self.spacing)) as i32;
        // A spanning cell covers its columns' widths plus the gaps it crosses.
        let width: u32 = (0..column_span)
            .map(|index| self.column_width(col + index))
            .sum::<u32>()
            .saturating_add(self.spacing.saturating_mul(column_span.saturating_sub(1)));
        let height = self.cell_height.saturating_mul(row_span)
            + self.spacing.saturating_mul(row_span.saturating_sub(1));
        Some(Rect::new(x, y, width.max(1), height))
    }

    /// Sets the span of a cell.
    ///
    /// A span of `(1, 1)` is an ordinary cell and removes the entry. The span is clipped to
    /// the grid so it can never address a cell that does not exist.
    pub fn set_cell_span(
        &mut self,
        row: u32,
        column: u32,
        row_span: u32,
        column_span: u32,
    ) -> bool {
        if row >= self.rows || column >= self.columns {
            return false;
        }
        let row_span = row_span.max(1).min(self.rows - row);
        let column_span = column_span.max(1).min(self.columns - column);
        self.spans.retain(|(r, c, _, _)| *r != row || *c != column);
        if row_span > 1 || column_span > 1 {
            self.spans.push((row, column, row_span, column_span));
        }
        self.invalidate_frame_cache();
        self.base.request_redraw();
        true
    }

    /// Returns the span of a cell as `(row_span, column_span)`; an ordinary cell answers `(1, 1)`.
    pub fn cell_span(&self, row: u32, column: u32) -> (u32, u32) {
        self.spans
            .iter()
            .find(|(r, c, _, _)| *r == row && *c == column)
            .map_or((1, 1), |(_, _, row_span, column_span)| (*row_span, *column_span))
    }

    /// Enables or disables multi-cell selection.
    pub fn set_multi_select(&mut self, multi: bool) {
        if self.multi_select == multi {
            return;
        }
        self.multi_select = multi;
        if !multi && self.selected_cells.len() > 1 {
            let keep = self.selected_cells[0];
            self.selected_cells.clear();
            self.selected_cells.push(keep);
        }
        self.invalidate_frame_cache();
        self.base.request_redraw();
    }

    /// Returns whether multi-cell selection is enabled.
    pub fn multi_select(&self) -> bool {
        self.multi_select
    }

    /// Returns the selected cells in selection order.
    pub fn selected_cells(&self) -> &[(u32, u32)] {
        &self.selected_cells
    }

    /// Toggles `cell` in the selection, replacing it when multi-select is off.
    pub fn select_cell(&mut self, cell: (u32, u32)) {
        if cell.0 >= self.rows || cell.1 >= self.columns {
            return;
        }
        if self.multi_select {
            if let Some(index) = self.selected_cells.iter().position(|selected| *selected == cell) {
                self.selected_cells.remove(index);
            } else {
                self.selected_cells.push(cell);
            }
        } else {
            self.selected_cells.clear();
            self.selected_cells.push(cell);
        }
        self.focused_cell = Some(cell);
        // The same page follow-through as the arrow keys: a selection that lands on another page
        // must take the page with it (SP-68).
        if let Some(page_rows) = self.page_rows {
            if let Some(page) = cell.0.checked_div(page_rows) {
                if page != self.page {
                    self.set_page(page);
                }
            }
        }
        self.invalidate_frame_cache();
        self.base.request_redraw();
    }

    /// Clears the selection.
    pub fn clear_selection(&mut self) {
        if self.selected_cells.is_empty() {
            return;
        }
        self.selected_cells.clear();
        self.invalidate_frame_cache();
        self.base.request_redraw();
    }

    /// Enables paging with `rows_per_page` rows per page.
    pub fn set_page_rows(&mut self, rows_per_page: Option<u32>) {
        let rows_per_page = rows_per_page.map(|rows| rows.max(1));
        if self.page_rows == rows_per_page {
            return;
        }
        self.page_rows = rows_per_page;
        let previous_page = self.page;
        self.page = 0;
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        // `set_page` publishes a page change; resetting the page here is the same observable
        // change (paging was enabled/disabled or re-sized), and a host mirroring it must hear it.
        if previous_page != 0 {
            self.page_changed.emit(0);
        }
        self.base.request_redraw();
    }

    /// Returns the rows shown per page, if paging is enabled.
    pub fn page_rows(&self) -> Option<u32> {
        self.page_rows
    }

    /// Returns the current page index.
    pub fn page(&self) -> u32 {
        self.page
    }

    /// Sets the current page, clamped to the available pages.
    pub fn set_page(&mut self, page: u32) {
        let pages = self.page_count();
        let page = page.min(pages.saturating_sub(1));
        if self.page == page {
            return;
        }
        self.page = page;
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        self.page_changed.emit(page);
        self.base.request_redraw();
    }

    /// Returns how many pages the grid has.
    pub fn page_count(&self) -> u32 {
        match self.page_rows {
            Some(rows) if rows > 0 => self.rows.div_ceil(rows).max(1),
            _ => 1,
        }
    }

    /// The first row drawn on the current page.
    fn first_row(&self) -> u32 {
        self.page.saturating_mul(self.page_rows.unwrap_or(0))
    }

    /// The number of rows drawn on the current page.
    fn visible_rows(&self) -> u32 {
        match self.page_rows {
            Some(rows) => rows.min(self.rows.saturating_sub(self.first_row())),
            None => self.rows,
        }
    }

    // ── Frozen bands and horizontal scroll (SP-115) ────────

    /// The number of leading columns that are actually pinned (bounded by the column count).
    fn frozen_column_count(&self) -> u32 {
        self.frozen_columns.min(self.columns)
    }

    /// The number of leading rows that are actually pinned (bounded by the row count).
    fn frozen_row_count(&self) -> u32 {
        self.frozen_rows.min(self.rows)
    }

    /// The first column painted in the scrolling band.
    ///
    /// A scroll position inside the frozen band is meaningless -- those columns are always
    /// visible -- so the value is raised to the frozen count. `0` when nothing is frozen and no
    /// scroll was requested, which is the historical first column.
    fn first_scrolling_column(&self) -> u32 {
        self.scroll_column.max(self.frozen_column_count()).min(self.columns)
    }

    /// The first row painted in the scrolling band.
    ///
    /// A frozen row is pinned, so the scrolling window starts past it as well as past the current
    /// page's first row. `0` when nothing is frozen, which is the historical first row.
    fn first_scrolling_row(&self) -> u32 {
        self.first_row().max(self.frozen_row_count())
    }

    /// Whether the column band is split into a frozen and a scrolling part.
    ///
    /// When it is not, every column keeps being painted, exactly as before SP-115. When it is,
    /// the paint stops at the body's right edge instead of painting columns the view cannot show.
    fn scrolls_columns(&self) -> bool {
        self.scroll_column > 0 || self.frozen_columns > 0
    }

    /// The row painted in `slot` of the body, or `None` when that slot is empty.
    ///
    /// Slot 0 is the top of the body. The first `frozen_rows` slots hold the pinned rows and the
    /// rest hold the scrolling window. With no frozen rows this is `first_row() + slot`, the
    /// historical mapping, so an unconfigured grid is bit-for-bit unchanged.
    fn row_at_slot(&self, slot: u32) -> Option<u32> {
        if slot >= self.visible_rows() {
            return None;
        }
        let frozen = self.frozen_row_count();
        if slot < frozen {
            return Some(slot);
        }
        let row = self.first_scrolling_row() + (slot - frozen);
        let end = self.first_row().saturating_add(self.visible_rows());
        (row < end).then_some(row)
    }

    /// The slot a row is painted in, or `None` when the row is outside the visible window.
    ///
    /// The inverse of [`Self::row_at_slot`]. A row inside the frozen band but not pinned (only
    /// reachable when paging and freezing are combined) is not painted at all.
    fn row_slot(&self, row: u32) -> Option<u32> {
        if row >= self.rows {
            return None;
        }
        let frozen = self.frozen_row_count();
        if row < frozen {
            return Some(row);
        }
        let first_scrolling = self.first_scrolling_row();
        if row < first_scrolling {
            return None;
        }
        let slot = frozen + (row - first_scrolling);
        (slot < self.visible_rows()).then_some(slot)
    }

    /// The first column shown in the scrolling band.
    pub fn scroll_column(&self) -> u32 {
        self.scroll_column
    }

    /// Scrolls the column band so `column` is its first column.
    ///
    /// Frozen columns stay pinned, so a position inside the frozen band is raised to the frozen
    /// count. Returns `false` when the column does not exist.
    pub fn set_scroll_column(&mut self, column: u32) -> bool {
        if column >= self.columns {
            return false;
        }
        if self.scroll_column == column {
            return true;
        }
        self.scroll_column = column;
        self.invalidate_frame_cache();
        self.base.request_redraw();
        true
    }

    /// The number of leading columns pinned to the left of the body.
    pub fn frozen_columns(&self) -> u32 {
        self.frozen_columns
    }

    /// Pins the first `columns` columns to the left of the body; `0` restores the historical grid.
    ///
    /// The pinned columns keep their painted width, so the scrolling columns share what the body
    /// has left after them rather than being squeezed by them.
    pub fn set_frozen_columns(&mut self, columns: u32) {
        let columns = columns.min(self.columns);
        if self.frozen_columns == columns {
            return;
        }
        self.frozen_columns = columns;
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// The number of leading rows pinned to the top of the body.
    pub fn frozen_rows(&self) -> u32 {
        self.frozen_rows
    }

    /// Pins the first `rows` rows to the top of the body; `0` restores the historical grid.
    ///
    /// A pinned row keeps its slot regardless of which page is shown, and the scrolling band below
    /// it starts at the first row past both the page's first row and the frozen band. Combining
    /// freezing with paging therefore shows `page_rows - frozen_rows` scrolling rows on page 0.
    pub fn set_frozen_rows(&mut self, rows: u32) {
        let rows = rows.min(self.rows);
        if self.frozen_rows == rows {
            return;
        }
        self.frozen_rows = rows;
        self.invalidate_frame_cache();
        self.base.request_redraw();
    }

    // ── Recalculate cell dimensions ────────────────────────
    fn update_cell_dimensions(&mut self) {
        let rect = self.body_rect();
        let cols = self.columns.max(1);
        // The matrix is divided over the rows **drawn on this page**, not over every row in
        // the model. Dividing by `rows` made a paged grid occupy only its first `page_rows`
        // rows' worth of the control, leaving the rest of the rectangle empty.
        let rows = self.visible_rows().max(1);
        let total_spacing_h = self.spacing.saturating_mul(rows.saturating_sub(1));
        self.cell_height = (rect.height.saturating_sub(total_spacing_h)) / rows;
        // Columns with an explicit width take it out of the pool first; the remaining ones share
        // what is left, so setting one column never squeezes the grid past its own width (SP-69).
        //
        // A frozen column is part of the pinned band, so it never competes for the scrolling
        // band's share: its explicit width (or the computed one) is taken out of the pool and the
        // scrolling columns divide the rest (SP-115). With nothing frozen this is the same sum as
        // before.
        let frozen = self.frozen_column_count();
        let mut fixed = 0u32;
        let mut auto = 0u32;
        for column in frozen..cols {
            match self.column_widths.get(column as usize).copied().flatten() {
                Some(width) => fixed = fixed.saturating_add(width.max(1)),
                None => auto += 1,
            }
        }
        let frozen_explicit: u32 = (0..frozen)
            .filter_map(|column| self.column_widths.get(column as usize).copied().flatten())
            .map(|width| width.max(1))
            .sum();
        let total_spacing_w =
            self.spacing.saturating_mul(cols.saturating_sub(frozen).saturating_sub(1));
        let frozen_spacing = self.spacing.saturating_mul(frozen);
        let free = rect
            .width
            .saturating_sub(total_spacing_w)
            .saturating_sub(frozen_spacing)
            .saturating_sub(frozen_explicit)
            .saturating_sub(fixed);
        let divisor = if auto == 0 { cols.saturating_sub(frozen) } else { auto };
        self.cell_width = free.checked_div(divisor.max(1)).unwrap_or(0).max(1);
    }
}

// ── Widget trait ──────────────────────────────────────────

impl Widget for GridWidget {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn set_geometry(&mut self, geometry: Rect) {
        self.base.set_geometry(geometry);
        self.update_cell_dimensions();
        self.invalidate_frame_cache();
    }

    /// Returns a size hint proportional to rows x columns.
    fn size_hint(&self) -> Size {
        // Each cell at least one `GRID_CELL_SIZE` square, times row/col count, plus spacing.
        let cell = crate::widget::metrics::dimensions::GRID_CELL_SIZE;
        let floor = crate::widget::metrics::dimensions::GRID_DEFAULT_FLOOR;
        let w = self.columns * cell + self.spacing.saturating_mul(self.columns.saturating_sub(1));
        let h = self.rows * cell + self.spacing.saturating_mul(self.rows.saturating_sub(1));
        Size::new(w.max(floor), h.max(floor))
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    /// Resolves a published event name to the control's own signal.
    ///
    /// # Why this is explicit
    ///
    /// `connect_event` validates a name against the capability table and registers a hub slot; only
    /// `event_signal_dyn` joins that name to the signal the control actually **emits**. Without an
    /// arm a published name is valid and inert, which is the silent failure
    /// `tools/check_event_signal_dyn.sh` exists to make impossible: the arm set is compared against
    /// the capability's published names, so the two cannot drift.
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        match name {
            "cell_clicked" => {
                Some(EventSignalRef::mapped("cell_clicked", &self.cell_clicked, |v| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                    ])
                }))
            }
            "cell_hovered" => {
                Some(EventSignalRef::mapped("cell_hovered", &self.cell_hovered, |v| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                    ])
                }))
            }
            "cell_unhovered" => {
                Some(EventSignalRef::mapped("cell_unhovered", &self.cell_unhovered, |v| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                    ])
                }))
            }
            "context_menu_requested" => Some(EventSignalRef::mapped(
                "context_menu_requested",
                &self.context_menu_requested,
                |v| {
                    crate::widget::capability::CapabilityValue::Tuple(crate::compat::Vec::from([
                        crate::widget::capability::CapabilityValue::Int(v.0 as i64),
                        crate::widget::capability::CapabilityValue::Int(v.1 as i64),
                    ]))
                },
            )),
            "page_changed" => {
                Some(EventSignalRef::mapped("page_changed", &self.page_changed, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "header_clicked" => {
                Some(EventSignalRef::mapped("header_clicked", &self.header_clicked, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "cell_edited" => {
                Some(EventSignalRef::mapped("cell_edited", &self.cell_edited, |v| {
                    // The declared shape is `Mixed`, so the payload arrives as the
                    // (row, column, text) tuple rather than its `Debug` spelling.
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                        CapabilityValue::String(v.2.clone()),
                    ])
                }))
            }
            "edit_requested" => {
                Some(EventSignalRef::mapped("edit_requested", &self.edit_requested, |v| {
                    // The declared shape is `Tuple2` of `UInt`, so the payload arrives as the
                    // (row, column) pair rather than its `Debug` spelling.
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::UInt(v.0 as u64),
                        CapabilityValue::UInt(v.1 as u64),
                    ])
                }))
            }
            _ => None,
        }
    }
}

/// `GridWidget`'s property contract, published under the `Grid` kind.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch, including
/// the `Null` handling of `line_color` and the `TypeMismatch` an unparsable hex
/// colour produced.
impl WidgetProperties for GridWidget {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "rows" => Ok(CapabilityValue::UInt(self.rows() as u64)),
            "columns" => Ok(CapabilityValue::UInt(self.columns() as u64)),
            "spacing" => Ok(CapabilityValue::UInt(self.spacing() as u64)),
            "line_color" => Ok(match self.line_color() {
                // No lines at all: the property reports null, which is the documented spelling for
                // "disabled".
                None => CapabilityValue::Null,
                // "Follow the theme": there is no caller-chosen colour to report, so this is null
                // as well. Reporting a concrete hex here was the old defect -- it made "unset"
                // read back as a specific colour a caller could then fail to reproduce.
                Some(None) => CapabilityValue::Null,
                Some(Some(color)) => CapabilityValue::String(color.to_hex_rgba()),
            }),
            "cell_width" => Ok(CapabilityValue::UInt(self.cell_width() as u64)),
            "cell_height" => Ok(CapabilityValue::UInt(self.cell_height() as u64)),
            "selected_cell" => Ok(match self.selected_cells.first().copied() {
                Some((row, column)) => CapabilityValue::UInt(
                    u64::from(row) * u64::from(self.columns.max(1)) + u64::from(column),
                ),
                None => CapabilityValue::Null,
            }),
            "selected_count" => Ok(CapabilityValue::UInt(self.selected_cells.len() as u64)),
            "page" => Ok(CapabilityValue::UInt(u64::from(self.page))),
            "page_count" => Ok(CapabilityValue::UInt(u64::from(self.page_count()))),
            "headers" => Ok(CapabilityValue::Tuple(
                self.headers.iter().cloned().map(CapabilityValue::String).collect(),
            )),
            "row_headers" => Ok(CapabilityValue::Tuple(
                self.row_headers.iter().cloned().map(CapabilityValue::String).collect(),
            )),
            "editable" => Ok(CapabilityValue::Bool(self.is_editable())),
            "frozen_columns" => Ok(CapabilityValue::UInt(self.frozen_columns() as u64)),
            "frozen_rows" => Ok(CapabilityValue::UInt(self.frozen_rows() as u64)),
            "multi_select" => Ok(CapabilityValue::Bool(self.multi_select())),
            "scroll_column" => Ok(CapabilityValue::UInt(self.scroll_column() as u64)),
            "cells" => {
                let mut records = Vec::with_capacity((self.rows * self.columns) as usize);
                for row in 0..self.rows {
                    for column in 0..self.columns {
                        let content = self.cell_content(row, column).unwrap_or_default();
                        records.push(grid_cell_record(row, column, &content));
                    }
                }
                Ok(CapabilityValue::Records(crate::widget::capability::RecordList::from_items(
                    &GRID_CELL_SCHEMA,
                    records,
                )))
            }
            "page_rows" => Ok(match self.page_rows() { Some(rows) => CapabilityValue::UInt(rows as u64), None => CapabilityValue::Null }),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "rows" => {
                self.set_rows(expect_u32(value)?);
                Ok(())
            }
            "columns" => {
                self.set_columns(expect_u32(value)?);
                Ok(())
            }
            "spacing" => {
                self.set_spacing(expect_u32(value)?);
                Ok(())
            }
            "line_color" => {
                match value {
                    CapabilityValue::Null => self.set_line_color(None),
                    CapabilityValue::String(raw) => {
                        let Some(color) = crate::core::Color::parse_hex(&raw) else {
                            return Err(CapabilityAccessError::TypeMismatch);
                        };
                        self.set_line_color(Some(Some(color)));
                    }
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                }
                Ok(())
            }
            // Cell extents are recomputed from the geometry and the row/column
            // counts, so they are derived reads rather than assignments.
            "cell_width" | "cell_height" | "selected_count" => {
                Err(CapabilityAccessError::ReadOnlyProperty)
            }
            "selected_cell" => {
                match value {
                    CapabilityValue::Null => self.clear_selection(),
                    CapabilityValue::UInt(index) => {
                        let columns = self.columns.max(1);
                        let row = (index / u64::from(columns)) as u32;
                        let column = (index % u64::from(columns)) as u32;
                        if row >= self.rows || column >= self.columns {
                            return Err(CapabilityAccessError::OutOfRange);
                        }
                        self.select_cell((row, column));
                    }
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                }
                Ok(())
            }
            "page" => {
                let CapabilityValue::UInt(page) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let page = u32::try_from(page).map_err(|_| CapabilityAccessError::OutOfRange)?;
                if page >= self.page_count() {
                    return Err(CapabilityAccessError::OutOfRange);
                }
                self.set_page(page);
                Ok(())
            }
            "headers" => {
                self.set_headers(expect_string_list(value)?);
                Ok(())
            }
            "row_headers" => {
                self.set_row_headers(expect_string_list(value)?);
                Ok(())
            }
            "editable" => {
                let CapabilityValue::Bool(editable) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_editable(editable);
                Ok(())
            }
            "page_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            "frozen_columns" => {
                self.set_frozen_columns(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "frozen_rows" => {
                self.set_frozen_rows(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "multi_select" => {
                self.set_multi_select(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "scroll_column" => {
                self.set_scroll_column(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "cells" => {
                let CapabilityValue::Records(list) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                list.validate_against(&GRID_CELL_SCHEMA).map_err(|violation| {
                    CapabilityAccessError::ConstraintViolation {
                        reason: crate::compat::format!(
                            "the `cells` list must match GRID_CELL_SCHEMA: {violation}"
                        ),
                        property: crate::compat::String::from("cells"),
                    }
                })?;
                // Parse and check the whole list before touching live storage so a refused write
                // cannot leave a half-replaced grid behind.
                let mut parsed = Vec::with_capacity(list.len());
                let mut seen: Vec<(u32, u32)> = Vec::with_capacity(list.len());
                for record in list.items() {
                    let ((row, column), content) = grid_cell_from_record(record)?;
                    if row >= self.rows || column >= self.columns {
                        return Err(CapabilityAccessError::OutOfRange);
                    }
                    if seen.contains(&(row, column)) {
                        return Err(CapabilityAccessError::ConstraintViolation {
                            reason: crate::compat::format!(
                                "cell ({row}, {column}) appears more than once in `cells`; each (row, column) address must be used at most once"
                            ),
                            property: crate::compat::String::from("cells"),
                        });
                    }
                    seen.push((row, column));
                    parsed.push((row, column, content));
                }
                self.ensure_cell_storage();
                for row in 0..self.rows as usize {
                    for column in 0..self.columns as usize {
                        self.cells[row][column].clear();
                        self.cell_kinds[row][column] = GridCellKind::Text;
                        self.cell_choices[row][column].clear();
                    }
                }
                for (row, column, content) in parsed {
                    self.cells[row as usize][column as usize] = content.text;
                    self.cell_kinds[row as usize][column as usize] = content.kind;
                    self.cell_choices[row as usize][column as usize] = content.choices;
                }
                if let Some((row, column)) = self.editing_cell {
                    self.begin_edit_state(row, column);
                }
                self.base.request_redraw();
                Ok(())
            }
            "page_rows" => {
                match value {
                    CapabilityValue::Null => self.set_page_rows(None),
                    other => self.set_page_rows(Some(crate::widget::capability::coercion::expect_u32(other)?)),
                }
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "rows",
            "columns",
            "spacing",
            "line_color",
            "cell_width",
            "cell_height",
            "selected_cell",
            "selected_count",
            "page",
            "page_count",
            "headers",
            "row_headers",
            "editable",
            "frozen_columns",
            "frozen_rows",
            "multi_select",
            "scroll_column",
            "cells",
            "page_rows",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `grid` publishes.
    ///
    /// The grid addresses cells by *hover*, not by a stored selection, so
    /// `select_cell` and `clear_selection` are names this control publishes through
    /// the shared `GridLayout` schema but cannot itself perform; they are reported as
    /// [`CapabilityAccessError::UnsupportedOnWidget`]. Note that the dispatcher
    /// already folds the trait default's `UnknownCommand` into exactly that error
    /// before the caller sees it, so the two spellings differ only in intent here.
    ///
    /// # Why the `set_*` arm
    ///
    /// `set_rows` / `set_columns` / `set_spacing` / `set_line_color` are published by
    /// this capability and are payload-carrying writes. An earlier revision answered
    /// them with `UnknownCommand`, which was a bug rather than a policy: the trait
    /// default deliberately accepts a bare `set_foo` as "needs its value", and a
    /// hand-written override that named only the non-`set_` commands silently
    /// contradicted it. `set_spacing` in particular slips past the default's
    /// `is_ascii_lowercase` prefix test, so `set_` names are matched here as a class
    /// instead of being enumerated one by one.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear_selection" => {
                self.clear_selection();
                Ok(())
            }
            _ => self.default_command(name),
        }
    }
}

impl GridWidget {
    /// Paints the active cell's inserted text, caret and IME preedit inside `area`.
    fn draw_editor_text(&self, context: &mut RenderContext, area: Rect, font: &Font, ink: Color) {
        let inset = 3u32.min(area.width / 2);
        let text_rect = Rect::new(
            area.x + inset as i32,
            area.y,
            area.width.saturating_sub(inset * 2).max(1),
            area.height,
        );
        context.draw_text_line_ellipsis(
            text_rect,
            &self.edit_buffer,
            font,
            ink,
            HorizontalAlignment::Left,
        );
        let caret_byte =
            crate::widget::text_utils::byte_index_of_char(&self.edit_buffer, self.edit_caret);
        let caret_x = area.x
            + inset as i32
            + context.measure_text(&self.edit_buffer[..caret_byte], font).width as i32;
        if !self.preedit.is_empty() {
            let preedit_x = caret_x.min(area.x + area.width as i32 - 1);
            context.draw_text(
                Point::new(preedit_x + 1, area.y + 2),
                &self.preedit,
                font,
                ink,
                HorizontalAlignment::Left,
            );
            let preedit_width = context.measure_text(&self.preedit, font).width as i32;
            let underline_y = area.y + area.height as i32 - 3;
            context.draw_line(
                Point::new(preedit_x + 1, underline_y),
                Point::new(preedit_x + 1 + preedit_width, underline_y),
                ink,
            );
        }
        context.fill_rect(
            Rect::new(
                caret_x.min(area.x + area.width as i32 - 1),
                area.y + 2,
                1,
                area.height.saturating_sub(4).max(1),
            ),
            ink,
        );
    }

    fn draw_spin_chevrons(context: &mut RenderContext, up: Rect, down: Rect, ink: Color) {
        let draw_triangle = |context: &mut RenderContext, rect: Rect, pointing_up: bool| {
            if rect.width < 5 || rect.height < 4 {
                return;
            }
            let cx = rect.x + rect.width as i32 / 2;
            let cy = rect.y + rect.height as i32 / 2;
            let half_w = (rect.width as i32 / 4).clamp(2, 4);
            let half_h = (rect.height as i32 / 4).clamp(1, 3);
            let points = if pointing_up {
                [
                    Point::new(cx, cy - half_h),
                    Point::new(cx - half_w, cy + half_h),
                    Point::new(cx + half_w, cy + half_h),
                ]
            } else {
                [
                    Point::new(cx - half_w, cy - half_h),
                    Point::new(cx + half_w, cy - half_h),
                    Point::new(cx, cy + half_h),
                ]
            };
            context.draw_path(&points, true, ink, true, 1);
        };
        draw_triangle(context, up, true);
        draw_triangle(context, down, false);
    }

    fn draw_calendar_icon(context: &mut RenderContext, button: Rect, ink: Color) {
        let size = button.width.min(button.height).saturating_sub(4).clamp(4, 10);
        let x = button.x + (button.width as i32 - size as i32) / 2;
        let y = button.y + (button.height as i32 - size as i32) / 2;
        let icon = Rect::new(x, y, size, size);
        context.draw_rect(icon, ink);
        context.fill_rect(Rect::new(x, y, size, 2u32.min(size)), ink);
        if size >= 6 {
            context.fill_rect(Rect::new(x + 2, y + 4, 1, 1), ink);
            context.fill_rect(Rect::new(x + size as i32 - 3, y + 4, 1, 1), ink);
        }
    }

    fn draw_combo_chevron(context: &mut RenderContext, button: Rect, ink: Color) {
        let cx = button.x + button.width as i32 / 2;
        let cy = button.y + button.height as i32 / 2;
        let half = (button.width as i32 / 4).clamp(2, 4);
        let vertical = (button.height as i32 / 4).clamp(1, 3);
        context.draw_line(
            Point::new(cx - half, cy - vertical / 2),
            Point::new(cx, cy + vertical / 2),
            ink,
        );
        context.draw_line(
            Point::new(cx, cy + vertical / 2),
            Point::new(cx + half, cy - vertical / 2),
            ink,
        );
    }

    /// Paints the typed in-cell editor for the active cell.
    #[allow(clippy::too_many_arguments)]
    fn draw_cell_editor(
        &self,
        context: &mut RenderContext,
        cell: Rect,
        kind: GridCellKind,
        cell_fill: Color,
        ink: Color,
        accent: Color,
        hover_fill: Color,
        font: &Font,
    ) {
        let field = editor_field_rect(cell);
        context.fill_rect(field, cell_fill.blend(&accent, 0.08));
        context.draw_rounded_rect_stroke(field, 2, accent, 1);
        let button = editor_button_rect(cell);
        let text_width = field.width.saturating_sub(button.width).max(1);
        let text_area = Rect::new(field.x, field.y, text_width, field.height);
        match kind {
            GridCellKind::Text => self.draw_editor_text(context, field, font, ink),
            GridCellKind::Number => {
                let (up, down) = number_spin_rects(cell);
                self.draw_editor_text(context, text_area, font, ink);
                context.fill_rect(button, hover_fill);
                context.draw_line(
                    Point::new(button.x, button.y),
                    Point::new(button.x, button.y + button.height as i32),
                    accent.with_alpha(120),
                );
                Self::draw_spin_chevrons(context, up, down, ink);
            }
            GridCellKind::Date | GridCellKind::DateTime => {
                self.draw_editor_text(context, text_area, font, ink);
                context.fill_rect(button, hover_fill);
                Self::draw_calendar_icon(context, button, ink);
            }
            GridCellKind::Time => {
                let (hour, minute, up, down) = time_editor_rects(cell);
                let active = if self.edit_time_section == 0 { hour } else { minute };
                context.fill_rect(active, accent.blend(&cell_fill, 0.65));
                let display = parse_time_text(&self.edit_buffer)
                    .map(format_time_text)
                    .unwrap_or_else(|| String::from(self.edit_buffer.as_str()));
                context.draw_text_line_ellipsis(
                    text_area,
                    &display,
                    font,
                    ink,
                    HorizontalAlignment::Left,
                );
                context.fill_rect(button, hover_fill);
                Self::draw_spin_chevrons(context, up, down, ink);
            }
            GridCellKind::Choice => {
                context.draw_text_line_ellipsis(
                    text_area,
                    &self.edit_buffer,
                    font,
                    ink,
                    HorizontalAlignment::Left,
                );
                context.fill_rect(button, hover_fill);
                Self::draw_combo_chevron(context, button, ink);
            }
        }
    }

    /// Paints the active editor's popup (choice list or calendar) over the grid.
    fn draw_edit_popup(
        &self,
        context: &mut RenderContext,
        grid_rect: Rect,
        cell: Rect,
        cell_fill: Color,
        ink: Color,
        accent: Color,
    ) {
        let Some((row, column)) = self.editing_cell else {
            return;
        };
        let kind = self.cell_kind(row, column);
        let popup_fill = cell_fill.blend(&ink, 0.02);
        match self.edit_popup {
            GridEditPopup::None => {}
            GridEditPopup::Choices => {
                let choices = self.cell_choices(row, column);
                let (popup, row_h) = choice_popup_layout(grid_rect, cell, choices.len());
                context.fill_rect(popup, popup_fill);
                context.draw_rounded_rect_stroke(popup, 3, accent, 1);
                let font = crate::widget::metrics::role_font(self.style(), 11.0);
                if choices.is_empty() {
                    context.draw_text_line_ellipsis(
                        popup,
                        "No choices",
                        &font,
                        ink.with_alpha(140),
                        HorizontalAlignment::Center,
                    );
                    return;
                }
                let row_h = row_h.max(1);
                let visible = ((popup.height / row_h) as usize).max(1).min(choices.len());
                let selected = self.edit_choice_index.unwrap_or(0).min(choices.len() - 1);
                let first = if selected >= visible { selected + 1 - visible } else { 0 };
                for slot in 0..visible {
                    let index = first + slot;
                    if index >= choices.len() {
                        break;
                    }
                    let rect = Rect::new(
                        popup.x,
                        popup.y + slot as i32 * row_h as i32,
                        popup.width,
                        row_h,
                    );
                    if index == selected {
                        context.fill_rect(rect, accent.blend(&cell_fill, 0.62));
                    } else if slot % 2 == 1 {
                        context.fill_rect(rect, ink.blend(&cell_fill, 0.96));
                    }
                    context.draw_text_line_ellipsis(
                        Rect::new(
                            rect.x + 4,
                            rect.y,
                            rect.width.saturating_sub(8).max(1),
                            rect.height,
                        ),
                        &choices[index],
                        &font,
                        ink,
                        HorizontalAlignment::Left,
                    );
                }
            }
            GridEditPopup::Calendar => {
                let popup = calendar_popup_rect(grid_rect, cell);
                let (header, prev, next, weekday, grid, col_w, row_h) = calendar_geometry(popup);
                context.fill_rect(popup, popup_fill);
                context.draw_rounded_rect_stroke(popup, 3, accent, 1);
                context.fill_rect(header, accent.blend(&cell_fill, 0.78));
                let header_font = crate::widget::metrics::role_font(self.style(), 11.0);
                let mut header_text = String::new();
                let _ = write!(
                    header_text,
                    "{:04}-{:02}",
                    self.edit_calendar_year, self.edit_calendar_month
                );
                context.draw_text_line_ellipsis(
                    header,
                    &header_text,
                    &header_font,
                    ink,
                    HorizontalAlignment::Center,
                );
                let chevron = |context: &mut RenderContext, rect: Rect, left: bool| {
                    if rect.width < 6 || rect.height < 4 {
                        return;
                    }
                    let cx = rect.x + rect.width as i32 / 2;
                    let cy = rect.y + rect.height as i32 / 2;
                    let half = (rect.width as i32 / 4).clamp(2, 4);
                    let vertical = (rect.height as i32 / 4).clamp(1, 3);
                    if left {
                        context.draw_line(
                            Point::new(cx + half, cy - vertical),
                            Point::new(cx - half, cy),
                            ink,
                        );
                        context.draw_line(
                            Point::new(cx - half, cy),
                            Point::new(cx + half, cy + vertical),
                            ink,
                        );
                    } else {
                        context.draw_line(
                            Point::new(cx - half, cy - vertical),
                            Point::new(cx + half, cy),
                            ink,
                        );
                        context.draw_line(
                            Point::new(cx + half, cy),
                            Point::new(cx - half, cy + vertical),
                            ink,
                        );
                    }
                };
                chevron(context, prev, true);
                chevron(context, next, false);
                let small_font = crate::widget::metrics::role_font(self.style(), 9.0);
                if weekday.height >= 6 {
                    for (index, label) in
                        ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"].iter().enumerate()
                    {
                        let rect = Rect::new(
                            weekday.x + index as i32 * col_w as i32,
                            weekday.y,
                            col_w,
                            weekday.height,
                        );
                        context.draw_text_line_ellipsis(
                            rect,
                            label,
                            &small_font,
                            ink.with_alpha(150),
                            HorizontalAlignment::Center,
                        );
                    }
                }
                let days = days_in_month(self.edit_calendar_year, self.edit_calendar_month);
                if days == 0 || grid.height == 0 {
                    return;
                }
                let first_weekday =
                    weekday_of_date(self.edit_calendar_year, self.edit_calendar_month, 1);
                let selected = match kind {
                    GridCellKind::Date => parse_date_text(&self.edit_buffer),
                    GridCellKind::DateTime => {
                        parse_datetime_text(&self.edit_buffer).map(|(date, _)| date)
                    }
                    _ => None,
                };
                let mut day_text = String::new();
                for day in 1..=days {
                    let index = first_weekday + u32::from(day) - 1;
                    let col = (index % 7) as i32;
                    let row = (index / 7) as i32;
                    let rect = Rect::new(
                        grid.x + col * col_w as i32,
                        grid.y + row * row_h as i32,
                        col_w,
                        row_h,
                    );
                    if selected == Some((self.edit_calendar_year, self.edit_calendar_month, day)) {
                        context.fill_rect(rect, accent.blend(&cell_fill, 0.55));
                    }
                    day_text.clear();
                    let _ = write!(day_text, "{}", day);
                    context.draw_text_line_ellipsis(
                        rect,
                        &day_text,
                        &small_font,
                        ink,
                        HorizontalAlignment::Center,
                    );
                }
            }
        }
    }

    fn open_calendar_for_edit(&mut self, row: u32, column: u32) {
        let date = match self.cell_kind(row, column) {
            GridCellKind::Date => parse_date_text(&self.edit_buffer),
            GridCellKind::DateTime => parse_datetime_text(&self.edit_buffer).map(|(date, _)| date),
            _ => None,
        }
        .unwrap_or((2024, 1, 1));
        self.edit_calendar_year = date.0;
        self.edit_calendar_month = date.1;
        self.edit_popup = GridEditPopup::Calendar;
        self.base.request_redraw();
    }

    fn open_choices_for_edit(&mut self, row: u32, column: u32) {
        if self.cell_choices(row, column).is_empty() {
            self.edit_popup = GridEditPopup::None;
        } else {
            let selected = self
                .cell_choices(row, column)
                .iter()
                .position(|choice| choice == &self.edit_buffer)
                .unwrap_or(0);
            self.edit_choice_index = Some(selected);
            self.edit_popup = GridEditPopup::Choices;
        }
        self.base.request_redraw();
    }

    fn cycle_edit_choice(&mut self, row: u32, column: u32, delta: i32) {
        let count = self.cell_choices(row, column).len();
        if count == 0 {
            return;
        }
        let current = self.edit_choice_index.unwrap_or(0) as i32;
        let next = (current + delta).rem_euclid(count as i32) as usize;
        let text = self.cell_choices(row, column).get(next).cloned();
        self.edit_choice_index = Some(next);
        if let Some(text) = text {
            self.edit_buffer = text;
            self.edit_caret = self.edit_buffer.chars().count();
        }
        self.base.request_redraw();
    }

    fn step_edit_number(&mut self, delta: f64) {
        self.edit_buffer = step_number_text(&self.edit_buffer, delta);
        self.edit_caret = self.edit_buffer.chars().count();
        self.base.request_redraw();
    }

    fn step_edit_date(&mut self, row: u32, column: u32, day_delta: i32, month_delta: i32) {
        let kind = self.cell_kind(row, column);
        let current = match kind {
            GridCellKind::Date => parse_date_text(&self.edit_buffer),
            GridCellKind::DateTime => parse_datetime_text(&self.edit_buffer).map(|(date, _)| date),
            _ => return,
        }
        .unwrap_or((2024, 1, 1));
        let mut date = current;
        if day_delta != 0 {
            date = add_days_to_date(date, day_delta);
        }
        if month_delta != 0 {
            date = add_months_to_date(date, month_delta);
        }
        match kind {
            GridCellKind::Date => self.edit_buffer = format_date_text(date),
            GridCellKind::DateTime => {
                let time =
                    parse_datetime_text(&self.edit_buffer).map(|(_, time)| time).unwrap_or((0, 0));
                self.edit_buffer = format_datetime_text(date, time);
            }
            _ => return,
        }
        self.edit_calendar_year = date.0;
        self.edit_calendar_month = date.1;
        self.edit_caret = self.edit_buffer.chars().count();
        self.base.request_redraw();
    }

    fn step_edit_time(&mut self, row: u32, column: u32, hour_delta: i32, minute_delta: i32) {
        match self.cell_kind(row, column) {
            GridCellKind::Time => {
                let time = parse_time_text(&self.edit_buffer).unwrap_or((0, 0));
                self.edit_buffer =
                    format_time_text(add_minutes_to_time(time, hour_delta * 60 + minute_delta));
            }
            GridCellKind::DateTime => {
                let (date, time) =
                    parse_datetime_text(&self.edit_buffer).unwrap_or(((2024, 1, 1), (0, 0)));
                self.edit_buffer = format_datetime_text(
                    date,
                    add_minutes_to_time(time, hour_delta * 60 + minute_delta),
                );
            }
            _ => return,
        }
        self.edit_caret = self.edit_buffer.chars().count();
        self.base.request_redraw();
    }

    fn select_calendar_day(&mut self, row: u32, column: u32, day: u8) {
        let date = (self.edit_calendar_year, self.edit_calendar_month, day);
        match self.cell_kind(row, column) {
            GridCellKind::Date => self.edit_buffer = format_date_text(date),
            GridCellKind::DateTime => {
                let time =
                    parse_datetime_text(&self.edit_buffer).map(|(_, time)| time).unwrap_or((0, 0));
                self.edit_buffer = format_datetime_text(date, time);
            }
            _ => return,
        }
        self.edit_caret = self.edit_buffer.chars().count();
        self.edit_popup = GridEditPopup::None;
        self.base.request_redraw();
    }

    fn calendar_day_at_point(&self, popup: Rect, pos: Point) -> Option<u8> {
        let (_, _, _, _, grid, col_w, row_h) = calendar_geometry(popup);
        if grid.width == 0 || grid.height == 0 || !grid.contains_point(pos) {
            return None;
        }
        let col = (pos.x - grid.x) as u32 / col_w;
        let row = (pos.y - grid.y) as u32 / row_h;
        if col >= 7 || row >= 6 {
            return None;
        }
        let first = weekday_of_date(self.edit_calendar_year, self.edit_calendar_month, 1);
        let index = row * 7 + col;
        if index < first {
            return None;
        }
        let day = index - first + 1;
        let days = u32::from(days_in_month(self.edit_calendar_year, self.edit_calendar_month));
        if day >= 1 && day <= days {
            Some(day as u8)
        } else {
            None
        }
    }

    /// Applies a caret/edit key to the active text-like buffer.
    fn apply_edit_text_key(&mut self, pressed: Option<crate::shortcut::Key>) -> bool {
        match pressed {
            Some(crate::shortcut::Key::Backspace) => {
                if self.edit_caret > 0 {
                    let mut chars: Vec<char> = self.edit_buffer.chars().collect();
                    chars.remove(self.edit_caret - 1);
                    self.edit_caret -= 1;
                    self.edit_buffer = chars.into_iter().collect();
                }
            }
            Some(crate::shortcut::Key::Delete) => {
                let length = self.edit_buffer.chars().count();
                if self.edit_caret < length {
                    let mut chars: Vec<char> = self.edit_buffer.chars().collect();
                    chars.remove(self.edit_caret);
                    self.edit_buffer = chars.into_iter().collect();
                }
            }
            Some(crate::shortcut::Key::Left) => {
                self.edit_caret = self.edit_caret.saturating_sub(1);
            }
            Some(crate::shortcut::Key::Right) => {
                self.edit_caret = (self.edit_caret + 1).min(self.edit_buffer.chars().count());
            }
            Some(crate::shortcut::Key::Home) => self.edit_caret = 0,
            Some(crate::shortcut::Key::End) => {
                self.edit_caret = self.edit_buffer.chars().count();
            }
            _ => return false,
        }
        self.base.request_redraw();
        true
    }

    /// Handles one event while a cell editor is active.
    ///
    /// Returns `true` when the event was consumed. A primary press outside both the editor and
    /// its popup commits the edit and returns `false` so the normal grid click path can select
    /// the cell under the pointer.
    fn handle_edit_event(&mut self, event: &Event) -> bool {
        let Some((row, column)) = self.editing_cell else {
            return false;
        };
        let kind = self.cell_kind(row, column);
        match event {
            Event::TextInput { text } | Event::ImeCommit { text } => {
                if kind == GridCellKind::Choice {
                    return true;
                }
                self.preedit.clear();
                let filtered: String = text
                    .chars()
                    .filter(|ch| {
                        !ch.is_control()
                            && match kind {
                                GridCellKind::Number => {
                                    matches!(ch, '0'..='9' | '.' | '-' | '+' | 'e' | 'E')
                                }
                                GridCellKind::Date => ch.is_ascii_digit() || *ch == '-',
                                GridCellKind::Time => ch.is_ascii_digit() || *ch == ':',
                                GridCellKind::DateTime => {
                                    ch.is_ascii_digit() || *ch == '-' || *ch == ':' || *ch == ' '
                                }
                                _ => true,
                            }
                    })
                    .collect();
                if filtered.is_empty() {
                    return true;
                }
                let mut chars: Vec<char> = self.edit_buffer.chars().collect();
                let at = self.edit_caret.min(chars.len());
                let added = filtered.chars().count();
                chars.splice(at..at, filtered.chars());
                self.edit_buffer = chars.into_iter().collect();
                self.edit_caret = at + added;
                self.base.request_redraw();
                true
            }
            Event::ImePreedit { text, .. } => {
                if matches!(kind, GridCellKind::Text | GridCellKind::Number) {
                    self.preedit = text.clone();
                    self.base.request_redraw();
                }
                true
            }
            Event::KeyPress { key, .. } => {
                let pressed = crate::shortcut::Key::from_key_code(*key);
                let shift = event.modifiers_typed().contains(crate::shortcut::Modifiers::SHIFT);
                match pressed {
                    Some(crate::shortcut::Key::Escape) => {
                        if self.edit_popup != GridEditPopup::None {
                            self.edit_popup = GridEditPopup::None;
                            self.base.request_redraw();
                        } else {
                            self.cancel_edit();
                        }
                        return true;
                    }
                    Some(crate::shortcut::Key::Enter) => {
                        self.commit_edit();
                        return true;
                    }
                    Some(crate::shortcut::Key::Space) if kind == GridCellKind::Choice => {
                        if self.edit_popup == GridEditPopup::Choices {
                            self.edit_popup = GridEditPopup::None;
                            self.base.request_redraw();
                        } else {
                            self.open_choices_for_edit(row, column);
                        }
                        return true;
                    }
                    _ => {}
                }
                if self.edit_popup == GridEditPopup::Calendar {
                    match pressed {
                        Some(crate::shortcut::Key::Left) => self.step_edit_date(row, column, -1, 0),
                        Some(crate::shortcut::Key::Right) => self.step_edit_date(row, column, 1, 0),
                        Some(crate::shortcut::Key::Up) => self.step_edit_date(row, column, -7, 0),
                        Some(crate::shortcut::Key::Down) => self.step_edit_date(row, column, 7, 0),
                        Some(crate::shortcut::Key::PageUp) => {
                            self.step_edit_date(row, column, 0, -1)
                        }
                        Some(crate::shortcut::Key::PageDown) => {
                            self.step_edit_date(row, column, 0, 1)
                        }
                        _ => {}
                    }
                    return true;
                }
                if self.edit_popup == GridEditPopup::Choices {
                    match pressed {
                        Some(crate::shortcut::Key::Up) | Some(crate::shortcut::Key::Left) => {
                            self.cycle_edit_choice(row, column, -1)
                        }
                        Some(crate::shortcut::Key::Down) | Some(crate::shortcut::Key::Right) => {
                            self.cycle_edit_choice(row, column, 1)
                        }
                        Some(crate::shortcut::Key::Space) => {
                            self.edit_popup = GridEditPopup::None;
                            self.base.request_redraw();
                        }
                        _ => {}
                    }
                    return true;
                }
                match kind {
                    GridCellKind::Choice => {
                        match pressed {
                            Some(crate::shortcut::Key::Up) | Some(crate::shortcut::Key::Left) => {
                                self.cycle_edit_choice(row, column, -1)
                            }
                            Some(crate::shortcut::Key::Down)
                            | Some(crate::shortcut::Key::Right) => {
                                self.cycle_edit_choice(row, column, 1)
                            }
                            _ => {}
                        }
                        true
                    }
                    GridCellKind::Number => {
                        let step = if shift { 10.0 } else { 1.0 };
                        match pressed {
                            Some(crate::shortcut::Key::Up) => self.step_edit_number(step),
                            Some(crate::shortcut::Key::Down) => self.step_edit_number(-step),
                            Some(crate::shortcut::Key::PageUp) => self.step_edit_number(10.0),
                            Some(crate::shortcut::Key::PageDown) => self.step_edit_number(-10.0),
                            _ => {
                                self.apply_edit_text_key(pressed);
                            }
                        }
                        true
                    }
                    GridCellKind::Date => {
                        match pressed {
                            Some(crate::shortcut::Key::Up) => {
                                self.step_edit_date(row, column, 1, 0)
                            }
                            Some(crate::shortcut::Key::Down) => {
                                self.step_edit_date(row, column, -1, 0)
                            }
                            Some(crate::shortcut::Key::PageUp) => {
                                self.step_edit_date(row, column, 0, -1)
                            }
                            Some(crate::shortcut::Key::PageDown) => {
                                self.step_edit_date(row, column, 0, 1)
                            }
                            _ => {
                                self.apply_edit_text_key(pressed);
                            }
                        }
                        true
                    }
                    GridCellKind::Time => {
                        match pressed {
                            Some(crate::shortcut::Key::Left) => {
                                self.edit_time_section = 0;
                                self.base.request_redraw();
                            }
                            Some(crate::shortcut::Key::Right) => {
                                self.edit_time_section = 1;
                                self.base.request_redraw();
                            }
                            Some(crate::shortcut::Key::Up) => {
                                if self.edit_time_section == 0 {
                                    self.step_edit_time(row, column, 1, 0)
                                } else {
                                    self.step_edit_time(row, column, 0, 1)
                                }
                            }
                            Some(crate::shortcut::Key::Down) => {
                                if self.edit_time_section == 0 {
                                    self.step_edit_time(row, column, -1, 0)
                                } else {
                                    self.step_edit_time(row, column, 0, -1)
                                }
                            }
                            Some(crate::shortcut::Key::PageUp) => {
                                self.step_edit_time(row, column, -10, 0)
                            }
                            Some(crate::shortcut::Key::PageDown) => {
                                self.step_edit_time(row, column, 10, 0)
                            }
                            _ => {
                                self.apply_edit_text_key(pressed);
                            }
                        }
                        true
                    }
                    GridCellKind::DateTime => {
                        if shift {
                            match pressed {
                                Some(crate::shortcut::Key::Up) => {
                                    self.step_edit_time(row, column, 0, 1)
                                }
                                Some(crate::shortcut::Key::Down) => {
                                    self.step_edit_time(row, column, 0, -1)
                                }
                                Some(crate::shortcut::Key::PageUp) => {
                                    self.step_edit_time(row, column, -1, 0)
                                }
                                Some(crate::shortcut::Key::PageDown) => {
                                    self.step_edit_time(row, column, 1, 0)
                                }
                                _ => {
                                    self.apply_edit_text_key(pressed);
                                }
                            }
                        } else {
                            match pressed {
                                Some(crate::shortcut::Key::Up) => {
                                    self.step_edit_date(row, column, 1, 0)
                                }
                                Some(crate::shortcut::Key::Down) => {
                                    self.step_edit_date(row, column, -1, 0)
                                }
                                Some(crate::shortcut::Key::PageUp) => {
                                    self.step_edit_date(row, column, 0, -1)
                                }
                                Some(crate::shortcut::Key::PageDown) => {
                                    self.step_edit_date(row, column, 0, 1)
                                }
                                _ => {
                                    self.apply_edit_text_key(pressed);
                                }
                            }
                        }
                        true
                    }
                    GridCellKind::Text => {
                        self.apply_edit_text_key(pressed);
                        true
                    }
                }
            }
            Event::MousePress { pos, button: 1, .. } => {
                let grid_rect = self.base.geometry();
                let cell = self.cell_rect(row, column);
                if self.edit_popup == GridEditPopup::Choices {
                    if let Some(cell) = cell {
                        let count = self.cell_choices(row, column).len();
                        let (popup, row_h) = choice_popup_layout(grid_rect, cell, count);
                        if popup.contains_point(*pos) {
                            let row_h = row_h.max(1);
                            let visible =
                                ((popup.height / row_h) as usize).max(1).min(count.max(1));
                            let selected =
                                self.edit_choice_index.unwrap_or(0).min(count.saturating_sub(1));
                            let first =
                                if selected >= visible { selected + 1 - visible } else { 0 };
                            let slot = ((pos.y - popup.y) as u32 / row_h) as usize;
                            let index = first + slot;
                            if index < count {
                                let text = self.cell_choices(row, column).get(index).cloned();
                                self.edit_choice_index = Some(index);
                                if let Some(text) = text {
                                    self.edit_buffer = text;
                                    self.edit_caret = self.edit_buffer.chars().count();
                                }
                                self.edit_popup = GridEditPopup::None;
                                self.base.request_redraw();
                            }
                            return true;
                        }
                    }
                }
                if self.edit_popup == GridEditPopup::Calendar {
                    if let Some(cell) = cell {
                        let popup = calendar_popup_rect(grid_rect, cell);
                        if popup.contains_point(*pos) {
                            let (_, prev, next, _, _, _, _) = calendar_geometry(popup);
                            if prev.contains_point(*pos) {
                                if self.edit_calendar_month <= 1 {
                                    self.edit_calendar_month = 12;
                                    self.edit_calendar_year -= 1;
                                } else {
                                    self.edit_calendar_month -= 1;
                                }
                            } else if next.contains_point(*pos) {
                                if self.edit_calendar_month >= 12 {
                                    self.edit_calendar_month = 1;
                                    self.edit_calendar_year += 1;
                                } else {
                                    self.edit_calendar_month += 1;
                                }
                            } else if let Some(day) = self.calendar_day_at_point(popup, *pos) {
                                self.select_calendar_day(row, column, day);
                            }
                            self.base.request_redraw();
                            return true;
                        }
                    }
                }
                if let Some(cell) = cell {
                    if cell.contains_point(*pos) {
                        match kind {
                            GridCellKind::Number => {
                                let (up, down) = number_spin_rects(cell);
                                if up.contains_point(*pos) {
                                    self.step_edit_number(1.0);
                                } else if down.contains_point(*pos) {
                                    self.step_edit_number(-1.0);
                                } else {
                                    self.edit_caret = self.edit_buffer.chars().count();
                                    self.base.request_redraw();
                                }
                            }
                            GridCellKind::Date | GridCellKind::DateTime => {
                                let button = editor_button_rect(cell);
                                if button.contains_point(*pos) {
                                    if self.edit_popup == GridEditPopup::Calendar {
                                        self.edit_popup = GridEditPopup::None;
                                        self.base.request_redraw();
                                    } else {
                                        self.open_calendar_for_edit(row, column);
                                    }
                                } else if self.edit_popup != GridEditPopup::None {
                                    self.edit_popup = GridEditPopup::None;
                                    self.base.request_redraw();
                                }
                            }
                            GridCellKind::Time => {
                                let (hour, minute, up, down) = time_editor_rects(cell);
                                if hour.contains_point(*pos) {
                                    self.edit_time_section = 0;
                                    self.base.request_redraw();
                                } else if minute.contains_point(*pos) {
                                    self.edit_time_section = 1;
                                    self.base.request_redraw();
                                } else if up.contains_point(*pos) {
                                    if self.edit_time_section == 0 {
                                        self.step_edit_time(row, column, 1, 0);
                                    } else {
                                        self.step_edit_time(row, column, 0, 1);
                                    }
                                } else if down.contains_point(*pos) {
                                    if self.edit_time_section == 0 {
                                        self.step_edit_time(row, column, -1, 0);
                                    } else {
                                        self.step_edit_time(row, column, 0, -1);
                                    }
                                }
                            }
                            GridCellKind::Choice => {
                                if self.edit_popup == GridEditPopup::Choices {
                                    self.edit_popup = GridEditPopup::None;
                                    self.base.request_redraw();
                                } else {
                                    self.open_choices_for_edit(row, column);
                                }
                            }
                            GridCellKind::Text => {
                                self.edit_caret = self.edit_buffer.chars().count();
                                self.base.request_redraw();
                            }
                        }
                        return true;
                    }
                }
                self.commit_edit();
                false
            }
            Event::MouseRelease { .. } => {
                self.base.set_mouse_pressed(false);
                true
            }
            _ => true,
        }
    }
}

// ── Draw ──────────────────────────────────────────────────

impl Draw for GridWidget {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.base.geometry();
        self.ensure_frame_tables();
        let body = self.body_rect();

        // Chrome colours resolve the explicit style first, then the theme's resolved style for
        // this control, and only then a literal. Every colour below used to be a literal, so a
        // light/dark switch left the matrix and its separators unchanged — the rendering census
        // reported the control as theme-blind.
        //
        // The theme read is a separate manager lock, taken and released inside
        // `resolved_theme_style`, so it is not held across the draw — the global manager's mutex
        // is not re-entrant.
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("grid");
        // Read once from the palette snapshot and copied out as values; `palette_shared()` holds
        // no manager guard, so the manager is free for the rest of the draw.
        let (window_fill, foreground, secondary, accent) = {
            match crate::style::palette_shared() {
                Some(colors) => {
                    (colors.background, colors.foreground, colors.secondary, colors.primary)
                }
                None => (
                    Color::rgb(240, 240, 240),
                    Color::BLACK,
                    Color::rgb(158, 158, 158),
                    Color::PRIMARY,
                ),
            }
        };

        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(foreground);
        // The matrix: one step from the window fill toward the text colour, so it is a distinct
        // element on a light theme and on a dark one. `grid` is absent from
        // `WidgetRole::for_kind_name`'s table, so it classifies as `Surface` and the active theme
        // has already written the window fill into `style.background_color`; the resolved value is
        // filtered so a byte-identical-to-the-frame fill cannot be let through unfiltered, while a
        // colour the caller set still wins.
        let surface = window_fill.blend(&ink, 0.08);
        let cell_fill = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => surface,
        };
        context.face_with_gradient_corners(
            rect,
            cell_fill,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );

        // Border
        let border_color = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .filter(|resolved| *resolved != cell_fill)
            .unwrap_or_else(|| cell_fill.blend(&secondary, 0.45));
        crate::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            border_color,
            1,
        );

        // Selection and hover are chrome states. The selection carries the accent (spreadsheet
        // selection), hover a neutral ink wash and alternate rows a faint band so long rows stay
        // readable. They are painted before the separators, so a line stays visible over a cell.
        let selection_fill = accent.blend(&cell_fill, 0.72);
        let hover_fill = ink.blend(&cell_fill, 0.88);
        let stripe_fill = ink.blend(&cell_fill, 0.965);
        let header_fill = ink.blend(&cell_fill, 0.86);
        let header_accent = accent.blend(&cell_fill, 0.62);
        let cell_font = crate::widget::metrics::role_font(self.style(), 12.0);
        let active_cell = self.focused_cell.or_else(|| self.selected_cells.first().copied());
        // The frame tables come from the cache: a still frame reuses the span table, the selection
        // set and the column offsets instead of rebuilding all three (SP-114).
        let tables = self
            .frame_cache
            .as_ref()
            .expect("ensure_frame_tables() must populate the frame cache before paint reads it");
        // A frozen band is painted first and the scrolling band after it (SP-115). With nothing
        // frozen there is a single band starting at `first_row()` and this walks exactly the cells
        // the pre-SP-115 loop walked.
        let frozen_columns = self.frozen_column_count();
        let first_scrolling = self.first_scrolling_column();
        let stop_at_edge = self.scrolls_columns();
        for slot in 0..self.visible_rows() {
            let Some(row) = self.row_at_slot(slot) else {
                continue;
            };
            let mut column = if frozen_columns > 0 { 0 } else { first_scrolling };
            while column < self.columns {
                // Step from the pinned band to the scrolling band in one hop, so a scrolled grid
                // does not paint the columns it scrolled past.
                if column == frozen_columns && first_scrolling > frozen_columns {
                    column = first_scrolling;
                    continue;
                }
                let offset = tables.column_offsets.get(column as usize).copied().unwrap_or(0);
                if stop_at_edge && offset >= body.width as i32 {
                    break;
                }
                let Some(cell) = self.cell_rect_in(
                    row,
                    column,
                    Some(&tables.spans),
                    Some(&tables.column_offsets),
                ) else {
                    column += 1;
                    continue;
                };
                if tables.selected.contains_key(&(row, column)) {
                    context.fill_rect(cell, selection_fill);
                } else if self.hovered_cell == Some((row, column)) {
                    context.fill_rect(cell, hover_fill);
                } else if row % 2 == 1 {
                    context.fill_rect(cell, stripe_fill);
                }
                let kind = self.cell_kind(row, column);
                let editing = self.editing_cell == Some((row, column));
                if editing {
                    self.draw_cell_editor(
                        context, cell, kind, cell_fill, ink, accent, hover_fill, &cell_font,
                    );
                } else {
                    let text = self.cell_text(row, column);
                    if !text.is_empty() {
                        let inset = 3u32.min(cell.width / 2);
                        let alignment = match kind {
                            GridCellKind::Number
                            | GridCellKind::Date
                            | GridCellKind::Time
                            | GridCellKind::DateTime => HorizontalAlignment::Right,
                            GridCellKind::Choice => HorizontalAlignment::Left,
                            GridCellKind::Text => {
                                if is_numeric_cell_text(text) {
                                    HorizontalAlignment::Right
                                } else {
                                    HorizontalAlignment::Left
                                }
                            }
                        };
                        context.draw_text_line_ellipsis(
                            Rect::new(
                                cell.x + inset as i32,
                                cell.y,
                                cell.width.saturating_sub(inset * 2).max(1),
                                cell.height,
                            ),
                            text,
                            &cell_font,
                            ink,
                            alignment,
                        );
                    }
                }
                column += 1;
            }
        }

        // ── Column headings ──
        //
        // Headings reserve their own band above the matrix, so a heading cannot be mistaken
        // for row 0's data and the cell geometry stays a single derivation (`body_rect`).
        if !self.headers.is_empty() && body.y > rect.y {
            let band = Rect::new(body.x, rect.y, body.width, (body.y - rect.y) as u32);
            context.fill_rect(band, header_fill);
            if let Some((_, active_column)) = active_cell {
                if let Some(column) = tables.column_offsets.get(active_column as usize).copied() {
                    let x = body.x + column;
                    if x < band.x + band.width as i32 {
                        context.fill_rect(
                            Rect::new(
                                x,
                                band.y,
                                self.column_width(active_column)
                                    .min(band.width.saturating_sub((x - band.x).max(0) as u32)),
                                band.height,
                            ),
                            header_accent,
                        );
                    }
                }
            }
            // The corner cell above the row headings belongs to neither band; painting it with the
            // heading tint keeps the two bands from looking like one continuous strip.
            if self.row_header_width() > 0 {
                context.fill_rect(
                    Rect::new(rect.x, rect.y, self.row_header_width(), (body.y - rect.y) as u32),
                    ink.blend(&cell_fill, 0.78),
                );
            }
            let font = crate::widget::metrics::role_font(self.style(), 11.0);
            for column in 0..self.columns {
                let Some(title) = self.headers.get(column as usize) else {
                    continue;
                };
                // A heading follows its column: pinned ones stay put, scrolled ones move with the
                // scrolling band and are skipped once they leave the body (SP-115).
                if column >= frozen_columns && column < first_scrolling {
                    continue;
                }
                let x = body.x + tables.column_offsets.get(column as usize).copied().unwrap_or(0);
                if stop_at_edge && x >= body.x + body.width as i32 {
                    continue;
                }
                let width = self.column_width(column);
                context.draw_text_line_ellipsis(
                    Rect::new(x + 3, band.y, width.saturating_sub(6).max(1), band.height),
                    title,
                    &font,
                    ink,
                    HorizontalAlignment::Center,
                );
                if column + 1 < self.columns {
                    let divider = x + width as i32;
                    context.draw_line(
                        Point::new(divider, band.y),
                        Point::new(divider, band.y + band.height as i32),
                        border_color.with_alpha(120),
                    );
                }
            }
            context.draw_line(
                Point::new(body.x, band.y + band.height as i32),
                Point::new(body.x + band.width as i32, band.y + band.height as i32),
                border_color,
            );
        }

        // ── Row headings (SP-115) ──
        // A non-empty list reserves a leading column, so a row's title cannot be mistaken for the
        // first cell's data. The band shares the body's vertical derivation, so a page that shows
        // rows 4..8 labels those rows and not rows 0..4.
        let row_header_width = self.row_header_width();
        if row_header_width > 0 && !self.row_headers.is_empty() {
            let band_x = rect.x;
            context
                .fill_rect(Rect::new(band_x, body.y, row_header_width, body.height), header_fill);
            let active_row = active_cell.map(|(row, _)| row);
            let font = crate::widget::metrics::role_font(self.style(), 11.0);
            let rows = self.visible_rows();
            for slot in 0..rows {
                let Some(row) = self.row_at_slot(slot) else {
                    continue;
                };
                let Some(title) = self.row_headers.get(row as usize) else {
                    continue;
                };
                let y = body.y + (slot * (self.cell_height + self.spacing)) as i32;
                if y >= body.y + body.height as i32 {
                    break;
                }
                let height = self.cell_height.min((body.y + body.height as i32 - y).max(0) as u32);
                if active_row == Some(row) {
                    context
                        .fill_rect(Rect::new(band_x, y, row_header_width, height), header_accent);
                }
                context.draw_text_line_ellipsis(
                    Rect::new(band_x + 3, y, row_header_width.saturating_sub(6).max(1), height),
                    title,
                    &font,
                    ink,
                    HorizontalAlignment::Center,
                );
                if slot + 1 < rows {
                    let divider_y = y + height as i32;
                    context.draw_line(
                        Point::new(band_x, divider_y),
                        Point::new(band_x + row_header_width as i32, divider_y),
                        border_color.with_alpha(120),
                    );
                }
            }
            context.draw_line(
                Point::new(body.x, body.y),
                Point::new(body.x, body.y + body.height as i32),
                border_color,
            );
        }
        if !self.selected_cells.is_empty() {
            // A focused cell keeps a visible accent outline after the pointer leaves, so keyboard
            // navigation has something to show for itself (spreadsheet active-cell border).
            if let Some(cell) = self.focused_cell.and_then(|(r, c)| self.cell_rect(r, c)) {
                context.draw_rounded_rect_stroke(cell, 0, accent, 2);
            }
        }

        // Grid lines (skip for 1×1, also skip if color is None). A caller-set line colour still
        // wins; `Some(None)` means the caller chose nothing, so the separators are derived from the
        // themed border and move with it. There is no sentinel value here: the old form compared
        // against `Color::rgb(220,220,220)`, which made that exact grey impossible to request.
        if let Some(chosen) = self.line_color {
            let line_color = chosen.unwrap_or(border_color);
            if self.rows > 1 || self.columns > 1 {
                let total_w: u32 = (0..self.columns)
                    .map(|column| self.column_width(column))
                    .sum::<u32>()
                    .saturating_add(self.spacing.saturating_mul(self.columns.saturating_sub(1)));
                let total_h = self.visible_rows() * self.cell_height
                    + self.spacing.saturating_mul(self.visible_rows().saturating_sub(1));

                // Vertical lines
                for col in 1..self.columns {
                    let x = body.x + self.column_offset(col) - (self.spacing / 2) as i32;
                    let x = x.max(body.x).min(body.x + total_w as i32);
                    context.draw_line(
                        Point::new(x, body.y),
                        Point::new(x, body.y + total_h as i32),
                        line_color,
                    );
                }

                // Horizontal lines
                for row in 1..self.visible_rows() {
                    let y = body.y + (row * (self.cell_height + self.spacing)) as i32
                        - (self.spacing / 2) as i32;
                    let y = y.max(body.y).min(body.y + total_h as i32);
                    context.draw_line(
                        Point::new(body.x, y),
                        Point::new(body.x + total_w as i32, y),
                        line_color,
                    );
                }
            }
        }

        // Editor popups paint over the whole grid after the matrix and its lines, so an open
        // calendar or combo list is never covered by a later cell. They are clamped to `rect`
        // by their layout helpers.
        if let Some((row, column)) = self.editing_cell {
            if self.edit_popup != GridEditPopup::None {
                if let Some(cell) = self.cell_rect(row, column) {
                    self.draw_edit_popup(context, rect, cell, cell_fill, ink, accent);
                }
            }
        }
    }
}

// ── EventHandler ──────────────────────────────────────────

impl EventHandler for GridWidget {
    fn handle_event(&mut self, event: &crate::event::Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }

        // An active in-place edit owns the keyboard and its typed editor gestures until it
        // commits or cancels; a click outside commits and falls through to selection.
        if self.editing_cell.is_some() && self.handle_edit_event(event) {
            return;
        }

        match *event {
            Event::MouseMove { pos } => {
                let next = self.cell_at(pos);
                if self.hovered_cell != next {
                    self.hovered_cell = next;
                    if let Some(cell) = next {
                        self.cell_hovered.emit(cell);
                    }
                    // The hover wash is painted from `hovered_cell`; a backend repaints a move
                    // only when the hovered *widget* changes, so the wash needs its own request.
                    self.base.request_redraw();
                }
            }
            Event::MousePress { pos, button: 1, .. } => {
                self.base.set_mouse_pressed(true);
                // The heading band is a target of its own: a press there reports the column
                // instead of selecting the first cell under it (SP-69).
                if !self.headers.is_empty() && self.hit_header(pos) {
                    if let Some(column) = self.cell_at_x(pos.x) {
                        self.header_clicked.emit(column);
                        self.base.clicked.emit();
                    }
                    return;
                }
                if let Some(cell) = self.cell_at(pos) {
                    self.base.clicked.emit();
                    self.select_cell(cell);
                    self.cell_clicked.emit(cell);
                }
            }
            Event::MouseDoubleClick { pos, button: 1, .. } => {
                // Double-click is the reachable edit gesture when the control is editable; with
                // editing off it stays an ordinary pair of presses (SP-115).
                if self.editable {
                    if let Some((row, column)) = self.cell_at(pos) {
                        self.select_cell((row, column));
                        self.begin_edit(row, column);
                    }
                }
            }
            Event::MouseRelease { pos: _, button: 1, .. } => {
                self.base.set_mouse_pressed(false);
            }
            Event::MouseLeave { .. } => {
                // The hover wash is painted from `hovered_cell`; leaving the control has to drop
                // it, or the last cell stays lit with no pointer over the grid.
                if self.hovered_cell.is_some() {
                    if let Some(cell) = self.hovered_cell.take() {
                        self.cell_unhovered.emit(cell);
                    }
                    self.base.request_redraw();
                }
            }
            Event::ContextMenu { pos } => {
                if let Some(cell) = self.cell_at(pos) {
                    self.context_menu_requested.emit(cell);
                }
            }
            Event::KeyPress { key, .. } => {
                let pressed = crate::shortcut::Key::from_key_code(key);
                let current = self.focused_cell.unwrap_or((0, 0));
                let (mut row, mut column) = current;
                match pressed {
                    Some(crate::shortcut::Key::Left) => column = column.saturating_sub(1),
                    Some(crate::shortcut::Key::Right) => {
                        column = (column + 1).min(self.columns.saturating_sub(1));
                    }
                    Some(crate::shortcut::Key::Up) => row = row.saturating_sub(1),
                    Some(crate::shortcut::Key::Down) => {
                        row = (row + 1).min(self.rows.saturating_sub(1));
                    }
                    Some(crate::shortcut::Key::Home) => column = 0,
                    Some(crate::shortcut::Key::End) => column = self.columns.saturating_sub(1),
                    Some(crate::shortcut::Key::Enter) | Some(crate::shortcut::Key::Space) => {
                        // Enter into an editable cell starts the edit rather than re-committing
                        // the selection; with editing off the historical behaviour is unchanged.
                        if self.editable && pressed == Some(crate::shortcut::Key::Enter) {
                            self.begin_edit(current.0, current.1);
                            return;
                        }
                        self.select_cell(current);
                        self.cell_clicked.emit(current);
                        return;
                    }
                    Some(crate::shortcut::Key::Escape) => {
                        self.clear_selection();
                        return;
                    }
                    _ => return,
                }
                self.focused_cell = Some((row, column));
                // A focus that scrolls off the current page is invisible: the ring stays on a page
                // the user is not looking at and the arrow keys appear dead. Bring the page the
                // focused row belongs to into view (SP-68).
                if let Some(page_rows) = self.page_rows {
                    if let Some(page) = row.checked_div(page_rows) {
                        if page != self.page {
                            self.set_page(page);
                        }
                    }
                }
                if self.multi_select {
                    // Arrow navigation moves the focus only; Space/Enter commits it.
                } else {
                    self.select_cell((row, column));
                }
                self.base.request_redraw();
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A shrunk row count brings the page back into range.
    ///
    /// # What this pins
    ///
    /// `set_rows` left `page` alone while `page_count()` collapsed, so the grid started past its
    /// own last row and painted (and hit-tested) nothing.
    #[test]
    fn shrinking_the_rows_reclamps_the_page() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 120, 80), 10, 2);
        grid.set_page_rows(Some(2));
        grid.set_page(2);
        assert_eq!(grid.page(), 2);

        grid.set_rows(3);
        assert_eq!(grid.page(), 1, "three rows of two make two pages");
        assert!(grid.cell_at(crate::core::Point::new(5, 5)).is_some(), "the grid still paints");
    }

    #[test]
    fn with_dimensions_uses_columns_for_width_and_rows_for_height() {
        let grid = GridWidget::with_dimensions(Rect::new(0, 0, 120, 80), 2, 4);
        assert_eq!(grid.cell_width(), 30);
        assert_eq!(grid.cell_height(), 40);
    }

    #[test]
    fn grid_mouse_interaction_emits_cell_signals() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 100, 100), 2, 2);

        let clicked = Arc::new(Mutex::new(Vec::<(u32, u32)>::new()));
        let hovered = Arc::new(Mutex::new(Vec::<(u32, u32)>::new()));

        let clicked_sink = clicked.clone();
        grid.cell_clicked.connect(move |cell| {
            if let Ok(mut guard) = clicked_sink.lock() {
                guard.push(*cell);
            }
        });

        let hovered_sink = hovered.clone();
        grid.cell_hovered.connect(move |cell| {
            if let Ok(mut guard) = hovered_sink.lock() {
                guard.push(*cell);
            }
        });

        grid.handle_event(&Event::mouse_move(75, 25));
        grid.handle_event(&Event::mouse_press(75, 25, 1));

        let hovered_values = hovered.lock().expect("hovered lock poisoned").clone();
        let clicked_values = clicked.lock().expect("clicked lock poisoned").clone();

        assert_eq!(hovered_values, vec![(0, 1)]);
        assert_eq!(clicked_values, vec![(0, 1)]);
    }

    /// A press outside the grid reports no cell, in any direction.
    ///
    /// # Why this test exists even though the code is already right
    ///
    /// `cell_at` bounds-checks both axes (`cell_at_y` and `cell_at_x` each return `None` outside
    /// `base.geometry()`), so a point outside cannot resolve to a cell and the press arm's
    /// `clicked.emit()` is unreachable. That was an **argument**, and this file is listed in
    /// `tools/click_release_exemptions.txt` on the strength of it -- but the exemption table's own
    /// header is explicit that the vocabulary-based scan "does not prove the containment test guards
    /// the specific `clicked.emit()`", and that a mechanism the scan cannot name shows up as a
    /// finding precisely so it gets looked at.
    ///
    /// The risk this pins is drift, not a present defect: `cell_at_y`'s bound and `cell_at_x`'s bound
    /// are two separate lines, and deleting either one leaves the file's vocabulary unchanged and the
    /// gate green, while restoring the exact bug class the gate exists for.
    ///
    /// # Why the grid is built with a spacing
    ///
    /// At `spacing == 0` the cells tile the rectangle exactly and the column bound
    /// (`col < self.columns`) rejects every outside point on its own -- so a test written that way
    /// passes even with the rectangle bound deleted, proving nothing. It did: the first version of
    /// this test used `with_dimensions`, whose spacing defaults to `0`, and survived that injection.
    ///
    /// A spacing opens a gutter between the columns, and the gutter is exactly where the two bounds
    /// disagree: `x` past the last cell but still under `rect.right` maps to a *valid* column index,
    /// so only the rectangle bound rejects it. `rect.right` itself is that case -- `cell_at_x` admits
    /// it by division and the bound is what excludes it.
    #[test]
    fn a_press_outside_the_grid_reports_no_cell() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 100, 100), 2, 2);
        // The gutter is what makes the rectangle bound observable; see this test's rustdoc.
        grid.set_spacing(10);

        let clicked = Arc::new(Mutex::new(Vec::<(u32, u32)>::new()));
        let sink = clicked.clone();
        grid.cell_clicked.connect(move |cell| {
            if let Ok(mut guard) = sink.lock() {
                guard.push(*cell);
            }
        });

        // A point inside the first cell, to prove the coordinates below are the only difference.
        assert_eq!(grid.cell_at(Point::new(10, 10)), Some((0, 0)));

        // `rect.right` and `rect.bottom` are excluded (`>=`), and the far corner is 4000 px away.
        let rect = grid.geometry();
        let right = rect.x + rect.width as i32;
        let bottom = rect.y + rect.height as i32;
        for (label, point) in [
            ("left", Point::new(-1, 10)),
            ("right", Point::new(right, 10)),
            ("above", Point::new(10, -1)),
            ("below", Point::new(10, bottom)),
            ("far away", Point::new(5000, 5000)),
        ] {
            assert_eq!(grid.cell_at(point), None, "{label} of the grid must resolve to no cell");
            grid.handle_event(&Event::mouse_press(point.x, point.y, 1));
        }
        assert!(
            clicked.lock().expect("clicked lock poisoned").is_empty(),
            "a press outside the grid reported a cell"
        );
    }

    /// `#DCDCDC` is a colour a caller can actually ask for.
    ///
    /// # The defect this pins
    ///
    /// The separator colour was `Some(Color::rgb(220,220,220))` and the draw compared against that
    /// exact value as a **sentinel**: `if line_color == Color::rgb(220,220,220) { themed }`. Two
    /// consequences, and the first is the one that is a correctness problem rather than a smell —
    /// an application that wanted its grid lines in `#DCDCDC` asked for them and got the theme's
    /// border colour instead, with no error and nothing to report. The second is that the property
    /// route could not distinguish "the caller set nothing" from "the caller set that grey".
    ///
    /// The assertions cover both: the requested grey is painted as requested, and it is *different*
    /// from what an unset grid paints. The second half is what makes this a test of the sentinel
    /// rather than of a single value.
    #[test]
    fn a_caller_can_ask_for_the_separator_colour_that_used_to_be_the_sentinel() {
        use crate::widget::svg::render_to_svg;
        let _theme_guard = crate::style::theme_test_guard();

        // The sentinel's own value, in both the accessor and the property route.
        use crate::widget::capability::types::CapabilityValue as V;
        use crate::widget::capability::write_widget_property_by_name;
        let sentinel_hex = Color::rgb(220, 220, 220).to_hex_rgba();
        let mut asked = GridWidget::with_dimensions(Rect::new(0, 0, 120, 120), 2, 2);
        write_widget_property_by_name(&mut asked, "line_color", V::String(sentinel_hex.clone()))
            .expect("an explicit separator colour is a valid write");
        assert_eq!(
            asked.line_color(),
            Some(Some(Color::rgb(220, 220, 220))),
            "the caller's colour is stored as an explicit choice, not collapsed into the default"
        );

        // A grid that was never given a colour follows the theme.
        let unset = GridWidget::with_dimensions(Rect::new(0, 0, 120, 120), 2, 2);
        assert_eq!(
            unset.line_color(),
            Some(None),
            "an unset separator is \"follow the theme\", which is distinct from any colour"
        );

        // And the two paint differently -- which is the whole point: the old code made them paint
        // the same, so the requested grey was unreachable.
        let asked_svg = render_to_svg(&mut asked);
        let mut unset = unset;
        let unset_svg = render_to_svg(&mut unset);
        assert_ne!(
            asked_svg, unset_svg,
            "a requested separator colour must change the picture, or it was silently ignored"
        );
    }

    /// Disabling the separators is still expressible, and is distinct from "follow the theme".
    #[test]
    fn no_separators_is_still_the_null_write() {
        use crate::widget::capability::types::CapabilityValue as V;
        use crate::widget::capability::{
            read_widget_property_by_name, write_widget_property_by_name,
        };
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 120, 120), 2, 2);
        write_widget_property_by_name(&mut grid, "line_color", V::Null)
            .expect("null disables the lines");
        assert_eq!(grid.line_color(), None, "disabled is the outer none");
        assert_eq!(
            read_widget_property_by_name(&grid, "line_color").expect("publishable"),
            V::Null,
            "and it reads back as null"
        );
    }

    /// A paged matrix fills the control with the rows it shows, not with a share of every
    /// row in the model.
    #[test]
    fn a_paged_grid_fills_the_control_with_its_visible_rows() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 100, 100), 8, 2);
        grid.set_page_rows(Some(2));
        assert_eq!(grid.page_count(), 4);
        assert_eq!(grid.cell_height(), 50, "two visible rows share the 100 px body");

        let changed = std::sync::Arc::new(std::sync::Mutex::new(Vec::<u32>::new()));
        let sink = std::sync::Arc::clone(&changed);
        grid.page_changed.connect(move |page| sink.lock().unwrap().push(*page));
        grid.set_page(2);
        assert_eq!(grid.page(), 2);
        assert_eq!(*changed.lock().unwrap(), vec![2]);
    }

    /// The grid owns per-cell text and a heading band; both are painted from that model.
    #[test]
    fn cell_text_and_headers_are_drawn_and_round_trip() {
        use crate::widget::svg::render_to_svg;
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 200, 100), 2, 2);
        let empty = render_to_svg(&mut grid);
        assert!(grid.set_cell_text(0, 0, "Alpha"));
        assert!(grid.set_cell_text(1, 1, "Beta"));
        assert!(!grid.set_cell_text(4, 0, "out of range"));
        assert_eq!(grid.cell_text(0, 0), "Alpha");
        grid.set_headers(vec!["One".to_string(), "Two".to_string()]);

        let painted = render_to_svg(&mut grid);
        assert_ne!(empty, painted, "cell text and headings change the picture");

        // Escape clears the selection without clearing the focus.
        grid.select_cell((1, 1));
        assert_eq!(grid.selected_cells().len(), 1);
        grid.handle_event(&Event::key_press(27, 0));
        assert!(grid.selected_cells().is_empty());
    }

    #[test]
    fn set_geometry_updates_cell_dimensions() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 100, 100), 2, 2);
        assert_eq!(grid.cell_width(), 50);
        assert_eq!(grid.cell_height(), 50);

        grid.set_geometry(Rect::new(0, 0, 200, 300));
        assert_eq!(grid.cell_width(), 100);
        assert_eq!(grid.cell_height(), 150);
    }

    /// A still frame reuses the span/selection/offset tables; a model or viewport change rebuilds
    /// them (SP-114).
    #[test]
    fn the_frame_tables_are_reused_until_the_model_or_viewport_moves() {
        use crate::widget::svg::render_to_svg;
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 120, 120), 2, 2);

        let _ = render_to_svg(&mut grid);
        assert_eq!(grid.frame_builds, 1, "the first draw builds the tables");

        // The same model and geometry: no second build.
        let _ = render_to_svg(&mut grid);
        assert_eq!(grid.frame_builds, 1, "a still frame rebuilt the frame tables");

        // A selection change invalidates the selected-cell set.
        grid.select_cell((0, 1));
        let _ = render_to_svg(&mut grid);
        assert_eq!(grid.frame_builds, 2);

        // A viewport change invalidates the column offsets and the cell dimensions.
        grid.set_geometry(Rect::new(0, 0, 200, 200));
        let _ = render_to_svg(&mut grid);
        assert_eq!(grid.frame_builds, 3);
    }

    /// Row headings reserve a leading band, so the matrix starts to the right of it and every cell
    /// shares what is left (SP-115).
    #[test]
    fn row_headers_reserve_a_leading_band() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 200, 100), 2, 2);
        assert_eq!(grid.cell_at(Point::new(10, 10)), Some((0, 0)));
        assert_eq!(grid.column_width(0), 100);

        grid.set_row_headers(vec![String::from("Alpha"), String::from("Beta")]);
        assert_eq!(grid.row_header_width(), GRID_ROW_HEADER_WIDTH);
        // The heading column is not part of the matrix any more.
        assert_eq!(grid.cell_at(Point::new(10, 10)), None);
        assert_eq!(grid.cell_at(Point::new(GRID_ROW_HEADER_WIDTH as i32 + 10, 10)), Some((0, 0)));
        // Two columns share the 140 px left of the heading band.
        assert_eq!(grid.column_width(0), 70);
        assert_eq!(grid.column_width(1), 70);

        grid.set_row_headers(Vec::new());
        assert_eq!(grid.row_header_width(), 0);
        assert_eq!(grid.cell_at(Point::new(10, 10)), Some((0, 0)));
    }

    /// Frozen row/column bands and horizontal scrolling are opt-in; their defaults reproduce the
    /// historical grid exactly (SP-115).
    #[test]
    fn frozen_bands_and_horizontal_scroll_are_opt_in() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 120, 100), 3, 4);
        assert_eq!(grid.frozen_columns(), 0);
        assert_eq!(grid.frozen_rows(), 0);
        assert_eq!(grid.scroll_column(), 0);
        assert_eq!(grid.cell_at(Point::new(10, 10)), Some((0, 0)));
        assert_eq!(grid.cell_rect(0, 3).map(|rect| rect.x), Some(90), "every column paints");

        // Pin column 0, then scroll the band to column 2.
        grid.set_frozen_columns(1);
        assert_eq!(
            grid.cell_at(Point::new(10, 10)),
            Some((0, 0)),
            "the pinned column keeps its slot"
        );
        assert!(grid.set_scroll_column(2));
        assert!(!grid.set_scroll_column(9), "a column outside the grid cannot become first");
        let pinned = grid.cell_rect(0, 0).expect("the pinned column is always painted");
        assert_eq!(pinned.x, 0);
        assert_eq!(grid.cell_rect(0, 1), None, "a scrolled-past column has no rectangle");
        let scrolled = grid.cell_rect(0, 2).expect("the scrolled-to column is painted");
        assert_eq!(scrolled.x, pinned.width as i32, "it starts right of the pinned band");
        assert_eq!(grid.cell_at(Point::new(scrolled.x + 1, 10)), Some((0, 2)));

        // Pin row 0 above the scrolling window.
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 100, 90), 3, 2);
        grid.set_frozen_rows(1);
        let first = grid.cell_rect(0, 0).expect("the pinned row is painted");
        let second = grid.cell_rect(1, 0).expect("the window starts below the pinned row");
        assert_eq!(second.y, first.y + first.height as i32);
        assert_eq!(grid.cell_at(Point::new(10, first.y + 1)), Some((0, 0)));
        assert_eq!(grid.cell_at(Point::new(10, second.y + 1)), Some((1, 0)));

        // Paging and freezing together: the pinned row survives the page change and is not
        // repeated inside the page's window.
        let mut paged = GridWidget::with_dimensions(Rect::new(0, 0, 100, 90), 6, 2);
        paged.set_page_rows(Some(3));
        paged.set_page(1);
        paged.set_frozen_rows(1);
        assert!(paged.cell_rect(0, 0).is_some(), "the pinned row is not paged away");
        assert!(paged.cell_rect(2, 0).is_none(), "the pinned band is not repeated below");
        assert!(paged.cell_rect(3, 0).is_some(), "the page's first row is the window's first");

        // Freezing is bounded by the grid's shape.
        paged.set_frozen_rows(99);
        assert_eq!(paged.frozen_rows(), 6);
    }

    /// Editing is off by default; when enabled, a double-click starts it and Enter commits the
    /// buffer into the cell, emitting `cell_edited` (SP-115).
    #[test]
    fn in_place_editing_is_opt_in_and_commits_the_buffer() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 100, 100), 2, 2);
        grid.handle_event(&Event::mouse_double_click(10, 10, 1, 0));
        assert_eq!(grid.editing_cell(), None, "a read-only grid must not start an edit");
        assert!(!grid.begin_edit(0, 0));

        let edited = Arc::new(Mutex::new(Vec::<(u32, u32, String)>::new()));
        let sink = edited.clone();
        grid.cell_edited.connect(move |cell| {
            if let Ok(mut guard) = sink.lock() {
                guard.push((*cell).clone());
            }
        });

        grid.set_editable(true);
        grid.handle_event(&Event::mouse_double_click(10, 10, 1, 0));
        assert_eq!(grid.editing_cell(), Some((0, 0)));
        grid.handle_event(&Event::text_input("Hello"));
        grid.handle_event(&Event::key_press(13, 0));

        assert_eq!(grid.editing_cell(), None);
        assert_eq!(grid.cell_text(0, 0), "Hello");
        assert_eq!(
            edited.lock().expect("edited lock poisoned").clone(),
            vec![(0, 0, String::from("Hello"))]
        );
    }

    /// Shrinking the matrix drops every cell reference that no longer names a cell.
    ///
    /// # What this pins
    ///
    /// `sync_cells` resized the text but left the selection, focus, hover and edit target alone.
    /// A selected `(2, 2)` in a grid shrunk to one row survived, and the property route reported
    /// index 8 while writing 8 back was refused as `OutOfRange`.
    #[test]
    fn shrinking_the_matrix_prunes_selection_focus_hover_and_the_edit_target() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 300, 300), 3, 3);
        grid.set_editable(true);
        grid.handle_event(&Event::mouse_move(250, 250));
        grid.select_cell((2, 2));
        assert!(grid.begin_edit(2, 2));
        assert_eq!(grid.hovered_cell, Some((2, 2)));

        grid.set_rows(1);
        assert!(grid.selected_cells().is_empty(), "a row that no longer exists is not selected");
        assert_eq!(grid.focused_cell, Some((0, 2)), "focus is relocated into the matrix");
        assert_eq!(grid.hovered_cell, None, "the old hover names no cell");
        assert_eq!(grid.editing_cell(), None, "the edit target disappeared");

        grid.select_cell((0, 2));
        grid.set_columns(1);
        assert!(grid.selected_cells().is_empty(), "the column is gone as well");
        assert_eq!(grid.focused_cell, Some((0, 0)), "both axes are clamped");
    }

    /// A dimension or spacing change asks the parent to re-run layout.
    ///
    /// # What this pins
    ///
    /// All three setters change `size_hint` but only requested a repaint, so an auto-layout
    /// parent kept the rectangle the old hint produced (`set_columns(4)` never widened the grid).
    #[test]
    fn changing_the_dimensions_and_spacing_requests_a_fresh_layout() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 120, 80), 2, 2);
        let layouts = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&layouts);
        grid.base().layout_requested.connect(move || {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        grid.set_columns(4);
        assert_eq!(layouts.load(Ordering::SeqCst), 1);
        grid.set_rows(4);
        assert_eq!(layouts.load(Ordering::SeqCst), 2);
        grid.set_spacing(6);
        assert_eq!(layouts.load(Ordering::SeqCst), 3);
    }

    /// Re-configuring paging publishes the page the reset landed on.
    ///
    /// # What this pins
    ///
    /// `set_page_rows` reset `page` to 0 without emitting `page_changed`, while `set_page` did
    /// emit it — so a host mirroring the page missed the reset.
    #[test]
    fn resetting_the_page_rows_publishes_the_page_change() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 100, 100), 8, 2);
        grid.set_page_rows(Some(2));
        grid.set_page(2);
        assert_eq!(grid.page(), 2);

        let changed = Arc::new(Mutex::new(Vec::<u32>::new()));
        let sink = Arc::clone(&changed);
        grid.page_changed.connect(move |page| sink.lock().unwrap().push(*page));

        grid.set_page_rows(Some(4));
        assert_eq!(grid.page(), 0);
        assert_eq!(*changed.lock().unwrap(), vec![0], "the reset is published");
    }

    /// Leaving the grid clears the hover wash.
    ///
    /// # What this pins
    ///
    /// There was no `MouseLeave` arm, so the last hovered cell stayed lit after the pointer left
    /// the control.
    #[test]
    fn leaving_the_grid_clears_the_hover_wash() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 100, 100), 2, 2);
        grid.handle_event(&Event::mouse_move(75, 25));
        assert_eq!(grid.hovered_cell, Some((0, 1)));

        grid.handle_event(&Event::mouse_leave(200, 200));
        assert_eq!(grid.hovered_cell, None, "the pointer is no longer over a cell");
    }

    /// Numeric cells are recognised without allocating, and the heading/editing properties
    /// round-trip through the capability contract.
    #[test]
    fn numeric_cells_and_the_new_capability_properties_round_trip() {
        assert!(is_numeric_cell_text("42"));
        assert!(is_numeric_cell_text(" -3.5 "));
        assert!(is_numeric_cell_text("$1.20"));
        assert!(is_numeric_cell_text("75%"));
        assert!(!is_numeric_cell_text("Apple"));
        assert!(!is_numeric_cell_text(""));
        assert!(!is_numeric_cell_text("NaN"));

        use crate::widget::capability::types::CapabilityValue as V;
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 120, 80), 2, 2);
        assert_eq!(grid.get("row_headers"), Ok(V::Tuple(crate::compat::Vec::new())));
        assert_eq!(grid.get("editable"), Ok(V::Bool(false)));

        grid.set("row_headers", V::Tuple(vec![V::String("R1".to_string())])).unwrap();
        grid.set("editable", V::Bool(true)).unwrap();
        assert_eq!(grid.row_headers(), &[String::from("R1")]);
        assert!(grid.is_editable());
        assert_eq!(grid.get("editable"), Ok(V::Bool(true)));
        for name in grid.property_names() {
            assert!(grid.get(name).is_ok(), "published property {name} must be readable");
        }
    }

    /// The `cells` record property round-trips every cell's kind, text and choices.
    #[test]
    fn cells_property_round_trips_and_refuses_malformed_records() {
        use crate::widget::capability::types::CapabilityValue as V;
        use crate::widget::capability::{RecordList, RecordValue};
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 240, 120), 2, 2);
        let list = RecordList::from_items(
            &GRID_CELL_SCHEMA,
            vec![
                RecordValue::new()
                    .with("row", V::UInt(0))
                    .with("column", V::UInt(0))
                    .with("kind", V::String("number".to_string()))
                    .with("text", V::String("42".to_string())),
                RecordValue::new()
                    .with("row", V::UInt(0))
                    .with("column", V::UInt(1))
                    .with("kind", V::String("choice".to_string()))
                    .with("text", V::String("One".to_string()))
                    .with(
                        "choices",
                        V::Tuple(vec![V::String("One".to_string()), V::String("Two".to_string())]),
                    ),
            ],
        );
        grid.set("cells", V::Records(list)).expect("cells is writable");
        assert_eq!(grid.cell_kind(0, 0), GridCellKind::Number);
        assert_eq!(grid.cell_text(0, 0), "42");
        assert_eq!(grid.cell_kind(0, 1), GridCellKind::Choice);
        assert_eq!(grid.cell_choices(0, 1), &["One".to_string(), "Two".to_string()]);
        // Cells not named by the list are cleared.
        assert_eq!(grid.cell_text(1, 1), "");
        assert_eq!(grid.cell_kind(1, 1), GridCellKind::Text);

        match grid.get("cells").expect("cells is readable") {
            V::Records(read) => {
                assert_eq!(read.len(), 4);
                assert_eq!(read.items()[1].get("text"), Some(&V::String("One".to_string())));
            }
            other => panic!("cells should read back as Records, got {other:?}"),
        }

        // A duplicate composite address is refused and leaves the grid untouched.
        let duplicate = RecordList::from_items(
            &GRID_CELL_SCHEMA,
            vec![
                RecordValue::new().with("row", V::UInt(0)).with("column", V::UInt(0)),
                RecordValue::new().with("row", V::UInt(0)).with("column", V::UInt(0)),
            ],
        );
        assert!(matches!(
            grid.set("cells", V::Records(duplicate)),
            Err(CapabilityAccessError::ConstraintViolation { .. })
        ));
        assert_eq!(grid.cell_text(0, 0), "42");

        // An out-of-range address is refused.
        let out_of_range = RecordList::from_items(
            &GRID_CELL_SCHEMA,
            vec![RecordValue::new().with("row", V::UInt(5)).with("column", V::UInt(0))],
        );
        assert!(matches!(
            grid.set("cells", V::Records(out_of_range)),
            Err(CapabilityAccessError::OutOfRange)
        ));
    }

    /// Every cell carries a typed content property; number and choice editors follow it.
    #[test]
    fn typed_cells_open_their_own_editors_and_commit_valid_values() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 240, 120), 2, 2);
        grid.set_editable(true);

        assert!(grid.set_cell_content(0, 0, GridCellContent::new(GridCellKind::Number, "10")));
        assert_eq!(grid.cell_content(0, 0).expect("in range").kind, GridCellKind::Number);
        assert_eq!(grid.cell_kind(0, 0), GridCellKind::Number);
        assert!(grid.set_cell_content(
            0,
            1,
            GridCellContent::new(GridCellKind::Choice, "One")
                .with_choices(vec!["One".to_string(), "Two".to_string()])
        ));
        assert_eq!(grid.cell_choices(0, 1), &["One".to_string(), "Two".to_string()]);

        // Number: spinner key steps the value, letters are filtered out of the numeric field.
        assert!(grid.begin_edit(0, 0));
        grid.handle_event(&Event::key_press(38, 0)); // Up
        assert_eq!(grid.edit_text(), "11");
        grid.handle_event(&Event::text_input("x9"));
        assert_eq!(grid.edit_text(), "119");
        grid.handle_event(&Event::key_press(13, 0));
        assert_eq!(grid.cell_text(0, 0), "119");

        // A non-numeric draft leaves the previous number untouched.
        grid.set_cell_text(0, 0, "55");
        assert!(grid.begin_edit(0, 0));
        grid.handle_event(&Event::text_input("abc"));
        grid.handle_event(&Event::key_press(13, 0));
        assert_eq!(grid.cell_text(0, 0), "55");

        // Choice: Space opens the combo list, Down moves the highlight, Enter commits.
        assert!(grid.begin_edit(0, 1));
        grid.handle_event(&Event::key_press(32, 0));
        assert_eq!(grid.edit_popup, GridEditPopup::Choices);
        grid.handle_event(&Event::key_press(40, 0)); // Down
        assert_eq!(grid.edit_text(), "Two");
        grid.handle_event(&Event::key_press(13, 0));
        assert_eq!(grid.cell_text(0, 1), "Two");
    }

    /// Date, time and date-time editors step their values and the calendar popup picks a day.
    #[test]
    fn date_time_and_calendar_editors_step_and_pick_days() {
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 240, 160), 3, 2);
        grid.set_editable(true);

        grid.set_cell_kind(0, 0, GridCellKind::Date);
        grid.set_cell_text(0, 0, "2024-01-31");
        assert!(grid.begin_edit(0, 0));
        grid.handle_event(&Event::key_press(38, 0)); // Up: next day
        assert_eq!(grid.edit_text(), "2024-02-01");
        grid.handle_event(&Event::key_press(34, 0)); // PageDown: next month
        assert_eq!(grid.edit_text(), "2024-03-01");
        grid.cancel_edit();

        grid.set_cell_text(0, 0, "2024-01-31");
        assert!(grid.begin_edit(0, 0));
        let cell = grid.cell_rect(0, 0).expect("the cell is laid out");
        let button = editor_button_rect(cell);
        grid.handle_event(&Event::mouse_press(
            button.x + button.width as i32 / 2,
            button.y + button.height as i32 / 2,
            1,
        ));
        assert_eq!(grid.edit_popup, GridEditPopup::Calendar);
        assert_eq!(grid.edit_calendar_month, 1);
        let popup = calendar_popup_rect(grid.geometry(), cell);
        let (_, _, _, _, cal_grid, col_w, row_h) = calendar_geometry(popup);
        let first = weekday_of_date(2024, 1, 1);
        let index = first + 14; // 15 January
        let col = (index % 7) as i32;
        let row = (index / 7) as i32;
        let day_pos = Point::new(
            cal_grid.x + col * col_w as i32 + col_w as i32 / 2,
            cal_grid.y + row * row_h as i32 + row_h as i32 / 2,
        );
        grid.handle_event(&Event::mouse_press(day_pos.x, day_pos.y, 1));
        assert_eq!(grid.edit_popup, GridEditPopup::None);
        assert_eq!(grid.edit_text(), "2024-01-15");
        grid.handle_event(&Event::key_press(13, 0));
        assert_eq!(grid.cell_text(0, 0), "2024-01-15");

        grid.set_cell_kind(0, 1, GridCellKind::Time);
        grid.set_cell_text(0, 1, "09:30");
        assert!(grid.begin_edit(0, 1));
        grid.handle_event(&Event::key_press(39, 0)); // Right: minute section
        grid.handle_event(&Event::key_press(38, 0)); // Up: minute + 1
        assert_eq!(grid.edit_text(), "09:31");
        grid.handle_event(&Event::key_press(37, 0)); // Left: hour section
        grid.handle_event(&Event::key_press(38, 0)); // Up: hour + 1
        assert_eq!(grid.edit_text(), "10:31");
        grid.handle_event(&Event::key_press(13, 0));
        assert_eq!(grid.cell_text(0, 1), "10:31");

        grid.set_cell_kind(1, 0, GridCellKind::DateTime);
        grid.set_cell_text(1, 0, "2024-01-01 00:00");
        assert!(grid.begin_edit(1, 0));
        let shift = u32::from(crate::shortcut::Modifiers::SHIFT.bits());
        grid.handle_event(&Event::key_press(38, shift)); // Shift+Up: minute + 1
        assert_eq!(grid.edit_text(), "2024-01-01 00:01");
        grid.handle_event(&Event::key_press(38, 0)); // Up: next day
        assert_eq!(grid.edit_text(), "2024-01-02 00:01");
        grid.handle_event(&Event::key_press(13, 0));
        assert_eq!(grid.cell_text(1, 0), "2024-01-02 00:01");
    }

    /// The typed editors and both popups paint without escaping the grid rectangle.
    #[test]
    fn typed_editors_and_popups_paint_inside_the_grid() {
        use crate::widget::svg::render_to_svg;
        let _theme_guard = crate::style::theme_test_guard();
        let mut grid = GridWidget::with_dimensions(Rect::new(0, 0, 240, 160), 3, 2);
        grid.set_editable(true);
        grid.set_cell_kind(0, 0, GridCellKind::Date);
        grid.set_cell_text(0, 0, "2024-01-15");
        assert!(grid.begin_edit(0, 0));
        grid.open_calendar_for_edit(0, 0);
        assert!(render_to_svg(&mut grid).contains("<path"));
        grid.cancel_edit();

        grid.set_cell_kind(0, 1, GridCellKind::Choice);
        grid.set_cell_text(0, 1, "One");
        grid.set_cell_choices(
            0,
            1,
            vec!["One".to_string(), "Two".to_string(), "Three".to_string()],
        );
        assert!(grid.begin_edit(0, 1));
        grid.open_choices_for_edit(0, 1);
        assert!(render_to_svg(&mut grid).contains("<path"));
        grid.handle_event(&Event::key_press(27, 0));
        assert_eq!(grid.edit_popup, GridEditPopup::None);
        assert!(grid.editing_cell().is_some(), "Escape closes the popup before the editor");
        grid.handle_event(&Event::key_press(27, 0));
        assert_eq!(grid.editing_cell(), None);
    }
}
