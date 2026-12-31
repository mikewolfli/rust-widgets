// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Combo box widget — a text field with a drop-down indicator (BLUE13 R2.4).
//!
//! # The indicator drives the value's box, and both come from one derivation
//!
//! The indicator is part of the control's trailing chrome, and the value's box must *yield*
//! to it: the shared relation states this as `rightPadding: padding + indicator.width`, and
//! the reason is that a fixed text inset and a fixed indicator inset are two unrelated
//! derivations from the *same* edge. A wider indicator — or a larger font measuring one —
//! then overlaps the value instead of pushing it. The previous form could not express that
//! at all: the value's width was `rect.width - (PADDING + ARROW_SIZE + PADDING)` and the
//! indicator sat at `rect.x + rect.width - PADDING - ARROW_SIZE`, two spellings of one fact
//! in two different orders.
//!
//! BLUE22 §B.8 asks for `HBox` with the direction-appropriate padding, so both boxes come from
//! `IndicatorGeometry::column_widths`: the value column (which fills) and the indicator column,
//! stated as "the value takes what the indicator does not", which makes "the value yields to the
//! indicator" true by construction rather than by two subtractions that happen to agree.

#[cfg(all(alloc_frugal, bare_metal))]
use num_traits::Float;
#[cfg(full_widgets)]
use crate::compat::{lock, Arc, Mutex};
use crate::compat::{HashMap, Instant, Rc, RefCell, String, ToString, Vec};
use crate::core::{Color, Font, HorizontalAlignment, Point, Rect, Size};
use crate::event::key_codes;
use crate::event::{wheel::WheelScroll, Event, EventHandler};
use crate::render::RenderContext;
#[cfg(full_widgets)]
use crate::signal::ConnectionScope;
use crate::signal::{GenericSignal, Signal1};
use crate::style::EdgeOffsets;
use crate::widget::capability::coercion::{
    expect_bool, expect_horizontal_alignment, expect_string, expect_string_list,
    expect_text_direction, expect_usize, horizontal_alignment_to_str, text_direction_to_str,
};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
#[cfg(full_widgets)]
use crate::widget::companions::{DropDownPopupHost, PopupItem as HostPopupItem};
use crate::widget::input_widgets::suggestion_popup::{MatchMode, PopupItem, SuggestionPopup};
use crate::widget::metrics::{
    active_profile, dimensions, effective_font, estimate_text_width, focus_ring_color,
    profile_metrics, ControlMetrics, FocusRing, FOCUS_RING_WIDTH,
};
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};

/// Space between the indicator's leading edge and the end of the value's box.
///
/// Half the field's own horizontal padding, so the gap between the value and the indicator is
/// visibly tighter than the gap between the value and the field's edge — the reading every
/// toolkit uses, and a *relation* rather than a third independent numeral.
const INDICATOR_LEADING_GAP: u32 = dimensions::TEXT_FIELD_PADDING_H / 2;

/// The box the drop-down indicator occupies, and the space the value leaves for it.
///
/// # Why the two boxes come from one derivation
///
/// The indicator's box, the value's right inset and the value's available width were three
/// separate computations in `draw`, all spelled from the same two numerals (`PADDING = 4`,
/// `ARROW_SIZE = 8`) in three different orders, and none of them was reachable from a test.
/// Both boxes now come from [`IndicatorGeometry::column_widths`], which is what makes "the value
/// yields to the indicator" a property the suite can assert instead of a coincidence.
#[derive(Debug, Clone, Copy, PartialEq)]
struct IndicatorGeometry {
    /// The triangle's bounding box.
    box_rect: Rect,
    /// The rectangle the value text may occupy.
    text_box: Rect,
    /// The wide indicator column the triangle is the leading slice of.
    ///
    /// Kept so a right-to-left mirror can reflect the **column** rather than the slice: the column
    /// carries the field's trailing inset, and reflecting only the narrow box would drop the inset
    /// on the wrong side of it. Private because it is a derivation detail — callers want the two
    /// boxes, and publishing the middle value would invite a second way to compute them.
    column: Rect,
}

impl IndicatorGeometry {
    /// Re-slices the triangle's box out of the current column, on the side that faces the inside.
    ///
    /// # Why the side is a parameter
    ///
    /// In a left-to-right field the triangle is the column's **leading** slice, so the field's
    /// trailing inset ends up outside it against the band's right edge. A right-to-left field is the
    /// mirror: the triangle is the column's **trailing** slice, and the same inset ends up outside it
    /// against the band's left edge. Picking the wrong slice puts the icon hard against the band's
    /// edge with the inset on its inner side — a visible asymmetry that only shows up in one
    /// direction.
    fn recompute_box(&mut self, mirror: bool) {
        let width = self.box_rect.width.min(self.column.width);
        let x = if mirror {
            self.column.x + self.column.width as i32 - width as i32
        } else {
            self.column.x
        };
        self.box_rect.x = x;
        self.box_rect.width = width;
    }
    /// Assembles the field's three columns and reports the two boxes.
    ///
    /// `line_height` is a parameter rather than measured here, for the same reason
    /// `CheckBox::indicator_rect` takes one: the indicator must sit on the *value's* line box,
    /// and only the caller knows which font the value is drawn in. Deriving the two from the
    /// band's midpoint instead is how a glyph ends up half a line from the text it labels.
    ///
    /// # The children and what each is for
    ///
    /// 1. **The value column**, which declares `fill`: it takes whatever the trailing columns
    ///    leave. Its own floor is the field's leading padding, so a band narrower than the
    ///    indicator plus that padding collapses it to zero rather than inverting it.
    ///    Its trailing margin is the gap to the indicator, expressed on the value's *own*
    ///    trailing side — a margin, so it is room the text never draws in.
    /// 2. **The indicator column**, which declares the field's trailing padding on its own
    ///    trailing side, so the indicator lines up with the value's leading inset. That symmetry is
    ///    the whole reason the box is derived from the band rather than from the control's
    ///    rectangle.
    ///
    /// Two children rather than three: the leading gap rides on the value column's trailing
    /// margin, which is how [`LayoutParams`] expresses inter-element space — a third child holding
    /// a fixed gap would be a column whose only job is to be empty.
    /// [`Self::for_band_in`] for an explicit writing direction.
    ///
    /// # How the mirror is expressed
    ///
    /// The boxes are derived **once**, left-to-right, and then reflected within the band when the
    /// direction is right-to-left. Deriving a second set of rectangles for RTL is what makes the two
    /// directions drift — BLUE21 §4.3's lesson is that both directions must share **one inset** — so
    /// the reflection is applied to the finished boxes rather than to the arithmetic that produced
    /// them.
    ///
    /// A horizontal reflection of a box inside the band is exact: `x' = band.right - (x - band.x) -
    /// width`. Because the two boxes tile the band's width, the reflected pair tiles it too, and the
    /// values that were adjacent inward stay adjacent inward — which is the relation the row exists
    /// to state.
    fn for_band_in(band: Rect, line_height: u32, direction: crate::core::TextDirection) -> Self {
        let mut placed = Self::for_band_ltr(band, line_height);
        if !direction.is_right_to_left() {
            return placed;
        }
        // Mirror the two **columns**, not the finished boxes. The narrow triangle box is the
        // *leading slice* of the wide indicator column (which also carries the field's trailing
        // inset), so reflecting only the slice would place it at a third position: the inset has to
        // travel with the column it belongs to. That is the "both directions share one inset" rule
        // BLUE21 §4.3 records, expressed as one reflection of the pair.
        let band_right = band.x + band.width as i32;
        let reflect = |rect: Rect| -> Rect {
            let x = band_right - (rect.x - band.x) - rect.width as i32;
            Rect::new(x, rect.y, rect.width, rect.height)
        };
        placed.text_box = reflect(placed.text_box);
        placed.column = reflect(placed.column);
        placed.recompute_box(true);
        placed
    }

    /// The two columns' widths: the value's (including its gap to the indicator) and the
    /// indicator's (including the field's trailing inset).
    ///
    /// # The two cases
    ///
    /// * The band holds both columns: the indicator keeps the width it declares — its own icon plus
    ///   the field's trailing inset — and the value takes the remainder. That is the `fill` column's
    ///   statement, and it is why the value stops one gap short of the indicator.
    /// * The band is narrower than the two columns' sum: tiling at their preferred sizes cannot
    ///   work, so the shortfall is shared **proportionally** (G-1). Giving the indicator its full
    ///   width would take the whole shortfall out of the value and, on a narrow enough field, leave
    ///   no value at all; scaling keeps the icon's share, so the drop-down affordance is never the
    ///   part that disappears. The integer remainder goes to the leading column so the pair sums to
    ///   exactly `band_width`.
    fn column_widths(band_width: u32, indicator_width: u32) -> (u32, u32) {
        // The value column's outer width is its floor (the field's leading padding) plus the gap it
        // carries on its trailing side; the indicator column's is its icon plus the trailing inset.
        let value_outer = dimensions::TEXT_FIELD_PADDING_H + INDICATOR_LEADING_GAP;
        let column_outer = indicator_width + dimensions::TEXT_FIELD_PADDING_H;
        let total = value_outer.saturating_add(column_outer);
        if total <= band_width || total == 0 {
            (band_width - column_outer.min(band_width), column_outer.min(band_width))
        } else {
            let scaled = |width: u32| -> u32 {
                ((u64::from(width) * u64::from(band_width)) / u64::from(total)) as u32
            };
            let value = scaled(value_outer);
            let column = scaled(column_outer);
            let short = band_width.saturating_sub(value.saturating_add(column));
            (value + short, column)
        }
    }

    /// The left-to-right geometry, which is the only one written out.
    ///
    /// `line_height` measures the box the triangle may occupy; it is not the text's band. The value
    /// text is centred in the **field band** (its `text_box` carries the band's height, which is what
    /// [`RenderContext::text_line`] centres in), because the indicator is centred on the band too —
    /// two different vertical anchors is how the value used to sit half a line above its arrow.
    fn for_band_ltr(band: Rect, line_height: u32) -> Self {
        let indicator_width = dimensions::BUTTON_ICON_SIZE.min(band.width);
        let height = line_height.min(band.height);
        let (value_width, column_width) = Self::column_widths(band.width, indicator_width);
        // The value column's drawn box excludes the gap it carries on its trailing side; the text
        // never draws in that gap, which is what keeps "the value yields to the indicator" true
        // without the value having to know the indicator's own size.
        let text_box = Rect::new(
            band.x,
            band.y,
            value_width.saturating_sub(INDICATOR_LEADING_GAP),
            band.height,
        );
        let column = Rect::new(band.x + value_width as i32, band.y, column_width, height);
        let box_rect = Rect::new(
            column.x,
            band.y + (band.height.saturating_sub(height) / 2) as i32,
            column.width.min(indicator_width),
            height,
        );
        Self { box_rect, text_box, column }
    }

    /// The triangle's three points, derived from its own box.
    ///
    /// The points were previously computed as three loose `y` values around the field's
    /// middle line with the half-width spelled inline, which made the shape a fourth
    /// expression of the same fact and left it unclamped when the field was short.
    fn points(&self) -> [Point; 3] {
        let b = self.box_rect;
        let mid_y = b.y + b.height as i32 / 2;
        let half_height = b.height as i32 / 4;
        [
            Point::new(b.x, mid_y - half_height),
            Point::new(b.x + b.width as i32, mid_y - half_height),
            Point::new(b.x + b.width as i32 / 2, mid_y + half_height),
        ]
    }
}

// ─────────────────── Shared drop-down window (I-133) ───────────────────

/// The fixed-height row window both `ComboBox` and `Dropdown` paint below their field.
///
/// # Why this is extracted
///
/// The two controls were two implementations of one popup: both clamped a scroll offset against
/// a row cap, both kept a selected row inside the painted window, both mapped a row index to a
/// rectangle in that window, and both resolved a pointer to a row through the same arithmetic.
/// The copies drifted the moment one of them gained a rule the other did not, so the kernel is
/// stated once here and both controls call it (I-133).
///
/// # What is *not* shared
///
/// The decorated row itself, the collapsed field and the popup anchor stay with each control:
/// a combo box hangs its list from the field band and paints icons/hints, while a dropdown hangs
/// it from the control's own bottom edge. Those are appearance facts, not window facts.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PopupWindow {
    /// First painted row.
    offset: usize,
    /// How many rows are painted at once, or `None` for "all of them".
    max_visible: Option<usize>,
}

impl PopupWindow {
    /// A window showing every row from the top.
    pub(crate) const fn new() -> Self {
        Self { offset: 0, max_visible: None }
    }

    /// The first painted row.
    pub(crate) fn offset(&self) -> usize {
        self.offset
    }

    /// The row cap, or `None` when the list is uncapped.
    pub(crate) fn max_visible(&self) -> Option<usize> {
        self.max_visible
    }

    /// Sets the row cap; `None` restores an uncapped list.
    pub(crate) fn set_max_visible(&mut self, max_visible: Option<usize>) {
        self.max_visible = max_visible.map(|value| value.max(1));
    }

    /// How many rows one page holds for a list of `rows` rows.
    pub(crate) fn page_size(&self, rows: usize) -> usize {
        self.max_visible.map(|max| max.max(1)).unwrap_or(rows).max(1)
    }

    /// The painted row count for a list of `rows` rows.
    pub(crate) fn window_rows(&self, rows: usize) -> usize {
        self.page_size(rows).min(rows)
    }

    /// `offset` clamped so the window stays inside a list of `rows` rows.
    pub(crate) fn clamp_offset(&self, rows: usize) -> usize {
        let page = self.page_size(rows);
        self.offset.min(rows.saturating_sub(page.min(rows)))
    }

    /// Sets the first painted row, clamped to the rows that exist; returns whether it moved.
    pub(crate) fn set_offset(&mut self, offset: usize, rows: usize) -> bool {
        let next = offset.min(rows.saturating_sub(self.page_size(rows).min(rows)));
        if self.offset == next {
            return false;
        }
        self.offset = next;
        true
    }

    /// Moves the window so `index` is inside it, moving as little as it takes.
    pub(crate) fn ensure_visible(&mut self, index: usize, rows: usize) {
        if rows == 0 {
            self.offset = 0;
            return;
        }
        let page = self.page_size(rows);
        if index < self.offset {
            self.offset = index;
        } else if index >= self.offset + page {
            self.offset = index + 1 - page;
        }
        self.offset = self.clamp_offset(rows);
    }

    /// The rows currently inside the window: `start..end`.
    pub(crate) fn visible_range(&self, rows: usize) -> (usize, usize) {
        let start = self.clamp_offset(rows);
        (start, (start + self.page_size(rows)).min(rows))
    }

    /// The rectangle of `row` inside `list`, where `row` is relative to the first painted row.
    pub(crate) fn row_box(list: Rect, row_height: u32, row: usize) -> Rect {
        Rect::new(
            list.x,
            list.y + (row_height.saturating_mul(row as u32)) as i32,
            list.width,
            row_height,
        )
    }

    /// The rectangle of a list of `rows` rows, anchored at `list`.
    pub(crate) fn window_rect(list: Rect, row_height: u32, rows: usize) -> Rect {
        Rect::new(list.x, list.y, list.width, row_height.saturating_mul(rows as u32))
    }

    /// The row under `pos` in a list of `rows` rows, or `None` when the point misses it.
    pub(crate) fn row_at(
        &self,
        pos: Point,
        list: Rect,
        row_height: u32,
        rows: usize,
    ) -> Option<usize> {
        let hit = Self::window_rect(list, row_height, self.window_rows(rows).max(1));
        if !hit.contains_point(pos) {
            return None;
        }
        let row_height = row_height.max(1) as i32;
        let row = (pos.y - list.y) / row_height;
        if row < 0 {
            return None;
        }
        let index = self.offset() + row as usize;
        (index < rows).then_some(index)
    }
}

/// The first enabled row at or after `start` whose label begins with `prefix`, wrapping once.
///
/// Both controls' type-ahead read this: the prefix is folded once and compared byte-wise, so a
/// keystroke does not allocate a lowercased copy of every label (I-P05, I-133).
pub(crate) fn prefix_row(
    labels: &[String],
    prefix: &str,
    start: usize,
    is_enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    let needle = crate::widget::input_widgets::text_match::fold(prefix);
    let count = labels.len();
    if count == 0 {
        return None;
    }
    (0..count).map(|offset| (start + offset) % count).find(|&index| {
        is_enabled(index)
            && crate::widget::input_widgets::text_match::starts_with(&labels[index], &needle)
    })
}

/// The nearest enabled row strictly before or after `from`.
///
/// This is the arrow-key step both controls use while their list is open: a disabled row is not a
/// navigation target, so the mark skips it instead of stopping on a row a press would refuse.
pub(crate) fn neighbour_row(
    count: usize,
    from: usize,
    forward: bool,
    is_enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    if forward {
        (from.saturating_add(1)..count).find(|&index| is_enabled(index))
    } else {
        (0..from.min(count)).rev().find(|&index| is_enabled(index))
    }
}

/// A completion provider: given the typed prefix, returns candidate strings.
pub type ComboBoxCompleter = Rc<dyn Fn(&str) -> Vec<String>>;

/// Presentation metadata for one combo-box row.
///
/// The label vector stays the public item accessor, so a host that only deals in strings is
/// unchanged; this carries the per-item extras a combo box tends to grow. Every field is
/// optional or defaults to the plain state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ComboBoxItem {
    /// A short glyph or marker drawn before the label.
    pub icon: Option<String>,
    /// A caller-owned data token.
    pub data: Option<String>,
    /// Whether the row can be selected.
    pub enabled: bool,
}

impl ComboBoxItem {
    /// Creates a plain, enabled row.
    pub fn new() -> Self {
        Self { icon: None, data: None, enabled: true }
    }

    /// Sets the row's icon text.
    pub fn with_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Attaches a caller-owned data token.
    pub fn with_data(mut self, data: impl Into<String>) -> Self {
        self.data = Some(data.into());
        self
    }

    /// Marks the row as disabled.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// What an editable combo box does with a value that is not already an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ComboBoxInsertPolicy {
    /// The typed value is selected only when it matches an existing item.
    NoInsert,
    /// A new item is inserted at the top of the list.
    InsertAtTop,
    /// A new item is inserted at the current index.
    InsertAtCurrent,
    /// A new item is appended to the list. This is the default, so an editable box keeps
    /// the long-standing "type a custom value and it is kept" contract.
    #[default]
    InsertAtBottom,
    /// A new item is inserted in alphabetical order.
    InsertAlphabetically,
}

/// How a combo box adjusts its width to its contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ComboBoxSizeAdjustPolicy {
    /// The control keeps the width the layout gave it.
    AdjustToMinimumContentsLength,
    /// The hint follows the widest item. This is the default, so the control keeps the
    /// hint it has always reported.
    #[default]
    AdjustToContents,
    /// The hint follows the widest item measured on the first show only.
    AdjustToContentsOnFirstShow,
}

/// The published token naming a [`ComboBoxInsertPolicy`].
fn insert_policy_token(policy: ComboBoxInsertPolicy) -> &'static str {
    match policy {
        ComboBoxInsertPolicy::NoInsert => "no_insert",
        ComboBoxInsertPolicy::InsertAtTop => "insert_at_top",
        ComboBoxInsertPolicy::InsertAtCurrent => "insert_at_current",
        ComboBoxInsertPolicy::InsertAtBottom => "insert_at_bottom",
        ComboBoxInsertPolicy::InsertAlphabetically => "insert_alphabetically",
    }
}

/// The insert policy a published token names, or `None` for an unknown token.
fn insert_policy_from_token(token: &str) -> Option<ComboBoxInsertPolicy> {
    match token {
        "no_insert" => Some(ComboBoxInsertPolicy::NoInsert),
        "insert_at_top" => Some(ComboBoxInsertPolicy::InsertAtTop),
        "insert_at_current" => Some(ComboBoxInsertPolicy::InsertAtCurrent),
        "insert_at_bottom" => Some(ComboBoxInsertPolicy::InsertAtBottom),
        "insert_alphabetically" => Some(ComboBoxInsertPolicy::InsertAlphabetically),
        _ => None,
    }
}

/// The published token naming a [`ComboBoxSizeAdjustPolicy`].
fn size_adjust_policy_token(policy: ComboBoxSizeAdjustPolicy) -> &'static str {
    match policy {
        ComboBoxSizeAdjustPolicy::AdjustToMinimumContentsLength => {
            "adjust_to_minimum_contents_length"
        }
        ComboBoxSizeAdjustPolicy::AdjustToContents => "adjust_to_contents",
        ComboBoxSizeAdjustPolicy::AdjustToContentsOnFirstShow => "adjust_to_contents_on_first_show",
    }
}

