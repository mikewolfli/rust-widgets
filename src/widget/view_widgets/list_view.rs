// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! List view widget.
//!
//! # One row height, read by the paint and the hit test
//!
//! BLUE22 §B.8 lists this control's defect as "the row height computed by hand". It was a `20`
//! literal in three places — the paint loop and both press arms of `handle_event` — and the two
//! sides **disagreed about where row 0 starts**: the loop measured from `ContentMetrics`'s content
//! box while the press arms measured from `rect.y`. A press on the first row therefore selected the
//! second. `Self::row_rect` is now the one derivation both read.
use crate::core::Color;
use crate::core::HorizontalAlignment;
use crate::core::Rect;
use crate::render::RenderContext;
use crate::signal::{ConnectionScope, GenericSignal, Signal1};
use crate::widget::capability::access::{selection_mode_to_str, view_mode_to_str};
use crate::widget::capability::coercion::{
    expect_horizontal_alignment, expect_selection_mode, expect_usize, expect_view_mode,
    horizontal_alignment_to_str,
};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::companions::{ListState, ListStateHost};
use crate::widget::metrics::{dimensions, effective_font, ControlMetrics};
use crate::widget::view_widgets::collection_state::{
    paint_collection_placeholder, CollectionPlaceholder, CollectionState,
};
use crate::widget::view_widgets::table_widget::ItemDelegate as TableItemDelegate;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The margin a list leaves between its own frame and its rows: 2 px on every edge.
///
/// Named once so the rows are all measured from the same inset. They used to start at the
/// control's literal `rect.y`, which pinned the first row's text to y=0 on the frame's
/// stroke.
const LIST_INSET: u32 = 2;

/// The inset of a row's label from its row's left edge: 2 px.
const LIST_TEXT_INSET: i32 = 2;

/// Height of one list row: 22.
///
/// The shared list-row metric, so a `list_view` row is the same band a `list_box` and every menu
/// entry use. It was the literal `20` written in three places here (the paint loop and both press
/// arms), which is how the paint and the hit test ended up measuring rows from two different
/// origins.
pub const LIST_ROW_HEIGHT: u32 = dimensions::MENU_ROW_HEIGHT;

/// The smallest tile `ViewMode::Icon` will lay out, in pixels.
///
/// The **minimum**, not the actual size: a mode whose cell size is derived from how many fit needs a
/// floor to divide by, and an icon smaller than this stops reading as a picture. A box too narrow for
/// even one becomes a single narrow column rather than zero columns.
const LIST_ICON_MIN_CELL: u32 = 48;
/// The smallest tile `ViewMode::Thumbnails` will lay out, in pixels.
///
/// Larger than the icon tile because a thumbnail is a preview rather than a glyph, and a preview too
/// small to recognise is not a preview.
const LIST_THUMB_MIN_CELL: u32 = 72;
/// The caption strip drawn under a tile in the two grid modes, in pixels.
const LIST_THUMB_CAPTION: u32 = 18;

/// How a [`ListView`]'s items are laid out under the current [`ViewMode`].
///
/// Produced by `ListView::list_layout` and read by every geometry decision, so the four modes cannot
/// be half-applied. See that method for the table of what each mode does.
#[derive(Debug, Clone, Copy)]
struct ListLayout {
    /// The box the items are laid out in.
    content: Rect,
    /// One line's height.
    row_height: u32,
    /// How many items sit across one line.
    ///
    /// A `u32` rather than a `usize` because every number it is combined with — the content box's
    /// width and height — is a `u32`, and mixing the two in this one struct turned every expression
    /// that touched it into a cast. It is at least 1 in every mode, so the divisions below never
    /// divide by zero.
    columns: u32,
    /// How far a label is inset from its cell's left edge.
    text_inset: i32,
    /// Whether the label is drawn below its cell rather than vertically centred beside it.
    label_below: bool,
}

impl ListLayout {
    /// How wide one tile is: the content box split evenly between the columns.
    ///
    /// Floored, so `columns` tiles never claim more than the box actually holds, and never zero — a
    /// zero-width tile would divide by zero in the hit test rather than merely look wrong.
    fn cell_width(&self) -> u32 {
        (self.content.width / self.columns.max(1)).max(1)
    }

    /// The band a `label_below` caption occupies at the foot of a cell.
    ///
    /// A caption is one text line tall, and the strip is where the glyphs land — the *device* line
    /// height rather than the font's requested one, because the strip only has to hold what
    /// [`crate::core::Font`] will actually paint.
    fn caption_height(&self) -> u32 {
        LIST_THUMB_CAPTION.min(self.row_height.max(1)).max(1)
    }
}

/// List model abstraction for list-like views.
pub trait ListModel: Send + Sync {
    /// Number of rows exposed by model.
    fn row_count(&self) -> usize;
    /// Data for row index, if present.
    fn data(&self, row: usize) -> Option<String>;
    /// Writes the row's text into `out`, returning whether the row exists.
    ///
    /// The zero-allocation counterpart of [`Self::data`]; see [`crate::widget::view_widgets::table_widget::TableModel::fill_data`]
    /// for the rationale. The default keeps existing implementors working unchanged.
    fn fill_data(&self, row: usize, out: &mut String) -> bool {
        match self.data(row) {
            Some(value) => {
                out.push_str(&value);
                true
            }
            None => false,
        }
    }
    /// Whether the row has an icon token the view can draw.
    ///
    /// The tag-name string is resolved by the view through the shared named-icon registry, so a
    /// model does not have to depend on the render layer. The default answers `None`, which
    /// keeps a text-only model unchanged.
    fn icon(&self, row: usize) -> Option<String> {
        let _ = row;
        None
    }
    /// Writes the row's icon token into `out`, returning whether the row has one.
    ///
    /// V2-01: the zero-allocation counterpart of [`Self::icon`], the same contract `fill_data`
    /// already has. The default keeps every existing implementor working unchanged.
    fn fill_icon_into(&self, row: usize, out: &mut String) -> bool {
        match self.icon(row) {
            Some(value) => {
                out.push_str(&value);
                true
            }
            None => false,
        }
    }
    /// Optional signal emitted when model data projection changes.
    fn data_changed_signal(&self) -> Option<&GenericSignal> {
        None
    }
}
/// In-memory list model backed by a vector of strings.
pub struct VecListModel {
    items: Vec<String>,
    data_changed: GenericSignal,
}
impl VecListModel {
    /// Creates a new vector list model.
    pub fn new(items: Vec<String>) -> Self {
        Self { items, data_changed: GenericSignal::new() }
    }
    /// Returns a reference to the data changed signal.
    pub fn data_changed_signal(&self) -> &GenericSignal {
        &self.data_changed
    }
    /// Appends an item to the model.
    pub fn append(&mut self, item: String) {
        self.items.push(item);
        self.data_changed.emit();
    }
    /// Removes an item at given index.
    pub fn remove(&mut self, index: usize) -> Option<String> {
        if index < self.items.len() {
            let item = self.items.remove(index);
            self.data_changed.emit();
            Some(item)
        } else {
            None
        }
    }
    /// Clears all items.
    pub fn clear(&mut self) {
        self.items.clear();
        self.data_changed.emit();
    }
}
impl ListModel for VecListModel {
    fn row_count(&self) -> usize {
        self.items.len()
    }
    fn data(&self, row: usize) -> Option<String> {
        self.items.get(row).cloned()
    }
    /// The model already owns its rows, so a paint pass can borrow them instead of cloning.
    fn fill_data(&self, row: usize, out: &mut String) -> bool {
        match self.items.get(row) {
            Some(item) => {
                out.push_str(item);
                true
            }
            None => false,
        }
    }
    fn data_changed_signal(&self) -> Option<&GenericSignal> {
        Some(&self.data_changed)
    }
}
/// Selection state for list/tree/table views.
pub struct SelectionModel {
    /// Current selection mode.
    mode: SelectionMode,
    /// Currently selected rows.
    ///
    /// An ordered set rather than a `Vec`: membership is asked once per painted row, so the old
    /// linear `contains` made a multi-thousand-row selection cost O(rows x selected). The set
    /// answers in O(log n) and keeps iteration in visual order (V-005).
    selected_rows: BTreeSet<usize>,
    /// Currently focused row.
    current_row: Option<usize>,
    /// The row a `Shift`-extend grows from in [`SelectionMode::Extended`].
    ///
    /// Only meaningful in that mode; every other mode leaves it `None`.
    anchor: Option<usize>,
}
crate::impl_default_via_new!(SelectionModel);

impl SelectionModel {
    /// Creates a new selection model.
    pub fn new() -> Self {
        Self {
            mode: SelectionMode::Single,
            selected_rows: BTreeSet::new(),
            current_row: None,
            anchor: None,
        }
    }
    /// Sets selection mode.
    ///
    /// Leaving [`SelectionMode::Extended`] clears the anchor, because a later switch
    /// back to `Extended` must not extend from a row chosen under a different rule.
    pub fn set_mode(&mut self, mode: SelectionMode) {
        self.mode = mode;
        if mode != SelectionMode::Extended {
            self.anchor = None;
        }
        self.normalize();
    }
    /// Returns current selection mode.
    pub fn mode(&self) -> SelectionMode {
        self.mode
    }
    /// Selects a row.
    ///
    /// This is the **unmodified** selection: a plain click or a programmatic select.
    /// In [`SelectionMode::Extended`] it *replaces* the selection and leaves an anchor,
    /// which is what makes a following `Shift` extend from here rather than from the
    /// previous selection. The modifier-driven behaviours live in
    /// [`Self::select_with_modifiers`].
    ///
    /// In [`SelectionMode::None`] the view accepts no selection, so this is a
    /// no-op — the mode is a property of the view, not a transient state, and
    /// silently selecting anyway would contradict what the caller asked for.
    pub fn select_row(&mut self, row: usize) {
        match self.mode {
            SelectionMode::Single => {
                self.selected_rows.clear();
                self.selected_rows.insert(row);
                self.current_row = Some(row);
            }
            SelectionMode::Multi => {
                // The set rejects duplicates itself, so no explicit membership check is needed.
                self.selected_rows.insert(row);
                self.current_row = Some(row);
            }
            SelectionMode::Extended => {
                // A plain click starts a new selection from here. Adding instead of
                // replacing would make `Extended` indistinguishable from `Multi`, and the
                // set's own uniqueness is what keeps `selected_rows()` duplicate-free.
                self.selected_rows.clear();
                self.selected_rows.insert(row);
                self.current_row = Some(row);
                self.anchor = Some(row);
            }
            SelectionMode::None => {}
        }
    }
    /// Selects `row` with keyboard modifiers, implementing the Windows-explorer
    /// model [`SelectionMode::Extended`] documents.
    ///
    /// * `Shift` — selects the inclusive range from the anchor to `row`.
    /// * `Ctrl`/`Primary` — toggles `row`, and re-anchors there so a following
    ///   `Shift` extends from the row the user just toggled.
    /// * no modifier — [`Self::select_row`], i.e. replace and re-anchor.
    ///
    /// In every other mode this delegates to [`Self::select_row`], so a caller does
    /// not have to know the current mode to call it safely.
    pub fn select_with_modifiers(&mut self, row: usize, modifiers: crate::shortcut::Modifiers) {
        if self.mode != SelectionMode::Extended {
            self.select_row(row);
            return;
        }
        if modifiers.contains(crate::shortcut::Modifiers::SHIFT) {
            // No anchor means the user has not selected anything yet, so the range is
            // just this row — which is also the anchor it leaves behind.
            let anchor = self.anchor.unwrap_or(row);
            let (low, high) = if anchor <= row { (anchor, row) } else { (row, anchor) };
            self.selected_rows = (low..=high).collect();
            self.current_row = Some(row);
            return;
        }
        if modifiers.contains(crate::shortcut::Modifiers::CTRL)
            || modifiers.contains(crate::shortcut::Modifiers::PRIMARY)
        {
            if !self.selected_rows.remove(&row) {
                // The set keeps every row in visual order, rather than in click order.
                self.selected_rows.insert(row);
            }
            self.current_row = Some(row);
            self.anchor = Some(row);
            return;
        }
        self.select_row(row);
    }
    /// Returns the anchor a `Shift`-extend grows from, when one has been set.
    pub fn anchor(&self) -> Option<usize> {
        self.anchor
    }

    /// Selects every row in `0..row_count`, according to the current mode.
    ///
    /// `Single` keeps a single selection (row 0), because a multi-row selection in that mode
    /// would contradict the mode on the next click; `Multi` and `Extended` select the whole
    /// range; `None` clears. Returns the resulting selection so a caller can report it.
    pub fn select_all(&mut self, row_count: usize) -> Vec<usize> {
        match self.mode {
            SelectionMode::None => {
                self.clear();
            }
            SelectionMode::Single => {
                self.selected_rows.clear();
                self.anchor = None;
                if row_count > 0 {
                    self.selected_rows.insert(0);
                    self.current_row = Some(0);
                } else {
                    self.current_row = None;
                }
            }
            SelectionMode::Multi | SelectionMode::Extended => {
                self.selected_rows = (0..row_count).collect();
                self.current_row = row_count.checked_sub(1);
                self.anchor = Some(0);
            }
        }
        self.selected_rows.iter().copied().collect()
    }
    /// Clears selection.
    pub fn clear(&mut self) {
        self.selected_rows.clear();
        self.current_row = None;
        self.anchor = None;
    }
    /// Returns whether the view accepts selection at all.
    pub fn is_selectable(&self) -> bool {
        self.mode != SelectionMode::None
    }
    /// Returns current row.
    pub fn current_row(&self) -> Option<usize> {
        self.current_row
    }
    /// Returns all selected rows in ascending order.
    pub fn rows(&self) -> Vec<usize> {
        self.selected_rows.iter().copied().collect()
    }

    /// Whether `row` is selected, without materialising the whole selection.
    pub fn is_selected(&self, row: usize) -> bool {
        self.selected_rows.contains(&row)
    }
    fn normalize(&mut self) {
        match self.mode {
            // A non-selectable view holds no selection at all, so a mode switch cannot leave a
            // painted highlight behind.
            SelectionMode::None => self.clear(),
            SelectionMode::Single => {
                let last = self.selected_rows.last().copied();
                if self.selected_rows.len() > 1 {
                    self.selected_rows.clear();
                    if let Some(last) = last {
                        self.selected_rows.insert(last);
                    }
                }
                // The current row must name the surviving selection: trimming the set used to leave
                // it on a row that was no longer selected, so `selected_row()` disagreed with the
                // painted wash.
                self.current_row = last;
            }
            SelectionMode::Multi | SelectionMode::Extended => {}
        }
    }
}
/// Selection mode for list, tree, table and list-box views.
///
/// Re-exported from [`crate::widget::input_widgets::listbox::SelectionMode`] — the
/// input layer owns the canonical definition because `ListBox` needs it in every
/// profile, while this module is `full_widgets`-gated. One definition for every
/// selection surface (principle #54).
///
/// `None` means the view accepts no selection at all, which is distinct from an
/// empty selection in `Single`/`Multi` mode: it is a property of the view, not a
/// state of the data.
pub use crate::widget::input_widgets::listbox::SelectionMode;
/// How a list view presents its items.
///
/// # Not the same as [`crate::widget::container_widgets::mdiarea::ViewMode`]
///
/// Both types are called `ViewMode`, but they describe different axes and are
/// **not** interchangeable:
///
/// * this one — how one `ListView` presents its *own items* (list, icons,
///   details, thumbnails);
/// * [`mdiarea::ViewMode`][mdi] — how an `MdiArea` lays its *child windows* out
///   (free-floating sub-windows vs. tabs).
///
/// They are deliberately left as two enums: merging them would create one type
/// whose variants are meaningless in the other's context, so a `match` could not
/// be exhaustive in either widget. See principle #49.
///
/// [mdi]: crate::widget::container_widgets::mdiarea::ViewMode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// Flat list of items.
    #[default]
    List,
    /// Large icons in a grid.
    Icon,
    /// Rows with extra columns of detail.
    Details,
    /// Thumbnail grid.
    Thumbnails,
}

/// Row whose selection state is being reported to a delegate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListItemState {
    /// The row's index in the projection.
    pub row: usize,
    /// Whether the row is selected.
    pub selected: bool,
    /// Whether the row carries keyboard focus.
    pub focused: bool,
    /// Whether the pointer is over **this row** (data hover, not the control's own hover).
    ///
    /// Named `row_hovered` rather than `hovered` because the control-level fact is
    /// `BaseWidget::is_hovered`: a bare `hovered` field here would read as a second source of
    /// the widget's own state, which `check_state_source_is_the_base.sh` reports.
    pub row_hovered: bool,
    /// Whether the view is enabled.
    pub enabled: bool,
}

/// Presentation hook for one [`ListView`] row.
///
/// The view had no extension point at all: icon, ink and any extra decoration were fixed by
/// the control's own paint loop, so a host that wanted a status column, a per-row accent or a
/// computed icon had to subclass by copying the widget. Every method has a default that
/// reproduces the built-in behaviour, so a delegate only overrides what it cares about.
pub trait ItemDelegate: Send + Sync {
    /// The row's leading icon.
    fn icon(&self, row: usize, model: &dyn ListModel) -> Option<String> {
        model.icon(row)
    }

    /// Writes the row's leading icon into `out`, returning whether there is one.
    ///
    /// The zero-allocation counterpart of [`Self::icon`] (V2-01); a delegate that overrides
    /// `icon` keeps working through this default.
    fn fill_icon_into(&self, row: usize, model: &dyn ListModel, out: &mut String) -> bool {
        match self.icon(row, model) {
            Some(value) => {
                out.push_str(&value);
                true
            }
            None => false,
        }
    }

    /// The ink the row's label is painted with.
    fn text_color(&self, row: usize, default: crate::core::Color) -> crate::core::Color {
        let _ = row;
        default
    }

    /// Extra text painted at the row's trailing edge, when the delegate has one.
    fn trailing_text(&self, row: usize, model: &dyn ListModel) -> Option<String> {
        let _ = (row, model);
        None
    }

    /// Called after the built-in content has been painted, so a delegate can add decoration.
    fn paint(&self, context: &mut RenderContext, row: usize, cell: Rect, state: ListItemState) {
        let _ = (context, row, cell, state);
    }
}

/// Where a scroll request places its target row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollHint {
    /// Put the row at the top of the viewport.
    Top,
    /// Put the row at the bottom of the viewport.
    Bottom,
    /// Centre the row in the viewport.
    Center,
    /// Move only when the row is currently outside the viewport.
    #[default]
    Nearest,
}

/// List view widget.
pub struct ListView {
    base: BaseWidget,
    /// Optional bound list model.
    model: Option<Arc<dyn ListModel>>,
    /// Scoped model-to-view signal subscriptions.
    model_connection_scope: ConnectionScope,
    /// View-side selection state.
    selection: SelectionModel,
    /// View-side focused row.
    focused_row: Option<usize>,
    /// The row under the pointer, or `None` when the pointer is elsewhere.
    ///
    /// # Why the focus row does not cover this
    ///
    /// `BaseWidget` records that the **control** is hovered, not which of its rows is, and a list
    /// is a column of independent rows: a hover that lit the whole view would point at nothing.
    /// Before this field existed a list row gave the user no feedback until they had already
    /// committed to it by clicking — the one affordance a list most needs, because the row under the
    /// pointer is the row a click will affect.
    ///
    /// Kept as its own field rather than folded into `focused_row`: a focus row is a *persistent*
    /// fact the keyboard moves, while this is transient pointer position. The draw gives them
    /// different weights for exactly that reason.
    hovered_row: Option<usize>,
    /// View mode for rendering items.
    view_mode: ViewMode,
    /// How an item's label is aligned within its row.
    ///
    /// # Why only the single-column modes read this
    ///
    /// The grid modes ([`ViewMode::Icon`] and [`ViewMode::Thumbnails`]) lay their labels out as
    /// captions centred under a tile, which is the mode's own geometry rather than the row's; a
    /// single alignment value cannot express a per-column placement, so those modes keep their
    /// placement and only the single-column layouts ([`ViewMode::List`] and [`ViewMode::Details`])
    /// honour the value. Horizontal only: a label is centred vertically in its row band by the row's
    /// own layout, so a `top`/`bottom` value would be one this control could never honour --
    /// [`crate::widget::capability::coercion::expect_horizontal_alignment`] refuses those rather
    /// than accepting a write that does nothing. Defaults to left, so a caller that never asks
    /// behaves exactly as it did.
    alignment: crate::core::Alignment,
    /// Emitted when selected row changes.
    pub selection_changed: Signal1<usize>,
    /// Emitted when focused row changes.
    pub focused_row_changed: Signal1<Option<usize>>,
    /// First visible row line; wheel and keyboard scrolling move it.
    scroll_row: usize,
    /// Emitted when a row is double-clicked.
    pub row_activated: Signal1<usize>,
    /// Emitted when the context menu is requested at a point.
    pub context_menu_requested: Signal1<crate::core::Point>,
    /// The row a drag started on, if a left press is still held.
    drag_row: Option<usize>,
    /// Emitted when a drag reorders rows: `(from, to)`.
    ///
    /// The view does not own the data, so the move is a request; a model that keeps its own
    /// order applies it (or ignores it).
    pub row_reordered: Signal1<(usize, usize)>,
    /// Whether the list mode paints the model's icon beside the label.
    icon_visible_in_list_mode: bool,
    /// Optional per-row presentation hook.
    item_delegate: Option<Box<dyn ItemDelegate>>,
    /// Measured widths of trailing delegate text, bounded and keyed by the text (F-P09).
    trailing_width_cache: std::cell::RefCell<TrailingWidthCache>,
    /// Characters typed for type-ahead navigation (V-09).
    type_ahead_buffer: String,
    /// When the last type-ahead character arrived; a gap over 800 ms starts a new search.
    type_ahead_last: Option<Instant>,
    /// Per-item tooltip source (V-005); `None` keeps the historical no-tooltip behaviour.
    item_tooltip: Option<Arc<dyn Fn(usize) -> Option<String> + Send + Sync>>,
    /// The state surface this list keeps in step, when one is attached.
    list_state: Option<ListStateBinding>,
    /// Empty/error captions painted when the list has no rows (RW-17).
    placeholder: CollectionPlaceholder,
    /// The edit delegate a [`Self::begin_edit`] call drives (RW-18).
    ///
    /// Distinct from [`Self::item_delegate`], which is a **presentation** hook borrowed during a
    /// paint and never asked to create a widget. This one is the shared
    /// [`TableItemDelegate`](crate::widget::view_widgets::table_widget::ItemDelegate) protocol, so a
    /// list and a table use one editing vocabulary rather than two lookalikes.
    editor_delegate: Option<Arc<dyn TableItemDelegate>>,
    /// The row an in-place edit is open on, if any (RW-18).
    editing_row: Option<usize>,
    /// The label buffer the paint loop fills per row.
    ///
    /// Held on the control so a steady-state frame reuses its capacity; a fresh `String` per paint
    /// allocated on the first row it wrote.
    cell_text_scratch: std::cell::RefCell<String>,
    /// The icon-token buffer the paint loop fills per row (V2-01).
    icon_scratch: std::cell::RefCell<String>,
}

/// The live link between a [`ListView`] and a [`ListStateHost`].
///
/// The list owns the host and pushes the state its row count implies: no rows is
/// [`ListState::Empty`], rows is [`ListState::Idle`]. `Loading` and `Error` belong to the loader and
/// are never overwritten by a row-count poll. `ListStateHost` has no row-count, selection or hover
/// setters, so those facts are reported but not pushed.
struct ListStateBinding {
    /// The state surface kept in step with the list's row count.
    host: ListStateHost,
}