/// The size-adjust policy a published token names, or `None` for an unknown token.
fn size_adjust_policy_from_token(token: &str) -> Option<ComboBoxSizeAdjustPolicy> {
    match token {
        "adjust_to_minimum_contents_length" => {
            Some(ComboBoxSizeAdjustPolicy::AdjustToMinimumContentsLength)
        }
        "adjust_to_contents" => Some(ComboBoxSizeAdjustPolicy::AdjustToContents),
        "adjust_to_contents_on_first_show" => {
            Some(ComboBoxSizeAdjustPolicy::AdjustToContentsOnFirstShow)
        }
        _ => None,
    }
}

/// Combo box widget.
pub struct ComboBox {
    base: BaseWidget,
    items: Vec<String>,
    current_index: Option<usize>,
    editable: bool,
    max_visible_items: usize,
    /// The writing direction the field runs in.
    ///
    /// # Why a combo box needs this
    ///
    /// A combo box is a field with an **indicator at its trailing edge**, and "trailing" is a fact
    /// about the writing direction: in a right-to-left interface the arrow belongs on the left, just
    /// as `AppBar`'s action does. The row was assembled `[value, indicator]` for every caller, so an
    /// RTL host got its arrow on the wrong side — and, worse, the value's box yielded to an
    /// indicator that was no longer between it and the page edge.
    ///
    /// Only the **horizontal** axis is affected, so this is scoped exactly like
    /// [`crate::core::TextDirection`] documents: a vertical control ignores it. Defaults to
    /// left-to-right, so a caller that never asks behaves exactly as it did.
    direction: crate::core::TextDirection,
    /// How the field's value is aligned within its own box.
    ///
    /// Horizontal only: the value is centred vertically in the field band as a matter of the
    /// field's own layout, so a `top`/`bottom` value would be one this control could never honour —
    /// [`crate::widget::capability::coercion::expect_horizontal_alignment`] refuses those rather
    /// than accepting a write that does nothing. Defaults to left, so a caller that never asks
    /// behaves exactly as it did.
    alignment: crate::core::Alignment,
    /// Whether the drop-down list is showing.
    ///
    /// # Why this is the field the list needed
    ///
    /// The widget published `max_visible_items` ("how many items the drop-down shows at once") and
    /// carried `items` and `current_index` -- but **there was no drop-down at all**. The field
    /// therefore described a control that did not exist: `max_visible_items` was stored, published
    /// via `get`/`set` and covered by a round-trip test, and read by nothing, because there was
    /// nothing to clamp. This flag is what makes the list reachable, and the list is what makes the
    /// field meaningful.
    open: bool,
    /// The item the pointer is over while the list is open, if any.
    ///
    /// The highlight is what tells a user which row a click will take, so it is derived from the
    /// same row geometry the draw uses rather than from a second calculation in `handle_event`.
    hovered_item: Option<usize>,
    /// Emitted with the new index after `current_index` changes, including when
    /// it is cleared to `None`. An out-of-range index is ignored (and emits
    /// nothing); re-applying the same value emits nothing.
    pub current_index_changed: Signal1<Option<usize>>,
    /// Emitted with the text of the new item after `current_index` changes; the
    /// empty string is emitted when the index is cleared.
    pub current_text_changed: Signal1<String>,
    /// Emitted after `current_index_changed` when the user activates an item
    /// (click, or keyboard confirm) with the activated item's index. Not emitted
    /// by programmatic `set_current_index`.
    pub activated: Signal1<usize>,
    /// Emitted with the new open state when the drop-down is shown or hidden, so a
    /// host can dismiss its other popups without polling.
    pub popup_visibility_changed: Signal1<bool>,
    /// Emitted with the index of the row the highlight moves to, whether by keyboard or pointer.
    ///
    /// The highlight is the row a commit would take but is *not* committed yet, which is the fact
    /// `current_index_changed` cannot express: it moves on hover without changing the value.
    pub highlighted: Signal1<usize>,
    /// Emitted with the value of an editable box after its text is edited.
    ///
    /// Non-editable boxes never emit it, because their value can only change by selecting an item.
    pub text_edited: Signal1<String>,
    /// Emitted with the new value whenever undo availability changes.
    pub undo_available: Signal1<bool>,
    /// Emitted with the new value whenever redo availability changes.
    pub redo_available: Signal1<bool>,
    /// Emitted when editing ends — the editable field loses focus and its value is committed.
    ///
    /// Carries no payload because the committed value is read back through [`Self::current_text`];
    /// this is the notification a form waits for before validating, and the counterpart of the
    /// same signal on [`crate::widget::EditableComboBox`] and `SpinBox` (W7-11).
    pub editing_finished: GenericSignal,
    /// Last undo/redo availability announced, so both signals are edge-triggered.
    undo_available_announced: bool,
    redo_available_announced: bool,
    /// Text shown when the field has no value and the list is empty.
    ///
    /// Empty by default, in which case the field paints its historical `"(Empty)"` fallback and
    /// the open list paints `"(No items)"`.
    placeholder_text: String,
    /// How many characters a [`ComboBoxSizeAdjustPolicy::AdjustToMinimumContentsLength`] hint asks for.
    ///
    /// Zero means "no content request": the hint stays at the field's own chrome, which is what
    /// the policy did before the numeral existed.
    minimum_contents_length: usize,
    /// Per-item presentation metadata, parallel to `items`.
    item_meta: Vec<ComboBoxItem>,
    /// What an editable box does with a value that is not already an item.
    insert_policy: ComboBoxInsertPolicy,
    /// How the control's width hint follows its contents.
    size_adjust_policy: ComboBoxSizeAdjustPolicy,
    /// Prefix typed since the last navigation, for first-letter selection.
    type_ahead: String,
    /// When the current type-ahead prefix began, for the shared 800 ms rule (I-P06).
    type_ahead_started: Option<Instant>,
    /// The editable value's text model: caret, selection and undo (I-06).
    ///
    /// Inert unless [`Self::is_editable`]: a non-editable box's value is the selected row, and
    /// the field never consults this. When it is editable, this is the source of truth for the
    /// text the field shows — the same model `EditableComboBox` implements.
    editor: crate::widget::input_widgets::line_editor::LineEditor,
    /// Optional completion provider: given the typed prefix, returns candidates.
    completer: Option<ComboBoxCompleter>,
    /// The candidates the completer produced for the current text.
    completions: Vec<String>,
    /// Fade progress of the drop-down, `0.0..=1.0`, advanced by [`ComboBox::tick`].
    reveal_progress: f32,
    /// Bumped whenever `items` or `item_meta` changes.
    ///
    /// The width hint and the row icons are derived from those two vectors, so each mutation
    /// advances this revision. A cache entry keyed on an older revision is unreachable, which is
    /// what keeps a replacement list from being measured as the one before it.
    item_revision: u64,
    /// Memoised width of the widest item, keyed by the item revision and the font.
    size_hint_cache: RefCell<Option<SizeHintCache>>,
    /// Memoised advances of the row icons, parallel to `item_meta`.
    icon_advance_cache: RefCell<Option<IconAdvanceCache>>,
    /// Memoised first-row index for every label, keyed by the item revision.
    ///
    /// An editable box re-derives its selection from the typed value on every keystroke. Scanning
    /// [`Self::items`] for the label made that O(n) per key; this map is rebuilt only when the item
    /// list itself changes ([`Self::item_revision`]), so typing costs one hash lookup instead.
    label_index: RefCell<Option<LabelIndex>>,
    /// The candidate-list engine the open list is painted from (I-129).
    ///
    /// The popup owns the filtered rows, the painted window, the hit test and the highlight. This
    /// control keeps its own item storage and paints the decorated rows, so its public item API
    /// and its icons are unchanged; the popup is told which rows exist and which one is marked.
    popup: SuggestionPopup,
    /// Bumped whenever the popup's candidate rows change.
    ///
    /// The popup's rows are rebuilt only when this revision moves, so a repaint cannot turn into
    /// a per-frame list copy.
    popup_revision: u64,
    /// The revision the popup's row list currently reflects.
    popup_synced_revision: u64,
    /// Bumped whenever the editable value changes, so its advance cache invalidates (IP-002).
    editor_revision: u64,
    /// Cumulative advances of the editable value, keyed by revision and font (IP-002).
    editor_advance_cache: RefCell<Option<EditorAdvanceCache>>,
    /// The editable caret's blink state (X-003).
    cursor_blink: crate::style::CursorBlink,
    /// The shared pop-up host this combo box keeps in step, when one is attached.
    #[cfg(full_widgets)]
    popup_host: Option<PopupHostBinding>,
    /// Memoised host rows, keyed by `item_revision` (W25-20).
    #[cfg(full_widgets)]
    popup_items_cache: RefCell<(u64, Rc<Vec<HostPopupItem>>)>,
}

/// The live link between a [`ComboBox`] and a [`DropDownPopupHost`].
///
/// The combo box owns the host and pushes its open state, anchor, rows and selection into it; the
/// host's `item_clicked` stream is parked in the shared cell and applied by
/// [`ComboBox::poll_drop_down_popup_host`] through [`ComboBox::set_current_index`].
#[cfg(full_widgets)]
struct PopupHostBinding {
    /// The pop-up surface kept in step with this control.
    host: DropDownPopupHost,
    /// The row the host activated since the last poll.
    clicked: Arc<Mutex<Option<usize>>>,
    /// The subscription, dropped with the binding so a detach leaves no slot behind.
    _scope: ConnectionScope,
}

/// Per-character cumulative advances for an editable combo box's value (IP-002).
struct EditorAdvanceCache {
    revision: u64,
    font: Font,
    cuts: Vec<(usize, i32)>,
}

/// First-row index for every label, matching `Iterator::position`'s first-match semantics.
struct LabelIndex {
    revision: u64,
    /// The first row carrying each label. Disabled rows stay in the map; the enabled check is
    /// applied to the first match at lookup time, exactly as the scan's `.filter()` did.
    first: HashMap<String, usize>,
}

/// Memoised widest-item width, keyed by the item revision and the font.
struct SizeHintCache {
    revision: u64,
    font: Font,
    widest: u32,
}

/// Memoised per-row icon advances, parallel to `item_meta`.
///
/// `None` means "not measured yet"; a row without an icon never reads its slot.
struct IconAdvanceCache {
    revision: u64,
    font: Font,
    dpi_bits: u32,
    advances: Vec<Option<i32>>,
}
impl ComboBox {
    /// The rectangle the open list hangs from: the field band's bottom edge.
    ///
    /// The popup uses an anchor rather than a stored list rectangle so the list follows the field
    /// when the control is laid out again; an anchor of zero height at the band's bottom is the
    /// "directly below the field" rule this control has always documented.
    fn popup_anchor(&self) -> Rect {
        let band = self.field_band();
        Rect::new(band.x, band.y + band.height as i32, band.width, 0)
    }

    /// Follows a [`DropDownPopupHost`] with this control's open state, anchor, rows and selection.
    ///
    /// This is the companion binding for COMP-A8. The host mirrors the control's item list (ids are
    /// item indices, so an activation maps back to [`Self::set_current_index`]), its open state
    /// follows [`Self::is_open`], and its anchor is the field band's bottom edge.
    /// [`Self::poll_drop_down_popup_host`] repeats the comparison on every paint and event, so
    /// opening, closing and replacing the items reach the host without host bookkeeping. The host
    /// mirrors the full item list, not the completer's filtered candidates. Attaching replaces any
    /// previous host.
    #[cfg(full_widgets)]
    pub fn attach_drop_down_popup_host(&mut self, mut host: DropDownPopupHost) {
        let clicked = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&clicked);
        let scope = ConnectionScope::new();
        let redraw = self.base.redraw_requested_signal().clone();
        host.item_clicked.connect_scoped(&scope, move |item| {
            if let Ok(index) = item.id.parse::<usize>() {
                *lock(&sink) = Some(index);
                // A host activation is a command, so the poll that applies it runs next frame.
                redraw.emit();
            }
        });
        let items = self.popup_host_items();
        let anchor = self.popup_anchor();
        let open = self.is_open();
        let selected = self.current_index();
        Self::push_popup_host_state(&mut host, items.as_slice(), anchor, open, selected);
        self.popup_host = Some(PopupHostBinding { host, clicked, _scope: scope });
        self.base.request_redraw();
    }

    /// Stops following the attached pop-up host and returns it.
    #[cfg(full_widgets)]
    pub fn detach_drop_down_popup_host(&mut self) -> Option<DropDownPopupHost> {
        let binding = self.popup_host.take()?;
        self.base.request_redraw();
        Some(binding.host)
    }

    /// Whether a [`DropDownPopupHost`] is attached.
    #[cfg(full_widgets)]
    pub fn is_drop_down_popup_host_attached(&self) -> bool {
        self.popup_host.is_some()
    }

    /// The attached pop-up host, if any.
    #[cfg(full_widgets)]
    pub fn drop_down_popup_host(&self) -> Option<&DropDownPopupHost> {
        self.popup_host.as_ref().map(|binding| &binding.host)
    }

    /// The attached pop-up host for editing, if any.
    #[cfg(full_widgets)]
    pub fn drop_down_popup_host_mut(&mut self) -> Option<&mut DropDownPopupHost> {
        self.popup_host.as_mut().map(|binding| &mut binding.host)
    }

    /// Applies the control's pop-up state to the attached host and drains an activation.
    ///
    /// Returns whether the host's open state, anchor, rows or highlight changed, or an activation
    /// was applied. A second call with nothing pending returns `false`.
    #[cfg(full_widgets)]
    pub fn poll_drop_down_popup_host(&mut self) -> bool {
        if self.popup_host.is_none() {
            return false;
        }
        let items = self.popup_host_items();
        let anchor = self.popup_anchor();
        let open = self.is_open();
        let selected = self.current_index();
        let Some(binding) = self.popup_host.as_mut() else {
            return false;
        };
        let mut changed = Self::push_popup_host_state(
            &mut binding.host,
            items.as_slice(),
            anchor,
            open,
            selected,
        );
        let pending = lock(&binding.clicked).take();
        if let Some(index) = pending {
            self.set_current_index(Some(index));
            self.set_open(false);
            changed = true;
            // The activation closed the control, so close the host in this poll rather than
            // leaving it open until the next frame.
            let items = self.popup_host_items();
            let anchor = self.popup_anchor();
            let selected = self.current_index();
            if let Some(binding) = self.popup_host.as_mut() {
                changed |= Self::push_popup_host_state(
                    &mut binding.host,
                    items.as_slice(),
                    anchor,
                    false,
                    selected,
                );
            }
        }
        changed
    }

    /// Writes `open = false` into the attached pop-up host without waiting for the next poll (IN2-03).
    ///
    /// Used when the control is about to stop painting and receiving events, so the poll it relies
    /// on will not run again.
    #[cfg(full_widgets)]
    fn close_attached_popup_host(&mut self) {
        let items = self.popup_host_items();
        let anchor = self.popup_anchor();
        let selected = self.current_index();
        if let Some(binding) = self.popup_host.as_mut() {
            let _ = Self::push_popup_host_state(
                &mut binding.host,
                items.as_slice(),
                anchor,
                false,
                selected,
            );
        }
    }

    /// Writes `open`, `anchor`, `items` and `selected` into `host`, returning whether anything
    /// moved. Kept free of `&self` so a poll can hold a mutable borrow of the binding.
    #[cfg(full_widgets)]
    fn push_popup_host_state(
        host: &mut DropDownPopupHost,
        items: &[HostPopupItem],
        anchor: Rect,
        open: bool,
        selected: Option<usize>,
    ) -> bool {
        let mut changed = false;
        if host.items() != items {
            host.set_items(items.to_vec());
            changed = true;
        }
        if open {
            if !host.is_open() || host.anchor_rect() != anchor {
                host.open_at(anchor);
                changed = true;
            }
            if host.highlighted_index() != selected {
                changed |= host.set_highlighted_index(selected);
            }
        } else if host.is_open() {
            host.close();
            changed = true;
        }
        changed
    }

    /// The rows this control offers, as host rows keyed by their item index.
    #[cfg(full_widgets)]
    fn popup_host_items(&self) -> Rc<Vec<HostPopupItem>> {
        let revision = self.item_revision;
        let mut cache = self.popup_items_cache.borrow_mut();
        if cache.0 != revision {
            let items = Rc::make_mut(&mut cache.1);
            items.clear();
            items.extend(self.items.iter().enumerate().map(|(index, label)| {
                HostPopupItem::new(index.to_string(), label.clone())
                    .with_enabled(self.is_item_enabled(index))
            }));
            cache.0 = revision;
        }
        Rc::clone(&cache.1)
    }

    /// The rows the open list offers: the completer's candidates when it has any, the items
    /// otherwise.
    ///
    /// The popup is handed descriptions rather than indices so its filter, window and hit test
    /// run over the same rows the control paints; the control still owns the labels it draws.
    fn popup_rows(&self) -> Vec<PopupItem> {
        if self.showing_completions() {
            return self.completions.iter().map(PopupItem::new).collect();
        }
        self.items
            .iter()
            .enumerate()
            .map(|(index, label)| PopupItem {
                label: label.clone(),
                icon: None,
                hint: String::new(),
                enabled: self.is_item_enabled(index),
            })
            .collect()
    }

    /// Brings the popup engine's rows, metrics and anchor up to date.
    ///
    /// Every popup read (paint, hit test, keyboard scroll) goes through the engine, so this is the
    /// one sync point. It is idempotent and allocation-free once the row revision and the
    /// geometry have settled, which is what makes it safe to call at the start of a frame.
    fn sync_popup(&mut self) {
        if self.popup.max_visible() != self.max_visible_items {
            self.popup.set_max_visible(self.max_visible_items);
        }
        if self.popup.row_height() != dimensions::MENU_ROW_HEIGHT {
            self.popup.set_row_height(dimensions::MENU_ROW_HEIGHT);
        }
        self.popup.set_anchor(self.popup_anchor());
        // DL2-04: the popup engine can flip above the field, but only when it knows the window it
        // must fit into. Without this the viewport stayed `None`, so `fits_below` was always true
        // and a field near the bottom edge overflowed the window.
        #[cfg(not(alloc_frugal))]
        {
            let viewport = crate::widget::runtime::window_bounds_of(self.base.id());
            self.popup.set_viewport(viewport);
        }
        if self.popup_revision != self.popup_synced_revision {
            // Replacing the row list re-derives the window; keep the offset the user had, clamped
            // to the new rows, so an item edit does not send a scrolled list back to its top.
            let offset = self.popup.scroll_offset();
            let rows = self.popup_rows();
            self.popup.set_match_mode(MatchMode::Prefix);
            self.popup.set_popup_items(rows);
            self.popup.set_scroll_offset(offset);
            self.popup_synced_revision = self.popup_revision;
        }
        // The popup's highlight is this control's pointer highlight. Its rows are item rows
        // (there is no filter here), so the row index and the item index are the same number.
        self.popup.set_selected_index(self.hovered_item);
    }

    /// The band the control actually paints: full width, one field tall, centred.
    ///
    /// # Why the control is not its own rectangle
    ///
    /// A combo box is a text field with an indicator in it, and the active profile's
    /// text-field height is what every field in this crate occupies — Material and Cupertino's
    /// 48 px, or macOS's compact 22 px. The 240x120 census cell drew a 240x120 slab, so a combo
    /// box and the `line_edit` beside it in the same form were different objects even though a
    /// user reads them as one. The band is the single derivation the fill, the border, the
    /// indicator and the value's box all read.
    fn field_band(&self) -> Rect {
        ControlMetrics::full_width_band(
            self.geometry(),
            profile_metrics(active_profile()).text_field_min_height,
        )
    }

    /// The indicator's box and the value's box, derived from the band and one line height.
    fn indicator_geometry(&self, line_height: u32) -> IndicatorGeometry {
        IndicatorGeometry::for_band_in(self.field_band(), line_height, self.direction)
    }

    /// The writing direction the field runs in.
    pub fn direction(&self) -> crate::core::TextDirection {
        self.direction
    }

    /// Sets the writing direction.
    ///
    /// The indicator moves to the other edge and the value's box yields to it there, which is the
    /// whole effect — spelled through the shared derivation so the paint, the hit test and the
    /// published geometry all follow one reflection.
    pub fn set_direction(&mut self, direction: crate::core::TextDirection) {
        if self.direction == direction {
            return;
        }
        self.direction = direction;
        self.base.request_redraw();
        self.base.request_layout();
    }

    /// How the field's value is aligned within its own box.
    pub fn alignment(&self) -> crate::core::Alignment {
        self.alignment
    }

    /// Sets how the field's value is aligned within its own box.
    ///
    /// Horizontal only. A `top`/`bottom` alignment is **ignored**, because the value is centred
    /// vertically in the field band by the field's own layout — the property route refuses it
    /// through [`crate::widget::capability::coercion::expect_horizontal_alignment`], and this setter
    /// matching that keeps the two entry points from disagreeing.
    pub fn set_alignment(&mut self, alignment: crate::core::Alignment) {
        if alignment.to_horizontal().is_none() || self.alignment == alignment {
            return;
        }
        self.alignment = alignment;
        self.base.request_redraw();
    }

    /// Creates an empty combo box with geometry.
    pub fn new(geometry: Rect) -> Self {
        let mut combo = Self {
            base: BaseWidget::new(WidgetKind::ComboBox, geometry, "ComboBox"),
            items: Vec::new(),
            current_index: None,
            editable: false,
            max_visible_items: 10,
            direction: crate::core::TextDirection::LeftToRight,
            alignment: crate::core::Alignment::Left,
            open: false,
            hovered_item: None,
            current_index_changed: Signal1::new(),
            current_text_changed: Signal1::new(),
            activated: Signal1::new(),
            popup_visibility_changed: Signal1::new(),
            highlighted: Signal1::new(),
            text_edited: Signal1::new(),
            undo_available: Signal1::new(),
            redo_available: Signal1::new(),
            editing_finished: GenericSignal::new(),
            undo_available_announced: false,
            redo_available_announced: false,
            placeholder_text: String::new(),
            minimum_contents_length: 0,
            item_meta: Vec::new(),
            insert_policy: ComboBoxInsertPolicy::InsertAtBottom,
            size_adjust_policy: ComboBoxSizeAdjustPolicy::AdjustToContents,
            type_ahead: String::new(),
            type_ahead_started: None,
            editor: crate::widget::input_widgets::line_editor::LineEditor::new(),
            completer: None,
            completions: Vec::new(),
            reveal_progress: 1.0,
            item_revision: 0,
            size_hint_cache: RefCell::new(None),
            icon_advance_cache: RefCell::new(None),
            label_index: RefCell::new(None),
            popup: SuggestionPopup::new(geometry),
            popup_revision: 0,
            popup_synced_revision: u64::MAX,
            editor_revision: 0,
            editor_advance_cache: RefCell::new(None),
            cursor_blink: crate::style::CursorBlink::new(),
            #[cfg(full_widgets)]
            popup_host: None,
            #[cfg(full_widgets)]
            popup_items_cache: RefCell::new((u64::MAX, Rc::new(Vec::new()))),
        };
        combo.sync_popup();
        combo
    }

    /// Compatibility spelling of [`Self::current_index_changed`] (W-20).
    ///
    /// Both names resolve to the same emitted signal; the published row keeps the
    /// index spelling, so this accessor is the only Rust-side canonical name.
    pub fn current_changed(&self) -> &Signal1<Option<usize>> {
        &self.current_index_changed
    }
    /// Bumped whenever `items` or `item_meta` changes, so the derived caches invalidate.
    fn invalidate_item_caches(&mut self) {
        self.item_revision = self.item_revision.wrapping_add(1);
        // The popup's row list is derived from the items, so it is stale as of now (I-129).
        self.popup_revision = self.popup_revision.wrapping_add(1);
        self.sync_popup();
    }

    /// The first row whose label is exactly `label`, when that row is enabled.
    ///
    /// This is the keystroke hot path for an editable box. The label map is keyed by
    /// [`Self::item_revision`], so it is rebuilt only when the item list changes; a keystroke is
    /// one hash lookup plus the enabled check instead of an O(n) label scan (I-102).
    ///
    /// The first-match rule is preserved: the map holds the *first* row for a label, and a
    /// disabled first row yields `None` rather than falling through to a later duplicate — the
    /// same result as `iter().position(..).filter(..)`.
    fn find_label(&self, label: &str) -> Option<usize> {
        let stale = match self.label_index.try_borrow() {
            Ok(cache) => cache.as_ref().is_none_or(|cache| cache.revision != self.item_revision),
            Err(_) => false,
        };
        if stale {
            if let Ok(mut cache) = self.label_index.try_borrow_mut() {
                if cache.as_ref().is_none_or(|cache| cache.revision != self.item_revision) {
                    let mut first = HashMap::new();
                    for (index, item) in self.items.iter().enumerate() {
                        first.entry(item.clone()).or_insert(index);
                    }
                    *cache = Some(LabelIndex { revision: self.item_revision, first });
                }
            }
        }
        let index = self
            .label_index
            .try_borrow()
            .ok()
            .and_then(|cache| cache.as_ref().and_then(|cache| cache.first.get(label).copied()));
        index.filter(|index| self.is_item_enabled(*index))
    }

    /// The widest item's measured width, memoised for the current items and font.
    fn widest_item_width(&self) -> u32 {
        let font = effective_font(self.style());
        if let Ok(cache) = self.size_hint_cache.try_borrow() {
            if let Some(cache) = cache.as_ref() {
                if cache.revision == self.item_revision && cache.font == *font {
                    return cache.widest;
                }
            }
        }
        let widest =
            self.items.iter().map(|s| estimate_text_width(s, font, 1.0)).max().unwrap_or(8);
        if let Ok(mut cache) = self.size_hint_cache.try_borrow_mut() {
            *cache =
                Some(SizeHintCache { revision: self.item_revision, font: font.clone(), widest });
        }
        widest
    }

    /// The measured advance of a row's icon, memoised for the current items, font and scale.
    fn icon_advance(&self, context: &RenderContext, index: usize, icon: &str, font: &Font) -> i32 {
        let dpi_bits = context.dpi_scale().to_bits();
        if let Ok(cache) = self.icon_advance_cache.try_borrow() {
            if let Some(cache) = cache.as_ref() {
                if cache.revision == self.item_revision
                    && cache.font == *font
                    && cache.dpi_bits == dpi_bits
                {
                    if let Some(Some(advance)) = cache.advances.get(index) {
                        return *advance;
                    }
                }
            }
        }
        let advance = context.measure_text(icon, font).width as i32;
        if let Ok(mut cache) = self.icon_advance_cache.try_borrow_mut() {
            let stale = cache.as_ref().is_none_or(|cache| {
                cache.revision != self.item_revision
                    || cache.font != *font
                    || cache.dpi_bits != dpi_bits
            });
            if stale {
                let mut advances = Vec::new();
                advances.resize(self.item_meta.len(), None);
                *cache = Some(IconAdvanceCache {
                    revision: self.item_revision,
                    font: font.clone(),
                    dpi_bits,
                    advances,
                });
            }
            if let Some(cache) = cache.as_mut() {
                if cache.advances.len() < self.item_meta.len() {
                    cache.advances.resize(self.item_meta.len(), None);
                }
                if let Some(slot) = cache.advances.get_mut(index) {
                    *slot = Some(advance);
                }
            }
        }
        advance
    }

    /// Returns number of items.
    pub fn count(&self) -> usize {
        self.items.len()
    }
    /// Returns whether the combo box is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// Returns item at specified index.
    pub fn item(&self, index: usize) -> Option<&str> {
        self.items.get(index).map(|s| s.as_str())
    }
    /// Adds an item.
    pub fn add_item(&mut self, text: String) {
        self.items.push(text);
        self.item_meta.push(ComboBoxItem::new());
        self.invalidate_item_caches();
        self.refresh_completions();
        self.base.request_redraw();
    }
    /// Adds multiple items.
    ///
    /// Repaints: the popup list is what `draw` renders, so growing it without a redraw left the
    /// control showing the old list until something unrelated repainted.
    pub fn add_items(&mut self, items: Vec<String>) {
        if items.is_empty() {
            return;
        }
        let added = items.len();
        self.items.extend(items);
        self.item_meta.resize(self.item_meta.len() + added, ComboBoxItem::new());
        self.invalidate_item_caches();
        // A bulk write is an item write like any other, so the completer's answer for the current
        // value is recomputed here too — without this, `add_item` refreshed and `add_items` left
        // the published candidates stale (I-08).
        self.refresh_completions();
        self.base.request_redraw();
    }
    /// Replaces all items with the given items. Clears the current selection.
    ///
    /// Repaints: both the item list and the now-empty current text are painted, so a caller that
    /// swapped the items saw the previous value and list until an unrelated event repainted.
    pub fn set_items(&mut self, items: Vec<String>) {
        let added = items.len();
        self.items = items;
        self.item_meta.clear();
        self.item_meta.resize(added, ComboBoxItem::new());
        self.invalidate_item_caches();
        self.current_index = None;
        self.current_index_changed.emit(None);
        self.current_text_changed.emit(String::new());
        self.refresh_completions();
        self.base.request_redraw();
    }

    /// Replaces the items together with their presentation metadata.
    ///
    /// `items` supplies the labels; `meta` is matched by position and padded with plain rows
    /// when it is shorter, so a caller that only decorates some rows does not have to build a
    /// full parallel vector.
    pub fn set_items_rich(&mut self, items: Vec<String>, meta: Vec<ComboBoxItem>) {
        let count = items.len();
        self.items = items;
        self.item_meta = meta;
        self.item_meta.resize(count, ComboBoxItem::new());
        self.invalidate_item_caches();
        self.current_index = None;
        self.current_index_changed.emit(None);
        self.current_text_changed.emit(String::new());
        self.refresh_completions();
        self.base.request_redraw();
    }

    /// The presentation metadata for a row.
    pub fn item_meta(&self, index: usize) -> Option<&ComboBoxItem> {
        self.item_meta.get(index)
    }

    /// Replaces one row's presentation metadata.
    pub fn set_item_meta(&mut self, index: usize, meta: ComboBoxItem) {
        let Some(slot) = self.item_meta.get_mut(index) else {
            return;
        };
        if *slot == meta {
            return;
        }
        *slot = meta;
        self.invalidate_item_caches();
        self.base.request_redraw();
    }

    /// Sets a row's icon text, or clears it with `None`.
    pub fn set_item_icon(&mut self, index: usize, icon: Option<String>) {
        if let Some(meta) = self.item_meta.get_mut(index) {
            if meta.icon == icon {
                return;
            }
            meta.icon = icon;
            self.invalidate_item_caches();
            self.base.request_redraw();
        }
    }

    /// Enables or disables a row. A disabled row is drawn dimmed and cannot be selected.
    pub fn set_item_enabled(&mut self, index: usize, enabled: bool) {
        if let Some(meta) = self.item_meta.get_mut(index) {
            if meta.enabled == enabled {
                return;
            }
            meta.enabled = enabled;
            self.item_revision = self.item_revision.wrapping_add(1);
            self.popup_revision = self.popup_revision.wrapping_add(1);
            self.sync_popup();
            self.base.request_redraw();
        }
    }

    /// Whether a row can be selected.
    pub fn is_item_enabled(&self, index: usize) -> bool {
        self.item_meta.get(index).is_none_or(|meta| meta.enabled)
    }

    /// What an editable box does with an unmatched value.
    pub fn insert_policy(&self) -> ComboBoxInsertPolicy {
        self.insert_policy
    }

    /// Sets what an editable box does with an unmatched value.
    pub fn set_insert_policy(&mut self, policy: ComboBoxInsertPolicy) {
        if self.insert_policy == policy {
            return;
        }
        self.insert_policy = policy;
    }

    /// How the control's width hint follows its contents.
    pub fn size_adjust_policy(&self) -> ComboBoxSizeAdjustPolicy {
        self.size_adjust_policy
    }

    /// Sets how the control's width hint follows its contents.
    pub fn set_size_adjust_policy(&mut self, policy: ComboBoxSizeAdjustPolicy) {
        if self.size_adjust_policy == policy {
            return;
        }
        self.size_adjust_policy = policy;
        self.base.request_redraw();
    }

    /// Installs a completion provider.
    ///
    /// The provider is consulted whenever the typed value changes, and its result is
    /// published through [`Self::completions`] so a host can show candidates wherever it
    /// draws them.
    pub fn set_completer(&mut self, completer: Option<ComboBoxCompleter>) {
        self.completer = completer;
        self.refresh_completions();
        self.base.request_redraw();
    }

    /// The candidates the completer produced for the current text.
    pub fn completions(&self) -> &[String] {
        &self.completions
    }

    fn refresh_completions(&mut self) {
        // Borrow the live value rather than cloning it into a temporary: the completer takes
        // `&str`, and this runs on every keystroke (I-102).
        let computed = match &self.completer {
            Some(completer) => completer(self.displayed_text()),
            None => Vec::new(),
        };
        self.completions = computed;
        // The open list shows candidate rows instead of items while completions exist, so the
        // candidate set is a source change for the popup too (I-129).
        self.popup_revision = self.popup_revision.wrapping_add(1);
        self.sync_popup();
    }

    /// Selects the first row at or after `start` whose label begins with `prefix`.
    ///
    /// The search is the shared kernel's, so this control's type-ahead and `Dropdown`'s cannot
    /// disagree about folding or about which rows count as targets (I-P05, I-133).
    fn find_prefix(&self, prefix: &str, start: usize) -> Option<usize> {
        prefix_row(&self.items, prefix, start, |index| self.is_item_enabled(index))
    }

    /// Extends the closed-list type-ahead with one committed character.
    ///
    /// The character comes from `Event::TextInput`/`Event::ImeCommit`, the only delivery path
    /// every backend uses for typing (W4-01). Reading a printable key code instead only worked
    /// for letters on Windows, whose virtual-key code happens to equal the upper-case ASCII
    /// value; macOS and Linux never deliver a `KeyPress` for a printable character at all.
    fn type_ahead_push(&mut self, ch: char) {
        if ch.is_control() || self.items.is_empty() {
            return;
        }
        // A prefix older than the shared timeout no longer describes what the user is typing,
        // so it is dropped before this key extends it (I-P06). Clearing queues no frame.
        let now = Instant::now();
        let expired = self.type_ahead_started.is_none_or(|started| {
            now.duration_since(started).as_millis()
                > u128::from(crate::widget::input_widgets::text_match::TYPE_AHEAD_TIMEOUT_MS)
        });
        if expired {
            self.type_ahead.clear();
        }
        self.type_ahead_started = Some(now);
        self.type_ahead.push(ch);
        let start = self.hovered_item.or(self.current_index).map_or(0, |index| index + 1);
        if let Some(index) = self.find_prefix(&self.type_ahead, start) {
            self.set_hovered(Some(index));
            self.set_current_index(Some(index));
            self.base.request_redraw();
        }
    }
    /// Inserts an item at specified position.
    ///
    /// Repaints: the item list is painted, so a caller that grew it saw the old list until an
    /// unrelated event repainted.
    pub fn insert_item(&mut self, index: usize, text: String) {
        if index <= self.items.len() {
            self.items.insert(index, text);
            self.item_meta.insert(index.min(self.item_meta.len()), ComboBoxItem::new());
            self.invalidate_item_caches();
            // Adjust current index if needed
            if let Some(current) = &mut self.current_index {
                if index <= *current {
                    *current += 1;
                }
            }
            self.base.request_redraw();
        }
    }
    /// Removes item at specified index.
    ///
    /// Repaints: both the item list and (when the removed row was the current one) the cleared
    /// value are painted.
    pub fn remove_item(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
            if index < self.item_meta.len() {
                self.item_meta.remove(index);
            }
            self.invalidate_item_caches();
            // Adjust current index if needed
            if let Some(current) = &mut self.current_index {
                if index == *current {
                    self.current_index = None;
                    self.current_text_changed.emit(String::new());
                    self.current_index_changed.emit(None);
                } else if index < *current {
                    *current -= 1;
                }
            }
            self.base.request_redraw();
        }
    }
    /// Clears all items.
    ///
    /// Repaints: the list and the now-empty value are both painted.
    pub fn clear(&mut self) {
        if self.items.is_empty() && self.current_index.is_none() {
            return;
        }
        self.items.clear();
        self.item_meta.clear();
        self.invalidate_item_caches();
        self.current_index = None;
        self.current_text_changed.emit(String::new());
        self.current_index_changed.emit(None);
        self.base.request_redraw();
    }
    /// Returns current index.
    pub fn current_index(&self) -> Option<usize> {
        self.current_index
    }
    /// Sets current index.
    pub fn set_current_index(&mut self, index: Option<usize>) {
        if index == self.current_index {
            return;
        }
        if let Some(idx) = index {
            if idx < self.items.len() && self.is_item_enabled(idx) {
                self.current_index = Some(idx);
                if self.editable {
                    // The field shows the editable value, so a row becoming current writes its
                    // label there (I-06).
                    self.editor.set_text(self.items[idx].clone(), false);
                    self.editor_revision = self.editor_revision.wrapping_add(1);
                }
                self.current_text_changed.emit_lazy(|| self.items[idx].clone());
                self.current_index_changed.emit(Some(idx));
            } else {
                return;
            }
        } else {
            self.current_index = None;
            if self.editable {
                self.editor.set_text(String::new(), false);
                self.editor_revision = self.editor_revision.wrapping_add(1);
            }
            self.current_text_changed.emit(String::new());
            self.current_index_changed.emit(None);
        }
        self.refresh_completions();
        self.base.request_redraw();
    }
    /// Returns the current text.
    pub fn current_text(&self) -> String {
        if self.editable {
            // The editable value is what the user typed, not a row label (I-06).
            return self.editor.text().to_string();
        }
        self.current_index.and_then(|idx| self.items.get(idx)).cloned().unwrap_or_default()
    }

    /// The editable value's caret, in bytes from the start of the value (I-06).
    pub fn cursor_position(&self) -> usize {
        self.editor.cursor()
    }

    /// The editable value's selected byte range, or `None` when nothing is selected (I-06).
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        self.editor.selection()
    }

    /// Whether an edit of the editable value can be undone (I-06).
    pub fn can_undo(&self) -> bool {
        self.editor.can_undo()
    }

    /// Whether an undone edit of the editable value can be re-applied (I-06).
    pub fn can_redo(&self) -> bool {
        self.editor.can_redo()
    }

    /// Emits the undo/redo availability signals when their answers have changed.
    ///
    /// The history belongs to the hosted editable value, so the answers are read from it and the
    /// signals stay edge-triggered — a host menu can enable or disable Undo/Redo without polling,
    /// and a keystroke that leaves the stack unchanged stays quiet.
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

    /// The value the field paints: the live editor's text when editable, otherwise the
    /// selected row's label.
    fn displayed_text(&self) -> &str {
        if self.editable {
            return self.editor.text();
        }
        self.current_index.and_then(|idx| self.items.get(idx)).map(|s| s.as_str()).unwrap_or("")
    }

    /// The advance of the editable value before `end`, read from a revision-keyed cache (IP-002).
    fn editor_prefix_advance(&self, font: &Font, end: usize) -> i32 {
        let text = self.editor.text();
        let end = crate::widget::text_utils::floor_char_boundary(text, end.min(text.len()));
        {
            let cache = self.editor_advance_cache.borrow();
            if let Some(entry) = cache.as_ref() {
                if entry.revision == self.editor_revision && entry.font == *font {
                    return entry
                        .cuts
                        .iter()
                        .find(|(offset, _)| *offset >= end)
                        .map(|(_, advance)| *advance)
                        .unwrap_or_else(|| {
                            entry.cuts.last().map(|(_, advance)| *advance).unwrap_or(0)
                        });
                }
            }
        }
        let mut cuts = Vec::with_capacity(text.len() + 1);
        cuts.push((0usize, 0i32));
        let mut advance = 0i32;
        for (start, ch) in text.char_indices() {
            advance += crate::widget::metrics::estimate_text_width(
                &text[start..start + ch.len_utf8()],
                font,
                1.0,
            ) as i32;
            cuts.push((start + ch.len_utf8(), advance));
        }
        let width = cuts
            .iter()
            .find(|(offset, _)| *offset >= end)
            .map(|(_, advance)| *advance)
            .unwrap_or_else(|| cuts.last().map(|(_, advance)| *advance).unwrap_or(0));
        *self.editor_advance_cache.borrow_mut() =
            Some(EditorAdvanceCache { revision: self.editor_revision, font: font.clone(), cuts });
        width
    }

    /// The caret's advance in the editable value, in visual order when the value reorders.
    ///
    /// The logical prefix is the caret's visual position only for an all-LTR value; a right-to-left
    /// run paints reversed, so the prefix would put the caret at the opposite end (W7-18).
    fn editor_caret_advance(&self, font: &Font, end: usize) -> i32 {
        let text = self.editor.text();
        let end = crate::widget::text_utils::floor_char_boundary(text, end.min(text.len()));
        crate::widget::text_utils::visual_caret_advance(text, font, end)
            .unwrap_or_else(|| self.editor_prefix_advance(font, end))
    }

    /// The caret's window rectangle for an IME candidate window (X-001).
    fn caret_query(&self) -> crate::widget::widget_trait::InputMethodQuery {
        let band = self.field_band();
        let font = effective_font(self.style());
        let text = self.displayed_text();
        let caret = self.editor.cursor().min(text.len());
        let geometry = self.indicator_geometry(font.effective_line_height().max(1.0) as u32);
        let align = self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left);
        let advance = self.editor_prefix_advance(font, text.len());
        let origin = crate::render::fitted_origin(geometry.text_box, advance, align);
        let x = origin.x + self.editor_caret_advance(font, caret);
        crate::widget::widget_trait::InputMethodQuery {
            caret_rect: Rect::new(
                x.min(geometry.text_box.x + geometry.text_box.width as i32 - 1)
                    .max(geometry.text_box.x),
                band.y + 2,
                1,
                band.height.saturating_sub(4).max(1),
            ),
            caret_byte: Some(caret),
        }
    }

    /// Inserts typed text into the editable value and re-derives the current row (I-06).
    fn edit_insert(&mut self, text: &str) -> bool {
        if !self.editable || !self.editor.insert(text) {
            return false;
        }
        self.refresh_edit_capabilities();
        self.sync_editor_selection();
        self.text_edited.emit(self.current_text());
        self.base.request_redraw();
        true
    }

    /// Deletes from the editable value; the closure names the deletion (I-06).
    fn edit_delete(
        &mut self,
        delete: impl FnOnce(&mut crate::widget::input_widgets::line_editor::LineEditor) -> bool,
    ) -> bool {
        if !self.editable || !delete(&mut self.editor) {
            return false;
        }
        self.refresh_edit_capabilities();
        self.sync_editor_selection();
        self.text_edited.emit(self.current_text());
        self.base.request_redraw();
        true
    }

    /// Re-derives `current_index` from the editable value and reports the change.
    ///
    /// An editable box's value is the text the user typed; the selection is the row with that
    /// **same** label, when there is one. Emitting the index and the text together is what keeps
    /// a host that mirrors the value from seeing two disagreeing facts.
    fn sync_editor_selection(&mut self) {
        self.editor_revision = self.editor_revision.wrapping_add(1);
        // One hash lookup in the incrementally maintained label map, not an O(n) scan of the
        // candidate list, and no cloned copy of the editor text (I-102).
        let index = self.find_label(self.editor.text());
        if self.current_index != index {
            self.current_index = index;
            self.current_index_changed.emit(index);
        }
        self.refresh_completions();
        self.current_text_changed.emit_lazy(|| self.current_text());
    }

    /// Commits the editable value on Enter or focus loss, honouring the insert policy (I-06).
    ///
    /// The value lands as a selection when it matches a row, and otherwise goes through the same
    /// [`Self::set_current_text`] path that `insert_policy` describes, so typing and the
    /// programmatic writer cannot disagree about what a custom value does.
    fn commit_editor(&mut self) {
        if !self.editable {
            return;
        }
        let text = self.editor.text().to_string();
        self.set_current_text(text);
        self.set_open(false);
        self.base.request_redraw();
    }

    /// Undoes one edit of the editable value (I-06).
    fn editor_undo(&mut self) {
        if self.editor.undo() {
            self.refresh_edit_capabilities();
            self.sync_editor_selection();
            self.text_edited.emit(self.current_text());
            self.base.request_redraw();
        }
    }

    /// Redoes one edit of the editable value (I-06).
    fn editor_redo(&mut self) {
        if self.editor.redo() {
            self.refresh_edit_capabilities();
            self.sync_editor_selection();
            self.text_edited.emit(self.current_text());
            self.base.request_redraw();
        }
    }

    /// Whether the popup is currently listing completer candidates rather than items (I-07).
    fn showing_completions(&self) -> bool {
        self.open && self.editable && !self.completions.is_empty()
    }

    /// The number of rows the popup currently has: completions or items.
    fn popup_len(&self) -> usize {
        if self.showing_completions() {
            self.completions.len()
        } else {
            self.items.len()
        }
    }

    /// Takes the completion at `index` as the value (I-07).
    fn accept_completion(&mut self, index: usize) -> bool {
        let Some(text) = self.completions.get(index).cloned() else {
            return false;
        };
        self.editor.set_text(text, true);
        self.refresh_edit_capabilities();
        self.sync_editor_selection();
        self.text_edited.emit(self.current_text());
        self.set_open(false);
        self.base.request_redraw();
        true
    }

    /// The text shown when the field has no value and the list is empty.
    pub fn placeholder_text(&self) -> &str {
        &self.placeholder_text
    }

    /// Sets the empty-state text.
    ///
    /// The field and its open list both use it when there is nothing to show; the historical
    /// `"(Empty)"` and `"(No items)"` strings remain as the fallbacks when it is empty.
    pub fn set_placeholder_text(&mut self, text: String) {
        if self.placeholder_text == text {
            return;
        }
        self.placeholder_text = text;
        self.base.request_redraw();
    }

    /// The number of characters the minimum-content-length policy asks the hint for.
    pub fn minimum_contents_length(&self) -> usize {
        self.minimum_contents_length
    }

    /// Sets the character count the minimum-content-length policy measures.
    pub fn set_minimum_contents_length(&mut self, length: usize) {
        if self.minimum_contents_length == length {
            return;
        }
        self.minimum_contents_length = length;
        self.base.request_layout();
    }

    /// Replaces one item's label, keeping its presentation metadata.
    ///
    /// The counterpart of [`Self::set_item_icon`] / [`Self::set_item_enabled`] / [`Self::set_item_meta`]:
    /// a label used to be writable only when the row was added. When the edited row is the current
    /// one, `current_text_changed` reports the new value.
    pub fn set_item_text(&mut self, index: usize, text: String) {
        let Some(slot) = self.items.get_mut(index) else {
            return;
        };
        if *slot == text {
            return;
        }
        *slot = text;
        self.invalidate_item_caches();
        self.refresh_completions();
        if self.current_index == Some(index) {
            self.current_text_changed.emit_lazy(|| self.items[index].clone());
        }
        self.base.request_redraw();
    }
    /// Sets current text (for editable combo boxes).
    ///
    /// When the text matches an existing item, that item becomes current. When
    /// it does not match and the box is editable, the text is added as a new
    /// item, which then becomes current — the usual editable-combobox contract of
    /// "type a custom value and it is kept". An empty string selects nothing.
    /// Non-editable boxes ignore the call.
    pub fn set_current_text(&mut self, text: String) {
        if !self.editable {
            return;
        }
        let before = self.current_text();
        self.refresh_completions();
        // Kept because the insert arm moves the original into the item list, and the value still
        // has to reach the editor below (I-06).
        let typed = text.clone();
        let index = self.items.iter().position(|item| item == &text);
        let index = match index {
            Some(idx) => Some(idx),
            None if !text.is_empty() && self.insert_policy != ComboBoxInsertPolicy::NoInsert => {
                let at = match self.insert_policy {
                    ComboBoxInsertPolicy::InsertAtTop => 0,
                    ComboBoxInsertPolicy::InsertAtCurrent => {
                        self.current_index.unwrap_or(self.items.len())
                    }
                    ComboBoxInsertPolicy::InsertAtBottom => self.items.len(),
                    ComboBoxInsertPolicy::InsertAlphabetically => self
                        .items
                        .iter()
                        .position(|item| {
                            // Folding both sides per comparison allocated two strings per row;
                            // the ASCII path compares bytes (I-P09).
                            crate::widget::input_widgets::text_match::cmp_ignore_ascii_case(
                                item, &text,
                            ) == core::cmp::Ordering::Greater
                        })
                        .unwrap_or(self.items.len()),
                    ComboBoxInsertPolicy::NoInsert => self.items.len(),
                };
                self.items.insert(at, text);
                self.item_meta.insert(at.min(self.item_meta.len()), ComboBoxItem::new());
                self.invalidate_item_caches();
                if let Some(current) = &mut self.current_index {
                    if at <= *current {
                        *current += 1;
                    }
                }
                Some(at)
            }
            None => None,
        };
        self.set_current_index(index);
        // The editor is an editable box's value, so a programmatic write lands there as well —
        // including the `NoInsert` case, where the typed value belongs to no row (I-06).
        let value =
            self.current_index.and_then(|idx| self.items.get(idx)).cloned().unwrap_or(typed);
        self.editor.set_text(value, false);
        self.editor_revision = self.editor_revision.wrapping_add(1);
        // The editable value is this control's one editable-text mutation point. Report it through
        // `text_edited` as well as through the selection's `current_text_changed`, so a host can
        // distinguish "the user edited the value" from "the selection moved".
        let after = self.current_text();
        if after != before {
            self.text_edited.emit(after);
        }
    }
    /// Returns whether the combo box is editable.
    pub fn is_editable(&self) -> bool {
        self.editable
    }
    /// Sets editable state.
    ///
    /// Turning editing on gives the field a real value model — caret, selection, IME commit and
    /// undo (I-06) — seeded from the row that is currently selected, so switching a live control
    /// into editing does not blank what it was showing.
    pub fn set_editable(&mut self, editable: bool) {
        if self.editable == editable {
            return;
        }
        self.editable = editable;
        if !editable {
            self.cursor_blink.stop();
        } else if self.base.focus_reason().is_some() {
            self.cursor_blink.start();
        }
        let seed =
            self.current_index.and_then(|idx| self.items.get(idx)).cloned().unwrap_or_default();
        self.editor.set_text(seed, false);
        self.editor_revision = self.editor_revision.wrapping_add(1);
        self.popup_revision = self.popup_revision.wrapping_add(1);
        self.base.request_redraw();
    }
    /// Returns maximum number of visible items in dropdown.
    pub fn max_visible_items(&self) -> usize {
        self.max_visible_items
    }
    /// Sets maximum number of visible items in dropdown.
    ///
    /// Read by `Self::visible_item_count`, which clamps it against the item count to size
    /// `Self::list_rect`. It was stored, published (`get`/`set` plus a schema row and a round-trip
    /// test) and read by nothing, because there was no list to clamp.
    ///
    /// The window is re-clamped as well as the field, so shrinking the limit on a list scrolled past
    /// its new end cannot leave the window showing nothing.
    pub fn set_max_visible_items(&mut self, max: usize) {
        let max = max.max(1);
        if self.max_visible_items == max {
            return;
        }
        // Keep the window where the user left it; changing the cap re-clamps it rather than
        // sending the list back to its first row.
        let offset = self.popup.scroll_offset();
        self.max_visible_items = max;
        self.popup.set_max_visible(max);
        self.popup.set_scroll_offset(offset);
        self.base.request_redraw();
    }

    /// Whether the drop-down list is showing.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Shows or hides the drop-down list.
    ///
    /// Opening scrolls the window so the chosen item is on screen, which is the only thing that makes
    /// opening a list land on the value the user already has rather than at its beginning. Closing
    /// clears the pointer highlight, because a row cannot be hovered by a list that is not showing --
    /// leaving it set would paint a highlight the moment the list re-opened, before the pointer moved.
    pub fn set_open(&mut self, open: bool) {
        if self.open == open {
            return;
        }
        self.open = open;
        // Which source the rows come from depends on whether the list is open (completions are
        // only candidates while it is), so a toggle is a row revision even when the items did not
        // change.
        self.popup_revision = self.popup_revision.wrapping_add(1);
        if open {
            self.sync_popup();
            self.scroll_to_current();
            self.reveal_progress = 0.0;
            // The list owns the press that dismisses it, even when that press lands on a
            // control below the list. See `runtime::POPUP_GRAB`.
            #[cfg(not(alloc_frugal))]
            crate::widget::runtime::set_popup_grab(self.id());
        } else {
            self.hovered_item = None;
            #[cfg(not(alloc_frugal))]
            crate::widget::runtime::clear_popup_grab_for(self.id());
            self.sync_popup();
        }
        self.popup_visibility_changed.emit(open);
        self.base.request_redraw();
    }

    /// Opens the list if it is closed, closes it if it is open.
    pub fn toggle_open(&mut self) {
        self.set_open(!self.open);
    }

    /// The number of rows the list shows at once: the window [`Self::list_rect`] is sized by.
    ///
    /// Never more than the items there are, so a two-item list does not leave eight rows of empty
    /// space under it, and never zero, so an empty list still has a box to draw its "empty" row in.
    fn visible_item_count(&self) -> usize {
        // An empty list still owns one row, which is where it paints its "no items" message.
        self.popup.window_rows().max(1)
    }

    /// The first item the list's window shows, clamped to the rows that exist.
    ///
    /// The offset lives in the popup engine, which clamps it on every write, so removing items or
    /// shrinking `max_visible_items` cannot leave the window scrolled past its own end -- which
    /// would show an empty list that still claims to be open.
    fn first_visible_item(&self) -> usize {
        self.popup.scroll_offset()
    }

    /// The list's box: as wide as the field, as tall as its visible rows, below the field.
    ///
    /// # Why below rather than over
    ///
    /// A combo box normally sits at the top of whatever it is in, and a list hanging *over* the field
    /// would hide the value the user is choosing between. Below the field's bottom edge is also where
    /// the indicator points.
    ///
    /// # Why the height is derived and not stored
    ///
    /// The height is `rows x row_height`, and both terms are facts the control already has
    /// (`max_visible_items` and the shared row metric). A stored third number would be a third answer
    /// to one question.
    fn list_rect(&self) -> Rect {
        // The popup sizes the window from its anchor (the band's bottom edge) and its row height,
        // so this control and `Dropdown` share one "rows x row height below the field" rule.
        self.popup.popup_rect()
    }

    /// The box of the item at `index`, or `None` when the list's window does not show it.
    ///
    /// One derivation for the paint, the hit test and the keyboard's "scroll to selection", so the
    /// row that is highlighted is the row a click would take -- the same rule `list_view` records for
    /// its own rows, and the same reason it states: two independent calculations of "where is row 3"
    /// drift, and the symptom is a click activating the row next to the one that was clicked.
    fn item_rect(&self, index: usize) -> Option<Rect> {
        if !self.open {
            return None;
        }
        // `row_rect` is indexed in painted-row space: it answers `None` for a row outside the
        // window and maps the rest from the same offset `item_at_point` reads.
        self.popup.row_rect(index)
    }

    /// The item index a point falls on, if the list is open and the point is on a shown row.
    ///
    /// Built on the popup's row map rather than recomputing the rows, so the two directions
    /// cannot disagree about where row 0 begins.
    fn item_at_point(&self, point: Point) -> Option<usize> {
        if !self.open {
            return None;
        }
        let index = self.popup.window_row_at(point)?;
        if index >= self.popup_len() {
            return None;
        }
        // A completion row is always takeable; an item row must be enabled.
        if self.showing_completions() || self.is_item_enabled(index) {
            Some(index)
        } else {
            None
        }
    }

    /// Scrolls the window so `index` is shown, moving it as little as it takes.
    ///
    /// A window that jumped as far as it could on every step would make arrowing down a long list
    /// flicker; moving by one row when the selection leaves the window is what a list does.
    fn scroll_to(&mut self, index: usize) {
        self.popup.scroll_into_view(index);
    }

    /// Scrolls the window so the chosen item is shown.
    fn scroll_to_current(&mut self) {
        if let Some(index) = self.current_index {
            // Open on the selected row rather than at the top: a list that always opened at item 0
            // would make the user re-find the value the field already displays, and would make
            // `max_visible_items` irrelevant for every selection past the first window.
            let count = self.visible_item_count();
            self.popup.set_scroll_offset(index.saturating_sub(count / 2));
        } else {
            self.popup.set_scroll_offset(0);
        }
    }

    /// Moves the highlight to `hovered`, announcing a row that became highlighted.
    ///
    /// Returns whether it changed, so a caller repaints only on a real move. A cleared highlight
    /// emits nothing: the published payload is an index, and "no row" has none — a listener sees
    /// the absence by no longer receiving one.
    fn set_hovered(&mut self, hovered: Option<usize>) -> bool {
        if self.hovered_item == hovered {
            return false;
        }
        self.hovered_item = hovered;
        // The popup owns the painted highlight, so the control's pointer state is mirrored into
        // it whenever it moves. Row indices and item indices are the same number here because
        // the list has no filter of its own.
        self.popup.set_selected_index(hovered);
        if let Some(index) = hovered {
            self.highlighted.emit(index);
        }
        true
    }

    /// Repaints only the rows `rows` name, through the damage-tracking face.
    ///
    /// A hover move touches two rows. When the host has not opted into damage tracking
    /// this falls back to the whole-control request, which is the historical behaviour
    /// (I-132).
    fn request_rows_repaint(&self, rows: &[Option<usize>]) {
        // A frugal build has no damage tracking, so the row list has no reader here.
        #[cfg(alloc_frugal)]
        let _ = rows;
        #[cfg(not(alloc_frugal))]
        {
            if let Some(id) = crate::widget::runtime::registry_id_of(self.id()) {
                if crate::widget::runtime::repaint_mode(id)
                    != crate::widget::runtime::RepaintMode::Full
                {
                    let mut requested = false;
                    for row in rows.iter().flatten() {
                        if let Some(rect) = self.item_rect(*row) {
                            crate::widget::runtime::request_repaint_rect(id, rect);
                            requested = true;
                        }
                    }
                    if requested {
                        self.base.redraw_requested.emit();
                        return;
                    }
                }
            }
        }
        self.base.request_redraw();
    }

    /// Moves the highlight by `delta` rows, clamped to the items that exist.
    ///
    /// Returns whether the highlight moved, so a caller can repaint only when something changed.
    fn move_hover(&mut self, delta: isize) -> bool {
        let rows = self.popup_len();
        if rows == 0 {
            return false;
        }
        let completions = self.showing_completions();
        let last = rows - 1;
        let mut next = match self.hovered_item {
            Some(index) => (index as isize + delta).clamp(0, last as isize) as usize,
            // No highlight yet: the first move starts from whichever end the caller is heading
            // towards, so an up-arrow from nothing selects the last row rather than the first.
            None => {
                if delta < 0 {
                    last
                } else {
                    0
                }
            }
        };
        // A disabled row is skipped in the direction of travel, so the highlight always names
        // a row a press would actually take.
        let step: isize = if delta < 0 { -1 } else { 1 };
        let mut guard = 0usize;
        while !completions && !self.is_item_enabled(next) && guard <= rows {
            let candidate = next as isize + step;
            if candidate < 0 || candidate > last as isize {
                return false;
            }
            next = candidate as usize;
            guard += 1;
        }
        let moved = self.hovered_item != Some(next);
        self.set_hovered(Some(next));
        self.scroll_to(next);
        moved
    }

    /// Takes the highlighted row, if there is one, and closes the list.
    ///
    /// Returns whether a row was taken. The chooser is the list's only commit path, so it is where
    /// `activated` is emitted -- a programmatic `set_current_index` deliberately does not emit it.
    fn commit_hovered(&mut self) -> bool {
        let Some(index) = self.hovered_item else {
            return false;
        };
        if index >= self.items.len() || !self.is_item_enabled(index) {
            return false;
        }
        self.set_current_index(Some(index));
        self.activated.emit(index);
        self.set_open(false);
        true
    }
    /// Finds index of item with specified text.
    pub fn find_text(&self, text: &str) -> Option<usize> {
        self.items.iter().position(|item| item == text)
    }
    /// Returns all items.
    pub fn items(&self) -> &[String] {
        &self.items
    }
    /// Shared activation logic for mouse/touch/gesture input.
    ///
    /// # What this does now, and what it used to
    ///
    /// It used to advance `current_index` by one, wrapping at the end -- so reaching item 8 of a
    /// nine-item list took eight clicks and there was no way back. That is not what a combo box's
    /// field does: clicking it **opens the list**, and the choice is made on a row. Advancing a value
    /// is what the arrow keys are for.
    ///
    /// A single-item list still commits on the click, because there is nothing to choose between and
    /// an open list of one row would make the user click twice for a foregone answer.
    fn activate_combo(&mut self) {
        self.base.clicked.emit();
        if self.items.is_empty() {
            return;
        }
        if self.items.len() == 1 {
            self.set_current_index(Some(0));
            self.activated.emit(0);
            return;
        }
        self.toggle_open();
    }
    /// Routes a key to the editable value, returning whether it was consumed (I-06).
    ///
    /// List gestures are deliberately **not** consumed: Up/Down/Page/Home/End navigate the popup
    /// while it is open, Enter commits and Escape dismisses. Everything that edits the text —
    /// Backspace, Delete, the caret keys while the list is shut, Select-all and the undo/redo
    /// chords — lands here, which is what makes an editable box a real field rather than a
    /// type-ahead mode.
    fn handle_editing_key(&mut self, key: u32, modifiers: u32) -> bool {
        use crate::shortcut::Modifiers;
        let primary = crate::shortcut::event_carries_primary(modifiers);
        let modifiers = Modifiers::from_event_bits(modifiers);
        let shift = modifiers.contains(Modifiers::SHIFT);
        let caret_keys = !self.open;
        match key {
            key_codes::BACKSPACE => self.edit_delete(|editor| editor.backspace()),
            key_codes::DELETE_ASCII => self.edit_delete(|editor| editor.delete_forward()),
            key_codes::LEFT if caret_keys => self.move_editor_caret(-1, shift),
            key_codes::RIGHT if caret_keys => self.move_editor_caret(1, shift),
            key_codes::HOME if caret_keys => self.set_editor_caret(0, shift),
            key_codes::END if caret_keys => self.set_editor_caret(usize::MAX, shift),
            65 if primary => {
                let _ = self.editor.select_all();
                self.base.request_redraw();
                true
            }
            90 if primary && shift => {
                self.editor_redo();
                true
            }
            90 if primary => {
                self.editor_undo();
                true
            }
            89 if primary => {
                self.editor_redo();
                true
            }
            // A printable key is content, handled by the one match arm that already says so.
            32..=126 => false,
            _ => false,
        }
    }

    /// Moves the editable value's caret; the key is consumed even at an end.
    fn move_editor_caret(&mut self, delta: i32, extend: bool) -> bool {
        let _ = self.editor.move_caret(delta, extend);
        self.base.request_redraw();
        true
    }

    /// Places the editable value's caret; the key is consumed even when it cannot move.
    fn set_editor_caret(&mut self, position: usize, extend: bool) -> bool {
        let _ = self.editor.set_caret(position, extend);
        self.base.request_redraw();
        true
    }
}
// Implement Widget trait
impl ComboBox {
    /// Advances the drop-down fade. Returns whether another frame is due.
    pub fn tick(&mut self, delta_ms: u32) -> bool {
        let mut animating = false;
        if self.open && self.reveal_progress < 1.0 {
            self.reveal_progress = (self.reveal_progress + delta_ms as f32 / 150.0).min(1.0);
            self.base.request_frame_repaint();
            animating = true;
        }
        // The editable caret cycles only while the box is focused (X-003).
        if self.editable && self.base.focus_reason().is_some() && self.cursor_blink.tick(delta_ms) {
            self.base.request_frame_repaint();
            animating = true;
        }
        animating
    }
}