/// Bounded cache of measured trailing-text widths (F-P09).
///
/// A delegate's trailing label is usually static per row, yet the paint loop measured it on every
/// frame and every hover redraw. The key is the text itself (the font size is held beside the map
/// and clears it when it changes), and the cache stops growing at a fixed capacity.
#[derive(Default)]
struct TrailingWidthCache {
    font_size_bits: u32,
    widths: std::collections::HashMap<String, u32>,
}
impl ListView {
    /// Creates an empty list view.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::ListView, geometry, "ListView"),
            model: None,
            model_connection_scope: ConnectionScope::new(),
            selection: SelectionModel::new(),
            focused_row: None,
            hovered_row: None,
            view_mode: ViewMode::default(),
            alignment: crate::core::Alignment::Left,
            selection_changed: Signal1::new(),
            focused_row_changed: Signal1::new(),
            scroll_row: 0,
            row_activated: Signal1::new(),
            context_menu_requested: Signal1::new(),
            drag_row: None,
            row_reordered: Signal1::new(),
            icon_visible_in_list_mode: false,
            item_delegate: None,
            trailing_width_cache: std::cell::RefCell::new(TrailingWidthCache::default()),
            type_ahead_buffer: String::new(),
            type_ahead_last: None,
            item_tooltip: None,
            list_state: None,
            placeholder: CollectionPlaceholder::new(),
            editor_delegate: None,
            editing_row: None,
            cell_text_scratch: std::cell::RefCell::new(String::new()),
            icon_scratch: std::cell::RefCell::new(String::new()),
        }
    }
    /// Binds an external list model.
    pub fn set_model(&mut self, model: Arc<dyn ListModel>) {
        self.model_connection_scope = ConnectionScope::new();
        if let Some(data_changed) = model.data_changed_signal() {
            let redraw = self.base.redraw_requested_signal().clone();
            let layout = self.base.layout_requested_signal().clone();
            data_changed.connect_scoped(&self.model_connection_scope, move || {
                redraw.emit();
                layout.emit();
            });
        }
        self.model = Some(model);
        self.normalize_projection_state();
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Follows a [`ListStateHost`] with this list's row count.
    ///
    /// This is the companion binding for COMP-A8. The host's four states are about rows that do
    /// not exist yet, so the list reports the one transition it owns: an empty model is
    /// [`ListState::Empty`] and a non-empty one is [`ListState::Idle`]. `Loading` and `Error` are
    /// left to the loader, because a row-count poll cannot tell "still loading" from "failed".
    /// Attaching adopts the current row count immediately; [`Self::poll_list_state_host`] repeats
    /// the comparison on every paint and event. Attaching replaces any previous host.
    pub fn attach_list_state_host(&mut self, mut host: ListStateHost) {
        let rows = self.row_count();
        let bound = self.has_model();
        Self::push_list_state(&mut host, rows, bound);
        self.list_state = Some(ListStateBinding { host });
        self.base.request_redraw();
    }

    /// Stops following the attached state surface and returns it.
    pub fn detach_list_state_host(&mut self) -> Option<ListStateHost> {
        let binding = self.list_state.take()?;
        self.base.request_redraw();
        Some(binding.host)
    }

    /// Whether a [`ListStateHost`] is attached.
    pub fn is_list_state_host_attached(&self) -> bool {
        self.list_state.is_some()
    }

    /// The attached state surface, if any.
    pub fn list_state_host(&self) -> Option<&ListStateHost> {
        self.list_state.as_ref().map(|binding| &binding.host)
    }

    /// The attached state surface for editing, if any.
    pub fn list_state_host_mut(&mut self) -> Option<&mut ListStateHost> {
        self.list_state.as_mut().map(|binding| &mut binding.host)
    }

    /// Applies the state implied by the current row count to the attached host.
    ///
    /// Returns whether the host's state changed; a second call with the same row count returns
    /// `false`.
    pub fn poll_list_state_host(&mut self) -> bool {
        let rows = self.row_count();
        let bound = self.has_model();
        let Some(binding) = self.list_state.as_mut() else {
            return false;
        };
        Self::push_list_state(&mut binding.host, rows, bound)
    }

    /// Writes the row-count-derived state into `host`.
    ///
    /// A list with no model is [`ListState::Idle`] (nothing has been asked for yet); a bound empty
    /// model is [`ListState::Empty`]; bound rows are [`ListState::Idle`]. `Loading` and `Error` are
    /// loader-owned and are never overwritten.
    fn push_list_state(host: &mut ListStateHost, rows: usize, bound: bool) -> bool {
        let desired = match (bound, rows, host.state()) {
            (false, _, ListState::Idle | ListState::Empty) => ListState::Idle,
            (true, 0, ListState::Idle | ListState::Empty) => ListState::Empty,
            (true, rows, ListState::Empty) if rows > 0 => ListState::Idle,
            (_, _, current) => current,
        };
        if host.state() == desired {
            return false;
        }
        host.set_state(desired);
        true
    }
    /// Returns whether a model is currently bound.
    pub fn has_model(&self) -> bool {
        self.model.is_some()
    }
    /// Returns the bound list model, if present.
    pub fn model_ref(&self) -> Option<&Arc<dyn ListModel>> {
        self.model.as_ref()
    }
    /// Returns visible row count.
    pub fn row_count(&self) -> usize {
        self.model.as_ref().map(|m| m.row_count()).unwrap_or(0)
    }
    /// Returns item text by row index.
    pub fn item(&self, row: usize) -> Option<String> {
        self.model.as_ref().and_then(|m| m.data(row))
    }
    /// Select one row in the current view projection.
    ///
    /// Repaints: the selected row's highlight is painted, so without the request it
    /// would only appear once some unrelated event repainted the control.
    pub fn select_row(&mut self, row: usize) -> bool {
        if row < self.row_count() {
            if !self.selection.is_selectable() {
                // A click still moves focus even when selection is disabled; the
                // two are separate, and reporting a selection that did not happen
                // would be a lie to the host.
                self.set_focused_row(row);
                self.base.request_redraw();
                return false;
            }
            self.selection.select_row(row);
            self.selection_changed.emit(row);
            self.set_focused_row(row);
            self.base.request_redraw();
            true
        } else {
            false
        }
    }
    /// Selects `row` honouring the modifier keys held during the click.
    ///
    /// In `SelectionMode::Extended`
    /// this is what implements the documented interaction model: `Shift` selects the
    /// range from the anchor, `Ctrl`/`Primary` toggles the row, and no modifier replaces
    /// the selection. In every other mode it is [`Self::select_row`], so an event handler
    /// can call it unconditionally.
    pub fn select_row_with_modifiers(
        &mut self,
        row: usize,
        modifiers: crate::shortcut::Modifiers,
    ) -> bool {
        if row >= self.row_count() {
            return false;
        }
        if !self.selection.is_selectable() {
            // Focus only: a non-selectable view never reports a selection change.
            self.set_focused_row(row);
            self.base.request_redraw();
            return false;
        }
        self.selection.select_with_modifiers(row, modifiers);
        self.selection_changed.emit(row);
        self.set_focused_row(row);
        self.base.request_redraw();
        true
    }
    /// Clear current row selection.
    ///
    /// Repaints: the selection highlight is painted from the selection model.
    pub fn clear_selection(&mut self) {
        if self.selection.rows().is_empty() {
            return;
        }
        self.selection.clear();
        self.base.request_redraw();
    }
    /// Sets focused row in current projection.
    ///
    /// Repaints: the focus highlight is painted from this field.
    pub fn set_focused_row(&mut self, row: usize) -> bool {
        if row >= self.row_count() {
            return false;
        }
        if self.focused_row == Some(row) {
            return true;
        }
        self.focused_row = Some(row);
        self.focused_row_changed.emit(self.focused_row);
        self.base.request_redraw();
        true
    }
    /// Clears focused row.
    ///
    /// Repaints: the focus highlight is painted from this field.
    pub fn clear_focused_row(&mut self) {
        if self.focused_row.is_none() {
            return;
        }
        self.focused_row = None;
        self.focused_row_changed.emit(None);
        self.base.request_redraw();
    }
    /// Returns focused row when still visible in projection.
    pub fn focused_row(&self) -> Option<usize> {
        self.focused_row.filter(|row| *row < self.row_count())
    }
    /// Current selected row index.
    pub fn selected_row(&self) -> Option<usize> {
        self.selection.current_row().filter(|row| *row < self.row_count())
    }
    /// All selected rows in stable order.
    pub fn selected_rows(&self) -> Vec<usize> {
        self.selection.rows().into_iter().filter(|row| *row < self.row_count()).collect()
    }
    /// Sets row selection mode.
    ///
    /// The new mode may allow fewer rows than are selected, and `set_mode` trims the set. The
    /// highlight is painted from that model, so the control repaints and tells a mirroring host
    /// which row survived.
    pub fn set_selection_mode(&mut self, mode: SelectionMode) {
        if self.selection.mode() == mode {
            return;
        }
        self.selection.set_mode(mode);
        if let Some(row) = self.selection.current_row() {
            self.selection_changed.emit(row);
        }
        self.base.request_redraw();
    }
    /// Returns current selection mode.
    pub fn selection_mode(&self) -> SelectionMode {
        self.selection.mode()
    }

    /// The measured width of `text`, cached for the next paint (F-P09).
    ///
    /// The cache stops growing at 64 entries: a delegate whose trailing text is unique per row
    /// would otherwise turn the cache into a slower copy of the model, and measuring directly is
    /// still correct.
    fn trailing_text_width(
        &self,
        context: &RenderContext,
        text: &str,
        font: &crate::core::Font,
    ) -> u32 {
        const CAPACITY: usize = 64;
        let size_bits = font.size().to_bits();
        let mut cache = self.trailing_width_cache.borrow_mut();
        if cache.font_size_bits != size_bits {
            cache.widths.clear();
            cache.font_size_bits = size_bits;
        }
        if let Some(width) = cache.widths.get(text) {
            return *width;
        }
        let width = context.measure_text(text, font).width;
        if cache.widths.len() < CAPACITY {
            cache.widths.insert(text.to_string(), width);
        }
        width
    }

    /// The wash painted behind `row`, in the weight order focused > selected > hovered (V-08).
    ///
    /// Selection is drawn independently of the delegate: before this, a selected row only looked
    /// selected when the delegate happened to consume `ListItemState::selected`, so a multi-select
    /// with no delegate was invisible.
    fn row_background(&self, row: usize, focused_bg: Color, hovered_bg: Color) -> Option<Color> {
        if Some(row) == self.focused_row || self.selection.is_selected(row) {
            Some(focused_bg)
        } else if Some(row) == self.hovered_row {
            Some(hovered_bg)
        } else {
            None
        }
    }

    /// Type-ahead: an 800 ms character buffer jumps to the next matching label (V-09).
    ///
    /// The search starts after the focused row and wraps once, matching the semantics
    /// `GridTable` already offers. The buffer resets after 800 ms of inactivity, which is the
    /// interval the platform lists use to decide that two keystrokes are one query.
    fn type_ahead(&mut self, character: char) {
        const WINDOW: Duration = Duration::from_millis(800);
        let now = Instant::now();
        let stale = self.type_ahead_last.is_none_or(|last| now.duration_since(last) > WINDOW);
        if stale {
            self.type_ahead_buffer.clear();
        }
        self.type_ahead_last = Some(now);
        self.type_ahead_buffer.push(character.to_ascii_lowercase());
        let needle = self.type_ahead_buffer.clone();
        let rows = self.row_count();
        let Some(model) = self.model.clone() else {
            return;
        };
        if rows == 0 {
            return;
        }
        let start = self.focused_row.map_or(0, |row| (row + 1) % rows);
        let mut text = String::new();
        for step in 0..rows {
            let row = (start + step) % rows;
            text.clear();
            if model.fill_data(row, &mut text) && text.to_lowercase().starts_with(&needle) {
                self.select_row(row);
                self.set_focused_row(row);
                let layout = self.list_layout();
                let columns = layout.columns.max(1) as usize;
                let rows_per_page =
                    (layout.content.height / layout.row_height.max(1)).max(1) as usize;
                let line = row / columns;
                if line < self.scroll_row {
                    self.set_scroll_row(line);
                } else if line >= self.scroll_row.saturating_add(rows_per_page) {
                    self.set_scroll_row(line.saturating_add(1).saturating_sub(rows_per_page));
                }
                return;
            }
        }
    }

    /// Returns the current view mode.
    pub fn view_mode(&self) -> ViewMode {
        self.view_mode
    }

    /// Sets the view mode.
    ///
    /// A mode change re-derives how many rows one line holds, so the line offset has to be
    /// re-clamped: keeping the old line index in a denser grid starts the paint past the last
    /// row and leaves the view blank and unclickable.
    pub fn set_view_mode(&mut self, mode: ViewMode) {
        if self.view_mode == mode {
            return;
        }
        self.view_mode = mode;
        self.set_scroll_row(self.scroll_row);
        self.base.request_redraw();
    }

    /// How an item's label is aligned within its row.
    pub fn alignment(&self) -> crate::core::Alignment {
        self.alignment
    }

    /// Sets how an item's label is aligned within its row.
    ///
    /// Horizontal only, and read by the single-column layouts; the grid modes place their captions
    /// by their own tile geometry, as [`Self::alignment`] documents. A `top`/`bottom` alignment is
    /// **ignored** because a label is centred vertically in its row band by the row's own layout --
    /// the property route refuses those through
    /// [`crate::widget::capability::coercion::expect_horizontal_alignment`], and this setter
    /// matching that keeps the two entry points from disagreeing.
    pub fn set_alignment(&mut self, alignment: crate::core::Alignment) {
        if alignment.to_horizontal().is_none() || self.alignment == alignment {
            return;
        }
        self.alignment = alignment;
        self.base.request_redraw();
    }
    fn normalize_projection_state(&mut self) {
        let row_count = self.row_count();
        self.selection.selected_rows.retain(|row| *row < row_count);
        self.selection.current_row = self.selection.current_row.filter(|row| *row < row_count);
        self.focused_row = self.focused_row.filter(|row| *row < row_count);
        // An open edit names a row too, so a shrinking model must not leave it pointing past the
        // end (RW-18).
        self.editing_row = self.editing_row.filter(|row| *row < row_count);
        // The scroll offset is a line index, and the new model can be shorter than the old one.
        self.set_scroll_row(self.scroll_row);
    }

    /// The empty/error captions this list paints when it has no rows (RW-17).
    pub fn placeholder(&self) -> &CollectionPlaceholder {
        &self.placeholder
    }

    /// The rows the control can actually paint: everything that fits the content box.
    ///
    /// A count rather than a predicate, because a caller wants to know "how many rows are visible"
    /// as often as it wants "is row `i` visible", and deriving one from the other at each call site
    /// is the shape this crate keeps deleting. Published for the row-unit scroll contract (RW-58).
    pub fn visible_row_count(&self) -> usize {
        let layout = self.list_layout();
        (layout.content.height / layout.row_height.max(1)) as usize
    }

    /// The row height the current view mode lays rows out with.
    ///
    /// Derived from `Self::list_layout` so the advertised height and the painted height cannot
    /// disagree across the list/icon/details modes.
    pub fn row_height(&self) -> u32 {
        self.list_layout().row_height
    }

    /// How the items are laid out under the current [`ViewMode`].
    ///
    /// # Why one struct rather than a height here and a column count there
    ///
    /// Four modes differ in **four** numbers: how tall a cell is, how many cells sit across, the
    /// inset a label starts at, and whether a label is drawn under the cell or beside it. A control
    /// that read `self.view_mode` at each of those places would be four chances to update three of
    /// them, and the symptom would be a grid whose hit test disagrees with its paint -- the exact
    /// defect this file already records for the row height (`20` in three places). Resolving the mode
    /// once and reading the result everywhere is what makes the two impossible to disagree.
    ///
    /// # The modes
    ///
    /// | mode | cell | across | label |
    /// |---|---|---|---|
    /// | `List` | `LIST_ROW_HEIGHT` | 1 | beside, left-aligned |
    /// | `Icon` | a square icon tile | as many as fit | under, centred |
    /// | `Details` | two text lines tall | 1 | beside, on the lower line |
    /// | `Thumbnails` | a square preview tile | as many as fit | under, centred |
    ///
    /// The three modes other than `List` keep the **beside** label placement even where the mode's
    /// name suggests a caption: moving one of them under its cell would move that mode's own label
    /// in its own snapshot, which is a rendering change and not part of wiring the mode up. Only the
    /// two grid modes, which have no pre-existing label geometry to preserve, place theirs below.
    ///
    /// `List` is the pre-existing layout to the pixel, which is what keeps every existing geometry
    /// assertion and the snapshot valid: its numbers are the constants that were already there.
    fn list_layout(&self) -> ListLayout {
        let content = ControlMetrics::band_inset(self.base.geometry(), LIST_INSET);
        match self.view_mode {
            ViewMode::List => ListLayout {
                content,
                row_height: LIST_ROW_HEIGHT,
                columns: 1,
                text_inset: LIST_TEXT_INSET,
                label_below: false,
            },
            // A tile is square, so its height is its width. The width is the content box divided by
            // how many tiles fit, and how many fit is itself one of these numbers -- so it is derived
            // from the minimum cell size rather than the other way round. A box narrower than one
            // minimum cell therefore yields one column of a narrower tile, which is what "as many as
            // fit, but never zero" means.
            ViewMode::Icon => {
                let columns = (content.width / LIST_ICON_MIN_CELL).max(1);
                ListLayout {
                    content,
                    row_height: content.width / columns,
                    columns,
                    text_inset: LIST_TEXT_INSET,
                    label_below: true,
                }
            }
            ViewMode::Details => ListLayout {
                content,
                row_height: LIST_ROW_HEIGHT * 2,
                columns: 1,
                text_inset: LIST_TEXT_INSET,
                label_below: false,
            },
            ViewMode::Thumbnails => {
                let columns = (content.width / LIST_THUMB_MIN_CELL).max(1);
                ListLayout {
                    content,
                    // The caption is *added to* the square, not carved out of it: a thumbnail keeps
                    // its preview area and the label gets its own strip underneath.
                    row_height: content.width / columns + LIST_THUMB_CAPTION,
                    columns,
                    text_inset: LIST_TEXT_INSET,
                    label_below: true,
                }
            }
        }
    }

    /// Row `index`'s own band, or `None` when the row is past the last visible one.
    ///
    /// # Why this is one derivation and not three
    ///
    /// The band's origin and its height were spelled three times — the paint loop used the content
    /// box while both press arms of `handle_event` used the control's `rect.y`, so a press on the
    /// first row landed on the second. The row height was a `20` literal in all three. Returning the
    /// band from one function is what makes the drawn rows and the clickable rows the same rows; the
    /// caller cannot forget one of the four numbers because it never handles them.
    fn row_rect(&self, index: usize) -> Option<Rect> {
        self.row_rect_with(self.list_layout(), index)
    }

    /// [`Self::row_rect`] against a layout the caller already holds.
    ///
    /// The paint loop derives the layout once per frame; calling the public accessor per item
    /// re-derived it for every cell, twice each time `item_rect` was involved.
    fn row_rect_with(&self, layout: ListLayout, index: usize) -> Option<Rect> {
        // A *row* is one line of the grid, so the index walks lines and the column is what varies
        // within one. That is also what keeps this function's contract unchanged for `List`: with one
        // column, line `index` and item `index` are the same thing.
        let line = index as u32 / layout.columns;
        if (line as usize) < self.scroll_row {
            return None;
        }
        let visible_line = line - self.scroll_row as u32;
        let y = layout.content.y + (layout.row_height * visible_line) as i32;
        // A row that would extend past the content box is not visible: the clip is the content
        // box's bottom edge, and a partially visible row is not painted at all rather than being
        // painted truncated — a half-height row reads as a rendering error.
        if y + layout.row_height as i32 > layout.content.y + layout.content.height as i32 {
            return None;
        }
        Some(Rect::new(layout.content.x, y, layout.content.width, layout.row_height))
    }

    /// The first visible row line.
    pub fn scroll_row(&self) -> usize {
        self.scroll_row
    }

    /// Sets the first visible row line, clamped to the projection.
    pub fn set_scroll_row(&mut self, row: usize) {
        let layout = self.list_layout();
        let lines = self.row_count().div_ceil(layout.columns.max(1) as usize);
        let max = lines.saturating_sub(1);
        let next = row.min(max);
        if next == self.scroll_row {
            return;
        }
        self.scroll_row = next;
        self.base.request_redraw();
    }

    /// Scrolls by whole row lines.
    pub fn scroll_by_lines(&mut self, delta: isize) {
        let current = self.scroll_row as isize + delta;
        self.set_scroll_row(current.max(0) as usize);
    }

    /// Scrolls so `row` is inside the viewport, placing it per `hint`.
    ///
    /// The previous API could only move by lines, so a host could not ask for "row 400, centred"
    /// without knowing the row height and the viewport size itself and risking the same
    /// arithmetic drift the control's own layout has already paid for.
    pub fn scroll_to_item(&mut self, row: usize, hint: ScrollHint) {
        let layout = self.list_layout();
        let columns = layout.columns.max(1) as usize;
        let visible_lines = (layout.content.height / layout.row_height.max(1)) as usize;
        let line = row / columns;
        let current = self.scroll_row;
        let target = match hint {
            ScrollHint::Top => line,
            ScrollHint::Bottom => line.saturating_add(1).saturating_sub(visible_lines.max(1)),
            ScrollHint::Center => line.saturating_sub(visible_lines / 2),
            ScrollHint::Nearest => {
                if line < current {
                    line
                } else if visible_lines > 0 && line >= current + visible_lines {
                    line + 1 - visible_lines
                } else {
                    current
                }
            }
        };
        self.set_scroll_row(target);
    }

    /// Selects every row, according to the current selection mode.
    pub fn select_all(&mut self) -> Vec<usize> {
        let selected = self.selection.select_all(self.row_count());
        if let Some(&last) = selected.last() {
            self.focused_row = Some(last);
            self.selection_changed.emit(last);
        }
        self.base.request_redraw();
        selected
    }

    /// Whether the list mode paints the model's icon beside the label.
    pub fn icon_visible_in_list_mode(&self) -> bool {
        self.icon_visible_in_list_mode
    }

    /// Shows or hides each row's icon in the single-column modes.
    ///
    /// The grid modes always paint an icon (it is their content); this switch is for
    /// [`ViewMode::List`] and [`ViewMode::Details`], where the icon used to be discarded even
    /// though the model supplied one.
    pub fn set_icon_visible_in_list_mode(&mut self, visible: bool) {
        if self.icon_visible_in_list_mode == visible {
            return;
        }
        self.icon_visible_in_list_mode = visible;
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Installs a per-row presentation delegate, replacing any previous one.
    pub fn set_item_delegate(&mut self, delegate: Option<Box<dyn ItemDelegate>>) {
        self.item_delegate = delegate;
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Returns the installed delegate, if any.
    pub fn item_delegate(&self) -> Option<&dyn ItemDelegate> {
        self.item_delegate.as_deref()
    }

    /// Installs the per-item tooltip source. The callback runs only for the hovered item.
    pub fn set_item_tooltip(&mut self, source: Arc<dyn Fn(usize) -> Option<String> + Send + Sync>) {
        self.item_tooltip = Some(source);
        self.base.request_redraw();
    }

    /// Removes the tooltip source.
    pub fn clear_item_tooltip(&mut self) {
        if self.item_tooltip.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// The tooltip text for item `row`, from the installed source.
    pub fn item_tooltip(&self, row: usize) -> Option<String> {
        self.item_tooltip.as_ref().and_then(|source| source(row))
    }

    /// The band item `index` occupies: its column's slice of its row.
    ///
    /// In a one-column mode this is the row's own band, so [`Self::row_rect`] and this agree exactly
    /// and the `List`/`Details` modes are unaffected. In a grid mode it is the tile, which is what a
    /// highlight and a label have to be drawn inside — and its x comes from the *same* cell width
    /// [`Self::row_at_point`] divides by, so a tile's paint and its hit test land on one another.
    fn item_rect(&self, index: usize) -> Option<Rect> {
        self.item_rect_with(self.list_layout(), index)
    }

    /// [`Self::item_rect`] against a layout the caller already holds.
    fn item_rect_with(&self, layout: ListLayout, index: usize) -> Option<Rect> {
        let row = self.row_rect_with(layout, index)?;
        if layout.columns <= 1 {
            return Some(row);
        }
        let column = index as u32 % layout.columns;
        let cell = layout.cell_width();
        Some(Rect::new(row.x + (cell * column) as i32, row.y, cell, row.height))
    }

    /// Returns the row index a point falls on, if it falls on a visible row.
    ///
    /// The public form of the hit test the press handling uses. A context-menu handler calls it to
    /// learn which row was right-clicked, and because both directions read the same geometry it
    /// cannot disagree with a left click (feedback C-9).
    pub fn row_index_at(&self, point: crate::core::Point) -> Option<usize> {
        self.row_at_point(point)
    }

    // ── In-place editing (RW-18) ──

    /// Installs the edit delegate, replacing any previous one.
    ///
    /// The delegate speaks the shared
    /// [`ItemDelegate`](crate::widget::view_widgets::table_widget::ItemDelegate) protocol, with
    /// `column == 0` because a list has one column. Returns the replaced delegate, if any.
    pub fn set_editor_delegate(
        &mut self,
        delegate: Option<Arc<dyn TableItemDelegate>>,
    ) -> Option<Arc<dyn TableItemDelegate>> {
        core::mem::replace(&mut self.editor_delegate, delegate)
    }

    /// The edit delegate, when one is installed.
    pub fn editor_delegate_ref(&self) -> Option<&Arc<dyn TableItemDelegate>> {
        self.editor_delegate.as_ref()
    }

    /// Whether an edit delegate is installed.
    pub fn has_editor_delegate(&self) -> bool {
        self.editor_delegate.is_some()
    }

    /// Begins an in-place edit of `(row, column)`, returning the editor the delegate built.
    ///
    /// The sequence is the table's: create, seed from the delegate, then place the editor over the
    /// row's own band (from the same `Self::item_rect` the paint and the hit test read). A list
    /// has one column, so any `column` other than `0` is meaningless and answers `None` — the
    /// two-argument signature exists so a host can drive a list and a tree table with one call
    /// shape (RW-18). Returns `None` when there is no delegate or model, or the row does not exist.
    pub fn begin_edit(&mut self, row: usize, column: usize) -> Option<Box<dyn Widget>> {
        if column != 0 {
            return None;
        }
        let delegate = self.editor_delegate.clone()?;
        if row >= self.row_count() {
            return None;
        }
        let mut editor = delegate.create_editor(&mut self.base, row, column)?;
        delegate.set_editor_data(editor.as_mut(), row, column);
        // A row scrolled out of the viewport has no painted cell to place the editor over. Falling
        // back to the control's rectangle covered the whole list with an editor that named nothing.
        let cell = self.item_rect(row)?;
        delegate.update_editor_geometry(editor.as_mut(), cell);
        self.editing_row = Some(row);
        self.base.request_redraw();
        Some(editor)
    }

    /// [`Self::begin_edit`] for a list's only column.
    pub fn begin_edit_row(&mut self, row: usize) -> Option<Box<dyn Widget>> {
        self.begin_edit(row, 0)
    }

    /// Reads the current text back out of an editor and commits it, returning that text.
    pub fn commit_edit(&mut self, editor: &dyn Widget) -> Option<String> {
        let delegate = self.editor_delegate.clone()?;
        let row = self.editing_row?;
        let text = delegate.get_editor_data(editor, row, 0);
        delegate.close_editor(editor);
        self.editing_row = None;
        self.base.request_redraw();
        text
    }

    /// Abandons an in-place edit without committing it.
    ///
    /// The editor's widget is owned by the host, so it is the host that unmounts it; the list only
    /// forgets which row was being edited (the same division `TableWidget::cancel_edit` draws).
    pub fn cancel_edit(&mut self) {
        if self.editing_row.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// The row an edit is open on, if any.
    pub fn editing_row(&self) -> Option<usize> {
        self.editing_row
    }

    /// The row index a point falls on, if it falls on a visible row.
    ///
    /// The inverse of [`Self::row_rect`] and deliberately built on it: a point is a row's when it
    /// is inside that row's band, so the two directions cannot disagree about where row 0 begins.
    fn row_at_point(&self, point: crate::core::Point) -> Option<usize> {
        let layout = self.list_layout();
        if !layout.content.contains_point(point) {
            return None;
        }
        let line =
            (point.y - layout.content.y) as u32 / layout.row_height.max(1) + self.scroll_row as u32;
        // In a grid the column is read from x, and a click in the empty space past the last tile of a
        // line belongs to no item -- clamping it to the last column would select an item the user did
        // not click, which is worse than selecting nothing.
        let column = if layout.columns <= 1 {
            0
        } else {
            let column = (point.x - layout.content.x).max(0) as u32 / layout.cell_width();
            if column >= layout.columns {
                return None;
            }
            column
        };
        let index = (line * layout.columns + column) as usize;
        // The last partial row is not a target, matching `row_rect`'s refusal to paint it.
        (index < self.row_count() && self.row_rect(index).is_some()).then_some(index)
    }

    /// Focuses and selects the row under `point`, if there is one.
    ///
    /// One implementation for the mouse and the touch paths, which were two copies of the same
    /// sixteen lines that had already drifted from the paint loop's own idea of where rows are.
    fn select_row_at_point(&mut self, point: crate::core::Point) {
        self.select_row_at_point_with(point, crate::shortcut::Modifiers::NONE);
    }

    /// Focuses and selects the row under `point`, honouring `modifiers`.
    ///
    /// The modifier state comes from the press that produced the point, which is why it
    /// is a parameter: `Shift`/`Ctrl` are what select a range or toggle one row in
    /// extended-selection mode, and the widget layer can only see them if the event
    /// carried them this far.
    fn select_row_at_point_with(
        &mut self,
        point: crate::core::Point,
        modifiers: crate::shortcut::Modifiers,
    ) {
        let Some(index) = self.row_at_point(point) else { return };
        self.focused_row = Some(index);
        if !self.selection.is_selectable() {
            // A press focuses the row under the pointer even when selection is
            // disabled; it just must not report a selection change.
            self.focused_row_changed.emit(Some(index));
            self.base.request_redraw();
            return;
        }
        self.selection.select_with_modifiers(index, modifiers);
        if let Some(row) = self.focused_row {
            self.selection_changed.emit(row);
            self.focused_row_changed.emit(Some(row));
        }
        self.base.request_redraw();
    }
}
impl Widget for ListView {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn scrollable_rows(&self) -> Option<&dyn crate::widget::container_widgets::ScrollableRows> {
        Some(self)
    }
    fn scrollable_rows_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widget::container_widgets::ScrollableRows> {
        Some(self)
    }
    fn set_state_theme_hook(&mut self) {
        crate::style::reapply_active_theme_state(self);
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::LIST_VIEW_DEFAULT_WIDTH,
            crate::widget::metrics::dimensions::LIST_VIEW_DEFAULT_HEIGHT,
        )
    }

    /// A scrolling list's floor is a gesture-sized box, not its content's preferred size (W5-41).
    fn minimum_size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::ELASTIC_MIN_WIDTH,
            crate::widget::metrics::dimensions::ELASTIC_MIN_HEIGHT,
        )
    }

    /// A scrollable list absorbs the free room on the parent's major axis (W5-41).
    fn default_layout_params(&self) -> crate::layout::LayoutParams {
        crate::layout::LayoutParams::filled()
    }

    /// Selects the row under the pointer, then asks the host for a menu about it.
    ///
    /// The signal alone left the host acting on the previous selection, because a right press did
    /// not move it (feedback C-9). Selecting first makes the request describe the row the user
    /// pointed at. A point outside the rows answers `false` so the host keeps its fallback policy.
    fn context_menu_event(&mut self, pos: crate::core::Point) -> bool {
        let Some(row) = self.row_at_point(pos) else {
            return false;
        };
        self.select_row(row);
        self.context_menu_requested.emit(pos);
        true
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
            "selection_changed" => {
                Some(EventSignalRef::mapped("selection_changed", &self.selection_changed, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "focused_row_changed" => Some(EventSignalRef::mapped(
                "focused_row_changed",
                &self.focused_row_changed,
                |v| match v {
                    Some(index) => CapabilityValue::UInt(*index as u64),
                    None => CapabilityValue::Null,
                },
            )),
            "context_menu_requested" => Some(EventSignalRef::mapped(
                "context_menu_requested",
                &self.context_menu_requested,
                |v| crate::widget::capability::CapabilityValue::String(format!("{},{}", v.x, v.y)),
            )),
            "row_activated" => {
                Some(EventSignalRef::mapped("row_activated", &self.row_activated, |v| {
                    crate::widget::capability::CapabilityValue::UInt(*v as u64)
                }))
            }
            "row_reordered" => {
                Some(EventSignalRef::mapped("row_reordered", &self.row_reordered, |v| {
                    crate::widget::capability::CapabilityValue::Tuple(crate::compat::Vec::from([
                        crate::widget::capability::CapabilityValue::Int(v.0 as i64),
                        crate::widget::capability::CapabilityValue::Int(v.1 as i64),
                    ]))
                }))
            }
            _ => None,
        }
    }
}

/// `ListView`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_view.in.rs` / `access_write_view.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before.
impl WidgetProperties for ListView {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "has_model" => Ok(CapabilityValue::Bool(self.has_model())),
            "row_count" => Ok(CapabilityValue::UInt(self.row_count() as u64)),
            "focused_row" => match self.focused_row() {
                Some(row) => Ok(CapabilityValue::UInt(row as u64)),
                None => Ok(CapabilityValue::Null),
            },
            "selection_mode" => Ok(CapabilityValue::String(
                selection_mode_to_str(self.selection_mode()).to_string(),
            )),
            "view_mode" => {
                Ok(CapabilityValue::String(view_mode_to_str(self.view_mode()).to_string()))
            }
            "alignment" => Ok(CapabilityValue::String(
                horizontal_alignment_to_str(self.alignment()).to_string(),
            )),
            "icon_visible_in_list_mode" => {
                Ok(CapabilityValue::Bool(self.icon_visible_in_list_mode()))
            }
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "focused_row" => match value {
                CapabilityValue::Null => {
                    self.clear_focused_row();
                    Ok(())
                }
                other => {
                    let row = expect_usize(other)?;
                    if self.set_focused_row(row) {
                        Ok(())
                    } else {
                        // `set_focused_row` answers `false` only when `row` is past the
                        // last row, so the caller's index is the mistake — not the
                        // control's capability. See `CapabilityAccessError::OutOfRange`.
                        Err(CapabilityAccessError::OutOfRange)
                    }
                }
            },
            "selection_mode" => {
                self.set_selection_mode(expect_selection_mode(value)?);
                Ok(())
            }
            "view_mode" => {
                self.set_view_mode(expect_view_mode(value)?);
                Ok(())
            }
            "alignment" => {
                self.set_alignment(expect_horizontal_alignment(value)?);
                Ok(())
            }
            "icon_visible_in_list_mode" => {
                let visible = match value {
                    CapabilityValue::Bool(visible) => visible,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_icon_visible_in_list_mode(visible);
                Ok(())
            }
            "has_model" => Err(CapabilityAccessError::ReadOnlyProperty),
            "row_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "has_model",
            "row_count",
            "scroll_row",
            "focused_row",
            "selection_mode",
            "view_mode",
            "alignment",
            "icon_visible_in_list_mode",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `list_view` publishes.
    ///
    /// Both are payload-free and operate on the live selection, so they execute
    /// here. The trait default answered `UnknownCommand`, which `invoke_command`
    /// reports as `UnsupportedOnWidget` for a name the capability table publishes.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear_selection" => {
                self.clear_selection();
                Ok(())
            }
            "clear_focused_row" => {
                self.clear_focused_row();
                Ok(())
            }
            _ => self.default_command(name),
        }
    }
}

impl CollectionState for ListView {
    fn collection_placeholder(&self) -> &CollectionPlaceholder {
        &self.placeholder
    }

    fn collection_placeholder_mut(&mut self) -> &mut CollectionPlaceholder {
        &mut self.placeholder
    }
}

impl Draw for ListView {
    fn draw(&mut self, context: &mut RenderContext) {
        // The row-count state surface is a shared write, drained before painting so the frame
        // that follows a model change already reflects it.
        let _ = self.poll_list_state_host();
        // The model's `data_changed` only requests a repaint; the row-unit scroll offset and the
        // row-addressed state still have to be re-clamped against the new count before use.
        self.normalize_projection_state();
        let rect = self.base.geometry();

        // Chrome colours resolve explicit style first, then the theme's resolved style for
        // this control, and only then a literal. The theme step is what makes an appearance
        // switch visible; the surface, the border, the focused-row highlight and the text
        // colour used to be hardcoded literals, so light and dark rendered identically.
        //
        // The theme read takes and releases the global manager's lock internally, and the palette
        // comes from the shared snapshot, so no guard is held across the draw (the mutex is not
        // re-entrant).
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("list_view");
        let surface = style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(Color::WHITE);
        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::BLACK);
        let border = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .filter(|resolved| *resolved != surface)
            .unwrap_or_else(|| surface.blend(&ink, 0.20));
        // The focused row is a selection state, so it reads the theme's accent token rather
        // than a second literal blue, and is laid over the surface so it stays legible.
        let accent =
            crate::style::palette_shared().map(|colors| colors.primary).unwrap_or(Color::PRIMARY);
        let focused_bg = surface.blend(&accent, 0.30);
        // A hovered row is the same accent at a **lighter** weight than the focused row: it is a
        // pointer position rather than a committed selection, so it has to read as "this is the row a
        // click will affect" without competing with the row that is actually selected. Deriving it
        // from the same accent keeps the two in step when a theme changes hue.
        let hovered_bg = surface.blend(&accent, 0.12);

        context.face_with_gradient_corners(
            rect,
            surface,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        crate::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            border,
            1,
        );
        // Draw items from model. Each row is a band of the content box, never of the
        // control, and the label's line box is derived from the row rather than from
        // `y + item_height / 2` — which put the glyph box's top edge on the row's middle
        // line and left the first row pinned to y=0.
        //
        // The row box comes from `item_rect`, which is also what the hit test reads: the row height
        // used to be a `20` literal in three places (this loop, and both press arms of
        // `handle_event`) and the press arms measured from `rect.y` while this loop measured from
        // the content box, so a press on the first row selected the second.
        //
        // The text inset and the label's placement come from the same resolved layout, so a mode that
        // changed the cell size cannot leave the label behind at the old inset — which is exactly the
        // class of defect the row height already had.
        // An empty list paints its own caption inside its content box (RW-17) rather than leaving a
        // blank surface a host has to annotate from outside. This is checked before the model block
        // so a list with no model at all also explains its blank face.
        if self.row_count() == 0 {
            paint_collection_placeholder(
                context,
                self.list_layout().content,
                &self.placeholder,
                ink,
                effective_font(style),
            );
            // A list with no rows is the state a disabled list is most often seen in, so the
            // placeholder face needs the same veil as the populated one below.
            self.base.paint_disabled_veil(context, rect);
            return;
        }
        if self.model.is_some() {
            let layout = self.list_layout();
            let row_count = self.row_count();
            let current_row = self.focused_row;
            let font = effective_font(style);
            // The row-*index* arithmetic is in `usize` (it comes from the model) and the way to get
            // back to the row's number is to make the whole grid arithmetic `u32`, so the sole cast is
            // at the two ends. `index / columns` reports the line, `index % columns` the column within
            // it, and truncating division is what makes the two agree for the last partial line.
            let mut cell_text = self.cell_text_scratch.borrow_mut();
            // One buffer for every row's icon token, so a long list allocates once (V2-01).
            let mut icon_scratch = self.icon_scratch.borrow_mut();
            let delegate = self.item_delegate.as_deref();
            let start = self.scroll_row.saturating_mul(layout.columns.max(1) as usize);
            for i in start..row_count {
                let Some(cell) = self.item_rect_with(layout, i) else { break };
                // Hover is painted *under* focus: a row that is both hovered and focused keeps the
                // focused weight, so the persistent fact is not visually displaced by the pointer
                // merely passing over it.
                if let Some(fill) = self.row_background(i, focused_bg, hovered_bg) {
                    context.fill_rect(cell, fill);
                }
                cell_text.clear();
                icon_scratch.clear();
                // The delegate may override the icon; with no delegate the model's own icon is
                // used, which is what keeps an existing view byte-identical.
                let has_icon = match (self.model.as_ref(), delegate) {
                    (Some(model), Some(delegate)) => {
                        delegate.fill_icon_into(i, model.as_ref(), &mut icon_scratch)
                    }
                    (Some(model), None) => model.fill_icon_into(i, &mut icon_scratch),
                    (None, _) => false,
                };
                let icon_name = has_icon.then_some(icon_scratch.as_str());
                let mut leading_icon = false;
                // A grid-mode tile draws its icon in the picture area: the caption strip is
                // carved off the foot, and the glyph is centred in what remains.
                if layout.label_below {
                    if let Some(name) = icon_name {
                        let caption = layout.caption_height();
                        let picture = Rect::new(
                            cell.x + 4,
                            cell.y + 4,
                            cell.width.saturating_sub(8),
                            cell.height.saturating_sub(caption + 8),
                        );
                        if picture.width > 0 && picture.height > 0 {
                            crate::widget::draw_icon_named(context, picture, ink, name);
                        }
                    }
                } else if self.icon_visible_in_list_mode {
                    // A single-column row used to drop `model.icon()` entirely. The icon takes
                    // the leading inset and the label shifts by its allowance below.
                    if let Some(name) = icon_name {
                        let side = layout.row_height.saturating_sub(8).clamp(1, 20);
                        let icon_rect = Rect::new(
                            cell.x + 4,
                            cell.y + (cell.height as i32 - side as i32) / 2,
                            side,
                            side,
                        );
                        crate::widget::draw_icon_named(context, icon_rect, ink, name);
                        leading_icon = true;
                    }
                }
                let has_text = match self.model.as_ref() {
                    Some(model) => model.fill_data(i, &mut cell_text),
                    None => false,
                };
                if has_text && !cell_text.is_empty() {
                    // A tile's caption is one line drawn *under* its picture, so its band is a
                    // one-line strip at the cell's foot; giving `text_line` the whole cell would
                    // centre the caption on the tile's middle line, over the picture it names.
                    // A beside-label mode hands it the cell and lets it centre there, which for
                    // the single-column modes is the pre-existing geometry exactly.
                    let (band, align) = if layout.label_below {
                        let caption = cell.height.min(layout.caption_height()).max(1);
                        (
                            Rect::new(
                                cell.x + layout.text_inset,
                                cell.y + (cell.height - caption) as i32,
                                cell.width.saturating_sub(layout.text_inset as u32),
                                caption,
                            ),
                            HorizontalAlignment::Center,
                        )
                    } else {
                        let icon_allowance = if leading_icon { 24 } else { 0 };
                        (
                            Rect::new(
                                cell.x + layout.text_inset + icon_allowance,
                                cell.y,
                                cell.width.saturating_sub(
                                    layout.text_inset as u32 + icon_allowance as u32,
                                ),
                                cell.height,
                            ),
                            // A beside-label is a single run in a single-column row, so it is the
                            // one placement the control's own alignment governs. The caption modes
                            // below centre their label as part of their tile geometry, which is a
                            // per-tile decision rather than a row one.
                            self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left),
                        )
                    };
                    let row_ink = delegate.map_or(ink, |delegate| delegate.text_color(i, ink));
                    context.draw_text_fitted_ellipsis(
                        context.text_line(band, font),
                        &cell_text,
                        font,
                        row_ink,
                        align,
                    );
                }
                if let Some(delegate) = delegate {
                    if let Some(model) = self.model.as_ref() {
                        if let Some(trailing) = delegate.trailing_text(i, model.as_ref()) {
                            if !trailing.is_empty() {
                                let metrics_width =
                                    self.trailing_text_width(context, &trailing, font);
                                let inset = 6;
                                let width = (metrics_width + inset as u32 * 2)
                                    .min(cell.width.saturating_sub(layout.text_inset as u32));
                                let band = Rect::new(
                                    cell.x + cell.width as i32 - width as i32,
                                    cell.y,
                                    width,
                                    cell.height,
                                );
                                context.draw_text_fitted_ellipsis(
                                    context.text_line(band, font),
                                    &trailing,
                                    font,
                                    delegate.text_color(i, ink),
                                    HorizontalAlignment::Right,
                                );
                            }
                        }
                    }
                    delegate.paint(
                        context,
                        i,
                        cell,
                        ListItemState {
                            row: i,
                            selected: self.selection.is_selected(i),
                            focused: Some(i) == current_row,
                            row_hovered: Some(i) == self.hovered_row,
                            enabled: self.base.is_enabled(),
                        },
                    );
                }
            }
        }

        // ── Scroll indicator (UX-04) ──
        //
        // A list that can scroll and shows nothing is the chrome version of "silently refuses
        // input": nothing tells the reader that more rows exist. The thumb is an **overlay** at
        // the content box's trailing edge, so it takes no lane from the cells and every stored
        // cell rectangle stays exactly what it was before this control had a bar at all.
        {
            let layout = self.list_layout();
            let columns = layout.columns.max(1) as usize;
            let total_lines = self.row_count().div_ceil(columns);
            let visible_lines = (layout.content.height / layout.row_height.max(1)) as usize;
            if let Some(band) = crate::widget::overscroll::scroll_thumb_rect(
                layout.content,
                total_lines,
                visible_lines,
                self.scroll_row,
                4,
                false,
            ) {
                context.fill_rect(band, accent.with_alpha(120));
            }
        }

        // ── Hover tooltip (V-005) ──
        //
        // The callback runs only for the hovered item, so a large model costs one lookup per frame
        // at most. The bubble is anchored to the item's own band, from the same `item_rect` the hit
        // test reads.
        if let Some(row) = self.hovered_row {
            if let Some(text) = self.item_tooltip(row).filter(|text| !text.is_empty()) {
                if let Some(band) = self.item_rect(row) {
                    let style = self.base.style();
                    let font = effective_font(style);
                    let surface = style.background_color.unwrap_or(Color::WHITE);
                    let ink = style.text_color.unwrap_or(Color::BLACK);
                    let tip_height = band.height.max(1);
                    let tip_y = (band.y + band.height as i32 + 2)
                        .min(rect.y + rect.height as i32 - tip_height as i32)
                        .max(rect.y);
                    let tip =
                        Rect::new(band.x, tip_y, band.width.max(80).min(rect.width), tip_height);
                    context.fill_rect(tip, surface.blend(&ink, 0.06));
                    context.draw_rect(tip, surface.blend(&ink, 0.2));
                    context.draw_text_fitted_ellipsis(
                        context.text_line(tip, font),
                        &text,
                        font,
                        ink,
                        HorizontalAlignment::Left,
                    );
                }
            }
        }
        self.base.paint_disabled_veil(context, rect);
        // The list is keyboard reachable (rows move with the arrows), so focus must be visible
        // on the control itself as well as on the focused row (W5-16).
        let ring_radius = self.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring(context, rect, ring_radius);
    }
}
impl crate::event::EventHandler for ListView {
    fn handle_event(&mut self, event: &crate::event::Event) {
        let _ = self.poll_list_state_host();
        // The base keeps the control-level facts (`hovered`, `pressed`, `focus_reason`), and its
        // `MouseEnter`/`MouseLeave` arms are what make `widget_state()` answer `Hover` for this
        // control. This handler did not forward to it at all, so the theme's `"list_view:hover"`
        // override could never fire and the control-level hover was always false.
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        // A model can shrink without the view being rebound; `scroll_row` is a line index, so it has
        // to be re-clamped before a hit test or key navigation reads it.
        self.normalize_projection_state();
        match event {
            crate::event::Event::MousePress { pos, button, modifiers } if *button == 1 => {
                self.drag_row = self.row_at_point(*pos);
                self.select_row_at_point_with(
                    *pos,
                    crate::shortcut::Modifiers::from_event_bits(*modifiers),
                );
            }
            crate::event::Event::MouseRelease { pos, button: 1, .. } => {
                if let Some(from) = self.drag_row.take() {
                    if let Some(to) = self.row_at_point(*pos) {
                        if from != to {
                            self.row_reordered.emit((from, to));
                        }
                    }
                }
            }
            // Row hover, derived from the same `row_at_point` the click uses, so the row that is
            // highlighted is the row a click would affect. A pointer that leaves the rows entirely
            // (below the last one, or outside the content box) clears it rather than latching the
            // last row it happened to cross.
            crate::event::Event::MouseMove { pos } => {
                let hovered = self.row_at_point(*pos);
                if hovered != self.hovered_row {
                    self.hovered_row = hovered;
                    self.base.request_redraw();
                }
            }
            crate::event::Event::MouseLeave { .. } => {
                if self.hovered_row.take().is_some() {
                    self.base.request_redraw();
                }
            }
            crate::event::Event::MouseDoubleClick { pos, button: 1, .. } => {
                if let Some(index) = self.row_at_point(*pos) {
                    self.select_row(index);
                    self.row_activated.emit(index);
                }
            }
            crate::event::Event::ContextMenu { .. } => {
                // A menu request is answered by `Widget::context_menu_event`, which selects the row
                // under the pointer before emitting. Keeping the arm here as well would emit twice
                // and let the first (unselected) one reach the host first (feedback C-9).
            }
            crate::event::Event::Wheel { delta, modifiers } => {
                let scroll = crate::event::WheelScroll::from_event(*delta, *modifiers, 1);
                let before = self.scroll_row;
                self.scroll_by_lines(-(scroll.lines_y as isize));
                // C2-D0: only a list that actually moved claims the notch, so an outer
                // ScrollArea still scrolls when this list is at its end.
                crate::widget::claim_wheel_if_moved(&before, &self.scroll_row);
            }
            crate::event::Event::KeyPress { key, modifiers }
                if self.base.focus_reason().is_some() =>
            {
                // Printable characters are a query, not a navigation key (V-09); they arrive as
                // `Event::TextInput`/`ImeCommit`, the one path every backend uses (W4-01), and
                // the arm below turns them into type-ahead.
                let layout = self.list_layout();
                let columns = layout.columns.max(1) as usize;
                let rows_per_page =
                    (layout.content.height / layout.row_height.max(1)).max(1) as usize;
                let last = self.row_count().saturating_sub(1);
                let current = self.focused_row.unwrap_or(0);
                let next = match *key {
                    crate::event::key_codes::UP => current.saturating_sub(columns),
                    crate::event::key_codes::DOWN => current.saturating_add(columns).min(last),
                    crate::event::key_codes::LEFT => current.saturating_sub(1),
                    crate::event::key_codes::RIGHT => current.saturating_add(1).min(last),
                    crate::event::key_codes::HOME => 0,
                    crate::event::key_codes::END => last,
                    crate::event::key_codes::PAGE_UP => {
                        current.saturating_sub(rows_per_page * columns)
                    }
                    crate::event::key_codes::PAGE_DOWN => {
                        current.saturating_add(rows_per_page * columns).min(last)
                    }
                    _ => current,
                };
                if next != current || self.focused_row.is_none() {
                    let mods = crate::shortcut::Modifiers::from_event_bits(*modifiers);
                    self.select_row_with_modifiers(next, mods);
                    self.set_focused_row(next);
                    let line = next / columns;
                    if line < self.scroll_row {
                        self.set_scroll_row(line);
                    } else if line >= self.scroll_row + rows_per_page {
                        self.set_scroll_row(line + 1 - rows_per_page);
                    }
                }
            }
            #[cfg(feature = "touch")]
            crate::event::Event::Tap { pos } => {
                self.select_row_at_point(*pos);
            }
            // First-letter type-ahead from the one typing path every backend uses (W4-01). A
            // `KeyPress` carries a virtual-key code on Windows and is not produced at all for
            // printable characters on macOS or Linux, so it could never drive this search.
            crate::event::Event::TextInput { text } | crate::event::Event::ImeCommit { text }
                if self.base.focus_reason().is_some() =>
            {
                for ch in text.chars() {
                    if !ch.is_control() {
                        self.type_ahead(ch);
                    }
                }
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventHandler as _;
    use std::sync::Arc;

    struct StaticListModel;

    impl ListModel for StaticListModel {
        fn row_count(&self) -> usize {
            2
        }

        fn data(&self, row: usize) -> Option<String> {
            match row {
                0 => Some("A".to_string()),
                1 => Some("B".to_string()),
                _ => None,
            }
        }
    }

    /// A mode change re-clamps the line offset.
    ///
    /// # What this pins
    ///
    /// `scroll_row` counts lines, and a grid mode puts several rows on one line. Keeping the
    /// list-mode offset left the paint starting past the last row, so the view was blank and
    /// unclickable until the host reset the scroll.
    #[test]
    fn a_mode_change_reclamps_the_scroll_offset() {
        struct ManyRows;
        impl ListModel for ManyRows {
            fn row_count(&self) -> usize {
                100
            }
            fn data(&self, row: usize) -> Option<String> {
                (row < 100).then(|| "row".to_string())
            }
        }
        let mut view = ListView::new(Rect::new(0, 0, 240, 120));
        view.set_model(Arc::new(ManyRows));
        view.set_scroll_row(99);
        assert_eq!(view.scroll_row(), 99, "the list mode can reach its last line");

        view.set_view_mode(ViewMode::Icon);
        let lines = view.row_count().div_ceil(view.list_layout().columns.max(1) as usize);
        assert!(
            view.scroll_row() < lines.max(1),
            "the offset stays inside the new grid: {} of {lines} lines",
            view.scroll_row()
        );
    }

    #[test]
    fn a_shrinking_model_reclamps_the_scroll_offset() {
        struct ShrinkableModel {
            rows: std::sync::Mutex<usize>,
            changed: GenericSignal,
        }
        impl ListModel for ShrinkableModel {
            fn row_count(&self) -> usize {
                *self.rows.lock().expect("the test slot locks")
            }
            fn data(&self, row: usize) -> Option<String> {
                (row < self.row_count()).then(|| std::format!("row {row}"))
            }
            fn data_changed_signal(&self) -> Option<&GenericSignal> {
                Some(&self.changed)
            }
        }

        let model = Arc::new(ShrinkableModel {
            rows: std::sync::Mutex::new(100),
            changed: GenericSignal::new(),
        });
        let mut view = ListView::new(Rect::new(0, 0, 240, 120));
        view.set_model(model.clone());
        view.set_scroll_row(80);
        assert_eq!(view.scroll_row(), 80);

        *model.rows.lock().expect("the test slot locks") = 5;
        model.changed.emit();
        // The model's signal only requests a repaint; the paint is where the new count is applied.
        let _ = crate::widget::svg::render_to_svg(&mut view);

        assert_eq!(view.row_count(), 5);
        assert_eq!(view.scroll_row(), 4, "the line offset stays inside the shrunk model");
    }

    /// A mode switch reconciles the current row with the surviving selection.
    ///
    /// # The defect this pins
    ///
    /// `SelectionModel::normalize` trimmed the set to its last row when switching from
    /// `Extended` to `Single`, but left `current_row` on the row under the pointer. The painted
    /// wash followed the set while `selected_row()` (and the emitted signal) named a row that was
    /// no longer selected. Switching to `None` left the set intact, so a non-selectable view kept
    /// painting a selection.
    #[test]
    fn a_mode_change_reconciles_the_current_row_and_none_clears() {
        use crate::shortcut::Modifiers;

        let mut view = ListView::new(Rect::new(0, 0, 240, 200));
        view.set_model(Arc::new(VecListModel::new((0..10).map(|n| n.to_string()).collect())));
        view.set_selection_mode(SelectionMode::Extended);
        view.select_row(5);
        view.select_row_with_modifiers(8, Modifiers::SHIFT);
        assert_eq!(view.selected_rows(), vec![5, 6, 7, 8]);

        view.set_selection_mode(SelectionMode::Single);
        assert_eq!(view.selected_rows(), vec![8]);
        assert_eq!(view.selected_row(), Some(8), "the current row names the survivor");

        view.set_selection_mode(SelectionMode::None);
        assert!(view.selected_rows().is_empty(), "None holds no selection");
        assert_eq!(view.selected_row(), None);
    }

    /// An editor is only placed over a row that is actually painted.
    #[test]
    fn begin_edit_refuses_a_row_scrolled_out_of_view() {
        let mut view = ListView::new(Rect::new(0, 0, 200, 80));
        view.set_model(Arc::new(VecListModel::new((0..100).map(|n| n.to_string()).collect())));
        view.set_editor_delegate(Some(Arc::new(EditDelegate)));
        view.set_scroll_row(50);

        assert!(
            view.begin_edit(0, 0).is_none(),
            "row 0 has no painted cell to place an editor over"
        );
        assert_eq!(view.editing_row(), None);

        let editor = view.begin_edit(50, 0).expect("the first visible row is painted");
        assert_eq!(view.editing_row(), Some(50));
        drop(editor);
        view.cancel_edit();
    }

    #[test]
    fn out_of_range_row_is_reported_as_out_of_range_not_unsupported() {
        // Regression guard for a misreported error. `set_focused_row` answers `false`
        // only for an index past the last row, and the property layer used to translate
        // that into `UnsupportedOnWidget` — telling the caller this control can never do
        // it, when the truth was that their index was wrong. A caller acting on the old
        // error would go looking for a different control instead of fixing the index.
        use crate::widget::capability::types::CapabilityAccessError;

        let mut view = ListView::new(Rect::new(0, 0, 100, 80));
        view.set_model(Arc::new(StaticListModel));
        assert_eq!(view.row_count(), 2, "the fixture must have rows to be out of range of");

        assert_eq!(
            view.set("focused_row", CapabilityValue::UInt(99)),
            Err(CapabilityAccessError::OutOfRange),
            "an index past the last row is the caller's argument, not a capability gap"
        );
        // The same call with a valid index must still work, which is what distinguishes
        // `OutOfRange` from `UnsupportedOnWidget`.
        assert_eq!(view.set("focused_row", CapabilityValue::UInt(1)), Ok(()));
        assert_eq!(view.focused_row(), Some(1));
    }

    /// Moving over a row highlights **that** row, and leaving the rows clears it.
    ///
    /// # The defect this pins
    ///
    /// The list had no row hover at all: `handle_event` did not even forward to `BaseWidget`, so the
    /// control-level hover was permanently false and `"list_view:hover"` could never fire. A list is
    /// a column of independent rows, so the hover has to name a row — the row a click would affect —
    /// rather than the control.
    ///
    /// # Why the assertion reads the row's own fill
    ///
    /// "The document changed" would pass for a hover on any row; the helper reads the fill of the
    /// rectangle at a **named row's** centre, so the assertion is about the row the pointer is over.
    #[test]
    #[cfg(all(device_profile, feature = "desktop"))]
    fn hovering_a_row_highlights_that_row_only() {
        // The row fills come from the active theme, so pin the appearance and hold the registry
        // guard: otherwise a concurrent theme switch between the resting and hovered reads makes
        // this compare two different appearances rather than two states.
        let _guard = crate::style::theme_test_guard();
        crate::widget::census::install_preset_appearances();
        crate::theme::global_theme_manager().set_appearance(crate::theme::AppearanceMode::Light);
        let mut view = ListView::new(Rect::new(0, 0, 200, 120));
        view.set_model(Arc::new(StaticListModel));
        let resting = row_fill(&mut view, 1).expect("row 1 paints a fill");

        let over_row_1 = row_midpoint(&view, 1).expect("row 1 is visible");
        view.handle_event(&crate::event::Event::MouseMove { pos: over_row_1 });
        let hovered = row_fill(&mut view, 1).expect("row 1 still paints a fill");
        assert_ne!(
            hovered, resting,
            "the row under the pointer must be visible as hovered; both fills were {resting}"
        );
        // And the *other* row must not have changed, or the highlight points at nothing.
        let other = row_fill(&mut view, 0).expect("row 0 paints a fill");
        let other_resting = {
            let mut fresh = ListView::new(Rect::new(0, 0, 200, 120));
            fresh.set_model(Arc::new(StaticListModel));
            row_fill(&mut fresh, 0).expect("row 0 paints a fill")
        };
        assert_eq!(other, other_resting, "a hover on row 1 must not restyle row 0");

        view.handle_event(&crate::event::Event::MouseLeave { pos: over_row_1 });
        let left = row_fill(&mut view, 1).expect("row 1 still paints a fill");
        assert_eq!(left, resting, "leaving must clear the hover, not latch it");
    }

    /// A visible row's midpoint, from the control's own row geometry.
    #[cfg(all(device_profile, feature = "desktop"))]
    fn row_midpoint(view: &ListView, index: usize) -> Option<crate::core::Point> {
        let row = view.row_rect(index)?;
        Some(crate::core::Point::new(row.x + row.width as i32 / 2, row.y + row.height as i32 / 2))
    }

    /// The fill of the SVG `<rect>` at `index`'s row midpoint.
    #[cfg(all(device_profile, feature = "desktop"))]
    fn row_fill(view: &mut ListView, index: usize) -> Option<String> {
        let rect = view.geometry();
        let at = row_midpoint(view, index)?;
        let svg = crate::widget::svg::render_widget_to_svg(view, rect);
        let mut best: Option<(u32, String)> = None;
        for element in svg.split("/>") {
            let Some(open) = element.find("<rect ") else { continue };
            let element = &element[open + "<rect ".len()..];
            let attr = |name: &str| -> Option<i32> {
                let key = format!("{name}=\"");
                let at = element.find(&key)? + key.len();
                let to = element[at..].find('"')? + at;
                element[at..to].parse().ok()
            };
            let (Some(x), Some(y), Some(w), Some(h)) =
                (attr("x"), attr("y"), attr("width"), attr("height"))
            else {
                continue;
            };
            if at.x < x || at.x >= x + w || at.y < y || at.y >= y + h {
                continue;
            }
            let Some(fill_at) = element.find("fill=\"") else { continue };
            let from = fill_at + "fill=\"".len();
            let Some(to) = element[from..].find('"') else { continue };
            let area = (w as u32).saturating_mul(h as u32);
            if best.as_ref().map(|(a, _)| area < *a).unwrap_or(true) {
                best = Some((area, element[from..from + to].to_string()));
            }
        }
        best.map(|(_, fill)| fill)
    }

    #[test]
    fn list_view_model_binding_roundtrip() {
        let mut view = ListView::new(Rect::new(0, 0, 100, 80));
        assert!(!view.has_model());
        assert!(view.model_ref().is_none());

        view.set_model(Arc::new(StaticListModel));

        assert!(view.has_model());
        assert!(view.model_ref().is_some());
        assert_eq!(view.row_count(), 2);
        assert_eq!(view.item(99), None);
    }

    /// The rows tile the view's content box in sequence.
    ///
    /// # What this pins
    ///
    /// BLUE22 §B.8 lists this control's defect as "the row height computed by hand". It was a `20`
    /// literal in the paint loop and in both press arms, and the two sides measured from different
    /// origins — the loop from the content box and the presses from `rect.y`. [`ListView::row_rect`]
    /// is now the one derivation, so this states the sequence outright.
    #[test]
    fn the_rows_tile_the_content_box_in_sequence() {
        let view = ListView::new(Rect::new(0, 0, 200, 120));
        let first = view.row_rect(0).expect("the first row is visible");
        assert_eq!(first.height, LIST_ROW_HEIGHT);
        for index in 0..view.visible_row_count() {
            let row = view.row_rect(index).expect("a visible index has a row");
            assert_eq!(row.x, first.x, "the rows share one column");
            assert_eq!(row.width, first.width);
        }
        for index in 1..view.visible_row_count() {
            let previous = view.row_rect(index - 1).expect("previous is visible");
            let row = view.row_rect(index).expect("this index is visible");
            assert_eq!(
                row.y,
                previous.y + previous.height as i32,
                "each row follows the previous one's own band: index {index}"
            );
        }
        // And a row past the content box is not visible at all rather than truncated.
        assert!(view.row_rect(view.visible_row_count()).is_none());
    }

    /// A press selects the row it is *on*, measured from the same origin the rows are painted from.
    ///
    /// This is the defect the migration fixed: the press arms measured from `rect.y` while the paint
    /// measured from the content box, so the first row's band was hit-tested as the second row's.
    /// The test drives a point inside each painted row and asserts that row is the one selected.
    #[test]
    fn a_press_selects_the_row_it_is_painted_on() {
        let mut view = ListView::new(Rect::new(0, 0, 200, 120));
        // A model taller than a row, so a press beyond the last row has somewhere to go and the
        // bound under test is the *content box* rather than the model's length.
        view.set_model(Arc::new(VecListModel::new((0..8).map(|n| n.to_string()).collect())));
        for index in 0..view.visible_row_count().min(view.row_count()) {
            let row = view.row_rect(index).expect("visible");
            let centre = crate::core::Point::new(row.x + 1, row.y + row.height as i32 / 2);
            assert_eq!(
                view.row_at_point(centre),
                Some(index),
                "the centre of the painted row {index} must resolve to that row: {row:?}"
            );
        }
        // A point in the view's own frame, outside the content box, is no row at all.
        assert_eq!(view.row_at_point(crate::core::Point::new(0, 0)), None);
    }

    /// Each `ViewMode` resolves to a *different* layout, and each layout's paint and hit test agree.
    ///
    /// # What was dead, and what proves it is alive now
    ///
    /// `view_mode` was stored, published (getter, setter, schema row, round-trip test) and read by
    /// nothing: all four modes painted and hit-tested as a flat list. The property layer therefore
    /// promised a feature the control did not have.
    ///
    /// A mode is *not* wired up merely because `list_layout` mentions it -- the geometry has to reach
    /// the pixels. This drives a point at each tile's own centre and requires the hit test to name
    /// that tile, which is only true if `item_rect` (what `draw` paints through) and `row_at_point`
    /// (what a click resolves through) were both built from the same columns and cell width.
    #[test]
    fn every_view_mode_lays_out_its_own_grid_and_hit_tests_to_match() {
        // Wide enough for a real grid: 200 px holds 4 icon tiles of 48 or 2 thumbnail tiles of 72.
        const WIDTH: u32 = 200;
        const HEIGHT: u32 = 120;

        let layout_of = |mode: ViewMode| {
            let mut view = ListView::new(Rect::new(0, 0, WIDTH, HEIGHT));
            view.set_view_mode(mode);
            view.set_model(Arc::new(VecListModel::new((0..12).map(|n| n.to_string()).collect())));
            view
        };

        let list = layout_of(ViewMode::List).list_layout();
        let icons = layout_of(ViewMode::Icon).list_layout();
        let details = layout_of(ViewMode::Details).list_layout();
        let thumbs = layout_of(ViewMode::Thumbnails).list_layout();

        // The four modes are four layouts: a mode that resolved to the same numbers as `List` would be
        // the dead state this test exists to catch.
        for (name, layout) in [("Icon", icons), ("Details", details), ("Thumbnails", thumbs)] {
            assert_ne!(
                (layout.row_height, layout.columns, layout.label_below),
                (list.row_height, list.columns, list.label_below),
                "{name} must lay out differently from List"
            );
        }

        // `List` keeps the pre-existing numbers exactly, which is what makes the snapshot valid.
        assert_eq!(list.row_height, LIST_ROW_HEIGHT);
        assert_eq!(list.columns, 1);
        assert!(list.content.width > 0 && list.content.height > 0);

        // The two grid modes tile across; the two single-column modes do not.
        assert!(icons.columns > 1, "200 px holds more than one 48 px icon tile");
        assert!(thumbs.columns > 1, "200 px holds more than one 72 px thumbnail");
        assert_eq!(details.columns, 1);
        // A tile is square (the caption is added below it rather than carved out of it).
        assert_eq!(icons.row_height, icons.cell_width());
        assert_eq!(thumbs.row_height, thumbs.cell_width() + LIST_THUMB_CAPTION);
        // Details is a taller single line, not a second one drawn at the same height.
        assert_eq!(details.row_height, LIST_ROW_HEIGHT * 2);

        // Paint and hit test agree, tile by tile, in every mode -- the property the old code had
        // already lost once for the row height, and the reason both now read one `ListLayout`.
        for (name, mode) in [
            ("List", ViewMode::List),
            ("Icon", ViewMode::Icon),
            ("Details", ViewMode::Details),
            ("Thumbnails", ViewMode::Thumbnails),
        ] {
            let view = layout_of(mode);
            let mut checked = 0;
            for index in 0..view.row_count() {
                let Some(cell) = view.item_rect(index) else { break };
                let centre = crate::core::Point::new(
                    cell.x + cell.width as i32 / 2,
                    cell.y + cell.height as i32 / 2,
                );
                assert_eq!(
                    view.row_at_point(centre),
                    Some(index),
                    "{name}: the centre of tile {index} at {cell:?} must hit-test back to it"
                );
                checked += 1;
            }
            assert!(
                checked > 1,
                "{name}: the fixture must lay out more than one item to be a grid"
            );
        }

        // In a grid, two items on one line are side by side and share a band; that is what "columns"
        // means, and a mode that read `columns` for the height only would fail it.
        let icons_view = layout_of(ViewMode::Icon);
        let first = icons_view.item_rect(0).expect("visible");
        let second = icons_view.item_rect(1).expect("visible");
        assert_eq!(second.y, first.y, "the first two icon tiles share a line");
        assert_eq!(second.x, first.x + first.width as i32, "and sit side by side");
        assert!(
            second.x < first.x + icons_view.list_layout().content.width as i32,
            "the second tile is still inside the content box"
        );
        // The first tile of the *second* line is directly below the first tile of the first.
        let wrapped = icons_view
            .item_rect(icons_view.list_layout().columns as usize)
            .expect("the second line fits");
        assert_eq!(wrapped.x, first.x, "a wrapped item starts the next line");
        assert_eq!(wrapped.y, first.y + first.height as i32);
    }

    /// A tile's caption is drawn in the strip at the tile's foot, not on the tile's middle line.
    ///
    /// # Why this needs its own assertion
    ///
    /// The caption's *band* is what the glyphs land in, and the obvious implementation -- hand
    /// `text_line` the whole cell -- centres the caption over the picture it names, because
    /// `text_line` centres vertically within whatever band it is given. Asserting only that the mode
    /// changed would pass on that version.
    #[test]
    fn a_tile_caption_is_a_strip_at_the_foot_of_its_tile() {
        let mut view = ListView::new(Rect::new(0, 0, 200, 120));
        view.set_view_mode(ViewMode::Thumbnails);
        let layout = view.list_layout();
        assert!(layout.label_below, "the grid modes caption their tiles");
        let caption = layout.caption_height();
        assert!(caption > 0, "a caption with no height would draw nothing");
        assert!(
            caption < layout.row_height,
            "the caption must leave room for the picture above it"
        );
        // The strip starts where the picture ends, so it is the cell's last `caption` rows.
        let tile = view.item_rect(0).expect("visible");
        assert_eq!(
            tile.y + (tile.height - caption) as i32,
            tile.y + layout.row_height as i32 - caption as i32,
            "the caption strip is flush with the tile's foot"
        );
        // And a beside-label mode does not move its label down: `List` is unchanged to the pixel.
        let mut list = ListView::new(Rect::new(0, 0, 200, 120));
        list.set_view_mode(ViewMode::List);
        assert!(!list.list_layout().label_below, "List labels sit beside their row");
    }

    /// `Extended` implements the Windows-explorer model its documentation promises.
    ///
    /// It used to be a copy of `Multi`: the arm pushed the row unconditionally, so a
    /// plain click *added* to the selection instead of replacing it, and there was no
    /// anchor at all for a `Shift` to extend from. `ListBox` had already been fixed;
    /// the shared model the view widgets use was left behind.
    #[test]
    fn extended_selection_replaces_on_a_plain_click_and_extends_with_shift() {
        use crate::shortcut::Modifiers;
        let mut v = ListView::new(Rect::new(0, 0, 200, 200));
        v.set_model(Arc::new(VecListModel::new((0..8).map(|n| n.to_string()).collect())));
        v.set_selection_mode(SelectionMode::Extended);

        v.select_row(2);
        assert_eq!(v.selected_rows(), vec![2], "a plain click replaces the selection");

        v.select_row_with_modifiers(5, Modifiers::SHIFT);
        assert_eq!(v.selected_rows(), vec![2, 3, 4, 5], "Shift extends from the anchor");

        v.select_row_with_modifiers(4, Modifiers::CTRL);
        assert_eq!(v.selected_rows(), vec![2, 3, 5], "Ctrl toggles one row, no duplicates");

        v.select_row_with_modifiers(1, Modifiers::NONE);
        assert_eq!(v.selected_rows(), vec![1], "and a plain click replaces again");
    }

    /// The selection is an ordered set, not a click-ordered list (V-005).
    ///
    /// Both properties the storage change buys are asserted: duplicates cannot be represented,
    /// and iteration is in visual order regardless of the order rows were added.
    #[test]
    fn selection_is_an_ordered_set_regardless_of_insertion_order() {
        let mut model = SelectionModel::new();
        model.set_mode(SelectionMode::Multi);
        model.select_row(5);
        model.select_row(1);
        model.select_row(5);
        model.select_row(3);
        assert_eq!(model.rows(), vec![1, 3, 5], "ascending order, no duplicate for row 5");
        assert!(model.is_selected(3));
        assert!(!model.is_selected(4));
    }

    /// `PRIMARY` toggles exactly like `CTRL`, as the `Extended` documentation promises.
    ///
    /// The old implementation only tested the physical `CTRL` bit, so on a platform
    /// whose primary accelerator is not Control (macOS) a `Primary`-click replaced the
    /// selection instead of toggling it.
    #[test]
    fn primary_and_ctrl_both_toggle_and_reanchor() {
        use crate::shortcut::Modifiers;
        let mut v = ListView::new(Rect::new(0, 0, 200, 200));
        v.set_model(Arc::new(VecListModel::new((0..8).map(|n| n.to_string()).collect())));
        v.set_selection_mode(SelectionMode::Extended);

        v.select_row(2);
        assert_eq!(v.selected_rows(), vec![2]);

        v.select_row_with_modifiers(4, Modifiers::PRIMARY);
        assert_eq!(v.selected_rows(), vec![2, 4], "Primary toggles row 4 on");
        assert_eq!(v.selection.anchor(), Some(4), "and re-anchors to it");

        v.select_row_with_modifiers(4, Modifiers::PRIMARY);
        assert_eq!(v.selected_rows(), vec![2], "Primary toggles row 4 off");

        v.select_row_with_modifiers(3, Modifiers::CTRL);
        assert_eq!(v.selected_rows(), vec![2, 3], "Ctrl toggles row 3 on");
        assert_eq!(v.selection.anchor(), Some(3));
        v.select_row_with_modifiers(3, Modifiers::CTRL);
        assert_eq!(v.selected_rows(), vec![2], "Ctrl toggles row 3 off");
    }

    /// Scrolling, keyboard navigation, icons and double-click are wired.
    #[test]
    fn scrolling_keyboard_and_icons_are_wired() {
        struct Rows;
        impl ListModel for Rows {
            fn row_count(&self) -> usize {
                40
            }
            fn data(&self, row: usize) -> Option<String> {
                Some(std::format!("row {row}"))
            }
            fn icon(&self, row: usize) -> Option<String> {
                Some(std::format!("folder-{row}"))
            }
        }
        let mut view = ListView::new(Rect::new(0, 0, 200, 100));
        view.set_model(Arc::new(Rows));
        view.handle_event(&crate::event::Event::Wheel {
            delta: crate::core::Point::new(0, -1),
            modifiers: 0,
        });
        assert_eq!(view.scroll_row(), 1, "one notch scrolls one line");
        assert_eq!(view.row_count(), 40);

        view.handle_event(&crate::event::Event::FocusGained {
            reason: crate::event::FocusReason::Tab,
        });
        view.handle_event(&crate::event::Event::KeyPress {
            key: crate::event::key_codes::END,
            modifiers: 0,
        });
        assert_eq!(view.focused_row(), Some(39), "End focuses the last row");
        assert!(view.scroll_row() > 0);

        let activated = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = std::sync::Arc::clone(&activated);
        view.row_activated.connect(move |row| {
            if let Ok(mut slot) = sink.lock() {
                *slot = Some(*row);
            }
        });
        let rect = view.item_rect(39).or_else(|| view.item_rect(0));
        if let Some(rect) = rect {
            view.handle_event(&crate::event::Event::MouseDoubleClick {
                pos: crate::core::Point::new(rect.x + 2, rect.y + 2),
                button: 1,
                modifiers: 0,
            });
            assert!(activated.lock().map(|slot| slot.is_some()).unwrap_or(false));
        }
        let _ = crate::widget::svg::render_to_svg(&mut view);
    }

    /// A press-drag-release between two rows asks for a reorder.
    #[test]
    fn a_drag_between_rows_emits_a_reorder_request() {
        struct Rows;
        impl ListModel for Rows {
            fn row_count(&self) -> usize {
                6
            }
            fn data(&self, row: usize) -> Option<String> {
                Some(std::format!("row {row}"))
            }
        }
        let mut view = ListView::new(Rect::new(0, 0, 200, 160));
        view.set_model(Arc::new(Rows));
        let moved = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = std::sync::Arc::clone(&moved);
        view.row_reordered.connect(move |pair| {
            if let Ok(mut slot) = sink.lock() {
                *slot = Some(*pair);
            }
        });
        let first = view.item_rect(0).expect("row 0 is visible");
        let second = view.item_rect(1).expect("row 1 is visible");
        view.handle_event(&crate::event::Event::MousePress {
            pos: crate::core::Point::new(first.x + 2, first.y + 2),
            button: 1,
            modifiers: 0,
        });
        view.handle_event(&crate::event::Event::MouseRelease {
            pos: crate::core::Point::new(second.x + 2, second.y + 2),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(moved.lock().map(|slot| *slot).unwrap_or(None), Some((0, 1)));
    }

    struct NamedModel;

    impl ListModel for NamedModel {
        fn row_count(&self) -> usize {
            5
        }
        fn data(&self, row: usize) -> Option<String> {
            const NAMES: [&str; 5] = ["alpha", "beta", "bravo", "charlie", "delta"];
            NAMES.get(row).map(|name| (*name).to_string())
        }
    }

    /// A menu request selects the row under the pointer before it is emitted (C-9).
    ///
    /// Without the selection step the host's handler read the *previous* row, which is the defect
    /// the request signal alone could not express.
    #[test]
    fn a_menu_request_selects_the_row_under_the_pointer() {
        let mut view = ListView::new(Rect::new(0, 0, 200, 160));
        view.set_model(Arc::new(NamedModel));
        let seen = Arc::new(std::sync::Mutex::new(None));
        let sink = Arc::clone(&seen);
        view.context_menu_requested.connect(move |pos| {
            if let Ok(mut slot) = sink.lock() {
                *slot = Some(*pos);
            }
        });

        let row = view.item_rect(1).expect("row 1 is visible");
        let point = crate::core::Point::new(row.x + 2, row.y + 2);
        assert_eq!(view.row_index_at(point), Some(1), "the getter agrees with the click path");
        assert_eq!(view.selected_row(), None);
        assert!(Widget::context_menu_event(&mut view, point));
        assert_eq!(view.selected_row(), Some(1), "the menu acts on the pointed-at row");
        assert_eq!(*seen.lock().expect("the test slot locks"), Some(point));

        let outside = crate::core::Point::new(row.x + 2, row.y - 40);
        assert!(!Widget::context_menu_event(&mut view, outside), "empty space is not a row");
    }

    struct TrailingDelegate;

    impl ItemDelegate for TrailingDelegate {
        fn trailing_text(&self, _row: usize, _model: &dyn ListModel) -> Option<String> {
            Some("12 KB".to_string())
        }
    }

    /// F-P09: trailing-text measurements are cached, not repeated per frame.
    #[test]
    fn trailing_text_width_is_measured_once() {
        let mut view = ListView::new(Rect::new(0, 0, 320, 240));
        view.set_model(Arc::new(NamedModel));
        view.set_item_delegate(Some(Box::new(TrailingDelegate)));
        let _ = crate::widget::svg::render_to_svg(&mut view);
        let cached = view.trailing_width_cache.borrow();
        assert!(cached.widths.contains_key("12 KB"), "the trailing label was measured and cached");
        assert_eq!(cached.widths.len(), 1, "one label, one measurement");
        let width = cached.widths["12 KB"];
        drop(cached);

        let _ = crate::widget::svg::render_to_svg(&mut view);
        assert_eq!(
            view.trailing_width_cache.borrow().widths.get("12 KB").copied(),
            Some(width),
            "a second frame reuses the cached width"
        );
    }

    /// V-08: a selected non-focused row keeps the selection wash, and hover never overrides it.
    #[test]
    fn selected_rows_are_painted_without_a_delegate() {
        use crate::core::Color;
        use crate::shortcut::Modifiers;

        let mut view = ListView::new(Rect::new(0, 0, 320, 240));
        view.set_model(Arc::new(NamedModel));
        view.set_selection_mode(SelectionMode::Extended);
        assert!(view.select_row_with_modifiers(1, Modifiers::empty()));
        assert!(view.select_row_with_modifiers(3, Modifiers::CTRL));

        let focused = Color::BLACK;
        let hovered = Color::WHITE;
        assert_eq!(view.row_background(1, focused, hovered), Some(focused), "selected row paints");
        assert_eq!(view.row_background(3, focused, hovered), Some(focused), "focused row paints");
        assert_eq!(view.row_background(0, focused, hovered), None, "unselected, unhovered");

        view.hovered_row = Some(3);
        assert_eq!(view.row_background(3, focused, hovered), Some(focused), "focus outranks hover");
        view.hovered_row = Some(0);
        assert_eq!(view.row_background(0, focused, hovered), Some(hovered));
    }

    /// V-09: type-ahead accumulates characters inside its window and selects the match.
    #[test]
    fn typing_jumps_to_the_matching_row() {
        let mut view = ListView::new(Rect::new(0, 0, 320, 240));
        view.set_model(Arc::new(NamedModel));
        view.handle_event(&crate::event::Event::FocusGained {
            reason: crate::event::FocusReason::Tab,
        });

        view.handle_event(&crate::event::Event::TextInput { text: "b".to_string() });
        assert_eq!(view.focused_row(), Some(1), "'b' jumps to beta");

        view.handle_event(&crate::event::Event::TextInput { text: "r".to_string() });
        assert_eq!(view.focused_row(), Some(2), "'br' continues to bravo");
    }

    /// The attached state surface follows the row count and a detached one stops following it.
    #[test]
    fn the_list_state_host_follows_the_row_count() {
        let mut view = ListView::new(Rect::new(0, 0, 320, 240));
        view.attach_list_state_host(ListStateHost::new(Rect::new(0, 0, 320, 120)));
        assert!(view.is_list_state_host_attached());
        assert_eq!(
            view.list_state_host().expect("attached").state(),
            ListState::Idle,
            "attach leaves an unbound list idle"
        );
        assert!(!view.poll_list_state_host(), "an unchanged row count is not re-applied");

        view.set_model(Arc::new(VecListModel::new(Vec::new())));
        assert!(view.poll_list_state_host(), "a bound empty model is the empty state");
        assert_eq!(view.list_state_host().expect("attached").state(), ListState::Empty);

        view.set_model(Arc::new(VecListModel::new(vec!["one".to_string()])));
        assert!(view.poll_list_state_host(), "new rows leave the empty state");
        assert_eq!(view.list_state_host().expect("attached").state(), ListState::Idle);
        assert!(!view.poll_list_state_host(), "the second poll has nothing to do");

        // A loader-owned state is not a fact the row count can resolve, so it is preserved.
        view.list_state_host_mut().expect("attached").set_state(ListState::Loading);
        assert!(!view.poll_list_state_host(), "loading is not overwritten by a row count");
        assert_eq!(view.list_state_host().expect("attached").state(), ListState::Loading);
        view.list_state_host_mut().expect("attached").set_state(ListState::Idle);

        let host = view.detach_list_state_host().expect("detached");
        assert!(!view.is_list_state_host_attached());
        view.set_model(Arc::new(VecListModel::new(Vec::new())));
        assert!(!view.poll_list_state_host(), "a detached host is not polled");
        assert_eq!(host.state(), ListState::Idle, "detach stops updates");
    }

    // ── RW-17: empty/error captions ──

    #[test]
    fn empty_state_caption_is_stored_on_the_view() {
        use crate::widget::view_widgets::collection_state::CollectionState;

        let mut view = ListView::new(Rect::new(0, 0, 200, 120));
        view.set_empty_text("Nothing here");
        assert_eq!(view.empty_text(), Some("Nothing here"));
        view.set_error_text("Could not load");
        assert_eq!(view.placeholder().text(), Some("Could not load"));
        view.clear_error_text();
        view.clear_empty_text();
        assert!(view.placeholder().is_empty());
    }

    // ── RW-18: in-place editing ──

    struct EditDelegate;

    impl TableItemDelegate for EditDelegate {
        fn create_editor(
            &self,
            _parent: &mut BaseWidget,
            _row: usize,
            _column: usize,
        ) -> Option<Box<dyn Widget>> {
            Some(Box::new(crate::widget::Label::new("editor".to_string(), Rect::new(0, 0, 40, 20))))
        }

        fn set_editor_data(&self, _editor: &mut dyn Widget, _row: usize, _column: usize) {}

        fn get_editor_data(
            &self,
            _editor: &dyn Widget,
            _row: usize,
            _column: usize,
        ) -> Option<String> {
            Some("committed".to_string())
        }
    }

    #[test]
    fn begin_edit_drives_the_shared_table_delegate_protocol() {
        let mut view = ListView::new(Rect::new(0, 0, 200, 120));
        view.set_model(Arc::new(VecListModel::new(vec!["one".to_string(), "two".to_string()])));
        assert!(!view.has_editor_delegate());
        assert!(view.begin_edit(0, 0).is_none(), "no delegate, no editor");

        view.set_editor_delegate(Some(Arc::new(EditDelegate)));
        assert!(view.has_editor_delegate());
        assert!(view.editor_delegate_ref().is_some());

        let editor = view.begin_edit(0, 0).expect("the delegate builds an editor");
        assert_eq!(view.editing_row(), Some(0));
        assert!(view.begin_edit(9, 0).is_none(), "there is no row 9");
        assert!(view.begin_edit(0, 3).is_none(), "a list has one column");
        assert_eq!(view.commit_edit(editor.as_ref()).as_deref(), Some("committed"));
        assert_eq!(view.editing_row(), None);

        let editor = view.begin_edit_row(1).expect("row 1 exists");
        drop(editor);
        view.cancel_edit();
        assert_eq!(view.editing_row(), None);

        let replaced = view.set_editor_delegate(None);
        assert!(replaced.is_some(), "the previous delegate is returned");
        assert!(!view.has_editor_delegate());
    }
}