impl Widget for ComboBox {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    crate::impl_theme_state_hook!();
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// Hides the control **after** closing its list (IN2-03).
    ///
    /// `BaseWidget::hide` only flips the visibility flag, which left two things behind: the popup
    /// grab, so the framework kept routing presses to a control nobody could see, and — when a
    /// [`DropDownPopupHost`] is attached — an open host. The host is a separate node in the tree and
    /// is not hidden by this control's visibility, and the mirror that normally keeps it in step is
    /// driven by the poll at the top of `draw`/`handle_event`, both of which stop once the control
    /// is hidden. The close is therefore written out here, which is the last chance the control
    /// gets before it goes quiet.
    fn hide(&mut self) {
        self.set_open(false);
        #[cfg(full_widgets)]
        self.close_attached_popup_host();
        self.base_mut().hide();
    }

    /// Keeps the popup's anchor on the field when the control is laid out again.
    fn set_geometry(&mut self, geometry: Rect) {
        self.base.set_geometry(geometry);
        self.sync_popup();
    }

    /// The field **and** the open list accept the pointer.
    ///
    /// A combo box paints its list below its own rectangle. The default hit rule tests the
    /// control's geometry only, so every click on a row landed on whatever was underneath and
    /// the list could not be used with a pointer. The list is part of the control while it is
    /// open, so it is part of the control's interactive area.
    fn contains_point(&self, point: Point) -> bool {
        self.base().contains_point_with_touch_expansion(point)
            || (self.open && self.list_rect().contains_point(point))
    }

    fn has_open_popup(&self) -> bool {
        self.open
    }

    /// Reports the editable value's caret rectangle for an IME candidate window (X-001).
    fn input_method_query(&self) -> Option<crate::widget::widget_trait::InputMethodQuery> {
        Some(self.caret_query())
    }

    /// An open drop-down or a blinking editable caret owes frames.
    fn is_animating(&self) -> bool {
        (self.open && self.reveal_progress < 1.0)
            || (self.editable && self.base.focus_reason().is_some())
    }

    fn size_hint(&self) -> Size {
        // Find widest item.
        //
        // The measured width is the item's own content width and is handed to
        // `ControlMetrics::implicit_size` as content, with the field's padding-plus-indicator
        // requirement supplying the floor. The width was previously `max_w * 8 + 30` and the
        // height a flat `24` — neither had any relation to the 120 px slab `draw` painted, nor
        // to the 48 px band it paints now.
        // The widest item, measured with the **effective font** through the shared estimate rather
        // than an 8-px-per-UTF-8-byte guess. The old `s.len() * 8` counted bytes, so a CJK value
        // measured three times its drawn width, and it ignored the font entirely, so a scaled theme
        // font did not widen the field (D09-STYLE-02).
        let widest = self.widest_item_width();
        // The profile decides the field's height, so its half-height is also the vertical air
        // a value gets inside it; reading the constant here would size the hint for the wrong
        // platform.
        let field_height = profile_metrics(active_profile()).text_field_min_height;
        let side_air = (field_height / 2).saturating_sub(8);
        let trailing =
            dimensions::TEXT_FIELD_PADDING_H + dimensions::BUTTON_ICON_SIZE + INDICATOR_LEADING_GAP;
        let padding = EdgeOffsets {
            top: side_air,
            right: trailing,
            bottom: side_air,
            left: dimensions::TEXT_FIELD_PADDING_H,
        };
        // The floor: a field wide enough to hold its own leading inset, the indicator and the
        // indicator's gap, at the height every entry control in the crate shares. That height
        // is the active profile's, so the hint follows a Macos-profile theme down to 22 px.
        let floor = Size::new(
            dimensions::TEXT_FIELD_PADDING_H + dimensions::BUTTON_ICON_SIZE + trailing,
            field_height,
        );
        let hint = ControlMetrics::implicit_size(Size::new(widest, 0), padding, floor);
        // The height is the band's, not a second numeral: this is what makes "the reported
        // size and the drawn box agree" checkable rather than merely intended.
        let width = match self.size_adjust_policy {
            ComboBoxSizeAdjustPolicy::AdjustToContents
            | ComboBoxSizeAdjustPolicy::AdjustToContentsOnFirstShow => hint.width,
            // The minimum-length policy asks for the field's own chrome plus the requested number
            // of characters. A zero length keeps the historical "chrome only" floor, which is
            // what the policy meant before the numeral existed (I-13).
            ComboBoxSizeAdjustPolicy::AdjustToMinimumContentsLength => {
                let requested = if self.minimum_contents_length == 0 {
                    floor.width
                } else {
                    let font = effective_font(self.style());
                    // `M` is the widest common Latin glyph, so the measured request is an upper
                    // bound rather than an average that a wide value could exceed. The advance is
                    // measured **once** and multiplied, instead of building a `n`-character
                    // sample string on every size-hint call (I-P09).
                    let per_character = estimate_text_width("M", font, 1.0);
                    let content = per_character.saturating_mul(self.minimum_contents_length as u32);
                    ControlMetrics::implicit_size(Size::new(content, 0), padding, floor).width
                };
                floor.width.max(requested)
            }
        };
        Size::new(width, self.field_band().height.max(floor.height))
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
            "current_index_changed" => Some(EventSignalRef::mapped(
                "current_index_changed",
                &self.current_index_changed,
                |v| match v {
                    Some(index) => CapabilityValue::UInt(*index as u64),
                    None => CapabilityValue::Null,
                },
            )),
            "current_text_changed" => Some(EventSignalRef::mapped(
                "current_text_changed",
                &self.current_text_changed,
                |v| CapabilityValue::String(v.clone()),
            )),
            "activated" => Some(EventSignalRef::mapped("activated", &self.activated, |v| {
                CapabilityValue::UInt(*v as u64)
            })),
            "popup_visibility_changed" => Some(EventSignalRef::mapped(
                "popup_visibility_changed",
                &self.popup_visibility_changed,
                |v| CapabilityValue::Bool(*v),
            )),
            "highlighted" => Some(EventSignalRef::mapped("highlighted", &self.highlighted, |v| {
                CapabilityValue::UInt(*v as u64)
            })),
            "text_edited" => Some(EventSignalRef::mapped("text_edited", &self.text_edited, |v| {
                CapabilityValue::String(v.clone())
            })),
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
            "editing_finished" => {
                Some(EventSignalRef::unit("editing_finished", &self.editing_finished))
            }
            _ => None,
        }
    }
}

/// `ComboBox`'s property contract.
impl WidgetProperties for ComboBox {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "item_count" => Ok(CapabilityValue::UInt(self.count() as u64)),
            "items" => Ok(CapabilityValue::Tuple(
                self.items().iter().map(|item| CapabilityValue::String(item.clone())).collect(),
            )),
            "current_index" => match self.current_index() {
                Some(idx) => Ok(CapabilityValue::UInt(idx as u64)),
                None => Ok(CapabilityValue::Null),
            },
            "current_text" => Ok(CapabilityValue::String(self.current_text().to_string())),
            "editable" => Ok(CapabilityValue::Bool(self.is_editable())),
            "open" => Ok(CapabilityValue::Bool(self.is_open())),
            "direction" => {
                Ok(CapabilityValue::String(text_direction_to_str(self.direction()).to_string()))
            }
            "alignment" => Ok(CapabilityValue::String(
                horizontal_alignment_to_str(self.alignment()).to_string(),
            )),
            "max_visible_items" => Ok(CapabilityValue::UInt(self.max_visible_items() as u64)),
            "placeholder_text" => Ok(CapabilityValue::String(self.placeholder_text().to_string())),
            "minimum_contents_length" => {
                Ok(CapabilityValue::UInt(self.minimum_contents_length() as u64))
            }
            "insert_policy" => {
                Ok(CapabilityValue::String(insert_policy_token(self.insert_policy()).to_string()))
            }
            "size_adjust_policy" => Ok(CapabilityValue::String(
                size_adjust_policy_token(self.size_adjust_policy()).to_string(),
            )),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "current_index" => {
                match value {
                    // Clearing the selection always succeeds: "nothing is selected" is a state
                    // every combo box can hold, whatever its item count.
                    CapabilityValue::Null => self.set_current_index(None),
                    other => {
                        let index = expect_usize(other)?;
                        // `set_current_index` **ignores** an out-of-range index (it is the model
                        // setter, and refusing there would break the item-removal path that
                        // relies on a stale index simply not taking). Reporting `Ok` for it here
                        // is a different thing: this is the *property* contract, whose caller is
                        // told whether the write landed. Answering `Ok` for an index the control
                        // discarded is how `rw_combo_box_set_current_index(99)` on a three-item
                        // box returned `true` and then read back as unselected.
                        //
                        // It also broke the round trip a property editor depends on: write `n`,
                        // read `n`. The honest answer is `OutOfRange`, which is what the error
                        // type is for.
                        if index >= self.items.len() {
                            return Err(CapabilityAccessError::OutOfRange);
                        }
                        self.set_current_index(Some(index));
                    }
                }
                Ok(())
            }
            "current_text" => {
                self.set_current_text(expect_string(value)?);
                Ok(())
            }
            "editable" => {
                self.set_editable(expect_bool(value)?);
                Ok(())
            }
            "open" => {
                self.set_open(expect_bool(value)?);
                Ok(())
            }
            "direction" => {
                self.set_direction(expect_text_direction(value)?);
                Ok(())
            }
            "alignment" => {
                self.set_alignment(expect_horizontal_alignment(value)?);
                Ok(())
            }
            "max_visible_items" => {
                self.set_max_visible_items(expect_usize(value)?);
                Ok(())
            }
            "placeholder_text" => {
                self.set_placeholder_text(expect_string(value)?);
                Ok(())
            }
            "minimum_contents_length" => {
                self.set_minimum_contents_length(expect_usize(value)?);
                Ok(())
            }
            "insert_policy" => {
                let token = expect_string(value)?;
                let policy =
                    insert_policy_from_token(&token).ok_or(CapabilityAccessError::OutOfRange)?;
                self.set_insert_policy(policy);
                Ok(())
            }
            "size_adjust_policy" => {
                let token = expect_string(value)?;
                let policy = size_adjust_policy_from_token(&token)
                    .ok_or(CapabilityAccessError::OutOfRange)?;
                self.set_size_adjust_policy(policy);
                Ok(())
            }
            "item_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            "items" => {
                self.set_items(expect_string_list(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        // Mirrors `COMBO_BOX_PROPERTIES`.
        property_names_of![
            "item_count",
            "items",
            "current_index",
            "current_text",
            "editable",
            "open",
            "max_visible_items",
            "placeholder_text",
            "minimum_contents_length",
            "insert_policy",
            "size_adjust_policy",
            "direction",
            "alignment",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `combo_box` publishes.
    ///
    /// `clear` empties the item list and drops the selection — the only zero-argument
    /// action in the set. `set_items` and `set_current_index` assign state and need a
    /// payload, so they are answered through the property route: `OutOfRange` tells the
    /// caller the name is right and the property form is the one to use.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear" => {
                self.clear();
                Ok(())
            }
            "set_items" | "set_current_index" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

impl EventHandler for ComboBox {
    /// The drop-down's interaction, and the field's activation when it is closed.
    ///
    /// # What changed, and why
    ///
    /// A press used to *cycle the value* (`activate_combo` advanced `current_index` by one). That is
    /// not what a combo box does: the user cannot reach item 7 of a nine-item list without seven
    /// clicks, and there was no way to back up. Now a press on the field opens the list, a press on a
    /// row takes it, and a press outside closes it -- which is also what makes
    /// `popup_visibility_changed` worth publishing.
    ///
    /// The events are routed in one order: the list first (it is over everything), then the field,
    /// then the keyboard. A press that lands on neither still closes an open list rather than being
    /// swallowed, because a popup that cannot be dismissed by clicking away traps the user.
    fn handle_event(&mut self, event: &Event) {
        // A host activation is a shared write, drained before routing so this event and the next
        // frame see the chosen row.
        #[cfg(full_widgets)]
        let _ = self.poll_drop_down_popup_host();
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        // The popup's rows, row cap and anchor are read by the hit test and the navigation below,
        // so they are brought up to date before this event consults them.
        self.sync_popup();
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                // A row of the open list takes priority: it is drawn over the field, so a press
                // inside it belongs to the list even where the two boxes overlap.
                if let Some(index) = self.item_at_point(*pos) {
                    self.set_hovered(Some(index));
                    if self.showing_completions() {
                        // The open popup is listing candidates, so a press takes the candidate
                        // (I-07).
                        self.accept_completion(index);
                    } else {
                        self.commit_hovered();
                    }
                    return;
                }
                if self.open {
                    // A press anywhere else dismisses the list. `activate_combo` is deliberately not
                    // called here: the field is already showing a value, and re-opening on the same
                    // press that closed it would make the list impossible to close.
                    self.set_open(false);
                    return;
                }
                if self.field_band().contains_point(*pos) {
                    self.activate_combo();
                }
            }
            // The highlight follows the pointer, derived from the same row geometry the paint uses,
            // so the row the user sees highlighted is the row a click would take. A pointer that
            // leaves the rows (the gap, or outside the list) clears it rather than latching the last
            // row it crossed.
            Event::MouseMove { pos } => {
                if self.open {
                    let previous = self.hovered_item;
                    let hovered = self.item_at_point(*pos);
                    if self.set_hovered(hovered) {
                        self.request_rows_repaint(&[previous, hovered]);
                    }
                }
            }
            #[cfg(feature = "touch")]
            Event::Tap { pos } => {
                if let Some(index) = self.item_at_point(*pos) {
                    self.set_hovered(Some(index));
                    if self.showing_completions() {
                        self.accept_completion(index);
                    } else {
                        self.commit_hovered();
                    }
                } else if self.open {
                    self.set_open(false);
                } else if self.field_band().contains_point(*pos) {
                    self.activate_combo();
                }
            }
            #[cfg(feature = "touch")]
            Event::TouchBegin { .. } => {
                self.activate_combo();
            }
            Event::KeyPress { key, modifiers } => {
                // An editable box is a single-line editor first (I-06): edits win over list
                // navigation, while Up/Down/Page/Enter/Escape keep their list meaning.
                if self.editable && self.handle_editing_key(*key, *modifiers) {
                    return;
                }
                match *key {
                    // Up/Down move the *highlight* while the list is open, which is what makes the list
                    // navigable without a pointer. With the list closed they keep the old behaviour of
                    // stepping the value, because a closed field has no highlight to move.
                    crate::event::key_codes::UP => {
                        if self.open {
                            if self.move_hover(-1) {
                                self.base.request_redraw();
                            }
                        } else if let Some(current) = self.current_index {
                            if current > 0 {
                                self.set_current_index(Some(current - 1));
                                self.activated.emit(current - 1);
                            }
                        } else if !self.items.is_empty() {
                            self.set_current_index(Some(self.items.len() - 1));
                            self.activated.emit(self.items.len() - 1);
                        }
                    }
                    crate::event::key_codes::DOWN => {
                        if self.open {
                            if self.move_hover(1) {
                                self.base.request_redraw();
                            }
                        } else if let Some(current) = self.current_index {
                            if let Some(next) = (current + 1..self.items.len())
                                .find(|&index| self.is_item_enabled(index))
                            {
                                self.set_current_index(Some(next));
                                self.activated.emit(next);
                            }
                        } else if let Some(first) =
                            (0..self.items.len()).find(|&index| self.is_item_enabled(index))
                        {
                            self.set_current_index(Some(first));
                            self.activated.emit(first);
                        }
                    }
                    crate::event::key_codes::ENTER => {
                        // Enter takes the highlighted row when the list is open, and re-activates the
                        // current one when it is closed -- two different commitments, so the open arm
                        // does not fall through to the closed one and emit `activated` twice.
                        if self.open {
                            if self.showing_completions() {
                                // The popup is listing candidates: Enter takes the highlighted one
                                // (I-07).
                                match self.hovered_item {
                                    Some(index) => {
                                        self.accept_completion(index);
                                    }
                                    None => self.set_open(false),
                                }
                            } else if !self.commit_hovered() {
                                if self.editable {
                                    // Nothing is highlighted: Enter commits the typed value through
                                    // the insert policy (I-06).
                                    self.commit_editor();
                                } else {
                                    self.set_open(false);
                                }
                            }
                        } else if self.editable {
                            self.commit_editor();
                            if let Some(index) = self.current_index {
                                self.activated.emit(index);
                            }
                        } else if let Some(current) = self.current_index {
                            self.activated.emit(current);
                        }
                    }
                    // Escape closes an open list without committing, which is the one way out that does
                    // not change the value.
                    crate::event::key_codes::ESCAPE => {
                        if self.open {
                            self.set_open(false);
                        }
                    }
                    // Space and the "open" key both toggle the list, so a keyboard user has a key that
                    // does what a click on the field does. The empty-list guard is in the match arm's own
                    // condition rather than nested inside it, which is also what keeps the two spellings
                    // of "can this list be opened" from drifting.
                    crate::event::key_codes::SPACE | crate::event::key_codes::F2
                        if !self.items.is_empty() =>
                    {
                        self.toggle_open();
                    }
                    // Page keys move the highlight by a windowful while open, and jump to the
                    // ends with Home/End.
                    crate::event::key_codes::PAGE_UP if self.open => {
                        let page = self.visible_item_count() as isize;
                        if self.move_hover(-page) {
                            self.base.request_redraw();
                        }
                    }
                    crate::event::key_codes::PAGE_DOWN if self.open => {
                        let page = self.visible_item_count() as isize;
                        if self.move_hover(page) {
                            self.base.request_redraw();
                        }
                    }
                    crate::event::key_codes::HOME if self.open => {
                        let first =
                            (0..self.items.len()).find(|&index| self.is_item_enabled(index));
                        if let Some(index) = first {
                            self.set_hovered(Some(index));
                            self.scroll_to_current();
                            self.base.request_redraw();
                        }
                    }
                    crate::event::key_codes::END if self.open => {
                        let last =
                            (0..self.items.len()).rev().find(|&index| self.is_item_enabled(index));
                        if let Some(index) = last {
                            self.set_hovered(Some(index));
                            self.scroll_to_current();
                            self.base.request_redraw();
                        }
                    }
                    // Printable content is not taken from `KeyPress` (W4-01): every backend
                    // delivers a typed character as `TextInput`/`ImeCommit`, and the arms below
                    // own both the editable insertion and the closed-list type-ahead.
                    _ => {}
                }
            }
            Event::Wheel { delta, modifiers, .. } => {
                let scroll = WheelScroll::from_event(*delta, *modifiers, 1);
                if scroll.lines_y == 0 || self.items.is_empty() {
                    return;
                }
                if self.open {
                    if self.move_hover(scroll.lines_y as isize) {
                        self.base.request_redraw();
                    }
                } else {
                    // A closed field has no highlight, so a notch steps the value exactly as the
                    // Up/Down keys do. The wheel is one line per notch (`lines_per_notch = 1`).
                    let last = self.items.len() - 1;
                    let next = if scroll.lines_y > 0 {
                        self.current_index.map(|index| (index + 1).min(last)).unwrap_or(0)
                    } else {
                        self.current_index.map(|index| index.saturating_sub(1)).unwrap_or(last)
                    };
                    if self.current_index != Some(next) {
                        self.set_current_index(Some(next));
                        self.activated.emit(next);
                    }
                }
            }
            // Platform-committed text reaches the widget here, not as a key press (I-06). An
            // editable box inserts it into its value; a closed non-editable box uses it for the
            // first-letter type-ahead that a `KeyPress` could never provide on macOS or Linux
            // (W4-01).
            Event::TextInput { text } => {
                if self.editable {
                    self.edit_insert(text);
                } else {
                    for ch in text.chars() {
                        self.type_ahead_push(ch);
                    }
                }
            }
            // A commit ends the composition as well as inserting its text: an input method may
            // deliver the commit before its `preedit_end`, and the field would otherwise paint the
            // committed run and a stale composition together (IN2-04).
            Event::ImeCommit { text } => {
                if self.editable {
                    self.editor.clear_composition();
                    self.edit_insert(text);
                } else {
                    for ch in text.chars() {
                        self.type_ahead_push(ch);
                    }
                }
            }
            // The uncommitted composition belongs to the inner editor while the user is building
            // it: the value does not change, but the inline preview at the caret does (IN2-04).
            // The box only forwards, exactly as `SpinBox` forwards to its hosted field
            // (`spinbox.rs:2008-2018`), so there is one text model for typed and composed text.
            Event::ImePreedit { text, .. } => {
                if self.editable && self.editor.set_composition(text) {
                    self.base.request_redraw();
                }
            }
            Event::FocusGained { .. } if self.editable => {
                self.cursor_blink.start();
                self.base.request_redraw();
            }
            // Focus loss commits the typed value through the insert policy, so a host that
            // validates on `text_edited` sees the value the field is showing (I-06).
            // It also closes the list: a blurred box cannot keep owning the press stream, or a
            // Tab away leaves an open popup whose rows still apply choices to a control the user
            // has left (IN2-03, precedent `dropdown.rs:1074-1076`).
            Event::FocusLost if self.editable => {
                self.cursor_blink.stop();
                self.set_open(false);
                self.commit_editor();
                // The committed value is the fact a form validates on; `text_edited` is the
                // per-keystroke channel, so it cannot answer "editing ended" (W7-11).
                self.editing_finished.emit();
            }
            Event::FocusLost => {
                self.cursor_blink.stop();
                self.set_open(false);
                self.base.request_redraw();
            }
            // Other events are not relevant for this widget
            _ => {}
        }
    }
}
impl Draw for ComboBox {
    fn draw(&mut self, context: &mut RenderContext) {
        // Keep the attached pop-up host on this control's open state, rows and selection before
        // the frame is painted.
        #[cfg(full_widgets)]
        let _ = self.poll_drop_down_popup_host();
        // The list is painted from the popup's window and row boxes, so its rows, cap, anchor and
        // highlight are synchronised once at the top of the frame (I-129).
        self.sync_popup();
        let style = self.style();

        // ── The band actually painted ──
        //
        // `geometry()` is the area the control was *given*; a combo box is a text field, and a
        // field is a fixed-height band. Painting the given rectangle made a 240x120 census cell
        // a 240x120 surface, and the value and the indicator were then positioned against an
        // edge that was itself not the field's.
        let band = self.field_band();
        if band.width == 0 || band.height == 0 {
            return;
        }

        // Draw background
        let bg = style.background_color.unwrap_or(Color::rgb(255, 255, 255));
        // # Why the field acknowledges the pointer
        //
        // A closed combo box is a field the user is invited to press to open a list, and it
        // used to paint its resting fill whatever the pointer did — the only hover in this
        // control was `hovered_item`, which applies to *list rows* and therefore cannot fire
        // while the list is shut, i.e. in the state the field is normally seen in. The weight
        // comes from `StateOverlay::fill_blend` so it matches the theme's `"<kind>:hover"` key.
        let overlay = crate::style::StateOverlay::from_base(
            self.base.is_hovered(),
            self.base.is_pressed(),
            self.base.draws_focus_ring(),
        );
        let bg = if overlay.is_empty() {
            bg
        } else {
            bg.blend(&bg.contrast_color(), overlay.fill_blend())
        };
        // The field's own face, through the shared helper so a declared `background_gradient` paints
        // (the solid `bg` stays the fallback, exactly as `background_color` does for a button).
        context.face_with_gradient_corners(
            band,
            bg,
            style.background_gradient.as_ref(),
            style.surface.unwrap_or_default(),
            style.resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        // Draw border
        if let Some(border_color) = style.border_color {
            crate::widget::draw::stroke_surface_border(
                context,
                band,
                style.resolved_corner_radii().to_array(),
                border_color,
                1,
            );
        }

        let default_font = crate::core::Font::default();
        let font = style.font.as_ref().unwrap_or(&default_font);
        // One line box for both the current value and the indicator, so the two cannot end up at
        // different heights. The previous form used the control's middle for the text origin
        // — which is the glyph box's top edge, so the value sat half a line low — and the same
        // point for the indicator, which is why they agreed with each other while both being
        // wrong.
        let line = context.text_line(band, font);
        // The indicator's box and the value's box come from one derivation, so the value
        // yields to the indicator instead of being clipped by a second, unrelated inset.
        let geometry = self.indicator_geometry(line.height);

        // Draw dropdown indicator, on the same line box as the value.
        let arrow_color = style.text_color.unwrap_or(Color::rgb(100, 100, 100));
        let [apex_left, apex_right, tip] = geometry.points();
        context.draw_line(apex_left, apex_right, arrow_color);
        context.draw_line(apex_right, tip, arrow_color);
        context.draw_line(tip, apex_left, arrow_color);

        // Draw current text, or the placeholder when the list is empty. Bounded to the box the
        // indicator left, so a long value is fitted rather than run under the indicator.
        let text_color = style.text_color.unwrap_or(Color::rgb(0, 0, 0));
        // The value is borrowed rather than cloned: an editable box paints its live editor text,
        // everything else paints the selected row's label (I-06).
        let current_text: &str = self.displayed_text();
        let value_line = context.text_line(geometry.text_box, font);
        let text_box = Rect::new(
            geometry.text_box.x,
            value_line.y,
            geometry.text_box.width,
            value_line.height,
        );
        // The value's alignment is the control's own horizontal alignment; the vertical is the
        // field band's business, so only the horizontal axis is read here. The placeholder takes
        // the same alignment, so the field reads as one column whichever value it is showing.
        let value_align = self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left);
        if !current_text.is_empty() {
            context.draw_text_fitted_ellipsis(
                text_box,
                current_text,
                font,
                text_color,
                value_align,
            );
        } else if self.items.is_empty() {
            // A host-supplied empty-state text wins; the historical literal is the fallback.
            let empty = if self.placeholder_text.is_empty() {
                "(Empty)"
            } else {
                self.placeholder_text.as_str()
            };
            context.draw_text_fitted_ellipsis(text_box, empty, font, text_color, value_align);
        }

        // ── Editable value: selection band and caret (I-06) ──
        //
        // An editable box owns a caret and a range, so the field says where typing lands and
        // what a replacement would consume. Both are measured from the same fitted origin the
        // value was drawn from, so the marker cannot drift from the glyphs.
        if self.editable && self.base.draws_focus_ring() {
            let value_advance = self.editor_prefix_advance(font, current_text.len());
            let value_origin =
                crate::render::fitted_origin(geometry.text_box, value_advance, value_align);
            if let Some((start, end)) = self.editor.selection() {
                let start = start.min(current_text.len());
                let end = end.min(current_text.len());
                let start_x = value_origin.x + self.editor_caret_advance(font, start);
                let end_x = value_origin.x + self.editor_caret_advance(font, end);
                context.fill_rect(
                    Rect::new(
                        start_x.min(end_x),
                        value_line.y,
                        (end_x - start_x).unsigned_abs(),
                        value_line.height.max(1),
                    ),
                    text_color.with_alpha(70),
                );
            }
            let caret = self.editor.cursor().min(current_text.len());
            let caret_x = value_origin.x + self.editor_caret_advance(font, caret);
            let caret_x = caret_x
                .min(geometry.text_box.x + geometry.text_box.width as i32 - 1)
                .max(geometry.text_box.x);
            if self.cursor_blink.is_visible() {
                context.draw_line(
                    Point::new(caret_x, value_line.y),
                    Point::new(caret_x, value_line.y + value_line.height as i32),
                    text_color,
                );
            }
            // The uncommitted composition is drawn at the caret, where it will land when it is
            // committed, with an underline marking it as preedit (IN2-04). The inner editor owns
            // the state; the field only places it, exactly as it places the caret.
            if let Some(preedit) = self.editor.composition() {
                let preedit_width = context.measure_text(preedit, font).width as i32;
                context.push_clip(
                    geometry.text_box.x,
                    value_line.y,
                    geometry.text_box.width,
                    value_line.height.max(1),
                );
                context.draw_text(
                    Point::new(caret_x, value_line.y),
                    preedit,
                    font,
                    text_color,
                    HorizontalAlignment::Left,
                );
                context.draw_line(
                    Point::new(caret_x, value_line.y + value_line.height as i32),
                    Point::new(caret_x + preedit_width, value_line.y + value_line.height as i32),
                    text_color,
                );
                context.pop_clip();
            }
        }

        // ── Keyboard focus ring ──
        //
        // Around the field band — the part the keyboard operates on — rather than around the
        // control's laid-out rectangle, which can be taller than the field. Gated on the
        // *reason* focus arrived: a pointer press focuses the box without painting a ring
        // under the cursor, while Tab and Shortcut draw one.
        if self.base.draws_focus_ring() {
            let ring = FocusRing::for_control(band, style.border_radius.unwrap_or(0));
            if ring.is_drawable() {
                // The fallback is the field's contrasting tone; an active theme overrides it
                // with its declared `outline` token.
                context.draw_rounded_rect_stroke(
                    ring.rect,
                    ring.radius,
                    focus_ring_color(bg.contrast_color()),
                    FOCUS_RING_WIDTH,
                );
            }
        }

        // ── The drop-down list ──
        //
        // Drawn last so it sits over whatever follows the field, and drawn *from* `item_rect`, which
        // is also what the hit test resolves through -- so the row that is highlighted is the row a
        // click would take. `max_visible_items` is what sizes the window here; before this arm existed
        // the field described a list that no code drew.
        if self.open {
            let list = self.list_rect();
            let border_color = style.border_color.unwrap_or_else(|| bg.blend(&text_color, 0.35));
            let reveal_alpha = (self.reveal_progress.clamp(0.0, 1.0) * 255.0).round() as u8;
            context.fill_rect(list, bg.with_alpha(reveal_alpha));
            context.draw_rect(list, border_color.with_alpha(reveal_alpha));

            // The popup lists the completer's candidates when it has any, and the rows otherwise;
            // before this an editable box published `completions` that nothing painted, so the
            // completer was invisible (I-07).
            let rows = self.popup_len();
            if rows == 0 {
                // An open list with nothing in it still has to say so: a bare rectangle reads as a
                // rendering failure rather than as "there is nothing to choose", and a user cannot
                // tell it from a list that failed to load.
                let row = Rect::new(list.x, list.y, list.width, dimensions::MENU_ROW_HEIGHT);
                let empty = if self.placeholder_text.is_empty() {
                    "(No items)"
                } else {
                    self.placeholder_text.as_str()
                };
                context.draw_text_fitted_ellipsis(
                    context.text_line(row, font),
                    empty,
                    font,
                    text_color.blend(&bg, 0.45),
                    HorizontalAlignment::Left,
                );
            } else {
                let completions = self.showing_completions();
                for index in self.first_visible_item()..rows {
                    let Some(row) = self.item_rect(index) else { break };
                    // The highlight is two facts at two weights: a row the pointer is over is a
                    // pointer position, and the row the field currently holds is a committed value.
                    // Painting them the same would lose "which one am I already on".
                    if self.popup.selected_index() == Some(index) {
                        context
                            .fill_rect(row, bg.blend(&text_color, 0.18).with_alpha(reveal_alpha));
                    } else if self.current_index == Some(index) {
                        context
                            .fill_rect(row, bg.blend(&text_color, 0.08).with_alpha(reveal_alpha));
                    }
                    // The label's band is the row inset by the field's own padding, so a list entry
                    // lines up with the value shown in the field above it.
                    let inset = dimensions::TEXT_FIELD_PADDING_H;
                    let line = context.text_line(row, font);
                    let mut label_x = row.x + inset as i32;
                    let (label_text, enabled) = if completions {
                        // A candidate carries no icon or enabled flag: it is an offered string.
                        (self.completions.get(index).map(String::as_str).unwrap_or(""), true)
                    } else {
                        let meta = self.item_meta.get(index);
                        let enabled = meta.is_none_or(|meta| meta.enabled);
                        if let Some(icon) = meta.and_then(|meta| meta.icon.as_deref()) {
                            if !icon.is_empty() {
                                let advance = self.icon_advance(context, index, icon, font);
                                context.draw_text(
                                    Point::new(label_x, line.y),
                                    icon,
                                    font,
                                    text_color.with_alpha(if enabled { 255 } else { 110 }),
                                    HorizontalAlignment::Left,
                                );
                                label_x += advance + 6;
                            }
                        }
                        (self.items.get(index).map(String::as_str).unwrap_or(""), enabled)
                    };
                    let label = Rect::new(
                        label_x,
                        line.y,
                        (row.x + row.width as i32 - inset as i32 - label_x).max(1) as u32,
                        line.height,
                    );
                    context.draw_text_fitted_ellipsis(
                        label,
                        label_text,
                        font,
                        if enabled { text_color } else { text_color.with_alpha(110) },
                        HorizontalAlignment::Left,
                    );
                }
            }
        }
        // The band, because it is the face this control paints: the rows' per-item `enabled`
        // tint is a separate fact and does not stand in for the control-level disabled cue.
        self.base.paint_disabled_veil(context, band);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Rect;

    #[test]
    fn combobox_creation_defaults() {
        let cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        assert!(cb.items().is_empty());
        assert!(cb.is_empty());
        assert_eq!(cb.count(), 0);
        assert_eq!(cb.current_index(), None);
        assert!(!cb.is_editable());
        assert_eq!(cb.max_visible_items(), 10);
    }

    #[test]
    fn items_property_round_trips_the_entry_list() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        let written = CapabilityValue::Tuple(vec![
            CapabilityValue::String("Alpha".to_string()),
            CapabilityValue::String("Beta".to_string()),
            // A repeated label is legal for a combo box and must survive the round trip.
            CapabilityValue::String("Alpha".to_string()),
        ]);
        cb.set("items", written).expect("items is writable");
        assert_eq!(cb.count(), 3);
        match cb.get("items").expect("items is readable") {
            CapabilityValue::Tuple(items) => {
                let texts: Vec<&str> = items.iter().filter_map(|value| value.as_str()).collect();
                assert_eq!(texts, vec!["Alpha", "Beta", "Alpha"]);
            }
            other => panic!("items should read back as a Tuple, got {other:?}"),
        }
        // A non-list write is refused rather than coerced into one entry.
        assert_eq!(
            cb.set("items", CapabilityValue::String("Alpha".to_string())),
            Err(CapabilityAccessError::TypeMismatch)
        );
    }

    #[test]
    fn combobox_add_items() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_item("Item 1".to_string());
        cb.add_item("Item 2".to_string());
        assert_eq!(cb.items().len(), 2);
        assert_eq!(cb.items()[0], "Item 1");
        assert_eq!(cb.items()[1], "Item 2");
    }

    #[test]
    fn combobox_add_items_vec() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["A".to_string(), "B".to_string(), "C".to_string()]);
        assert_eq!(cb.count(), 3);
    }

    #[test]
    fn combobox_set_current_index() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["A".to_string(), "B".to_string(), "C".to_string()]);
        cb.set_current_index(Some(1));
        assert_eq!(cb.current_index(), Some(1));
        assert_eq!(cb.current_text(), "B".to_string());
    }

    #[test]
    fn combobox_set_current_index_none() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["A".to_string(), "B".to_string()]);
        cb.set_current_index(Some(1));
        cb.set_current_index(None);
        assert_eq!(cb.current_index(), None);
        assert!(cb.current_text().is_empty());
    }

    #[test]
    fn combobox_editable() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        assert!(!cb.is_editable());
        cb.set_editable(true);
        assert!(cb.is_editable());
        cb.set_editable(false);
        assert!(!cb.is_editable());
    }

    #[test]
    fn an_editable_box_is_a_real_single_line_editor() {
        // I-06: typing builds the value with a caret, a selection and undo — before this the
        // editable flag only switched on type-ahead.
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["alpha".into(), "beta".into()]);
        cb.set_editable(true);
        cb.handle_event(&Event::text_input("a"));
        assert_eq!(cb.current_text(), "a");
        assert_eq!(cb.cursor_position(), 1);
        cb.handle_event(&Event::text_input("lpha"));
        assert_eq!(cb.current_text(), "alpha");
        // The typed value selects the row with that label, when one exists.
        assert_eq!(cb.current_index(), Some(0));
        // Backspace edits the value rather than navigating the list.
        cb.handle_event(&Event::key_press(8, 0));
        assert_eq!(cb.current_text(), "alph");
        // Undo restores what the key removed.
        cb.handle_event(&Event::key_press(90, 0b1000));
        assert_eq!(cb.current_text(), "alpha");
    }

    #[test]
    fn an_editable_box_has_a_selection_and_a_caret() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_editable(true);
        cb.handle_event(&Event::text_input("hello"));
        cb.handle_event(&Event::key_press(65, 0b1000)); // Primary+A
        assert_eq!(cb.selection_range(), Some((0, 5)));
        cb.handle_event(&Event::key_press(36, 0)); // Home collapses the selection
        assert_eq!(cb.selection_range(), None);
        assert_eq!(cb.cursor_position(), 0);
    }

    #[test]
    fn combobox_set_current_text_selects_existing_item() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_editable(true);
        cb.add_items(vec!["Apple".to_string(), "Banana".to_string()]);
        cb.set_current_text("Banana".to_string());
        assert_eq!(cb.current_index(), Some(1));
        assert_eq!(cb.current_text(), "Banana");
        assert_eq!(cb.count(), 2);
    }

    #[test]
    fn combobox_set_current_text_adds_unknown_custom_value() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_editable(true);
        cb.add_items(vec!["Apple".to_string()]);
        cb.set_current_text("Custom entry".to_string());
        assert_eq!(cb.current_text(), "Custom entry");
        assert_eq!(cb.count(), 2);
        assert_eq!(cb.current_index(), Some(1));
    }

    #[test]
    fn combobox_set_current_text_ignored_when_not_editable() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["Apple".to_string()]);
        cb.set_current_text("Apple".to_string());
        assert_eq!(cb.current_index(), None);
        assert_eq!(cb.count(), 1);
    }

    #[test]
    fn combobox_set_current_text_empty_selects_nothing() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_editable(true);
        cb.set_current_text(String::new());
        assert_eq!(cb.current_index(), None);
        assert_eq!(cb.count(), 0);
    }

    #[test]
    fn combobox_max_visible_items() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        assert_eq!(cb.max_visible_items(), 10);
        cb.set_max_visible_items(5);
        assert_eq!(cb.max_visible_items(), 5);
        cb.set_max_visible_items(0); // floors at 1
        assert_eq!(cb.max_visible_items(), 1);
    }

    #[test]
    fn combobox_insert_item() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["A".to_string(), "C".to_string()]);
        cb.insert_item(1, "B".to_string());
        assert_eq!(cb.count(), 3);
        assert_eq!(cb.item(1), Some("B"));
    }

    #[test]
    fn combobox_remove_item() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["A".to_string(), "B".to_string(), "C".to_string()]);
        cb.remove_item(1);
        assert_eq!(cb.count(), 2);
        assert_eq!(cb.item(1), Some("C"));
    }

    #[test]
    fn combobox_clear() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["A".to_string(), "B".to_string()]);
        cb.set_current_index(Some(0));
        cb.clear();
        assert!(cb.is_empty());
        assert_eq!(cb.current_index(), None);
    }

    #[test]
    fn combobox_find_text() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["Apple".to_string(), "Banana".to_string(), "Cherry".to_string()]);
        assert_eq!(cb.find_text("Banana"), Some(1));
        assert_eq!(cb.find_text("Missing"), None);
    }

    #[test]
    fn combobox_set_items() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items(vec!["X".to_string(), "Y".to_string(), "Z".to_string()]);
        assert_eq!(cb.count(), 3);
        assert_eq!(cb.current_index(), None);
    }

    #[test]
    fn combobox_geometry_delegation() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_geometry(Rect::new(10, 10, 150, 30));
        assert_eq!(cb.geometry(), Rect::new(10, 10, 150, 30));
    }

    #[test]
    fn combobox_visibility() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        assert!(cb.is_visible());
        cb.hide();
        assert!(!cb.is_visible());
        cb.show();
        assert!(cb.is_visible());
    }

    #[test]
    fn combobox_enabled() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        assert!(cb.is_enabled());
        cb.set_enabled(false);
        assert!(!cb.is_enabled());
        cb.set_enabled(true);
        assert!(cb.is_enabled());
    }

    #[test]
    fn combobox_id_kind() {
        let cb_a = ComboBox::new(Rect::new(0, 0, 100, 24));
        let cb_b = ComboBox::new(Rect::new(0, 0, 100, 24));
        assert_ne!(cb_a.id(), cb_b.id());
        assert_eq!(cb_a.kind(), WidgetKind::ComboBox);
        assert_eq!(cb_b.kind(), WidgetKind::ComboBox);
    }

    #[test]
    fn combobox_signal_accessors() {
        let cb = ComboBox::new(Rect::new(0, 0, 100, 24));
        let _ = &cb.current_index_changed;
        let _ = &cb.current_text_changed;
        let _ = &cb.activated;
    }

    /// The value's box ends where the indicator's box begins, at every width that can hold both.
    ///
    /// # What this pins
    ///
    /// BLUE22 §B.6 rule 4: a sub-part's box is derived from its sibling, so the value *yields*
    /// to the indicator. Both boxes used to be computed from the same two numerals in two
    /// different orders — the value's width was `width - (PADDING + ARROW_SIZE + PADDING)`
    /// while the indicator sat at `width - PADDING - ARROW_SIZE` — so the two agreed only by
    /// coincidence and neither could be read from a test.
    ///
    /// The values are now the two columns of one assembled row, so the relation holds by
    /// construction. The iteration starts at the narrowest band that can hold all three
    /// requirements (the value's own floor, the gap, and the indicator with its trailing inset);
    /// a narrower one cannot be tiled and `a_band_too_narrow_for_the_indicator_overhangs` records
    /// what happens instead.
    #[cfg(device_profile)]
    #[test]
    fn the_value_box_ends_where_the_indicator_begins() {
        let narrowest = dimensions::TEXT_FIELD_PADDING_H  // the value's own floor
            + INDICATOR_LEADING_GAP
            + dimensions::BUTTON_ICON_SIZE
            + dimensions::TEXT_FIELD_PADDING_H; // the indicator's trailing inset
        for width in [narrowest, 64, 240, 400] {
            let cb = ComboBox::new(Rect::new(0, 0, width, 120));
            let geometry = cb.indicator_geometry(14);
            let band = cb.field_band();
            assert_eq!(
                geometry.text_box.x + geometry.text_box.width as i32 + INDICATOR_LEADING_GAP as i32,
                geometry.box_rect.x,
                "the value must stop one gap short of the indicator at width {width}"
            );
            assert_eq!(
                geometry.text_box.x, band.x,
                "the value starts at the field's leading edge at width {width}"
            );
            assert!(
                geometry.box_rect.x + geometry.box_rect.width as i32 <= band.x + band.width as i32,
                "the indicator must stay inside the band at width {width}"
            );
        }
    }

    /// A band too narrow for the value floor, the gap and the indicator keeps both inside it.
    ///
    /// # What this pins (and what G-1 changed)
    ///
    /// The three requirements together are `TEXT_FIELD_PADDING_H + INDICATOR_LEADING_GAP +
    /// BUTTON_ICON_SIZE + TEXT_FIELD_PADDING_H` (4 + 2 + 18 + 4 = 28 px). A narrower band cannot be
    /// tiled at those sizes — that is arithmetic.
    ///
    /// What the layout owes is that the shortfall is contained: before G-1 was resolved the value's
    /// column kept its floor and the indicator was pushed past the band's trailing edge, which on
    /// the SVG backend (absolute coordinates, no clip at this layer) means an **absent** drop-down
    /// arrow rather than an overflowing one. The test asserts containment plus the relation that
    /// makes a combo box a combo box: the value box is still the room the indicator leaves.
    ///
    /// The field's own `size_hint` floor is wider than this, so the case is not reachable from a
    /// form.
    #[cfg(device_profile)]
    #[test]
    fn a_band_too_narrow_for_the_indicator_keeps_both_inside_it() {
        let width = 20u32;
        let cb = ComboBox::new(Rect::new(0, 0, width, 120));
        let geometry = cb.indicator_geometry(14);
        assert!(
            geometry.text_box.width <= width,
            "the value box never exceeds the band: {:?}",
            geometry.text_box
        );
        assert!(
            geometry.text_box.x + geometry.text_box.width as i32 <= width as i32,
            "the value box stays inside the band: {:?}",
            geometry.text_box
        );
        assert!(
            geometry.box_rect.x >= 0
                && geometry.box_rect.x + geometry.box_rect.width as i32 <= width as i32,
            "and so does the indicator, rather than being pushed out of the field: {:?}",
            geometry.box_rect
        );
        // The value still yields to the indicator: the gap between them is the field's own, and the
        // two boxes plus that gap are the band.
        assert_eq!(
            geometry.text_box.x + geometry.text_box.width as i32 + INDICATOR_LEADING_GAP as i32,
            geometry.box_rect.x,
            "the value must still stop one gap short of the indicator"
        );
        assert_eq!(
            geometry.text_box.width + INDICATOR_LEADING_GAP + geometry.box_rect.width,
            width,
            "and the two boxes must account for the band"
        );
    }

    /// The reported height is the band that is painted.
    #[cfg(device_profile)]
    #[test]
    fn the_reported_height_is_the_band_that_is_painted() {
        // The assertion is the Material height, so a concurrent test that activates the Macos
        // profile must not change what this control measures.
        let _theme_guard = crate::style::theme_test_guard();
        assert!(crate::theme::global_theme_manager().set_theme("default"));

        let cb = ComboBox::new(Rect::new(0, 0, 240, 120));
        let band = cb.field_band();
        assert_eq!(band.height, dimensions::TEXT_FIELD_MIN_HEIGHT);
        assert_eq!(cb.size_hint().height, band.height);
        assert_eq!(band.width, 240, "a field spans its width");
        assert_eq!(band.y, (120 - dimensions::TEXT_FIELD_MIN_HEIGHT as i32) / 2);
    }

    /// A Macos-profile theme paints the compact 22 px field and reports that height.
    ///
    /// The band is the one derivation the fill, the indicator and the value's box read, and
    /// `size_hint` reports the band's own height, so this pins the control rather than a
    /// single call site.
    #[cfg(device_profile)]
    #[test]
    fn a_macos_profile_theme_uses_the_compact_field_height() {
        let _theme_guard = crate::style::theme_test_guard();
        let mut theme = crate::theme::Theme::default();
        theme.name = "p2-6-combobox-macos".to_string();
        theme.metrics_profile = crate::widget::metrics::ControlMetricsProfile::Macos;
        {
            let mut manager = crate::theme::global_theme_manager();
            manager.register_theme(theme);
            assert!(manager.set_theme("p2-6-combobox-macos"));
        }

        let cb = ComboBox::new(Rect::new(0, 0, 240, 120));
        let band = cb.field_band();
        let hint = cb.size_hint();
        assert!(crate::theme::global_theme_manager().set_theme("default"));

        assert_eq!(band.height, 22, "macOS's text field is 22 px tall: {band:?}");
        assert_eq!(hint.height, 22, "the hint reports the painted band: {hint:?}");
        assert_eq!(band.y, (120 - 22) / 2, "the compact band is still centred: {band:?}");
        assert_eq!(band.width, 240, "and still spans the control");
    }

    /// The Cupertino profile keeps the Material field height for a combo box.
    #[cfg(device_profile)]
    #[test]
    fn the_cupertino_profile_keeps_the_material_field_height() {
        let _theme_guard = crate::style::theme_test_guard();
        let mut theme = crate::theme::Theme::default();
        theme.name = "p2-6-combobox-cupertino".to_string();
        theme.metrics_profile = crate::widget::metrics::ControlMetricsProfile::Cupertino;
        {
            let mut manager = crate::theme::global_theme_manager();
            manager.register_theme(theme);
            assert!(manager.set_theme("p2-6-combobox-cupertino"));
        }

        let cb = ComboBox::new(Rect::new(0, 0, 240, 120));
        let band = cb.field_band();
        let hint = cb.size_hint();
        assert!(crate::theme::global_theme_manager().set_theme("default"));

        assert_eq!(band.height, dimensions::TEXT_FIELD_MIN_HEIGHT);
        assert_eq!(hint.height, dimensions::TEXT_FIELD_MIN_HEIGHT);
    }

    /// The indicator is laid out on the value's own line box, not on the band's midpoint.
    #[test]
    fn the_indicator_follows_the_line_box_it_shares_with_the_value() {
        let cb = ComboBox::new(Rect::new(0, 0, 240, 120));
        for line_height in [4u32, 14, 32] {
            let geometry = cb.indicator_geometry(line_height);
            assert_eq!(
                geometry.box_rect.height, line_height,
                "the indicator's box is the line at height {line_height}"
            );
            assert_eq!(
                geometry.box_rect.y + geometry.box_rect.height as i32 / 2,
                cb.field_band().y + cb.field_band().height as i32 / 2,
                "the indicator must sit on the band's middle line at line height {line_height}"
            );
        }
    }

    /// The triangle is drawn from its own box, so its points cannot leave it.
    #[test]
    fn the_indicator_points_stay_inside_the_indicator_box() {
        let cb = ComboBox::new(Rect::new(0, 0, 240, 120));
        let geometry = cb.indicator_geometry(14);
        let b = geometry.box_rect;
        for point in geometry.points() {
            assert!(
                point.x >= b.x
                    && point.x <= b.x + b.width as i32
                    && point.y >= b.y
                    && point.y <= b.y + b.height as i32,
                "{point:?} escaped the indicator box {b:?}"
            );
        }
    }

    /// A right-to-left field puts its indicator on the other edge, and its value yields to it there.
    ///
    /// # The defect this pins
    ///
    /// The row was assembled `[value, indicator]` for every caller, so an RTL host got its arrow on
    /// the wrong side — and the value's box yielded to an indicator that was no longer between it and
    /// the page edge. `AppBar` states the same rule for its own two affordances; a combo box is that
    /// shape on a field.
    ///
    /// The assertion is a relation between the two directions, not a literal x: the indicator must
    /// keep its trailing inset in both, and both boxes must stay inside the band, so a mirror that
    /// pushed something out of the field fails.
    #[test]
    fn a_right_to_left_field_mirrors_the_indicator() {
        use crate::core::TextDirection;
        use crate::widget::capability::WidgetProperties;

        let mut ltr = ComboBox::new(Rect::new(0, 0, 200, 30));
        ltr.set_direction(TextDirection::LeftToRight);
        let mut rtl = ComboBox::new(Rect::new(0, 0, 200, 30));
        rtl.set_direction(TextDirection::RightToLeft);

        let band = ltr.field_band();
        let left = ltr.indicator_geometry(0);
        let right = rtl.indicator_geometry(0);

        // The indicator keeps its trailing inset and hugs the other edge. In a reflection it is the
        // *insets* that correspond, not the right edges: the LTR box ends `inset` from the band's
        // right edge, and the RTL box must end `inset` from the band's **left** edge.
        let band_left_inset = left.box_rect.x - band.x;
        let band_right_inset =
            (band.x + band.width as i32) - (left.box_rect.x + left.box_rect.width as i32);
        assert_eq!(
            right.box_rect.x - band.x,
            band_right_inset,
            "the RTL inset must equal the LTR trailing inset, or the two directions are not mirrors"
        );
        assert_eq!(
            (band.x + band.width as i32) - (right.box_rect.x + right.box_rect.width as i32),
            band_left_inset,
            "and the RTL trailing inset must equal the LTR leading inset"
        );
        // The two are reflections of each other across the band's centre, so each one is on the edge
        // the *other* direction leaves free. (An LTR field's arrow is already on the right, which is
        // what makes "RTL moves it left" the correct reading rather than the reverse.)
        assert_eq!(
            left.box_rect.x + right.box_rect.x + right.box_rect.width as i32,
            band.x + band.x + band.width as i32,
            "the two boxes must be mirror images about the band's centre"
        );
        assert!(
            right.box_rect.x < left.box_rect.x,
            "an RTL field's indicator belongs on the other edge: ltr x={}, rtl x={}",
            left.box_rect.x,
            right.box_rect.x
        );

        // The whole row still tiles the band, so nothing was pushed out by the mirror.
        for (label, geom) in [("ltr", left), ("rtl", right)] {
            let band_right = band.x + band.width as i32;
            assert!(
                geom.text_box.x >= band.x
                    && geom.text_box.x + geom.text_box.width as i32 <= band_right,
                "{label}: the value box left the band: {:?}",
                geom.text_box
            );
            assert!(
                geom.box_rect.x >= band.x
                    && geom.box_rect.x + geom.box_rect.width as i32 <= band_right,
                "{label}: the indicator box left the band: {:?}",
                geom.box_rect
            );
        }

        // And the direction round-trips through the property API, so a host can read what it set.
        assert_eq!(rtl.get("direction").expect("direction is published").as_str(), Some("rtl"));
    }

    // ── The drop-down list, and `max_visible_items` ──

    /// `max_visible_items` sizes the list, and the list is what makes it meaningful.
    ///
    /// # What was dead, and what proves it is alive now
    ///
    /// The field was stored, published (`get`/`set` plus a schema row and a round-trip test) and read
    /// by nothing -- because **there was no list at all**. `count`, `current_index` and
    /// `max_visible_items` coexisted while nothing was ever drawn for them, so a user could not see a
    /// single item they had added. The assertion is on the list's own box, which is what a paint has
    /// to obey.
    #[test]
    fn max_visible_items_sizes_the_drop_down_list() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        let mut items = Vec::new();
        for n in 0..20 {
            items.push(format!("item {n}"));
        }
        cb.set_items(items);
        let band = cb.field_band();

        // Closed: there is no list, so no row has a box either.
        assert!(!cb.is_open());
        assert_eq!(cb.item_rect(0), None, "a closed list has no rows");

        cb.set_open(true);
        assert!(cb.is_open());
        // The list is as wide as the field and sits directly below it, so it never covers the value.
        let list = cb.list_rect();
        assert_eq!(list.x, band.x);
        assert_eq!(list.width, band.width);
        assert_eq!(list.y, band.y + band.height as i32, "the list hangs below the field");
        // And its height is the window, not the item count: 20 items with a limit of 10 must not
        // produce a 20-row box.
        assert_eq!(list.height, dimensions::MENU_ROW_HEIGHT * 10);

        cb.set_max_visible_items(3);
        assert_eq!(
            cb.list_rect().height,
            dimensions::MENU_ROW_HEIGHT * 3,
            "the limit is what sizes the window"
        );
        // Fewer items than the limit: the list shrinks to the items rather than leaving empty rows.
        let mut short = ComboBox::new(Rect::new(0, 0, 200, 24));
        short.set_items(vec!["a".to_string(), "b".to_string()]);
        short.set_max_visible_items(10);
        short.set_open(true);
        assert_eq!(short.list_rect().height, dimensions::MENU_ROW_HEIGHT * 2);
        // An empty list still has a row to draw its "no items" message in.
        let mut empty = ComboBox::new(Rect::new(0, 0, 200, 24));
        empty.set_open(true);
        assert_eq!(empty.list_rect().height, dimensions::MENU_ROW_HEIGHT);
    }

    /// The rows the list paints are the rows a click resolves to: the two share one derivation.
    #[test]
    fn a_click_takes_the_row_it_is_painted_on() {
        use crate::core::Point;

        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items((0..8).map(|n| format!("item {n}")).collect());
        cb.set_max_visible_items(4);
        // Scrolled into the middle of the list, so the window is *not* the first `max` rows: a
        // window that ignored the limit (or the scroll) would lay these rows out at 0..4 and the
        // centre of each painted row would hit-test to a different index.
        cb.set_current_index(Some(5));
        cb.set_open(true);
        assert!(cb.first_visible_item() > 0, "the window moved, or this proves nothing");

        let first = cb.first_visible_item();
        for index in first..first + 4 {
            let row = cb.item_rect(index).expect("four rows fit");
            let centre = Point::new(row.x + row.width as i32 / 2, row.y + row.height as i32 / 2);
            assert_eq!(
                cb.item_at_point(centre),
                Some(index),
                "the centre of row {index} at {row:?} must hit-test back to it"
            );
        }
        // A row outside the window has no box, so it is not a target either. Both ends are checked:
        // one is below the window and the other is above it.
        assert_eq!(cb.item_rect(first + 4), None, "the row past the window has no box");
        assert_eq!(cb.item_rect(first.saturating_sub(1)), None, "nor the one before it");
        assert_eq!(
            cb.item_at_point(Point::new(100, cb.list_rect().y + cb.list_rect().height as i32 + 5)),
            None,
            "a point past the list is no row"
        );
        // A point inside the list but *above* the first shown row is no row either, which is what
        // pins the rows to the list's own origin rather than to the item's index.
        assert_eq!(
            cb.item_at_point(Point::new(100, cb.list_rect().y - 3)),
            None,
            "a point above the list is no row"
        );
        // The rows tile the list exactly, in sequence.
        for index in (first + 1)..(first + 4) {
            let previous = cb.item_rect(index - 1).expect("visible");
            let row = cb.item_rect(index).expect("visible");
            assert_eq!(
                row.y,
                previous.y + previous.height as i32,
                "row {index} follows row {}",
                index - 1
            );
        }
    }

    /// A wheel notch steps the value while closed and the highlight while open.
    #[test]
    fn the_wheel_steps_the_closed_value_and_the_open_highlight() {
        use crate::event::{Event, EventHandler};

        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items((0..6).map(|n| format!("item {n}")).collect());

        cb.handle_event(&Event::wheel(0, 1, 0));
        assert_eq!(cb.current_index(), Some(0), "a closed field steps from no selection");
        cb.handle_event(&Event::wheel(0, 1, 0));
        assert_eq!(cb.current_index(), Some(1), "a notch moves one item");

        let value_before = cb.current_index();
        let band_centre = crate::core::Point::new(50, cb.field_band().y + 8);
        cb.handle_event(&Event::MousePress { pos: band_centre, button: 1, modifiers: 0 });
        assert!(cb.is_open());
        let highlight_before = cb.hovered_item;
        cb.handle_event(&Event::wheel(0, 1, 0));
        assert_ne!(
            cb.hovered_item, highlight_before,
            "the open list's highlight follows the wheel"
        );
        assert_eq!(cb.current_index(), value_before, "moving the highlight is not a commitment");
    }

    /// The list is reachable and committable: opening, choosing, and dismissing all work.
    #[test]
    fn pressing_the_field_opens_the_list_and_a_row_commits() {
        use crate::event::{Event, EventHandler};
        use crate::widget::svg::{render_to_svg, text_ink_boxes};

        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items((0..6).map(|n| format!("item {n}")).collect());
        cb.set_max_visible_items(3);

        // The resting frame has no list, so the two frames below differ by the list alone.
        let resting = render_to_svg(&mut cb);

        // A press on the field opens the list rather than cycling the value -- the defect this
        // replaces made a nine-item list take nine clicks to reach item 8.
        let band_centre = crate::core::Point::new(50, cb.field_band().y + 8);
        cb.handle_event(&Event::MousePress { pos: band_centre, button: 1, modifiers: 0 });
        assert!(cb.is_open(), "a press on the field opens the list");
        assert_eq!(cb.current_index(), None, "and does not change the value");

        let open = render_to_svg(&mut cb);
        assert_ne!(open, resting, "an open list must be visible -- that was the dead state");
        assert!(
            text_ink_boxes(&open).len() > text_ink_boxes(&resting).len(),
            "the list adds text runs for its rows: {} vs {}",
            text_ink_boxes(&open).len(),
            text_ink_boxes(&resting).len()
        );

        // A press on the second row takes it and closes the list.
        let row = cb.item_rect(1).expect("the second row is in the window");
        cb.handle_event(&Event::MousePress {
            pos: crate::core::Point::new(row.x + 5, row.y + row.height as i32 / 2),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(cb.current_index(), Some(1), "the row under the press is taken");
        assert_eq!(cb.current_text(), "item 1");
        assert!(!cb.is_open(), "and taking a row closes the list");
    }

    /// Re-opening the list lands on the value already chosen, and the window follows it.
    ///
    /// This is the one thing that makes `max_visible_items` matter for a selection past the first
    /// window: a list that always opened at item 0 would show rows 0..3 while the field displayed
    /// item 9, so the user could not see which row was chosen.
    #[test]
    fn opening_the_list_scrolls_to_the_chosen_row() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items((0..20).map(|n| format!("item {n}")).collect());
        cb.set_max_visible_items(4);
        cb.set_current_index(Some(15));

        cb.set_open(true);
        let first = cb.first_visible_item();
        let last = first + 4 - 1;
        assert!(
            (first..=last).contains(&15),
            "the chosen row is inside the window: {first}..={last}"
        );
        assert!(cb.item_rect(15).is_some(), "and it has a box");
        // Not pinned to the top: the window moved, which is what "scroll to" means.
        assert!(first > 0, "the window moved to reach a row past the first page");
    }

    /// Escape closes without committing; the keyboard can move the highlight and take it.
    #[test]
    fn the_keyboard_drives_the_open_list() {
        use crate::event::{Event, EventHandler};

        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items((0..5).map(|n| format!("item {n}")).collect());
        let press = |cb: &mut ComboBox, key: u32| {
            cb.handle_event(&Event::KeyPress { key, modifiers: 0 });
        };

        cb.set_open(true);
        // Down twice highlights rows 0 then 1, without committing anything.
        press(&mut cb, 40);
        assert_eq!(cb.current_index(), None, "moving the highlight is not a commitment");
        press(&mut cb, 40);
        // Enter takes the highlighted row and closes the list.
        press(&mut cb, 13);
        assert_eq!(cb.current_index(), Some(1));
        assert!(!cb.is_open());

        // Escape abandons the list: the value is unchanged and the list is closed.
        cb.set_open(true);
        press(&mut cb, 40);
        press(&mut cb, 27);
        assert!(!cb.is_open(), "escape closes the list");
        assert_eq!(cb.current_index(), Some(1), "and does not change the value");

        // A key that is neither of the above leaves the state alone.
        cb.set_open(true);
        press(&mut cb, 65);
        assert!(cb.is_open());
    }

    /// Shrinking the limit on a scrolled list re-clamps the window instead of showing nothing.
    #[test]
    fn shrinking_the_window_cannot_scroll_past_the_last_row() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items((0..20).map(|n| format!("item {n}")).collect());
        cb.set_max_visible_items(10);
        cb.set_current_index(Some(19));
        cb.set_open(true);
        assert!(cb.item_rect(19).is_some(), "the last row is reachable at first");

        // Removing items is the other way the window can end up past its own end.
        cb.set_items((0..3).map(|n| format!("item {n}")).collect());
        assert!(
            cb.first_visible_item() + cb.visible_item_count() <= 3,
            "the window is clamped to the rows that exist"
        );
        assert!(cb.item_rect(0).is_some(), "and item 0 is still shown");
    }

    // ── D09-STYLE-02: the hint measures with the font the paint uses ──

    /// A caller-authored `style.font` must widen the combo box hint, and the measured item width
    /// must follow the shared ruler rather than a byte count.
    #[test]
    fn a_custom_font_grows_the_combo_box_hint() {
        let mut baseline = ComboBox::new(Rect::new(0, 0, 200, 24));
        baseline.set_items(vec!["a modest option".to_string()]);
        let base_hint = baseline.size_hint();

        let mut big = ComboBox::new(Rect::new(0, 0, 200, 24));
        big.set_items(vec!["a modest option".to_string()]);
        big.set_style(
            crate::style::WidgetStyle::default().with_font(crate::core::Font::simple("Test", 30.0)),
        );
        let big_hint = big.size_hint();

        assert!(
            big_hint.width > base_hint.width,
            "a larger font must widen the combo hint: {} vs {}",
            big_hint.width,
            base_hint.width
        );
    }

    /// Keyboard focus paints the ring on the field; a pointer press does not.
    ///
    /// The box reported `WidgetState::Focused` (and even fed the fact into its hover overlay)
    /// but painted no ring, so the state had no visible consumer. The ring is the only 2 px
    /// stroke the control emits, which makes its presence observable in the render.
    #[test]
    fn a_keyboard_focused_box_paints_the_ring_and_pointer_focus_does_not() {
        // The ring's colour reads the process-wide theme; hold the guard so a concurrent
        // appearance switch cannot change this render mid-assertion.
        let _guard = crate::style::theme_test_guard();
        let make = || {
            let mut combo = ComboBox::new(Rect::new(0, 0, 200, 60));
            combo.set_items(vec!["one".to_string(), "two".to_string()]);
            combo
        };

        let mut keyboard = make();
        keyboard.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        assert!(keyboard.base.draws_focus_ring(), "Tab focus must ask for a ring");
        let focused = crate::widget::svg::render_to_svg(&mut keyboard);
        assert!(
            focused.lines().any(|line| line.contains("stroke-width=\"2\"")),
            "keyboard focus must paint the ring around the field: {focused}"
        );

        let mut pointer = make();
        pointer.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Pointer });
        let unfocused = crate::widget::svg::render_to_svg(&mut pointer);
        assert!(
            !unfocused.lines().any(|line| line.contains("stroke-width=\"2\"")),
            "pointer focus must not paint a ring: {unfocused}"
        );
    }

    /// The ring follows the field band, not the caller's taller rectangle.
    #[test]
    fn the_focus_ring_frames_the_field_band() {
        let mut combo = ComboBox::new(Rect::new(0, 0, 200, 120));
        combo.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        let band = combo.field_band();
        let ring = FocusRing::for_control(band, 0);
        assert!(
            ring.rect.y >= band.y,
            "the ring must sit inside the field band, not the 120 px cell"
        );
        assert!(ring.rect.height < 120, "a 120 px cell must not produce a 120 px focus ring");
    }

    /// Rows carry icons, data and an enabled flag, and a disabled row is skipped.
    #[test]
    fn structured_rows_and_disabled_navigation() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items_rich(
            vec!["Alpha".to_string(), "Beta".to_string(), "Gamma".to_string()],
            vec![
                ComboBoxItem::new().with_icon("*").with_data("a"),
                ComboBoxItem::new().with_enabled(false),
                ComboBoxItem::new(),
            ],
        );
        assert_eq!(cb.item_meta(0).and_then(|meta| meta.data.as_deref()), Some("a"));
        assert!(!cb.is_item_enabled(1));
        cb.set_open(true);
        cb.set_current_index(Some(0));

        cb.handle_event(&Event::KeyPress { key: 40, modifiers: 0 });
        cb.handle_event(&Event::KeyPress { key: 40, modifiers: 0 });
        cb.handle_event(&Event::KeyPress { key: 13, modifiers: 0 });
        assert_eq!(cb.current_index(), Some(2), "the disabled row is skipped");

        assert_eq!(cb.item_meta(0).and_then(|meta| meta.icon.as_deref()), Some("*"));
    }

    /// The insert policy decides where an unmatched editable value lands.
    #[test]
    fn insert_policies_place_a_new_value() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items(vec!["Alpha".to_string(), "Gamma".to_string()]);
        cb.set_editable(true);
        cb.set_insert_policy(ComboBoxInsertPolicy::InsertAtTop);
        assert_eq!(cb.insert_policy(), ComboBoxInsertPolicy::InsertAtTop);
        cb.set_current_text("First".to_string());
        assert_eq!(cb.items()[0], "First");

        cb.set_insert_policy(ComboBoxInsertPolicy::InsertAlphabetically);
        cb.set_current_text("Beta".to_string());
        assert_eq!(
            cb.items(),
            vec!["Beta".to_string(), "First".to_string(), "Alpha".to_string(), "Gamma".to_string()]
                .as_slice()
        );
    }

    /// Both policies are published by token and round-trip through the property route.
    #[test]
    fn the_insert_and_size_adjust_policies_are_published() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items(vec!["Alpha".to_string(), "Gamma".to_string()]);
        assert_eq!(
            cb.get("insert_policy").unwrap(),
            CapabilityValue::String("insert_at_bottom".to_string())
        );
        assert_eq!(
            cb.get("size_adjust_policy").unwrap(),
            CapabilityValue::String("adjust_to_contents".to_string())
        );

        cb.set("insert_policy", CapabilityValue::String("insert_at_top".to_string())).unwrap();
        assert_eq!(cb.insert_policy(), ComboBoxInsertPolicy::InsertAtTop);
        cb.set(
            "size_adjust_policy",
            CapabilityValue::String("adjust_to_minimum_contents_length".to_string()),
        )
        .unwrap();
        assert_eq!(
            cb.size_adjust_policy(),
            ComboBoxSizeAdjustPolicy::AdjustToMinimumContentsLength
        );

        assert_eq!(
            cb.set("insert_policy", CapabilityValue::String("sideways".to_string())),
            Err(CapabilityAccessError::OutOfRange),
            "an unknown token is refused rather than silently ignored"
        );
    }

    /// The drop-down fades in, and the completer is asked for candidates.
    #[test]
    fn the_dropdown_fades_and_the_completer_is_consulted() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items(vec!["Alpha".to_string(), "Beta".to_string()]);
        cb.set_editable(true);
        cb.set_completer(Some(Rc::new(|prefix: &str| {
            vec![format!("{prefix}-one"), format!("{prefix}-two")]
        })));
        cb.set_current_text("Al".to_string());
        assert_eq!(cb.completions().len(), 2);

        cb.set_open(true);
        assert!(cb.is_animating());
        assert!(cb.tick(16));
        cb.tick(500);
        assert!(!cb.is_animating());
    }

    #[test]
    fn a_hover_move_requests_one_repaint_for_the_row_change() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items(vec!["Alpha".to_string(), "Beta".to_string()]);
        cb.set_open(true);
        let row = cb.item_rect(0).expect("the first row is painted");
        let repaints = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        cb.base.redraw_requested.connect({
            let repaints = std::sync::Arc::clone(&repaints);
            move || {
                repaints.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
        let pos = Point::new(row.x + 1, row.y + 1);
        cb.handle_event(&Event::MouseMove { pos });
        let after_first = repaints.load(std::sync::atomic::Ordering::SeqCst);
        assert!(after_first >= 1);
        cb.handle_event(&Event::MouseMove { pos });
        assert_eq!(
            repaints.load(std::sync::atomic::Ordering::SeqCst),
            after_first,
            "hovering the same row is not a change"
        );
    }

    /// Typing reuses the label index instead of rescanning the candidate list (I-102).
    #[test]
    fn an_editable_keystroke_reuses_the_label_index() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["alpha".to_string(), "beta".to_string(), "alpha".to_string()]);
        cb.set_editable(true);
        assert_eq!(cb.find_label("beta"), Some(1));
        let revision = cb.label_index.borrow().as_ref().map(|cache| cache.revision);
        assert_eq!(revision, Some(cb.item_revision), "the map is seeded for the current items");

        cb.handle_event(&Event::text_input("a"));
        cb.handle_event(&Event::text_input("lpha"));

        assert_eq!(cb.current_index(), Some(0), "the first duplicate wins");
        assert_eq!(cb.current_text(), "alpha");
        assert_eq!(
            cb.label_index.borrow().as_ref().map(|cache| cache.revision),
            Some(cb.item_revision),
            "a keystroke must not rebuild the label index"
        );
    }

    /// The map must keep the old first-match-then-enabled rule for duplicate labels.
    #[test]
    fn a_disabled_first_duplicate_does_not_fall_through_to_a_later_copy() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_items(vec!["dup".to_string(), "dup".to_string()]);
        cb.set_item_enabled(0, false);
        assert_eq!(cb.find_label("dup"), None);
        cb.set_item_enabled(0, true);
        assert_eq!(cb.find_label("dup"), Some(0));
    }

    /// The attached pop-up host mirrors the combo box and routes its activation back.
    #[test]
    #[cfg(full_widgets)]
    fn the_popup_host_follows_the_combo_box_and_applies_its_choice() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items(vec!["A".to_string(), "B".to_string(), "C".to_string()]);
        cb.set_current_index(Some(0));
        cb.attach_drop_down_popup_host(DropDownPopupHost::new(Rect::new(0, 0, 200, 200)));
        assert!(cb.is_drop_down_popup_host_attached());
        {
            let host = cb.drop_down_popup_host().expect("attached");
            assert_eq!(host.items().len(), 3, "attach pushes the items");
            assert!(!host.is_open(), "a closed combo box is a closed host");
        }
        assert!(!cb.poll_drop_down_popup_host(), "nothing changed yet");

        cb.set_open(true);
        assert!(cb.poll_drop_down_popup_host(), "opening reaches the host");
        {
            let host = cb.drop_down_popup_host().expect("attached");
            assert!(host.is_open());
            assert_eq!(host.anchor_rect(), cb.popup_anchor());
            assert_eq!(host.highlighted_index(), Some(0), "the value row is highlighted");
        }
        assert!(!cb.poll_drop_down_popup_host(), "the second poll has nothing to do");

        cb.set_current_index(Some(2));
        assert!(cb.poll_drop_down_popup_host(), "a value change reaches the host");
        assert_eq!(cb.drop_down_popup_host().expect("attached").highlighted_index(), Some(2));

        cb.set_items(vec!["X".to_string(), "Y".to_string()]);
        assert!(cb.poll_drop_down_popup_host(), "a new item set reaches the host");
        {
            let host = cb.drop_down_popup_host().expect("attached");
            assert_eq!(host.items().len(), 2);
            assert_eq!(host.items()[0].label, "X");
        }
        assert!(!cb.poll_drop_down_popup_host(), "the new item set is stable");

        // The host's activation is applied through the control's item API and closes the list.
        assert!(cb.drop_down_popup_host_mut().expect("attached").activate(1));
        assert!(cb.poll_drop_down_popup_host(), "the host choice is applied");
        assert_eq!(cb.current_index(), Some(1));
        assert!(!cb.is_open(), "choosing a row closes the list");
        assert!(!cb.drop_down_popup_host().expect("attached").is_open());

        let host = cb.detach_drop_down_popup_host().expect("detached");
        assert!(!cb.is_drop_down_popup_host_attached());
        cb.set_open(true);
        assert!(!cb.poll_drop_down_popup_host(), "a detached host is not polled");
        assert!(!host.is_open(), "detach stops updates");
    }

    /// IN2-03: a blur or a hide closes the open list **and** the attached pop-up host.
    ///
    /// The mirror that normally keeps the host in step is driven by the poll at the top of
    /// `draw`/`handle_event`, and a hidden control neither paints nor receives events. Without the
    /// explicit write below, the host — a separate node in the tree — stayed open and went on
    /// applying choices to a field the user could no longer see.
    #[test]
    fn a_blur_or_hide_closes_the_list_and_the_attached_host() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_items(vec!["A".to_string(), "B".to_string()]);

        cb.set_open(true);
        cb.handle_event(&Event::FocusLost);
        assert!(!cb.is_open(), "a blurred box closes its list");

        #[cfg(full_widgets)]
        {
            cb.attach_drop_down_popup_host(DropDownPopupHost::new(Rect::new(0, 0, 200, 200)));
            cb.set_open(true);
            assert!(cb.poll_drop_down_popup_host(), "opening reaches the host");
            assert!(cb.drop_down_popup_host().expect("attached").is_open());

            Widget::hide(&mut cb);
            assert!(!cb.is_open(), "hiding closes the list first");
            assert!(
                !cb.drop_down_popup_host().expect("attached").is_open(),
                "and the attached host is closed with it, without waiting for a poll"
            );
            assert!(!Widget::is_visible(&cb), "the control itself is hidden");
        }
    }

    /// IN2-04: an editable box forwards the preedit to its inner editor and never types it early.
    #[test]
    fn an_editable_box_shows_an_ime_composition_without_changing_the_value() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_editable(true);
        cb.handle_event(&Event::TextInput { text: "a".to_string() });
        assert_eq!(cb.current_text(), "a");

        cb.handle_event(&Event::ImePreedit { text: "に".to_string(), cursor: Some(3) });
        assert_eq!(cb.current_text(), "a", "an uncommitted composition leaves the value alone");
        assert_eq!(cb.editor.composition(), Some("に"));

        cb.handle_event(&Event::ImeCommit { text: "に".to_string() });
        assert_eq!(cb.current_text(), "aに", "the commit inserts the composed run");
        assert_eq!(cb.editor.composition(), None, "the commit clears the preview");
    }

    /// W6-19b: the availability signals are edge-triggered, not per keystroke.
    #[test]
    fn undo_available_fires_only_when_availability_changes() {
        use std::sync::{Arc, Mutex};

        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.set_editable(true);
        let undo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&undo);
        cb.undo_available.connect(move |value: Arc<bool>| sink.lock().unwrap().push(*value));
        let redo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&redo);
        cb.redo_available.connect(move |value: Arc<bool>| sink.lock().unwrap().push(*value));

        assert!(!cb.can_undo());
        assert_eq!(*undo.lock().unwrap(), Vec::<bool>::new(), "nothing to report before an edit");

        cb.edit_insert("a");
        cb.editor_undo();
        assert!(!cb.can_undo(), "the history is exhausted after one undo");
        assert_eq!(*undo.lock().unwrap(), vec![true, false], "only changes are announced");
        assert_eq!(*redo.lock().unwrap(), vec![true], "redo becomes available once");
    }

    /// W25-20: the host row buffer is reused until the item generation moves.
    #[test]
    #[cfg(full_widgets)]
    fn popup_host_rows_are_rebuilt_only_when_the_revision_moves() {
        let mut cb = ComboBox::new(Rect::new(0, 0, 200, 24));
        cb.add_item("A".to_string());
        let first = cb.popup_host_items();
        let second = cb.popup_host_items();
        assert!(Rc::ptr_eq(&first, &second), "an unchanged item set is not rebuilt");
        cb.set_item_enabled(0, false);
        let third = cb.popup_host_items();
        assert!(!Rc::ptr_eq(&second, &third), "a disabled row reaches the host rows");
        assert!(!third[0].enabled);
    }
}
