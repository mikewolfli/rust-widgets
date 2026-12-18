// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! TreeTable widget combining hierarchical rows with table columns.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::core::{Color, HorizontalAlignment, Point, Rect};
use crate::event::Event;
use crate::render::RenderContext;
use crate::signal::{ConnectionScope, GenericSignal, Signal1};
use crate::widget::capability::coercion::{expect_bool, expect_usize};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::companions::ListStateHost;
use crate::widget::metrics::effective_font;
use crate::widget::view_widgets::table_widget::ItemDelegate;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};

/// Hierarchical model abstraction for TreeTable.
pub trait TreeTableModel: Send + Sync {
    /// Returns number of root nodes.
    fn root_count(&self) -> usize;
    /// Returns number of children for node path.
    fn child_count(&self, path: &[usize]) -> usize;
    /// Returns total visible columns.
    fn column_count(&self) -> usize;
    /// Returns cell text for node path and column.
    fn data(&self, path: &[usize], column: usize) -> Option<String>;
    /// The heading a column is painted with, if the model names its columns.
    fn column_name(&self, column: usize) -> Option<&str> {
        let _ = column;
        None
    }
    /// The value a sibling sort compares for `path`/`column`.
    ///
    /// Defaults to [`Self::data`], so an existing model sorts by its painted text. A model that
    /// wants a dedicated ordering key (a date, a numeric id, a rank) can return it without changing
    /// what the cell paints.
    fn sort_key(&self, path: &[usize], column: usize) -> Option<String> {
        self.data(path, column)
    }
    /// Writes the cell text into `out`, returning whether the cell exists.
    ///
    /// The default implementation delegates to [`Self::data`], so existing models keep working.
    /// A model that can format directly should override this: the paint path asks for one cell
    /// per visible row per column per frame, and `data`'s owned `String` is a heap allocation for
    /// every one of them (the same reason `TableModel::fill_data` exists).
    fn fill_data(&self, path: &[usize], column: usize, out: &mut String) -> bool {
        match self.data(path, column) {
            Some(text) => {
                out.push_str(&text);
                true
            }
            None => false,
        }
    }
    /// Optional signal emitted when model projection changes.
    fn data_changed_signal(&self) -> Option<&GenericSignal> {
        None
    }

    /// Whether more children can be fetched below `path`.
    ///
    /// `child_count` describes what the model already knows; a lazily loaded model uses this to
    /// answer "there may be more here". The default is `false`, which is the honest answer for an
    /// eager in-memory model and leaves existing models unchanged.
    fn can_fetch_more(&self, path: &[usize]) -> bool {
        let _ = path;
        false
    }

    /// Asks the model to load more children below `path`, returning whether its child count grew.
    ///
    /// **Synchronous and host-driven.** The crate does not own an async runtime, a thread pool or
    /// a timer: this hook is called on the UI thread by
    /// [`TreeTable::fetch_more`](super::tree_table::TreeTable::fetch_more), and a model that
    /// cannot answer immediately returns `false` and later raises its `data_changed` signal when
    /// the work completes. `&self` rather than `&mut self` is deliberate: the control holds the
    /// model in an `Arc<dyn TreeTableModel>`, so a model that mutates must own its storage behind
    /// interior mutability (a `Mutex` or an atomic) — exactly the shape a host's background
    /// loader already has.
    fn fetch_more(&self, path: &[usize]) -> bool {
        let _ = path;
        false
    }

    /// The icon token painted before `path`'s label in the tree column (RW-10).
    ///
    /// Path-addressed rather than index-addressed because [`TreeTableModel`] addresses nodes by
    /// their full path — the same address [`Self::data`] and [`Self::child_count`] use. The
    /// default answers `None`, leaving a text-only model unchanged.
    fn node_icon(&self, path: &[usize]) -> Option<&str> {
        let _ = path;
        None
    }
}

/// A single-column, flat model used by [`TreeTable::set_rows`].
///
/// Every row is a root with no children, which is the honest shape for "here are some
/// lines": a caller that has a tree supplies its own [`TreeTableModel`].
struct FlatTreeTableModel {
    rows: Vec<String>,
}

impl TreeTableModel for FlatTreeTableModel {
    fn root_count(&self) -> usize {
        self.rows.len()
    }

    fn child_count(&self, _path: &[usize]) -> usize {
        0
    }

    fn column_count(&self) -> usize {
        1
    }

    fn data(&self, path: &[usize], column: usize) -> Option<String> {
        if column != 0 {
            return None;
        }
        path.first().and_then(|&index| self.rows.get(index)).cloned()
    }

    fn fill_data(&self, path: &[usize], column: usize, out: &mut String) -> bool {
        if column != 0 {
            return false;
        }
        let Some(row) = path.first().and_then(|&index| self.rows.get(index)) else {
            return false;
        };
        out.push_str(row);
        true
    }
}

/// How sibling sort keys are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TreeTableSortRole {
    /// Text order, case-folded unless `case_sensitive` is on.
    #[default]
    Text,
    /// Numeric order when both sides parse as a number, text order otherwise.
    Number,
}

/// How much of the tree a projection materialises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TreeTableProjectionStrategy {
    /// Only the rows around the viewport (the default).
    #[default]
    Windowed,
    /// Every visible row, however long the tree.
    Eager,
}

fn projection_strategy_to_str(strategy: TreeTableProjectionStrategy) -> &'static str {
    match strategy {
        TreeTableProjectionStrategy::Windowed => "windowed",
        TreeTableProjectionStrategy::Eager => "eager",
    }
}

fn expect_projection_strategy(
    value: CapabilityValue,
) -> Result<TreeTableProjectionStrategy, CapabilityAccessError> {
    match value {
        CapabilityValue::String(token) => match token.as_str() {
            "windowed" => Ok(TreeTableProjectionStrategy::Windowed),
            "eager" => Ok(TreeTableProjectionStrategy::Eager),
            _ => Err(CapabilityAccessError::TypeMismatch),
        },
        _ => Err(CapabilityAccessError::TypeMismatch),
    }
}

/// A normalised sibling sort key, cached for the life of one sort generation.
type SortKey = (String, Option<f64>);

fn normalise_sort_key(text: &str, role: TreeTableSortRole, case_sensitive: bool) -> SortKey {
    let trimmed = text.trim();
    let text = if case_sensitive { trimmed.to_string() } else { trimmed.to_lowercase() };
    let number = match role {
        TreeTableSortRole::Number => trimmed.parse::<f64>().ok(),
        TreeTableSortRole::Text => None,
    };
    (text, number)
}

fn compare_sort_keys(left: &SortKey, right: &SortKey) -> core::cmp::Ordering {
    if let (Some(left), Some(right)) = (left.1, right.1) {
        if let Some(order) = left.partial_cmp(&right) {
            return order;
        }
    }
    left.0.cmp(&right.0)
}

fn tree_table_sort_role_to_str(role: TreeTableSortRole) -> &'static str {
    match role {
        TreeTableSortRole::Text => "text",
        TreeTableSortRole::Number => "number",
    }
}

fn expect_tree_table_sort_role(
    value: CapabilityValue,
) -> Result<TreeTableSortRole, CapabilityAccessError> {
    match value {
        CapabilityValue::String(token) => match token.as_str() {
            "text" => Ok(TreeTableSortRole::Text),
            "number" => Ok(TreeTableSortRole::Number),
            _ => Err(CapabilityAccessError::TypeMismatch),
        },
        _ => Err(CapabilityAccessError::TypeMismatch),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct VisibleRow {
    path: Vec<usize>,
    depth: usize,
}

/// Resolves a companion's column token to this table's column index (W5-11b).
///
/// A chooser and a summary row both speak the persisted `ColumnSpec` token, whose first field is
/// the title. The exact title is tried first, then the token is parsed so a token written with a
/// different width or capability still finds its column. A token this table does not know answers
/// `None` rather than being guessed at.
fn resolve_column_token(token: &str, titles: &HashMap<String, usize>) -> Option<usize> {
    if let Some(column) = titles.get(token) {
        return Some(*column);
    }
    let spec = crate::widget::view_widgets::data_grid::ColumnSpec::from_token(token)?;
    titles.get(&spec.title).copied()
}

/// The stable crumb id a model path is published under (W5-11c).
///
/// A visible row index renumbers whenever a branch opens or closes, so the path itself is the id.
fn path_prefix_id(path: &[usize]) -> String {
    path.iter().map(usize::to_string).collect::<Vec<_>>().join("/")
}

/// Parses a crumb id back into the model path it names (W5-11c).
fn parse_path_id(id: &str) -> Option<Vec<usize>> {
    id.split('/').map(|part| part.parse::<usize>().ok()).collect()
}

/// TreeTable control with expand/collapse and flattened visible projection.
pub struct TreeTable {
    base: BaseWidget,
    model: Option<Arc<dyn TreeTableModel>>,
    model_connection_scope: ConnectionScope,
    expanded_paths: HashSet<Vec<usize>>,
    visible_rows: Vec<VisibleRow>,
    /// The first-column labels of the visible rows, kept in step with the projection.
    search_rows: Vec<String>,
    row_height: u32,
    column_width: u32,
    /// Per-column width overrides (V-13). `column_width` stays the fallback/default.
    column_widths: Vec<u32>,
    /// Bumped by every width change, so the prefix table below can be reused.
    column_geometry_revision: u32,
    /// `(revision, column_count, prefix_sum)` for [`Self::prefix_width`] (T3-29).
    ///
    /// `column_span_ltr` runs per cell per frame and summed `0..column` each time, which made a
    /// paint O(rows × columns²). `grid_table` already keys its run cache on the same inputs;
    /// this is that cache for the tree table.
    column_prefix_cache: std::cell::RefCell<Option<(u32, usize, Vec<i32>)>>,
    selected_row: Option<usize>,
    /// The row the pointer is currently over, or `None` when it is between/outside the rows.
    ///
    /// Filled by `MouseMove` through the same [`Self::row_at`] the clicks use, so the highlighted
    /// row is the row a click would affect.
    hovered_row: Option<usize>,
    /// Emits visible row count changes.
    pub projection_changed: Signal1<usize>,
    /// Emits selected visible row index changes.
    pub selection_changed: Signal1<Option<usize>>,
    /// The attached [`crate::widget::companions::TreeFindBar`] binding, when one was attached
    /// (W5-09).
    tree_find_bar: Option<TreeFindBarBinding>,
    /// The attached [`crate::widget::companions::HeaderMenu`] binding, when one was attached
    /// (W5-11b): sort and hide requests are queued and drained by `poll_header_menu`.
    header_menu: Option<HeaderMenuBinding>,
    /// Emitted when a row's expansion changes: `(path, expanded)`.
    pub expansion_changed: Signal1<(Vec<usize>, bool)>,
    /// First visible row.
    scroll_row: usize,
    /// Pointer position of the last touch pan move (W25-43).
    drag_last: Option<Point>,
    /// Indent per depth level, in pixels.
    indent: u32,
    /// Whether a column-title row is painted above the data.
    show_header: bool,
    /// The column whose sibling order is sorted, if any.
    sort_column: Option<usize>,
    /// Whether the sort is descending.
    sort_descending: bool,
    /// Emitted when the header is clicked and the sort changed: `(column, descending)`.
    pub sort_changed: Signal1<(usize, bool)>,
    /// Emitted when the context menu is requested at a point.
    pub context_menu_requested: Signal1<Point>,
    /// Whether the projection materializes only the rows around the viewport.
    windowed_projection: bool,
    /// Rows materialized past the viewport in windowed mode.
    window_overscan: usize,
    /// Whether the last projection stopped before the end of the tree.
    projection_truncated: bool,
    /// How sibling sort keys are compared.
    sort_role: TreeTableSortRole,
    /// Whether text sort keys are compared case-sensitively.
    case_sensitive: bool,
    /// Sort keys cached for the current sort column/role/case while the data generation holds.
    sort_key_cache: HashMap<Vec<usize>, SortKey>,
    /// The data generation `sort_key_cache` was populated from.
    sort_key_generation: u64,
    /// Advanced by the model's `data_changed` signal.
    data_generation: Arc<AtomicU64>,
    /// Whether a double-click on a branch expands or collapses it.
    expands_on_double_click: bool,
    /// Whether the middle button still toggles a branch.
    middle_click_expands: bool,
    /// Labels supplied through [`TreeTable::set_header_labels`].
    header_labels: Vec<String>,
    /// Emitted with the visible row a double-click activated.
    row_activated: Signal1<usize>,
    /// Whether expanding a branch asks the model for more children.
    ///
    /// Off by default, so an eager model keeps the historical expand-and-show behaviour. A host
    /// that binds a lazy model sets this and implements
    /// [`TreeTableModel::can_fetch_more`]/[`TreeTableModel::fetch_more`].
    lazy_loading: bool,
    /// Whether the loading placeholder row is painted.
    ///
    /// `fetch_more` maintains it, but it is also settable so a host that completes a fetch on its
    /// own thread can keep the placeholder up until it raises `data_changed`.
    loading_indicator_visible: bool,
    /// Advisory ceiling, in milliseconds, for a host-driven fetch.
    ///
    /// The control never starts a timer (there is no async runtime here), so this value is
    /// published for the host's loader: a loader that exceeds it should report failure through
    /// [`TreeTable::finish_fetch`] rather than leaving the placeholder up forever.
    fetch_timeout_ms: u32,
    /// Paths whose children are currently being fetched.
    loading_paths: Vec<Vec<usize>>,
    /// Emitted when [`TreeTable::fetch_more`] asks the model for `path`.
    pub fetch_started: Signal1<Vec<usize>>,
    /// Emitted when the model answers a fetch: the path and whether children were found.
    pub fetch_finished: Signal1<(Vec<usize>, bool)>,
    /// Per-column cell alignment (V-001); an absent entry means `Left`.
    column_alignments: HashMap<usize, HorizontalAlignment>,
    /// The first scrolling column after the frozen tree column (V-006).
    scroll_column: usize,
    /// Expansion snapshot replayed after a model reset (V-004).
    saved_expansion: Vec<Vec<usize>>,
    /// Optional display/editor delegate (RW-18), shared with `TableWidget`'s protocol.
    delegate: Option<Arc<dyn ItemDelegate>>,
    /// The `(visible row, column)` an in-place edit is open on, if any (RW-18).
    editing: Option<(usize, usize)>,
    /// The cell-text buffer the paint loop fills per cell.
    ///
    /// Reused across rows and frames: a fresh `String` per paint allocated on the first cell it
    /// wrote, which is exactly the steady-state cost this buffer removes.
    cell_text_scratch: std::cell::RefCell<String>,
    /// The empty/error caption this table paints when it has no rows (UX-03).
    placeholder: crate::widget::view_widgets::CollectionPlaceholder,
    /// Columns excluded from the painted order (W5-11a).
    ///
    /// A hidden column keeps its absolute index and paints zero width, which is the contract
    /// `VirtualTable` publishes: the accessors and the hit test speak absolute indices, and only
    /// the painted slot collapses.
    hidden_columns: BTreeSet<usize>,
    /// The attached column chooser binding, when one was attached (W5-11b).
    column_chooser: Option<ColumnChooserBinding>,
    /// The attached count strip, when one was attached (W5-11b).
    grid_status_bar: Option<GridStatusBarBinding>,
    /// The attached aggregate row, when one was attached (W5-11b).
    summary_row: Option<SummaryRowBinding>,
    /// The attached breadcrumb trail, when one was attached (W5-11c).
    path_bar: Option<PathBarBinding>,
    /// The attached idle/loading/empty/error surface, when one was attached.
    list_state: Option<ListStateBinding>,
}

/// The shared slot and subscription an attached tree find bar reports through.
struct TreeFindBarBinding {
    matches: Arc<std::sync::Mutex<Option<usize>>>,
    /// The shared source cell the bar reads, refreshed when the projection changes.
    source: Option<
        crate::compat::Rc<
            crate::compat::RefCell<Option<Arc<dyn crate::widget::companions::TreeSearchSource>>>,
        >,
    >,
    _scope: ConnectionScope,
}

/// The live link between a [`TreeTable`] and a [`ListStateHost`].
struct ListStateBinding {
    /// The state surface kept in step with the table's visible row count.
    host: ListStateHost,
}

/// A snapshot of a tree table's visible first-column labels.
struct VisibleTreeTableRows {
    rows: Arc<Vec<String>>,
}

impl crate::widget::companions::TreeSearchSource for VisibleTreeTableRows {
    fn row_count(&self) -> usize {
        self.rows.len()
    }
    fn row_label(&self, row: usize) -> &str {
        self.rows.get(row).map(String::as_str).unwrap_or("")
    }
}

impl crate::widget::companions::TreeSearchSource for TreeTable {
    fn row_count(&self) -> usize {
        self.search_rows.len()
    }
    fn row_label(&self, row: usize) -> &str {
        self.search_rows.get(row).map(String::as_str).unwrap_or("")
    }
}

/// The live link between a [`TreeTable`] and a
/// [`ColumnChooser`](crate::widget::companions::ColumnChooser) (W5-11b).
///
/// The chooser's visibility signal carries persisted column tokens rather than source indices, so
/// the link resolves each token through the column set both controls were configured with and
/// parks the answer in a shared queue. [`TreeTable::poll_column_chooser`] drains that queue, the
/// same host-free shape `DataGrid`'s chooser binding uses.
struct ColumnChooserBinding {
    /// `(source column, visible)` changes reported since the last poll.
    visibility: Arc<std::sync::Mutex<Vec<(usize, bool)>>>,
    /// The subscription, dropped with the binding so a re-attach leaves no slot behind.
    _scope: ConnectionScope,
}

/// One intent reported by an attached [`HeaderMenu`](crate::widget::companions::HeaderMenu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeaderMenuRequest {
    /// Sort `column` in `state`; `None` clears the column's sort.
    Sort { column: usize, state: crate::widget::companions::SortState },
    /// Hide `column`.
    Hide { column: usize },
}

/// The live link between a [`TreeTable`] and a `HeaderMenu` (W5-11b).
struct HeaderMenuBinding {
    /// Requests reported since the last poll.
    requests: Arc<std::sync::Mutex<Vec<HeaderMenuRequest>>>,
    /// The subscriptions, dropped with the binding so a re-attach leaves no slot behind.
    _scope: ConnectionScope,
}

/// The live link between a [`TreeTable`] and a
/// [`GridStatusBar`](crate::widget::companions::GridStatusBar) (W5-11b).
///
/// The strip consumes no table signal, so the link holds no subscription; it keeps the shared
/// count cell, the strip's paint request and the pair last written. The last-write record is what
/// makes the poll idempotent.
struct GridStatusBarBinding {
    /// The count cell the strip reads through `GridStatusBar::row_count`.
    counts: Arc<std::sync::Mutex<(u64, u64)>>,
    /// The strip's paint request, emitted after a write.
    redraw: GenericSignal,
    /// The `(rows, selected)` pair last written.
    pushed: (u64, u64),
    /// Kept so the binding has the same shape as every other companion link.
    _scope: ConnectionScope,
}

/// The live link between a [`TreeTable`] and a
/// [`SummaryRow`](crate::widget::companions::SummaryRow) (W5-11b).
///
/// The table computes the aggregates from its visible rows and writes the row's shared value cell,
/// so the row repaints without the host copying numbers. `key` records the projection the values
/// describe, which is what keeps a steady frame from re-reading the model.
struct SummaryRowBinding {
    /// The value cell the row reads through `SummaryRow::value`.
    values: Arc<std::sync::Mutex<Vec<(String, f64)>>>,
    /// The row's paint request, emitted after a write.
    redraw: GenericSignal,
    /// The aggregates copied from the row at attach time.
    aggregates: Vec<crate::widget::companions::ColumnAggregate>,
    /// The projection the stored values were computed from, or `None` before the first push.
    key: Option<SummaryKey>,
    /// The subscription scope; a summary row owns no table-facing signal.
    _scope: ConnectionScope,
}

/// The inputs that decide an attached summary row's numbers (W5-11b).
///
/// A data change, a sort edit or an expand/collapse all move the visible rows, and the aggregate
/// list itself decides which cells are reported. Comparing this key is how
/// [`TreeTable::poll_summary_row`] tells "the projection moved" from "the frame is steady".
#[derive(Clone, PartialEq)]
struct SummaryKey {
    /// The model generation the values were read from.
    generation: u64,
    /// The sorted column, if the sibling order is sorted.
    sort_column: Option<usize>,
    /// Whether the sort is descending.
    sort_descending: bool,
    /// How many rows the projection held.
    rows: usize,
    /// The aggregate list being reported.
    aggregates: Vec<crate::widget::companions::ColumnAggregate>,
}

/// The live link between a tree and a
/// [`Breadcrumb`](crate::widget::special_widgets::breadcrumb::Breadcrumb) (W5-11c).
///
/// A widget cannot hold a borrow of another, so the trail is written through the bar's shared
/// segment cell and a crumb click arrives on its `segment_activated` stream. `applied` records the
/// chain last pushed, which is what keeps a steady frame from rewriting the bar.
struct PathBarBinding {
    /// The cell the bar adopts on its next paint.
    segments: Arc<
        std::sync::Mutex<
            Option<Vec<crate::widget::special_widgets::breadcrumb::BreadcrumbSegment>>,
        >,
    >,
    /// The bar's paint request, emitted after a write.
    redraw: GenericSignal,
    /// The segment id the bar activated since the last poll.
    activated: Arc<std::sync::Mutex<Option<String>>>,
    /// The `(id, label)` chain last pushed, so the poll is idempotent.
    applied: Vec<(String, String)>,
    /// The subscription, dropped with the binding so a detach leaves no slot behind.
    _scope: ConnectionScope,
}

impl TreeTable {
    // ── TreeFindBar wiring (W5-09) ──

    /// Follows `bar`'s `match_changed` stream.
    ///
    /// The bar searches a flattened row source, so the row it reports is a **visible** row — the
    /// space this table's own selection and hit test use. Attaching parks the report until the
    /// next [`Self::poll_tree_find_bar`], which selects that row and scrolls it into view.
    pub fn attach_tree_find_bar(&mut self, bar: &crate::widget::companions::TreeFindBar) {
        let matches = Arc::new(std::sync::Mutex::new(None));
        let sink = Arc::clone(&matches);
        let scope = ConnectionScope::new();
        let redraw = self.base.redraw_requested_signal().clone();
        bar.match_changed.connect_scoped(&scope, move |row| {
            *sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(*row);
            redraw.emit();
        });
        // A queued match must not survive the bar's close (W10-09).
        let closed_sink = Arc::clone(&matches);
        let closed_redraw = self.base.redraw_requested_signal().clone();
        bar.closed.connect_scoped(&scope, move |_| {
            *closed_sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
            closed_redraw.emit();
        });
        // Bind the bar to this table's visible row labels (W10-02).
        self.rebuild_search_rows();
        let source = Arc::new(VisibleTreeTableRows { rows: Arc::new(self.search_rows.clone()) });
        bar.set_source(source);
        let source = Some(bar.source_handle());
        self.tree_find_bar = Some(TreeFindBarBinding { matches, source, _scope: scope });
    }

    /// Stops following the attached find bar; the selection stays where it is.
    pub fn detach_tree_find_bar(&mut self) {
        if self.tree_find_bar.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`crate::widget::companions::TreeFindBar`] is attached.
    pub fn is_tree_find_bar_attached(&self) -> bool {
        self.tree_find_bar.is_some()
    }

    /// Applies the match the attached find bar reported since the last poll.
    pub fn poll_tree_find_bar(&mut self) -> bool {
        let reported = {
            let Some(binding) = self.tree_find_bar.as_ref() else {
                return false;
            };
            binding.matches.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()
        };
        let Some(row) = reported else {
            return false;
        };
        if !self.select_row(row) {
            return false;
        }
        self.ensure_row_visible(row);
        true
    }

    /// Scrolls the smallest amount that makes `row` visible.
    ///
    /// The visible-row counterpart of `TreeView::ensure_visible`, derived from the same body
    /// height the paint uses (geometry minus the optional header).
    fn ensure_row_visible(&mut self, row: usize) -> bool {
        if row >= self.visible_rows.len() {
            return false;
        }
        let rect = self.base.geometry();
        let row_height = self.row_height.max(1) as i32;
        let body = (rect.height as i32 - self.header_offset()).max(row_height);
        let page = (body / row_height).max(1) as usize;
        if row < self.scroll_row {
            self.set_scroll_row(row);
        } else if row >= self.scroll_row.saturating_add(page) {
            self.set_scroll_row(row.saturating_add(1).saturating_sub(page));
        }
        true
    }

    // ── ColumnChooser wiring (W5-11b) ──

    /// Follows `chooser`'s column-visibility signal (W5-11b).
    ///
    /// The chooser reports persisted column tokens rather than source indices, so the link
    /// resolves each token against the column titles both controls were configured with and parks
    /// the answer in a shared queue. [`Self::poll_column_chooser`] drains that queue from the paint
    /// and event paths, so a chooser click reaches this table without the host forwarding it.
    ///
    /// The chooser's reorder reports are deliberately not adopted: this table paints by absolute
    /// model index, so a display permutation would claim an order the picture does not have. A
    /// token this table does not know is ignored rather than guessed at.
    ///
    /// Attaching replaces any previous chooser, so calling this twice leaves one subscription.
    pub fn attach_column_chooser(&mut self, chooser: &crate::widget::companions::ColumnChooser) {
        let titles = Arc::new(self.column_title_lookup());
        let visibility = Arc::new(std::sync::Mutex::new(Vec::new()));
        let scope = ConnectionScope::new();
        let sink = Arc::clone(&visibility);
        let lookup = Arc::clone(&titles);
        let redraw = self.base.redraw_requested_signal().clone();
        chooser.column_visibility_changed.connect_scoped(&scope, move |change| {
            let (token, visible) = &*change;
            let Some(column) = resolve_column_token(token, &lookup) else {
                return;
            };
            sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((column, *visible));
            // A chooser click redraws the table, so the poll that applies it happens next frame.
            redraw.emit();
        });
        self.column_chooser = Some(ColumnChooserBinding { visibility, _scope: scope });
        self.base.request_redraw();
    }

    /// Stops following the attached chooser; the visibility it last set stays (W5-11b).
    pub fn detach_column_chooser(&mut self) {
        if self.column_chooser.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`crate::widget::companions::ColumnChooser`] is attached (W5-11b).
    pub fn is_column_chooser_attached(&self) -> bool {
        self.column_chooser.is_some()
    }

    /// Applies every chooser visibility report queued since the last poll (W5-11b).
    ///
    /// Called from `draw` and `handle_event`, so a chooser click is reflected by the next frame.
    /// Returns whether the painted columns changed.
    pub fn poll_column_chooser(&mut self) -> bool {
        let Some(binding) = self.column_chooser.as_ref() else {
            return false;
        };
        let changes: Vec<(usize, bool)> = {
            let mut guard =
                binding.visibility.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            core::mem::take(&mut *guard)
        };
        let mut changed = false;
        for (column, visible) in changes {
            changed |= self.set_column_hidden(column, !visible);
        }
        changed
    }

    // ── HeaderMenu wiring (W5-11b) ──

    /// Attaches `menu` to this table (W5-11b).
    ///
    /// Sort and hide requests are resolved against the column titles both controls were
    /// configured with and queued for [`Self::poll_header_menu`]. A filter request is ignored:
    /// this table has no filter model, and pretending to apply one would report a state the
    /// picture does not have. Attaching replaces any previous menu.
    pub fn attach_header_menu(&mut self, menu: &crate::widget::companions::HeaderMenu) {
        let lookup = Arc::new(self.column_title_lookup());
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let scope = ConnectionScope::new();
        let redraw = self.base.redraw_requested_signal().clone();

        let sink = Arc::clone(&requests);
        let titles = Arc::clone(&lookup);
        let request_redraw = redraw.clone();
        menu.sort_requested.connect_scoped(&scope, move |reported| {
            let (token, state) = &*reported;
            let Some(column) = titles.get(token).copied() else {
                return;
            };
            sink.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(HeaderMenuRequest::Sort { column, state: *state });
            request_redraw.emit();
        });

        let sink = Arc::clone(&requests);
        let titles = Arc::clone(&lookup);
        let request_redraw = redraw;
        menu.hide_column_requested.connect_scoped(&scope, move |token| {
            let Some(column) = titles.get(token.as_str()).copied() else {
                return;
            };
            sink.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(HeaderMenuRequest::Hide { column });
            request_redraw.emit();
        });

        self.header_menu = Some(HeaderMenuBinding { requests, _scope: scope });
        self.base.request_redraw();
    }

    /// Stops following the attached header menu; the sort/hide it last set stays (W5-11b).
    pub fn detach_header_menu(&mut self) {
        if self.header_menu.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`HeaderMenu`](crate::widget::companions::HeaderMenu) is attached (W5-11b).
    pub fn is_header_menu_attached(&self) -> bool {
        self.header_menu.is_some()
    }

    /// Applies every header-menu request queued since the last poll (W5-11b).
    pub fn poll_header_menu(&mut self) -> bool {
        let Some(binding) = self.header_menu.as_ref() else {
            return false;
        };
        let requests: Vec<HeaderMenuRequest> = {
            let mut guard =
                binding.requests.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            core::mem::take(&mut *guard)
        };
        let mut changed = false;
        for request in requests {
            match request {
                HeaderMenuRequest::Sort { column, state } => {
                    self.apply_header_sort(column, state);
                    changed = true;
                }
                HeaderMenuRequest::Hide { column } => {
                    changed |= self.set_column_hidden(column, true);
                }
            }
        }
        changed
    }

    /// Applies one sort intent without toggling to the wrong direction.
    fn apply_header_sort(&mut self, column: usize, state: crate::widget::companions::SortState) {
        use crate::widget::companions::SortState;
        if column >= self.column_count() {
            return;
        }
        match state {
            SortState::None => self.set_sort_column(None),
            SortState::Asc => {
                if self.sort_column != Some(column) {
                    self.set_sort_column(Some(column));
                } else if self.sort_descending {
                    self.toggle_sort_column(column);
                }
            }
            SortState::Desc => {
                if self.sort_column != Some(column) {
                    self.set_sort_column(Some(column));
                    self.toggle_sort_column(column);
                } else if !self.sort_descending {
                    self.toggle_sort_column(column);
                }
            }
        }
    }

    // ── GridStatusBar wiring (W5-11b) ──

    /// Attaches `bar` to this table (W5-11b).
    ///
    /// The strip learns the table's current row and selection counts immediately and
    /// [`Self::poll_grid_status_bar`] rewrites them when they move. Both are facts this table
    /// already maintains, so there is no signal to subscribe to and no per-frame work for the host.
    ///
    /// Attaching replaces any previous strip, so calling this twice leaves one link rather than
    /// two. The strip's own `status_clicked` signal is a strip-to-host fact; the table neither
    /// consumes nor forwards it.
    pub fn attach_grid_status_bar(&mut self, bar: &crate::widget::companions::GridStatusBar) {
        let (counts, redraw) = bar.counts_handle();
        let current = self.grid_status_counts();
        {
            let mut guard = counts.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = current;
        }
        // The strip is a different control, so it needs its own paint request.
        redraw.emit();
        self.grid_status_bar = Some(GridStatusBarBinding {
            counts,
            redraw,
            pushed: current,
            _scope: ConnectionScope::new(),
        });
        self.base.request_redraw();
    }

    /// Stops following the attached strip; the counts it last showed stay (W5-11b).
    pub fn detach_grid_status_bar(&mut self) {
        if self.grid_status_bar.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`crate::widget::companions::GridStatusBar`] is attached (W5-11b).
    pub fn is_grid_status_bar_attached(&self) -> bool {
        self.grid_status_bar.is_some()
    }

    /// Writes the table's current counts into the attached strip when they moved (W5-11b).
    ///
    /// Called from `draw` and `handle_event`, so a row-count or selection change reaches the strip
    /// on the next frame or interaction. Returns whether a write happened.
    pub fn poll_grid_status_bar(&mut self) -> bool {
        let current = self.grid_status_counts();
        let Some(binding) = self.grid_status_bar.as_mut() else {
            return false;
        };
        if binding.pushed == current {
            return false;
        }
        binding.pushed = current;
        {
            let mut guard = binding.counts.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = current;
        }
        binding.redraw.emit();
        true
    }

    /// The `(row count, selected count)` pair a status strip displays (W5-11b).
    fn grid_status_counts(&self) -> (u64, u64) {
        let rows = self.row_count() as u64;
        let selected = u64::from(self.selected_row().is_some());
        (rows, selected.min(rows))
    }

    // ── SummaryRow wiring (W5-11b) ──

    /// Attaches `row` to this table (W5-11b).
    ///
    /// The table computes each configured aggregate over its **visible** rows and writes the
    /// result through the row's shared value cell. The aggregate list is copied from the row at
    /// attach time: a widget cannot hold a borrow of another, so a later
    /// [`SummaryRow::set_aggregates`](crate::widget::companions::SummaryRow::set_aggregates) needs a
    /// re-attach.
    ///
    /// `Sum`, `Min`, `Max`, `Count` and `Average` are computed here;
    /// [`ColumnAggregateKind::Custom`](crate::widget::companions::ColumnAggregateKind::Custom)
    /// means a host-defined aggregate and is left to the row's own `set_value`. Cells are read as
    /// display text, so a non-numeric cell contributes to `Count` but not to a numeric aggregate.
    pub fn attach_summary_row(&mut self, row: &crate::widget::companions::SummaryRow) {
        let (values, redraw) = row.values_handle();
        let aggregates = row.aggregates().to_vec();
        self.summary_row = Some(SummaryRowBinding {
            values,
            redraw,
            aggregates,
            key: None,
            _scope: ConnectionScope::new(),
        });
        // Adopt the table's current numbers now, so attaching does not wait for a frame.
        self.apply_summary_row();
        self.base.request_redraw();
    }

    /// Stops following the attached summary row; the values it last showed stay (W5-11b).
    pub fn detach_summary_row(&mut self) {
        if self.summary_row.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`crate::widget::companions::SummaryRow`] is attached (W5-11b).
    pub fn is_summary_row_attached(&self) -> bool {
        self.summary_row.is_some()
    }

    /// Recomputes the attached row's aggregates when the projection moved (W5-11b).
    ///
    /// Called from `draw` and `handle_event`. Returns whether the row was written.
    pub fn poll_summary_row(&mut self) -> bool {
        let Some(binding) = self.summary_row.as_ref() else {
            return false;
        };
        let key = self.summary_key();
        if binding.key.as_ref() == Some(&key) {
            return false;
        }
        self.apply_summary_row();
        true
    }

    /// The projection an attached summary row's numbers depend on (W5-11b).
    fn summary_key(&self) -> SummaryKey {
        SummaryKey {
            generation: self.data_generation.load(Ordering::Relaxed),
            sort_column: self.sort_column,
            sort_descending: self.sort_descending,
            rows: self.visible_rows.len(),
            aggregates: self
                .summary_row
                .as_ref()
                .map(|binding| binding.aggregates.clone())
                .unwrap_or_default(),
        }
    }

    /// Computes the attached row's aggregates and writes them into its shared cell (W5-11b).
    fn apply_summary_row(&mut self) {
        let Some(binding) = self.summary_row.as_ref() else {
            return;
        };
        let aggregates = binding.aggregates.clone();
        let values = Arc::clone(&binding.values);
        let redraw = binding.redraw.clone();
        let key = self.summary_key();
        let computed = self.compute_summary_values(&aggregates);
        {
            let mut guard = values.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = computed;
        }
        redraw.emit();
        if let Some(binding) = self.summary_row.as_mut() {
            binding.key = Some(key);
        }
    }

    /// Aggregates `aggregates` over the visible rows (W5-11b).
    ///
    /// The tree column is the node's label, so an aggregate may address it; every other column is
    /// the model cell for the visible row. A token this table cannot resolve is skipped rather
    /// than reported as zero.
    fn compute_summary_values(
        &self,
        aggregates: &[crate::widget::companions::ColumnAggregate],
    ) -> Vec<(String, f64)> {
        use crate::widget::companions::ColumnAggregateKind;
        let titles = self.column_title_lookup();
        let mut values = Vec::new();
        for aggregate in aggregates {
            if aggregate.kind == ColumnAggregateKind::Custom {
                continue;
            }
            let Some(column) = resolve_column_token(&aggregate.column_token, &titles) else {
                continue;
            };
            let mut populated = 0usize;
            let mut numeric = 0usize;
            let mut sum = 0.0f64;
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for row in 0..self.visible_rows.len() {
                let Some(cell) = self.item(row, column) else {
                    continue;
                };
                let cell = cell.trim().to_string();
                if cell.is_empty() {
                    continue;
                }
                populated += 1;
                let Ok(number) = cell.parse::<f64>() else {
                    continue;
                };
                if !number.is_finite() {
                    continue;
                }
                numeric += 1;
                sum += number;
                min = min.min(number);
                max = max.max(number);
            }
            let value = match aggregate.kind {
                ColumnAggregateKind::Sum => Some(sum),
                ColumnAggregateKind::Min => (numeric > 0).then_some(min),
                ColumnAggregateKind::Max => (numeric > 0).then_some(max),
                ColumnAggregateKind::Count => Some(populated as f64),
                ColumnAggregateKind::Average => (numeric > 0).then_some(sum / numeric as f64),
                ColumnAggregateKind::Custom => None,
            };
            if let Some(value) = value.filter(|value| value.is_finite()) {
                values.push((aggregate.column_token.clone(), value));
            }
        }
        values
    }

    /// The title-to-column map built from this table's header labels and model names (W5-11b).
    ///
    /// A chooser and a summary row both address columns by their published token, whose title is
    /// the part this table can match. An explicit header label wins over the model's name, which
    /// is the same precedence the header paint uses.
    fn column_title_lookup(&self) -> HashMap<String, usize> {
        let mut titles = HashMap::new();
        for index in 0..self.column_count() {
            let title =
                self.header_labels.get(index).filter(|label| !label.is_empty()).cloned().or_else(
                    || {
                        self.model.as_ref().and_then(|model| {
                            model.column_name(index).map(std::string::ToString::to_string)
                        })
                    },
                );
            if let Some(title) = title {
                titles.entry(title).or_insert(index);
            }
        }
        titles
    }

    // ── Breadcrumb path bar (W5-11c) ──

    /// Attaches an ancestor trail to this table (W5-11c).
    ///
    /// Two directions are wired:
    ///
    /// * the table writes the selected node's ancestor chain into the bar's shared segment cell
    ///   whenever the selection moved, and [`Self::poll_path_bar`] does the rebuild from the paint
    ///   and event paths;
    /// * the bar's `segment_activated` stream is subscribed, and a crumb click expands to, selects
    ///   and scrolls to that ancestor.
    ///
    /// The crumb id is the ancestor's model path (`0/2/1`) rather than its visible row, because a
    /// row index renumbers when a branch above it opens or closes. Attaching replaces any previous
    /// bar, so calling this twice leaves one subscription rather than two.
    pub fn attach_path_bar(
        &mut self,
        bar: &crate::widget::special_widgets::breadcrumb::Breadcrumb,
    ) {
        let (segments, redraw) = bar.segments_handle();
        let activated = Arc::new(std::sync::Mutex::new(None));
        let sink = Arc::clone(&activated);
        let scope = ConnectionScope::new();
        let table_redraw = self.base.redraw_requested_signal().clone();
        bar.segment_activated.connect_scoped(&scope, move |id| {
            *sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(id.to_string());
            // A crumb click repaints the table, so the poll that applies it lands next frame.
            table_redraw.emit();
        });
        self.path_bar = Some(PathBarBinding {
            segments,
            redraw,
            activated,
            applied: Vec::new(),
            _scope: scope,
        });
        // Adopt the current selection now, so attaching does not wait for a selection change.
        self.poll_path_bar();
    }

    /// Stops following the attached trail; the crumbs it last showed stay (W5-11c).
    pub fn detach_path_bar(&mut self) {
        if self.path_bar.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Whether a [`Breadcrumb`](crate::widget::special_widgets::breadcrumb::Breadcrumb) is attached
    /// (W5-11c).
    pub fn is_path_bar_attached(&self) -> bool {
        self.path_bar.is_some()
    }

    /// Applies a crumb click and republishes the ancestor chain (W5-11c).
    ///
    /// Called from `draw` and `handle_event`, so a click on the bar is picked up on the next frame
    /// or interaction without the host forwarding it. Returns whether the trail or the selection
    /// changed.
    pub fn poll_path_bar(&mut self) -> bool {
        let Some(binding) = self.path_bar.as_ref() else {
            return false;
        };
        let activated = {
            let mut slot =
                binding.activated.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            slot.take()
        };
        let mut changed = false;
        if let Some(id) = activated {
            changed |= self.activate_path(&id);
        }
        let chain = self.path_chain();
        let Some(binding) = self.path_bar.as_mut() else {
            return changed;
        };
        if binding.applied == chain {
            return changed;
        }
        binding.applied = chain.clone();
        let segments: Vec<crate::widget::special_widgets::breadcrumb::BreadcrumbSegment> = chain
            .into_iter()
            .map(|(id, label)| {
                crate::widget::special_widgets::breadcrumb::BreadcrumbSegment::new(id, label)
            })
            .collect();
        {
            let mut slot = binding.segments.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            *slot = Some(segments);
        }
        binding.redraw.emit();
        true
    }

    /// The selected node's ancestor chain, root first, as `(crumb id, label)` (W5-11c).
    ///
    /// The chain is read from the visible projection: every ancestor of a visible node is itself
    /// visible, so each prefix of the selected row's path names a row that is on screen.
    fn path_chain(&self) -> Vec<(String, String)> {
        let Some(path) = self.selected_path() else {
            return Vec::new();
        };
        let mut chain = Vec::with_capacity(path.len());
        for length in 1..=path.len() {
            let prefix = &path[..length];
            let Some(row) =
                self.visible_rows.iter().position(|visible| visible.path.as_slice() == prefix)
            else {
                continue;
            };
            let id = path_prefix_id(prefix);
            let label = self.item(row, 0).unwrap_or_else(|| id.clone());
            chain.push((id, label));
        }
        chain
    }

    /// Expands to, selects and scrolls to the ancestor a crumb names (W5-11c).
    ///
    /// Returns whether anything moved. A crumb whose path the current projection cannot address
    /// (a stale click after the model was replaced) changes nothing.
    fn activate_path(&mut self, id: &str) -> bool {
        let Some(path) = parse_path_id(id) else {
            return false;
        };
        let mut expanded = false;
        for length in 1..path.len() {
            let prefix = path[..length].to_vec();
            if self.path_has_children(&prefix) && self.expanded_paths.insert(prefix.clone()) {
                self.expansion_changed.emit((prefix, true));
                expanded = true;
            }
        }
        if expanded {
            self.rebuild_projection();
        }
        let Some(row) =
            self.visible_rows.iter().position(|visible| visible.path.as_slice() == path.as_slice())
        else {
            return expanded;
        };
        let selected = self.select_row(row);
        let visible = self.ensure_row_visible(row);
        expanded || selected || visible
    }

    /// Creates an empty tree table.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::TreeTable, geometry, "TreeTable"),
            model: None,
            model_connection_scope: ConnectionScope::new(),
            expanded_paths: HashSet::new(),
            visible_rows: Vec::new(),
            search_rows: Vec::new(),
            row_height: 20,
            column_width: 140,
            column_widths: Vec::new(),
            column_geometry_revision: 0,
            column_prefix_cache: std::cell::RefCell::new(None),
            selected_row: None,
            hovered_row: None,
            projection_changed: Signal1::new(),
            selection_changed: Signal1::new(),
            expansion_changed: Signal1::new(),
            scroll_row: 0,
            drag_last: None,
            indent: 14,
            show_header: false,
            sort_column: None,
            sort_descending: false,
            sort_changed: Signal1::new(),
            context_menu_requested: Signal1::new(),
            windowed_projection: true,
            window_overscan: 8,
            projection_truncated: false,
            sort_role: TreeTableSortRole::Text,
            case_sensitive: false,
            sort_key_cache: HashMap::new(),
            sort_key_generation: 0,
            data_generation: Arc::new(AtomicU64::new(0)),
            expands_on_double_click: true,
            middle_click_expands: true,
            header_labels: Vec::new(),
            row_activated: Signal1::new(),
            lazy_loading: false,
            loading_indicator_visible: false,
            fetch_timeout_ms: 5000,
            loading_paths: Vec::new(),
            fetch_started: Signal1::new(),
            fetch_finished: Signal1::new(),
            column_alignments: HashMap::new(),
            scroll_column: 1,
            saved_expansion: Vec::new(),
            delegate: None,
            editing: None,
            cell_text_scratch: std::cell::RefCell::new(String::new()),
            placeholder: crate::widget::view_widgets::CollectionPlaceholder::new(),
            tree_find_bar: None,
            hidden_columns: BTreeSet::new(),
            column_chooser: None,
            header_menu: None,
            grid_status_bar: None,
            summary_row: None,
            path_bar: None,
            list_state: None,
        }
    }

    /// Binds flat, single-column rows without requiring a trait implementation.
    ///
    /// The lightweight counterpart of [`Self::set_model`]: a host or snapshot that only
    /// has lines of text no longer has to implement [`TreeTableModel`] to show them
    /// (VIEW-N05). It delegates to `set_model`, so expansion state, selection signalling
    /// and projection rebuilds behave exactly as for any other model.
    pub fn set_rows(&mut self, rows: Vec<String>) {
        self.set_model(Arc::new(FlatTreeTableModel { rows }));
    }

    /// Binds model and rebuilds visible projection.
    pub fn set_model(&mut self, model: Arc<dyn TreeTableModel>) {
        self.model_connection_scope = ConnectionScope::new();
        if let Some(data_changed) = model.data_changed_signal() {
            let redraw = self.base.redraw_requested_signal().clone();
            let layout = self.base.layout_requested_signal().clone();
            let generation = Arc::clone(&self.data_generation);
            data_changed.connect_scoped(&self.model_connection_scope, move || {
                generation.fetch_add(1, Ordering::Relaxed);
                redraw.emit();
                layout.emit();
            });
        }

        self.model = Some(model);
        self.data_generation.fetch_add(1, Ordering::Relaxed);
        self.sort_key_cache.clear();
        self.sort_key_generation = self.data_generation.load(Ordering::Relaxed);
        self.expanded_paths.clear();
        // The snapshot is model-relative, so it can be replayed against the replacement model
        // rather than lost with the old model's indices (V-004).
        self.restore_saved_expansion();
        // A new model invalidates the old selection: the visible rows no longer refer to the same
        // nodes. The clear is captured before it happens so it can be **announced** afterwards
        // (BLUE-issue E-20): a subscriber must see the selection go from its old value to `None`, not
        // have it vanish silently.
        let previous_selection = self.selected_row.take();
        // An open edit names a visible row of the old projection, which the new model replaces.
        self.editing = None;
        self.rebuild_projection();
        self.announce_selection_change(previous_selection);
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Clears model and resets projection.
    pub fn clear_model(&mut self) {
        self.model_connection_scope = ConnectionScope::new();
        self.model = None;
        self.expanded_paths.clear();
        self.visible_rows.clear();
        self.search_rows.clear();
        self.publish_tree_search_source();
        self.selected_row = None;
        self.editing = None;
        self.projection_changed.emit(0);
        self.selection_changed.emit(None);
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Returns whether model is bound.
    pub fn has_model(&self) -> bool {
        self.model.is_some()
    }

    /// Returns visible row count.
    pub fn row_count(&self) -> usize {
        self.visible_rows.len()
    }

    /// Follows a [`ListStateHost`] with this table's visible row count.
    ///
    /// A table with no bound model is idle; a bound table with no visible rows is empty; a bound
    /// table with rows is idle. `Loading` and `Error` are loader-owned and never overwritten.
    pub fn attach_list_state_host(&mut self, mut host: ListStateHost) {
        let rows = self.row_count();
        let bound = self.has_model();
        host.sync_row_state(rows, bound);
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

    /// Applies the state implied by the current visible row count to the attached host.
    pub fn poll_list_state_host(&mut self) -> bool {
        let rows = self.row_count();
        let bound = self.has_model();
        let Some(binding) = self.list_state.as_mut() else {
            return false;
        };
        binding.host.sync_row_state(rows, bound)
    }

    /// Returns model column count.
    pub fn column_count(&self) -> usize {
        self.model.as_ref().map(|m| m.column_count()).unwrap_or(0)
    }

    /// Returns selected visible row.
    pub fn selected_row(&self) -> Option<usize> {
        self.selected_row.filter(|row| *row < self.visible_rows.len())
    }

    /// Sets fixed row height.
    pub fn set_row_height(&mut self, row_height: u32) {
        let row_height = row_height.max(1);
        if self.row_height == row_height {
            return;
        }
        self.row_height = row_height;
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Returns row height.
    pub fn row_height(&self) -> u32 {
        self.row_height
    }

    /// Sets fixed column width.
    pub fn set_column_width(&mut self, column_width: u32) {
        let column_width = column_width.max(1);
        if self.column_width == column_width {
            return;
        }
        self.column_width = column_width;
        self.column_geometry_revision = self.column_geometry_revision.wrapping_add(1);
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Returns column width.
    pub fn column_width(&self) -> u32 {
        self.column_width
    }

    /// The width painted for `column` (V-13).
    ///
    /// Falls back to [`Self::column_width`], so a table that never sets a per-column width keeps
    /// the historical uniform geometry. A hidden column answers `0` because it occupies no space,
    /// which is the contract `VirtualTable::column_width_at` publishes (W5-11a).
    pub fn column_width_at(&self, column: usize) -> u32 {
        if self.hidden_columns.contains(&column) {
            return 0;
        }
        self.column_widths.get(column).copied().unwrap_or(self.column_width).max(1)
    }

    /// Sets one column's width, leaving the others on the default (V-13).
    pub fn set_column_width_at(&mut self, column: usize, width: u32) {
        if column >= self.column_count() {
            return;
        }
        let width = width.max(1);
        if self.column_widths.len() <= column {
            self.column_widths.resize(column + 1, self.column_width);
        }
        if self.column_widths[column] == width {
            return;
        }
        self.column_widths[column] = width;
        self.column_geometry_revision = self.column_geometry_revision.wrapping_add(1);
        self.base.request_redraw();
    }

    /// The alignment `column` paints its cells with (V-001).
    pub fn column_alignment(&self, column: usize) -> HorizontalAlignment {
        self.column_alignments
            .get(&column)
            .copied()
            .unwrap_or_else(crate::widget::view_widgets::rtl_columns::leading_alignment)
    }

    // ── Column visibility (W5-11a) ──

    /// Whether `column` is hidden (W5-11a).
    pub fn is_column_hidden(&self, column: usize) -> bool {
        self.hidden_columns.contains(&column)
    }

    /// The hidden columns, in ascending order (W5-11a).
    pub fn hidden_columns(&self) -> Vec<usize> {
        self.hidden_columns.iter().copied().collect()
    }

    /// Replaces the hidden-column set (W5-11a).
    ///
    /// An index past the model's column count is dropped rather than stored, so a set that outlives
    /// a narrower model cannot hide a column the replacement model does not have.
    pub fn set_hidden_columns(&mut self, columns: Vec<usize>) {
        let available = self.column_count();
        let next: BTreeSet<usize> =
            columns.into_iter().filter(|column| *column < available).collect();
        if next == self.hidden_columns {
            return;
        }
        self.hidden_columns = next;
        self.column_geometry_revision = self.column_geometry_revision.wrapping_add(1);
        self.base.request_redraw();
    }

    /// Hides or shows `column` (W5-11a). Returns `false` for a column the model lacks.
    ///
    /// The absolute index is unchanged by hiding: a hidden column keeps its slot in the model and
    /// the accessors, and only its painted width becomes zero, which is the same contract
    /// `VirtualTable` publishes.
    pub fn set_column_hidden(&mut self, column: usize, hidden: bool) -> bool {
        if column >= self.column_count() {
            return false;
        }
        let changed = if hidden {
            self.hidden_columns.insert(column)
        } else {
            self.hidden_columns.remove(&column)
        };
        if changed {
            self.column_geometry_revision = self.column_geometry_revision.wrapping_add(1);
            self.base.request_redraw();
        }
        true
    }

    /// Sets one column's cell alignment, returning whether the column exists (V-001).
    pub fn set_column_alignment(&mut self, column: usize, alignment: HorizontalAlignment) -> bool {
        if column >= self.column_count() {
            return false;
        }
        if alignment == HorizontalAlignment::Left {
            self.column_alignments.remove(&column);
        } else {
            self.column_alignments.insert(column, alignment);
        }
        self.base.request_redraw();
        true
    }

    // ── Horizontal scrolling (V-006) ──

    /// The first scrolling column after the frozen tree column.
    pub fn scroll_column(&self) -> usize {
        self.scroll_column
    }

    /// Sets the first scrolling column.
    ///
    /// Column `0` is always pinned as the tree column, so the value is clamped to `1..column_count`;
    /// a wide table can therefore be read with its hierarchy visible at the leading edge.
    pub fn set_scroll_column(&mut self, column: usize) {
        let max = self.column_count().saturating_sub(1).max(1);
        let next = column.clamp(1, max);
        if self.scroll_column == next {
            return;
        }
        self.scroll_column = next;
        self.base.request_redraw();
    }

    /// The frozen prefix: column `0`, which carries the disclosure glyph and the label.
    fn frozen_columns(&self) -> usize {
        self.column_count().min(1)
    }

    /// The x offset and width of `column` in the table's own coordinates (V-006).
    ///
    /// The frozen tree column is pinned at the leading edge; a scrolling column travels by the
    /// prefix before it, offset by the prefix before [`Self::scroll_column`]. The draw loops and
    /// the header hit test share this one derivation, so a press cannot name a column other than
    /// the one it is over.
    #[cfg(test)]
    fn column_span(&self, column: usize) -> (i32, u32) {
        let (x, width) = self.column_span_ltr(column);
        if crate::widget::view_widgets::rtl_columns::is_rtl() {
            // The frozen tree column belongs on the right in an RTL table, and the scrolling
            // band grows leftwards with it (U2-06).
            (
                crate::widget::view_widgets::rtl_columns::mirror_span(
                    x,
                    width,
                    self.base.geometry(),
                ),
                width,
            )
        } else {
            (x, width)
        }
    }

    /// The LTR span; [`Self::column_span`] is the direction-aware form every caller uses.
    fn column_span_ltr(&self, column: usize) -> (i32, u32) {
        let rect = self.base.geometry();
        let width = self.column_width_at(column);
        let frozen = self.frozen_columns();
        if column < frozen {
            return (rect.x.saturating_add(self.prefix_width(column)), width);
        }
        let frozen_width = self.prefix_width(frozen);
        let start = self.scroll_column.max(frozen);
        let x = rect.x.saturating_add(frozen_width).saturating_add(self.prefix_width(column))
            - self.prefix_width(start);
        (x, width)
    }

    /// The summed width of columns `0..upto`, from a revision-keyed prefix table (T3-29).
    fn prefix_width(&self, upto: usize) -> i32 {
        let count = self.column_count();
        let mut cache = self.column_prefix_cache.borrow_mut();
        let stale = match cache.as_ref() {
            Some((revision, cached_count, _)) => {
                *revision != self.column_geometry_revision || *cached_count != count
            }
            None => true,
        };
        if stale {
            let mut prefix = Vec::with_capacity(count.saturating_add(1));
            let mut sum = 0i32;
            prefix.push(0);
            for column in 0..count {
                sum = sum.saturating_add(self.column_width_at(column) as i32);
                prefix.push(sum);
            }
            *cache = Some((self.column_geometry_revision, count, prefix));
        }
        let (_, cached_count, prefix) = cache
            .as_ref()
            .expect("the `column_prefix_cache` must hold the prefix table built for this width");
        if upto <= *cached_count {
            return prefix.get(upto).copied().unwrap_or(0);
        }
        let base = prefix.get(*cached_count).copied().unwrap_or(0);
        base + (*cached_count..upto).map(|column| self.column_width_at(column) as i32).sum::<i32>()
    }

    /// The part of `column`'s span that is actually painted to the right of the frozen prefix.
    ///
    /// A scrolling column that has moved left of the frozen edge still has a raw span there
    /// (`column_span` is pure arithmetic), and painting it would overwrite the frozen tree column.
    /// The frozen column keeps its whole span; a scrolling column is clipped and reports `None` when
    /// nothing of it remains visible.
    fn visible_column_span(&self, column: usize) -> Option<(i32, u32)> {
        let (x, width) = self.column_span_ltr(column);
        // A hidden column paints nothing at all: its slot is zero width, so no cell border, header
        // band, title or editor can land on it while its absolute index stays unchanged (W5-11a).
        if width == 0 {
            return None;
        }
        let frozen = self.frozen_columns();
        if column < frozen {
            return self.mirror_span_if_rtl(x, width);
        }
        let rect = self.base.geometry();
        let frozen_end = rect.x.saturating_add(self.prefix_width(frozen));
        let end = x.saturating_add(width as i32);
        if end <= frozen_end {
            return None;
        }
        let visible_x = x.max(frozen_end);
        self.mirror_span_if_rtl(visible_x, (end - visible_x).max(0) as u32)
    }

    /// Mirrors a LTR span for the current direction; the clipping above ran in LTR space.
    fn mirror_span_if_rtl(&self, x: i32, width: u32) -> Option<(i32, u32)> {
        if crate::widget::view_widgets::rtl_columns::is_rtl() {
            Some((
                crate::widget::view_widgets::rtl_columns::mirror_span(
                    x,
                    width,
                    self.base.geometry(),
                ),
                width,
            ))
        } else {
            Some((x, width))
        }
    }

    /// Returns the node path for visible row.
    pub fn row_path(&self, row: usize) -> Option<&[usize]> {
        self.visible_rows.get(row).map(|visible| visible.path.as_slice())
    }

    /// Returns whether visible row is expanded.
    pub fn is_row_expanded(&self, row: usize) -> Option<bool> {
        let path = self.row_path(row)?;
        Some(self.expanded_paths.contains(path))
    }

    /// Returns depth for visible row.
    pub fn row_depth(&self, row: usize) -> Option<usize> {
        self.visible_rows.get(row).map(|visible| visible.depth)
    }

    /// Returns a cell value from visible projection.
    pub fn item(&self, row: usize, column: usize) -> Option<String> {
        let model = self.model.as_ref()?;
        let path = self.row_path(row)?;
        model.data(path, column)
    }

    /// Writes a visible cell's text into `out`, avoiding `item`'s per-cell allocation.
    fn fill_item(&self, row: usize, column: usize, out: &mut String) -> bool {
        let Some(model) = self.model.as_ref() else {
            return false;
        };
        let Some(path) = self.row_path(row) else {
            return false;
        };
        model.fill_data(path, column, out)
    }

    /// Expands row when it has children.
    pub fn expand_row(&mut self, row: usize) -> bool {
        let Some(path) = self.row_path(row).map(ToOwned::to_owned) else {
            return false;
        };
        // A lazy branch is expandable before its children exist: that is the whole point of
        // `can_fetch_more`. An eager branch keeps the historical "only with children" rule.
        let fetchable = self.lazy_loading && self.can_fetch_more(&path);
        if !self.path_has_children(&path) && !fetchable {
            return false;
        }
        if !self.expanded_paths.insert(path.clone()) {
            return true;
        }
        self.expansion_changed.emit((path.clone(), true));
        // Insert only the rows the branch reveals when the projection is complete. A truncated
        // windowed projection cannot prove where the tail belongs, so it falls back to one full
        // (budget-limited) rebuild rather than splicing a row into the wrong slot.
        if !self.insert_expanded_rows(row, &path) {
            self.rebuild_projection();
        }
        if fetchable {
            // Host-driven and synchronous; see `TreeTableModel::fetch_more`.
            let _ = self.fetch_more(&path);
        }
        self.base.request_layout();
        self.base.request_redraw();
        true
    }

    /// Whether expanding a branch asks the model for more children.
    pub fn lazy_loading(&self) -> bool {
        self.lazy_loading
    }

    /// Enables or disables fetch-on-expand.
    pub fn set_lazy_loading(&mut self, enabled: bool) {
        if self.lazy_loading == enabled {
            return;
        }
        self.lazy_loading = enabled;
        self.base.request_redraw();
    }

    /// Whether the loading placeholder row is being painted.
    pub fn loading_indicator_visible(&self) -> bool {
        self.loading_indicator_visible
    }

    /// Shows or hides the loading placeholder row.
    pub fn set_loading_indicator_visible(&mut self, visible: bool) {
        if self.loading_indicator_visible == visible {
            return;
        }
        self.loading_indicator_visible = visible;
        self.base.request_redraw();
    }

    /// The advisory fetch ceiling, in milliseconds. See the field docs for why it is advisory.
    pub fn fetch_timeout_ms(&self) -> u32 {
        self.fetch_timeout_ms
    }

    /// Sets the advisory fetch ceiling.
    pub fn set_fetch_timeout_ms(&mut self, timeout_ms: u32) {
        self.fetch_timeout_ms = timeout_ms;
    }

    /// Paths whose children are currently being fetched.
    pub fn loading_paths(&self) -> &[Vec<usize>] {
        &self.loading_paths
    }

    /// Whether the model can load more children below `path`.
    ///
    /// False while [`Self::lazy_loading`] is off: the flag is the host's statement that the model
    /// is lazy, and a control that fetched anyway would surprise an eager model.
    pub fn can_fetch_more(&self, path: &[usize]) -> bool {
        self.lazy_loading && self.model.as_ref().is_some_and(|model| model.can_fetch_more(path))
    }

    /// Asks the model for more children below `path` and reports the outcome.
    ///
    /// **Synchronous and host-driven.** `fetch_started` is emitted before the model is called and
    /// `fetch_finished` after it returns, so a subscriber sees a complete pair even when the
    /// model answers immediately. A model that cannot answer synchronously returns `false` here
    /// (announcing a failed fetch), keeps the path pending, and calls [`Self::finish_fetch`] when
    /// its background work completes — the control does not start an async runtime for it.
    pub fn fetch_more(&mut self, path: &[usize]) -> bool {
        if !self.can_fetch_more(path) {
            return false;
        }
        if !self.loading_paths.iter().any(|pending| pending == path) {
            self.loading_paths.push(path.to_vec());
        }
        self.loading_indicator_visible = true;
        self.fetch_started.emit(path.to_vec());
        let changed = self.model.as_ref().is_some_and(|model| model.fetch_more(path));
        self.finish_fetch(path, changed);
        changed
    }

    /// Completes a fetch the host performed on its own schedule.
    ///
    /// Removes `path` from [`Self::loading_paths`], hides the placeholder once the last pending
    /// path finishes, and emits `fetch_finished`. `changed` says whether the model grew, so a
    /// successful background load rebuilds the visible projection exactly once.
    pub fn finish_fetch(&mut self, path: &[usize], changed: bool) {
        self.loading_paths.retain(|pending| pending != path);
        self.loading_indicator_visible = !self.loading_paths.is_empty();
        if changed {
            self.rebuild_projection();
            self.base.request_layout();
        }
        self.fetch_finished.emit((path.to_vec(), changed));
        self.base.request_redraw();
    }

    /// Collapses row.
    pub fn collapse_row(&mut self, row: usize) -> bool {
        let Some(path) = self.row_path(row).map(ToOwned::to_owned) else {
            return false;
        };
        if !self.expanded_paths.remove(&path) {
            return true;
        }
        self.expanded_paths.retain(|expanded| !Self::is_descendant_of(expanded, &path));
        self.expansion_changed.emit((path.clone(), false));
        if !self.remove_expanded_rows(&path) {
            self.rebuild_projection();
        }
        self.base.request_layout();
        self.base.request_redraw();
        true
    }

    /// Toggles row expansion state.
    pub fn toggle_row_expanded(&mut self, row: usize) -> bool {
        match self.is_row_expanded(row) {
            Some(true) => self.collapse_row(row),
            Some(false) => self.expand_row(row),
            None => false,
        }
    }

    /// Expands every branch in the tree.
    ///
    /// Returns how many branches changed state. The projection is rebuilt once after the state is
    /// collected, rather than once per `expand_row` call.
    pub fn expand_all(&mut self) -> usize {
        let Some(model) = self.model.clone() else {
            return 0;
        };
        let mut paths = Vec::new();
        self.collect_paths(model.as_ref(), None, model.root_count(), &mut paths);
        let mut changed = 0usize;
        for path in paths {
            if self.path_has_children(&path) && self.expanded_paths.insert(path.clone()) {
                self.expansion_changed.emit((path, true));
                changed += 1;
            }
        }
        if changed > 0 {
            self.rebuild_projection();
            self.base.request_layout();
            self.base.request_redraw();
        }
        changed
    }

    /// Collapses every branch in the tree.
    pub fn collapse_all(&mut self) -> usize {
        let mut paths: Vec<Vec<usize>> = self.expanded_paths.iter().cloned().collect();
        // Deepest first keeps the signal order consistent with a sequence of individual collapses.
        paths.sort_by_key(|left| core::cmp::Reverse(left.len()));
        let changed = paths.len();
        self.expanded_paths.clear();
        for path in paths {
            self.expansion_changed.emit((path, false));
        }
        if changed > 0 {
            self.rebuild_projection();
            self.base.request_layout();
            self.base.request_redraw();
        }
        changed
    }

    // ── Expansion persistence (V-004) ──

    /// Every expanded branch, keyed by its model path.
    ///
    /// The paths are the same ones [`TreeTableModel`] addresses its nodes with, so they survive a
    /// model reload that renumbers the visible rows.
    pub fn expanded_paths(&self) -> Vec<Vec<usize>> {
        self.expanded_paths.iter().cloned().collect()
    }

    /// Restores an expansion snapshot captured by [`Self::expanded_paths`].
    ///
    /// The snapshot replaces the current state. It is retained, so [`Self::set_model`] replays it
    /// after a model reset: a host can restore once and keep it across reloads.
    pub fn restore_expanded_paths(&mut self, paths: &[Vec<usize>]) {
        self.saved_expansion = paths.to_vec();
        self.expanded_paths.clear();
        self.expanded_paths.extend(paths.iter().cloned());
        self.rebuild_projection();
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Replays the retained snapshot against the current model.
    fn restore_saved_expansion(&mut self) {
        let saved = self.saved_expansion.clone();
        for path in saved {
            if self.path_has_children(&path) || (self.lazy_loading && self.can_fetch_more(&path)) {
                self.expanded_paths.insert(path);
            }
        }
    }

    /// Collects every node path in model order, depth-first.
    fn collect_paths(
        &mut self,
        model: &dyn TreeTableModel,
        parent: Option<&[usize]>,
        count: usize,
        out: &mut Vec<Vec<usize>>,
    ) {
        for child in self.ordered_children(model, parent, count) {
            let mut path = parent.map(ToOwned::to_owned).unwrap_or_default();
            path.push(child);
            out.push(path.clone());
            let child_count = model.child_count(&path);
            if child_count > 0 {
                self.collect_paths(model, Some(&path), child_count, out);
            }
        }
    }

    /// Inserts the rows below an expanded branch, returning whether it could do so incrementally.
    fn insert_expanded_rows(&mut self, row: usize, path: &[usize]) -> bool {
        let Some(model) = self.model.clone() else {
            return false;
        };
        let Some(depth) = self.row_depth(row) else {
            return false;
        };
        let remaining = if self.windowed_projection {
            self.projection_budget().saturating_sub(self.visible_rows.len()).saturating_add(1)
        } else {
            usize::MAX
        };
        let mut added = Vec::new();
        let mut child_path = path.to_vec();
        let child_count = model.child_count(path);
        let complete = self.flatten_children(
            model.as_ref(),
            &mut added,
            &mut child_path,
            depth + 1,
            Some(path),
            child_count,
            remaining,
        );
        if !complete && self.windowed_projection {
            return false;
        }
        let previous_path = self.selected_path();
        self.visible_rows.splice(row.saturating_add(1)..row.saturating_add(1), added);
        self.projection_truncated = false;
        self.restore_selection_by_path(previous_path);
        self.rebuild_search_rows();
        self.projection_changed.emit(self.visible_rows.len());
        true
    }

    /// Removes the rows below a collapsed branch, returning whether it could do so incrementally.
    fn remove_expanded_rows(&mut self, path: &[usize]) -> bool {
        let previous_path = self.selected_path();
        let before = self.visible_rows.len();
        self.visible_rows.retain(|row| !Self::is_descendant_of(&row.path, path));
        let removed = before.saturating_sub(self.visible_rows.len());
        if removed > 0 {
            self.rebuild_search_rows();
        }
        if self.windowed_projection && self.projection_truncated {
            // The rows below the removed section were never materialized; refill the window.
            return false;
        }
        self.restore_selection_by_path(previous_path);
        // A collapse can shrink the projection below the current row-unit offset.
        self.scroll_row = self.scroll_row.min(self.visible_rows.len().saturating_sub(1));
        if removed > 0 {
            self.projection_changed.emit(self.visible_rows.len());
        }
        true
    }

    /// Flattens the children of `parent` into `acc`, with the same budget rule as a full rebuild.
    #[allow(clippy::too_many_arguments)]
    fn flatten_children(
        &mut self,
        model: &dyn TreeTableModel,
        acc: &mut Vec<VisibleRow>,
        path: &mut Vec<usize>,
        depth: usize,
        parent: Option<&[usize]>,
        child_count: usize,
        budget: usize,
    ) -> bool {
        for child in self.ordered_children(model, parent, child_count) {
            path.push(child);
            let keep_going = self.flatten_path(model, acc, path, depth, budget);
            path.pop();
            if !keep_going {
                return false;
            }
        }
        true
    }

    /// The selected row's model path, used to hold its identity across a splice.
    fn selected_path(&self) -> Option<Vec<usize>> {
        self.selected_row.and_then(|row| self.visible_rows.get(row).map(|row| row.path.clone()))
    }

    /// Re-points the selection at the same path after rows were inserted or removed.
    fn restore_selection_by_path(&mut self, previous: Option<Vec<usize>>) {
        let restored =
            previous.and_then(|path| self.visible_rows.iter().position(|row| row.path == path));
        if restored != self.selected_row {
            self.selected_row = restored;
            self.selection_changed.emit(self.selected_row);
        }
    }

    /// Clears the selection and announces the absence.
    ///
    /// Repaints: the selected-row wash is painted from `selected_row`.
    pub fn clear_selection(&mut self) {
        if self.selected_row.is_none() {
            return;
        }
        self.selected_row = None;
        self.selection_changed.emit(None);
        self.base.request_redraw();
    }

    /// Selects a visible row.
    pub fn select_row(&mut self, row: usize) -> bool {
        if row >= self.visible_rows.len() {
            return false;
        }
        if self.selected_row == Some(row) {
            return true;
        }
        self.selected_row = Some(row);
        self.selection_changed.emit(self.selected_row);
        self.base.request_redraw();
        true
    }

    fn path_has_children(&self, path: &[usize]) -> bool {
        self.model.as_ref().map(|model| model.child_count(path) > 0).unwrap_or(false)
    }

    /// Rebuilds the visible first-column labels and publishes them to an attached find bar (W10-02).
    fn rebuild_search_rows(&mut self) {
        let mut rows = Vec::with_capacity(self.visible_rows.len());
        if let Some(model) = self.model.clone() {
            for visible in &self.visible_rows {
                let mut text = String::new();
                if !model.fill_data(&visible.path, 0, &mut text) {
                    if let Some(value) = model.data(&visible.path, 0) {
                        text.push_str(&value);
                    }
                }
                rows.push(text);
            }
        }
        self.search_rows = rows;
        self.publish_tree_search_source();
    }

    /// Writes the current visible-row labels into an attached bar's shared source cell.
    fn publish_tree_search_source(&self) {
        let Some(binding) = self.tree_find_bar.as_ref() else {
            return;
        };
        let Some(handle) = binding.source.as_ref() else {
            return;
        };
        let source = Arc::new(VisibleTreeTableRows { rows: Arc::new(self.search_rows.clone()) });
        *handle.borrow_mut() = Some(source);
    }

    fn rebuild_projection(&mut self) {
        let previous_selection = self.selected_row;
        // A row index names the *previous* projection. A rebuild can renumber the same rows
        // (sorting or collapsing), so hold each addressed record by its path and re-resolve it
        // afterwards; the raw index would silently name whichever node lands there now.
        let selected_path = self.selected_path();
        let editing_path = self.editing.and_then(|(row, column)| {
            self.visible_rows.get(row).map(|visible| (visible.path.clone(), column))
        });
        let hovered_path = self
            .hovered_row
            .and_then(|row| self.visible_rows.get(row).map(|visible| visible.path.clone()));
        let mut next = Vec::new();
        let Some(model) = self.model.clone() else {
            self.visible_rows = next;
            self.rebuild_search_rows();
            self.projection_truncated = false;
            self.selected_row = None;
            self.hovered_row = None;
            self.editing = None;
            self.scroll_row = 0;
            self.projection_changed.emit(0);
            self.announce_selection_change(previous_selection);
            return;
        };

        let budget = self.projection_budget();
        let mut truncated = false;
        for root in self.ordered_children(model.as_ref(), None, model.root_count()) {
            let mut path = vec![root];
            if !self.flatten_path(model.as_ref(), &mut next, &mut path, 0, budget) {
                truncated = true;
                break;
            }
        }

        self.visible_rows = next;
        self.rebuild_search_rows();
        self.projection_truncated = truncated;
        self.selected_row = selected_path
            .and_then(|path| self.visible_rows.iter().position(|row| row.path == path));
        self.hovered_row =
            hovered_path.and_then(|path| self.visible_rows.iter().position(|row| row.path == path));
        self.editing = editing_path.and_then(|(path, column)| {
            self.visible_rows.iter().position(|row| row.path == path).map(|row| (row, column))
        });
        // A collapse (or a shorter model) can leave the row-unit scroll offset past the end; a
        // paint starting there would show blank rows, so the offset is clamped to the last row.
        self.scroll_row = self.scroll_row.min(self.visible_rows.len().saturating_sub(1));
        self.projection_changed.emit(self.visible_rows.len());
        self.announce_selection_change(previous_selection);
    }

    /// Emits `selection_changed` when a projection rebuild cleared or moved the selection.
    ///
    /// # The defect this closes (BLUE-issue E-20)
    ///
    /// Collapsing a row (or replacing the model) can remove the selected row from the visible
    /// projection, so `selected_row` silently becomes `None` while only `projection_changed` fires.
    /// A subscriber saw the selection disappear with no `selection_changed`, which is inconsistent
    /// with `clear_model`, which *does* announce it. Announcing from the one place the selection can
    /// change keeps every path \u2014 collapse, model swap, clear \u2014 reporting the same fact.
    fn announce_selection_change(&self, previous: Option<usize>) {
        if self.selected_row != previous {
            self.selection_changed.emit(self.selected_row);
        }
    }

    /// Flattens `path` into `acc`, stopping at `budget` rows.
    ///
    /// Returns `false` when the budget was reached, which lets the caller stop walking the
    /// remaining roots and report a truncated projection.
    fn flatten_path(
        &mut self,
        model: &dyn TreeTableModel,
        acc: &mut Vec<VisibleRow>,
        path: &mut Vec<usize>,
        depth: usize,
        budget: usize,
    ) -> bool {
        if acc.len() >= budget {
            return false;
        }
        acc.push(VisibleRow { path: path.clone(), depth });

        if !self.expanded_paths.contains(path) {
            return true;
        }

        let child_count = model.child_count(path);
        let children = self.ordered_children(model, Some(path.as_slice()), child_count);
        for child_index in children {
            path.push(child_index);
            let keep_going = self.flatten_path(model, acc, path, depth + 1, budget);
            let _ = path.pop();
            if !keep_going {
                return false;
            }
        }
        true
    }

    /// The child indices below `parent` in painted order.
    ///
    /// Model order is preserved unless a sort column is set. Keys are normalised through the
    /// configured role and case policy and cached by path, so a rebuild does not re-lowercase (and
    /// re-parse) every child again; the cache is dropped when the sort inputs or the data
    /// generation change.
    fn ordered_children(
        &mut self,
        model: &dyn TreeTableModel,
        parent: Option<&[usize]>,
        count: usize,
    ) -> Vec<usize> {
        let children: Vec<usize> = (0..count).collect();
        let Some(column) = self.sort_column else {
            return children;
        };
        let generation = self.data_generation.load(Ordering::Relaxed);
        if generation != self.sort_key_generation {
            self.sort_key_cache.clear();
            self.sort_key_generation = generation;
        }
        let mut keyed: Vec<(SortKey, usize)> = Vec::with_capacity(children.len());
        // One scratch path is reused for every child. The old form allocated a fresh `Vec` per
        // child just to look the key up, so a wide branch cloned its parent prefix once per row
        // (V-011). The only owned path left is the cache key itself, which must outlive the walk.
        let mut path: Vec<usize> = parent.map(ToOwned::to_owned).unwrap_or_default();
        for child in &children {
            path.push(*child);
            let key = match self.sort_key_cache.get(path.as_slice()) {
                Some(key) => key.clone(),
                None => {
                    let raw = model.sort_key(&path, column).unwrap_or_default();
                    let key = normalise_sort_key(&raw, self.sort_role, self.case_sensitive);
                    self.sort_key_cache.insert(path.clone(), key.clone());
                    key
                }
            };
            path.pop();
            keyed.push((key, *child));
        }
        keyed.sort_by(|a, b| compare_sort_keys(&a.0, &b.0).then(a.1.cmp(&b.1)));
        if self.sort_descending {
            keyed.reverse();
        }
        keyed.into_iter().map(|(_, child)| child).collect()
    }

    fn row_at(&self, y: i32) -> Option<usize> {
        let rect = self.base.geometry();
        let top = rect.y + self.header_offset();
        if y < top || y >= rect.y + rect.height as i32 {
            return None;
        }
        let local = (y - top).max(0) as usize;
        let index = local / self.row_height as usize + self.scroll_row;
        (index < self.visible_rows.len()).then_some(index)
    }

    /// The visible row a point falls on, if any.
    ///
    /// The public form of the hit test the press handling uses, so a context-menu handler resolves
    /// the row the user pointed at instead of the previously selected one (feedback C-9). Only the
    /// vertical band is consulted, exactly as a left press does.
    pub fn row_index_at(&self, point: Point) -> Option<usize> {
        self.row_at(point.y)
    }

    // ── In-place editing (RW-18) ──

    /// Installs the display/editor delegate, replacing any previous one.
    ///
    /// The delegate is the same [`ItemDelegate`] protocol `TableWidget` uses (create, seed, place,
    /// read back, close), addressed with `row = the visible row` and the real column index. A
    /// host that already edits a table therefore keeps one editing vocabulary for both controls.
    pub fn set_delegate(&mut self, delegate: Arc<dyn ItemDelegate>) {
        self.delegate = Some(delegate);
    }

    /// Whether a delegate is installed.
    pub fn has_delegate(&self) -> bool {
        self.delegate.is_some()
    }

    /// The installed delegate, if any.
    pub fn delegate_ref(&self) -> Option<&Arc<dyn ItemDelegate>> {
        self.delegate.as_ref()
    }

    /// Begins an in-place edit of `(row, column)`, returning the editor the delegate built.
    ///
    /// The editor is placed over the cell's painted rectangle, derived from the same
    /// `Self::column_span` and header offset the paint loop reads, so an editor cannot land on a
    /// cell it was not opened for. Returns `None` when there is no delegate or model, or the
    /// address is out of range.
    pub fn begin_edit(&mut self, row: usize, column: usize) -> Option<Box<dyn Widget>> {
        let delegate = self.delegate.clone()?;
        if row >= self.visible_rows.len() || column >= self.column_count() {
            return None;
        }
        // A cell scrolled behind the frozen column has no painted rectangle of its own.
        let (x, width) = self.visible_column_span(column)?;
        let mut editor = delegate.create_editor(&mut self.base, row, column)?;
        delegate.set_editor_data(editor.as_mut(), row, column);
        let rect = self.base.geometry();
        let y = rect.y
            + self.header_offset()
            + (row as i32 - self.scroll_row as i32) * self.row_height as i32;
        delegate.update_editor_geometry(editor.as_mut(), Rect::new(x, y, width, self.row_height));
        self.editing = Some((row, column));
        self.base.request_redraw();
        Some(editor)
    }

    /// Reads the current text back out of an editor and commits it, returning that text.
    pub fn commit_edit(&mut self, editor: &dyn Widget) -> Option<String> {
        let delegate = self.delegate.clone()?;
        let (row, column) = self.editing?;
        let text = delegate.get_editor_data(editor, row, column);
        delegate.close_editor(editor);
        self.editing = None;
        self.base.request_redraw();
        text
    }

    /// Abandons an in-place edit without committing it.
    pub fn cancel_edit(&mut self) {
        if self.editing.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// The `(visible row, column)` an edit is open on, if any.
    pub fn editing_cell(&self) -> Option<(usize, usize)> {
        self.editing
    }

    /// The vertical room the column-title row takes.
    fn header_offset(&self) -> i32 {
        if self.show_header {
            self.row_height as i32
        } else {
            0
        }
    }

    /// Whether `row` is a branch (has children).
    fn row_has_children(&self, row: usize) -> bool {
        let Some(path) = self.row_path(row) else {
            return false;
        };
        self.model.as_ref().is_some_and(|model| model.child_count(path) > 0)
    }

    /// The disclosure glyph box on `row`'s first cell (V-12).
    ///
    /// One derivation for the paint and the press test, so the glyph a click lands on is the
    /// glyph that was drawn.
    fn row_disclosure_rect(&self, row: usize) -> Option<Rect> {
        if !self.row_has_children(row) {
            return None;
        }
        let rect = self.base.geometry();
        if row < self.scroll_row {
            return None;
        }
        let y = rect
            .y
            .saturating_add(self.header_offset())
            .saturating_add((row - self.scroll_row) as i32 * self.row_height as i32);
        if y >= rect.y.saturating_add(rect.height as i32) {
            return None;
        }
        let depth = self.row_depth(row).unwrap_or(0) as i32;
        let x = rect.x.saturating_add(4).saturating_add(depth.saturating_mul(self.indent as i32));
        let side = self.row_height.min(12);
        Some(Rect::new(x, y.saturating_add((self.row_height as i32 - side as i32) / 2), side, side))
    }

    /// The visible row of `row`'s parent, if it has one (V-15).
    fn parent_row(&self, row: usize) -> Option<usize> {
        let path = self.row_path(row)?;
        if path.len() <= 1 {
            return None;
        }
        let parent = &path[..path.len() - 1];
        self.visible_rows.iter().position(|candidate| candidate.path.as_slice() == parent)
    }

    /// The first visible row.
    pub fn scroll_row(&self) -> usize {
        self.scroll_row
    }

    /// Sets the first visible row, clamped to the projection.
    pub fn set_scroll_row(&mut self, row: usize) {
        // In windowed mode the projection stops near the viewport, so a scroll past its end
        // re-materializes it with a budget that reaches the requested row.
        if self.windowed_projection
            && self.projection_truncated
            && row >= self.visible_rows.len().saturating_sub(self.window_overscan)
        {
            self.scroll_row = row;
            self.rebuild_projection();
        }
        let max = self.visible_rows.len().saturating_sub(1);
        let next = row.min(max);
        if next == self.scroll_row {
            return;
        }
        self.scroll_row = next;
        self.base.request_redraw();
    }

    /// Indent per depth level in pixels.
    pub fn indent(&self) -> u32 {
        self.indent
    }

    /// Sets the indent per depth level.
    pub fn set_indent(&mut self, indent: u32) {
        let indent = indent.min(64);
        if self.indent == indent {
            return;
        }
        self.indent = indent;
        self.base.request_redraw();
    }

    /// Whether the column-title row is painted.
    pub fn show_header(&self) -> bool {
        self.show_header
    }

    /// Enables or disables the column-title row.
    pub fn set_show_header(&mut self, show: bool) {
        if self.show_header == show {
            return;
        }
        self.show_header = show;
        self.base.request_redraw();
    }

    /// Whether the column-title row is painted (`show_header`'s alias).
    pub fn header_visible(&self) -> bool {
        self.show_header
    }

    /// Shows or hides the column-title row (`set_show_header`'s alias).
    pub fn set_header_visible(&mut self, visible: bool) {
        self.set_show_header(visible);
    }

    /// The header labels supplied by the host.
    pub fn header_labels(&self) -> &[String] {
        &self.header_labels
    }

    /// Replaces the header labels, taking precedence over [`TreeTableModel::column_name`].
    pub fn set_header_labels(&mut self, labels: &[&str]) {
        self.header_labels = labels.iter().map(|label| (*label).to_string()).collect();
        self.base.request_redraw();
    }

    /// Whether a double-click on a branch expands or collapses it.
    pub fn expands_on_double_click(&self) -> bool {
        self.expands_on_double_click
    }

    /// Enables or disables double-click expansion.
    pub fn set_expands_on_double_click(&mut self, expands: bool) {
        self.expands_on_double_click = expands;
    }

    /// Whether the middle button toggles a branch.
    pub fn middle_click_expands(&self) -> bool {
        self.middle_click_expands
    }

    /// Enables or disables middle-button expansion.
    pub fn set_middle_click_expands(&mut self, expands: bool) {
        self.middle_click_expands = expands;
    }

    /// The signal emitted with the row a double-click activated.
    pub fn row_activated_signal(&self) -> &Signal1<usize> {
        &self.row_activated
    }

    /// The column whose sibling order is sorted, if any.
    pub fn sort_column(&self) -> Option<usize> {
        self.sort_column
    }

    /// Whether the sibling sort is descending.
    pub fn sort_descending(&self) -> bool {
        self.sort_descending
    }

    /// Sorts siblings by `column`, or restores model order with `None`.
    pub fn set_sort_column(&mut self, column: Option<usize>) {
        let column = column.filter(|column| *column < self.column_count());
        if self.sort_column == column {
            return;
        }
        self.sort_column = column;
        self.sort_descending = false;
        self.sort_key_cache.clear();
        self.sort_key_generation = self.data_generation.load(Ordering::Relaxed);
        self.rebuild_projection();
        self.base.request_redraw();
    }

    /// Toggles the sort direction of `column`, selecting it when it was not sorted.
    pub fn toggle_sort_column(&mut self, column: usize) {
        if column >= self.column_count() {
            return;
        }
        if self.sort_column == Some(column) {
            self.sort_descending = !self.sort_descending;
        } else {
            self.sort_column = Some(column);
            self.sort_descending = false;
        }
        let descending = self.sort_descending;
        self.sort_key_cache.clear();
        self.sort_key_generation = self.data_generation.load(Ordering::Relaxed);
        self.rebuild_projection();
        self.sort_changed.emit((column, descending));
        self.base.request_redraw();
    }

    /// How sibling sort keys are compared.
    pub fn sort_role(&self) -> TreeTableSortRole {
        self.sort_role
    }

    /// Sets how sibling sort keys are compared.
    pub fn set_sort_role(&mut self, role: TreeTableSortRole) {
        if self.sort_role == role {
            return;
        }
        self.sort_role = role;
        self.sort_key_cache.clear();
        self.rebuild_projection();
        self.base.request_redraw();
    }

    /// Whether text sort keys are compared case-sensitively.
    pub fn case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    /// Sets the case policy for text sort keys.
    pub fn set_case_sensitive(&mut self, case_sensitive: bool) {
        if self.case_sensitive == case_sensitive {
            return;
        }
        self.case_sensitive = case_sensitive;
        self.sort_key_cache.clear();
        self.rebuild_projection();
        self.base.request_redraw();
    }

    /// Whether the projection materializes only the rows around the viewport.
    pub fn windowed_projection(&self) -> bool {
        self.windowed_projection
    }

    /// The materialisation strategy in its named form.
    pub fn projection_strategy(&self) -> TreeTableProjectionStrategy {
        if self.windowed_projection {
            TreeTableProjectionStrategy::Windowed
        } else {
            TreeTableProjectionStrategy::Eager
        }
    }

    /// Sets the materialisation strategy.
    pub fn set_projection_strategy(&mut self, strategy: TreeTableProjectionStrategy) {
        self.set_windowed_projection(strategy == TreeTableProjectionStrategy::Windowed);
    }

    /// Enables or disables the windowed projection.
    ///
    /// On by default: a large tree's expansion must not flatten the whole document to paint the
    /// viewport. When on, a rebuild materializes only the rows the viewport can show plus
    /// overscan, so opening a branch of a large tree stops flattening as soon as the visible
    /// window is full. [`Self::projection_truncated`] says whether more rows remain, and
    /// scrolling extends the projection on demand. Turning it off restores the eager projection
    /// for a caller that needs `row_count` to describe the whole tree.
    pub fn set_windowed_projection(&mut self, windowed: bool) {
        if self.windowed_projection == windowed {
            return;
        }
        self.windowed_projection = windowed;
        self.rebuild_projection();
        self.base.request_layout();
        self.base.request_redraw();
    }

    /// Whether the last projection stopped before the end of the tree.
    pub fn projection_truncated(&self) -> bool {
        self.projection_truncated
    }

    /// The column whose header band covers `pos`, when the header row is shown.
    fn header_column_at(&self, pos: Point) -> Option<usize> {
        if !self.show_header {
            return None;
        }
        let rect = self.base.geometry();
        let band = Rect::new(rect.x, rect.y, rect.width, self.row_height);
        if !band.contains_point(pos) {
            return None;
        }
        (0..self.column_count()).find(|column| {
            let Some((x, width)) = self.visible_column_span(*column) else {
                return false;
            };
            pos.x >= x && pos.x < x.saturating_add(width as i32)
        })
    }

    /// How many rows the projection may materialize.
    fn projection_budget(&self) -> usize {
        if !self.windowed_projection {
            return usize::MAX;
        }
        let capacity = (self.base.geometry().height / self.row_height.max(1)) as usize;
        self.scroll_row
            .saturating_add(capacity)
            .saturating_add(self.window_overscan)
            .max(capacity)
            .max(1)
    }

    fn is_descendant_of(path: &[usize], ancestor: &[usize]) -> bool {
        path.len() > ancestor.len() && path[..ancestor.len()] == *ancestor
    }
}

/// UX-03: the tree table publishes the same empty/error captions as the rest of the family.
impl crate::widget::view_widgets::CollectionState for TreeTable {
    fn collection_placeholder(&self) -> &crate::widget::view_widgets::CollectionPlaceholder {
        &self.placeholder
    }

    fn collection_placeholder_mut(
        &mut self,
    ) -> &mut crate::widget::view_widgets::CollectionPlaceholder {
        &mut self.placeholder
    }
}

impl Widget for TreeTable {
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
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::TREE_TABLE_DEFAULT_WIDTH,
            crate::widget::metrics::dimensions::TREE_TABLE_DEFAULT_HEIGHT,
        )
    }

    /// A scrolling tree table's floor is a gesture-sized box (W5-41).
    fn minimum_size_hint(&self) -> crate::core::Size {
        crate::core::Size::new(
            crate::widget::metrics::dimensions::ELASTIC_MIN_WIDTH,
            crate::widget::metrics::dimensions::ELASTIC_MIN_HEIGHT,
        )
    }

    /// A tree table absorbs the free room on the parent's major axis (W5-41).
    fn default_layout_params(&self) -> crate::layout::LayoutParams {
        crate::layout::LayoutParams::filled()
    }

    /// Selects the row under the pointer, then asks the host for a menu about it.
    ///
    /// Both halves describe the same row: the signal alone left the host acting on the previous
    /// selection because a right press did not move it (feedback C-9). A point outside the rows
    /// answers `false`.
    fn context_menu_event(&mut self, pos: Point) -> bool {
        let Some(row) = self.row_at(pos.y) else {
            return false;
        };
        let _ = self.select_row(row);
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
    ///
    /// # Payload mapping
    ///
    /// A hub name carries no value, so a `Signal1<T>` needs a conversion. The one used here is the
    /// same spelling the property side uses, so a designer reads one representation per kind: a
    /// number as `Int`, a float as `Float`, a flag as `Bool`, text as `String`, and a structured
    /// payload as its debug spelling. A `None` maps to `Null`, which is the same value an absent
    /// optional property uses — so "no selection" is distinguishable from "selection 0".
    fn event_signal_dyn(&self, name: &str) -> Option<crate::signal::EventSignalRef> {
        use crate::signal::EventSignalRef;
        match name {
            "projection_changed" => {
                Some(EventSignalRef::mapped("projection_changed", &self.projection_changed, |v| {
                    CapabilityValue::UInt(*v as u64)
                }))
            }
            "selection_changed" => {
                Some(EventSignalRef::mapped("selection_changed", &self.selection_changed, |v| {
                    match v {
                        Some(value) => CapabilityValue::UInt(*value as u64),
                        None => CapabilityValue::Null,
                    }
                }))
            }
            "context_menu_requested" => Some(EventSignalRef::mapped(
                "context_menu_requested",
                &self.context_menu_requested,
                |v| crate::widget::capability::CapabilityValue::String(format!("{},{}", v.x, v.y)),
            )),
            "expansion_changed" => {
                Some(EventSignalRef::mapped("expansion_changed", &self.expansion_changed, |v| {
                    crate::widget::capability::CapabilityValue::Tuple(crate::compat::Vec::from([
                        crate::widget::capability::CapabilityValue::Tuple(
                            v.0.iter()
                                .map(|item| {
                                    crate::widget::capability::CapabilityValue::UInt(*item as u64)
                                })
                                .collect(),
                        ),
                        crate::widget::capability::CapabilityValue::Bool(v.1),
                    ]))
                }))
            }
            "sort_changed" => {
                Some(EventSignalRef::mapped("sort_changed", &self.sort_changed, |v| {
                    crate::widget::capability::CapabilityValue::Tuple(crate::compat::Vec::from([
                        crate::widget::capability::CapabilityValue::UInt(v.0 as u64),
                        crate::widget::capability::CapabilityValue::Bool(v.1),
                    ]))
                }))
            }
            "fetch_started" => {
                Some(EventSignalRef::mapped("fetch_started", &self.fetch_started, |v| {
                    crate::widget::capability::CapabilityValue::Tuple(
                        v.iter()
                            .map(|item| {
                                crate::widget::capability::CapabilityValue::UInt(*item as u64)
                            })
                            .collect(),
                    )
                }))
            }
            "fetch_finished" => {
                Some(EventSignalRef::mapped("fetch_finished", &self.fetch_finished, |v| {
                    crate::widget::capability::CapabilityValue::Tuple(crate::compat::Vec::from([
                        crate::widget::capability::CapabilityValue::Tuple(
                            v.0.iter()
                                .map(|item| {
                                    crate::widget::capability::CapabilityValue::UInt(*item as u64)
                                })
                                .collect(),
                        ),
                        crate::widget::capability::CapabilityValue::Bool(v.1),
                    ]))
                }))
            }
            _ => None,
        }
    }
}

/// `TreeTable`'s property contract.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_view.in.rs` / `access_write_view.in.rs` dispatch, so callers see
/// the same coercions and the same errors as before. `TreeTable` reports
/// `WidgetKind::TreeView`, which it shares with `TreeView`; dispatching on the
/// concrete type here keeps the two contracts from answering for each other.
impl WidgetProperties for TreeTable {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "has_model" => Ok(CapabilityValue::Bool(self.has_model())),
            "row_count" => Ok(CapabilityValue::UInt(self.row_count() as u64)),
            "column_count" => Ok(CapabilityValue::UInt(self.column_count() as u64)),
            "selected_row" => match self.selected_row() {
                Some(row) => Ok(CapabilityValue::UInt(row as u64)),
                None => Ok(CapabilityValue::Null),
            },
            "row_height" => Ok(CapabilityValue::UInt(self.row_height() as u64)),
            "column_width" => Ok(CapabilityValue::UInt(self.column_width() as u64)),
            "header_visible" => Ok(CapabilityValue::Bool(self.header_visible())),
            "expands_on_double_click" => Ok(CapabilityValue::Bool(self.expands_on_double_click())),
            "middle_click_expands" => Ok(CapabilityValue::Bool(self.middle_click_expands())),
            "sort_role" => Ok(CapabilityValue::String(
                tree_table_sort_role_to_str(self.sort_role()).to_string(),
            )),
            "case_sensitive" => Ok(CapabilityValue::Bool(self.case_sensitive())),
            "projection_strategy" => Ok(CapabilityValue::String(
                projection_strategy_to_str(self.projection_strategy()).to_string(),
            )),
            "lazy_loading" => Ok(CapabilityValue::Bool(self.lazy_loading())),
            "loading_indicator_visible" => {
                Ok(CapabilityValue::Bool(self.loading_indicator_visible()))
            }
            "fetch_timeout_ms" => Ok(CapabilityValue::UInt(self.fetch_timeout_ms() as u64)),
            "projection_state" => {
                let selected = match self.selected_row() {
                    Some(row) => format!("Some({row})"),
                    None => "None".to_string(),
                };
                Ok(CapabilityValue::String(format!(
                    "rows={},selected={}",
                    self.row_count(),
                    selected
                )))
            }
            "indent" => Ok(CapabilityValue::UInt(self.indent() as u64)),
            "scroll_column" => Ok(CapabilityValue::UInt(self.scroll_column() as u64)),
            "show_header" => Ok(CapabilityValue::Bool(self.show_header())),
            "windowed_projection" => Ok(CapabilityValue::Bool(self.windowed_projection())),
            "sort_column" => Ok(match self.sort_column() { Some(column) => CapabilityValue::UInt(column as u64), None => CapabilityValue::Null }),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "selected_row" => match value {
                CapabilityValue::Null => {
                    self.clear_selection();
                    Ok(())
                }
                other => {
                    let row = expect_usize(other)?;
                    if self.select_row(row) || self.row_count() == 0 {
                        Ok(())
                    } else {
                        // `select_row` answers `false` for a row past the last one;
                        // the empty-table case is already accepted above, so what
                        // remains is an out-of-range index.
                        Err(CapabilityAccessError::OutOfRange)
                    }
                }
            },
            "row_height" => {
                self.set_row_height(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "column_width" => {
                self.set_column_width(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "header_visible" => {
                self.set_header_visible(expect_bool(value)?);
                Ok(())
            }
            "expands_on_double_click" => {
                self.set_expands_on_double_click(expect_bool(value)?);
                Ok(())
            }
            "middle_click_expands" => {
                self.set_middle_click_expands(expect_bool(value)?);
                Ok(())
            }
            "sort_role" => {
                self.set_sort_role(expect_tree_table_sort_role(value)?);
                Ok(())
            }
            "case_sensitive" => {
                self.set_case_sensitive(expect_bool(value)?);
                Ok(())
            }
            "projection_strategy" => {
                self.set_projection_strategy(expect_projection_strategy(value)?);
                Ok(())
            }
            "lazy_loading" => {
                self.set_lazy_loading(expect_bool(value)?);
                Ok(())
            }
            "loading_indicator_visible" => {
                self.set_loading_indicator_visible(expect_bool(value)?);
                Ok(())
            }
            "fetch_timeout_ms" => {
                self.set_fetch_timeout_ms(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            // Derived counts and the projection summary are computed from the
            // model, so they are refused as read-only rather than reported as
            // names this control does not know.
            "has_model" | "row_count" | "column_count" | "projection_state" => {
                Err(CapabilityAccessError::ReadOnlyProperty)
            }
            "indent" => {
                self.set_indent(crate::widget::capability::coercion::expect_u32(value)?);
                Ok(())
            }
            "scroll_column" => {
                self.set_scroll_column(crate::widget::capability::coercion::expect_usize(value)?);
                Ok(())
            }
            "show_header" => {
                self.set_show_header(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "windowed_projection" => {
                self.set_windowed_projection(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "sort_column" => {
                match value {
                    CapabilityValue::Null => self.set_sort_column(None),
                    other => self.set_sort_column(Some(crate::widget::capability::coercion::expect_usize(other)?)),
                }
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "has_model",
            "row_count",
            "column_count",
            "selected_row",
            "scroll_row",
            "row_height",
            "column_width",
            "header_visible",
            "expands_on_double_click",
            "middle_click_expands",
            "sort_role",
            "case_sensitive",
            "projection_strategy",
            "lazy_loading",
            "loading_indicator_visible",
            "fetch_timeout_ms",
            "indent",
            "scroll_column",
            "show_header",
            "windowed_projection",
            "sort_column",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `tree_table` publishes.
    ///
    /// `clear_model` is payload-free and executes here. `expand_row` /
    /// `collapse_row` / `select_row` need a row index and `set_model` needs a
    /// model object, so those are answered through the property route.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "clear_model" => {
                self.clear_model();
                Ok(())
            }
            "clear_selection" => {
                self.clear_selection();
                Ok(())
            }
            "set_model" | "expand_row" | "collapse_row" | "select_row" => {
                Err(CapabilityAccessError::OutOfRange)
            }
            _ => self.default_command(name),
        }
    }
}

impl Draw for TreeTable {
    fn draw(&mut self, context: &mut RenderContext) {
        // Apply an attached find bar's match before the frame is painted, so the selection
        // highlight and the scroll position land together (W5-09).
        self.poll_tree_find_bar();
        let _ = self.poll_list_state_host();
        // Companion edits apply before the frame is painted too, so a chooser click, a crumb
        // click and the count/aggregate pushes all land in the picture being drawn (W5-11b/c).
        self.poll_column_chooser();
        self.poll_header_menu();
        self.poll_grid_status_bar();
        self.poll_summary_row();
        self.poll_path_bar();
        let rect = self.base.geometry();

        // Chrome colours resolve explicit style first, then the theme's resolved style for
        // this control, and only then a literal. The theme step is what makes an appearance
        // switch visible; the surface, the border, the selected-row highlight, the cell
        // outlines and the text colour used to be hardcoded literals, so light and dark
        // rendered identically.
        //
        // The theme reads take and release the global manager's lock internally, so no guard
        // is held across the draw (the mutex is not re-entrant).
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("tree_table");
        let mut surface = style
            .background_color
            .or_else(|| theme.as_ref().and_then(|t| t.background_color))
            .unwrap_or(Color::WHITE);
        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(Color::BLACK);
        // `tree_table` is absent from `WidgetRole::for_kind_name`'s table, so it classifies as
        // `Surface` and resolves to `theme.colors.background` — the window's own fill. A panel
        // painted in that colour would be byte-identical to the frame behind it, so a resolved
        // surface equal to the window fill is re-derived a visible step away from it, the same
        // distinction `Colors::input_background` draws for a field.
        // One palette read for the surface, grid and accent roles (three theme locks before).
        let palette = crate::style::palette_shared();
        let window_fill = palette.as_ref().map(|colors| colors.background).unwrap_or(Color::WHITE);
        if surface == window_fill {
            surface = window_fill.blend(&ink, 0.08);
        }
        // A disabled tree table used to gate input only. Receding the ink toward the surface (the
        // crate's single disabled-ink rule) carries the header, cell text, grid and selection
        // chrome with it, while the rows keep their geometry. `tree_table:disabled` supplies the
        // palette's own disabled token for the surface.
        let ink = self.base.disabled_ink_on(ink, surface);
        let border = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .filter(|resolved| *resolved != surface)
            .unwrap_or_else(|| surface.blend(&ink, 0.20));
        // The cell grid is the theme's `outline_variant` — the **weak** separator role — so a
        // tree table's grid is visibly weaker than its `outline`-strength focus ring (§5.4), and so
        // it moves with a theme that tunes its separators. The local blend stays as the last rung for
        // a build with no theme.
        //
        // One source for the whole table family: `table_widget`, `virtual_table` and this control all
        // share the `Table`/`DataView` grid, so a theme cannot end up tuning one and not the others.
        let cell_border = palette
            .as_ref()
            .map(|colors| colors.outline_variant)
            .filter(|resolved| *resolved != surface)
            .unwrap_or_else(|| surface.blend(&ink, 0.10));
        // The selected row is a selection state, so it reads the theme's accent token and is
        // laid over the surface, which keeps it legible in either appearance.
        let accent = palette.as_ref().map(|colors| colors.primary).unwrap_or(Color::PRIMARY);
        let selected_bg = surface.blend(&accent, 0.30);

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

        if self.visible_rows.is_empty() {
            // UX-03: an empty table says so, in the language the rest of the collection family
            // uses. The header, when shown, keeps its own band so the caption sits under it.
            let top = if self.show_header { rect.y + self.row_height as i32 } else { rect.y };
            let body = Rect::new(
                rect.x,
                top,
                rect.width,
                rect.height.saturating_sub((top - rect.y).max(0) as u32),
            );
            crate::widget::view_widgets::paint_collection_placeholder(
                context,
                body,
                &self.placeholder,
                ink,
                effective_font(style),
            );
            return;
        }

        let columns = self.column_count();
        if columns == 0 {
            return;
        }

        let row_h = self.row_height as i32;
        // One font and one text buffer for the whole grid (see the cell loop below).
        let cell_font = effective_font(style);
        let mut cell_text = self.cell_text_scratch.borrow_mut();

        if self.show_header {
            let columns = self.column_count();
            let model_names = self.model.as_ref();
            for col in 0..columns {
                let Some((x, width)) = self.visible_column_span(col) else {
                    continue;
                };
                if x >= rect.x + rect.width as i32 {
                    break;
                }
                if x.saturating_add(width as i32) <= rect.x {
                    continue;
                }
                let band = Rect::new(x, rect.y, width, self.row_height);
                context.fill_rect(band, surface.blend(&ink, 0.08));
                // A sorted column reserves a trailing slot for its direction arrow (V-14).
                let sort_slot = if self.sort_column == Some(col) { 12 } else { 0 };
                let label = self
                    .header_labels
                    .get(col)
                    .map(String::as_str)
                    .filter(|label| !label.is_empty())
                    .or_else(|| model_names.and_then(|model| model.column_name(col)));
                if let Some(label) = label {
                    let label_band = Rect::new(
                        band.x,
                        band.y,
                        band.width.saturating_sub(sort_slot),
                        band.height,
                    );
                    context.draw_text_fitted_ellipsis(
                        crate::widget::base_widgets::measure_cache::text_line(
                            context, label_band, cell_font,
                        ),
                        label,
                        cell_font,
                        ink,
                        crate::widget::view_widgets::rtl_columns::leading_alignment(),
                    );
                }
                if sort_slot > 0 {
                    let side = band.height.min(10);
                    let icon_rect = Rect::new(
                        band.x + band.width as i32 - side as i32 - 2,
                        band.y + (band.height as i32 - side as i32) / 2,
                        side,
                        side,
                    );
                    let icon = if self.sort_descending {
                        crate::widget::IconName::ArrowDown
                    } else {
                        crate::widget::IconName::ArrowUp
                    };
                    crate::widget::draw_icon_at(context, icon_rect, ink, icon);
                }
            }
        }

        let top = rect.y + self.header_offset();
        for row in self.scroll_row..self.visible_rows.len() {
            let y = top + (row - self.scroll_row) as i32 * row_h;
            if y >= rect.y + rect.height as i32 {
                break;
            }

            if self.selected_row == Some(row) {
                context.fill_rect(Rect::new(rect.x, y, rect.width, self.row_height), selected_bg);
            } else if self.hovered_row == Some(row) {
                // A weaker wash than the selection, from the same accent: a row the pointer is over
                // is a *preview* of the row a click would select.
                context.fill_rect(
                    Rect::new(rect.x, y, rect.width, self.row_height),
                    surface.blend(&accent, 0.12),
                );
            }

            for col in 0..columns {
                let Some((x, width)) = self.visible_column_span(col) else {
                    continue;
                };
                if x >= rect.x + rect.width as i32 {
                    break;
                }
                if x.saturating_add(width as i32) <= rect.x {
                    continue;
                }

                context.draw_rect(Rect::new(x, y, width, self.row_height), cell_border);

                // One buffer and one font for the whole grid: this used to build a `String` per
                // visible cell (via `item`) and resolve the font twice per cell.
                cell_text.clear();
                if self.fill_item(row, col, &mut cell_text) {
                    let indent = if col == 0 {
                        self.row_depth(row).unwrap_or(0) as i32 * self.indent as i32
                    } else {
                        0
                    };
                    // The branch glyph sits in the indent gutter, so a branch and a leaf are
                    // distinguishable at a glance (V-12). The same rect is the press target.
                    let disclosure = if col == 0 { self.row_disclosure_rect(row) } else { None };
                    if let Some(box_rect) = disclosure {
                        let expanded = self.is_row_expanded(row).unwrap_or(false);
                        let icon = if expanded {
                            crate::widget::IconName::ChevronDown
                        } else {
                            crate::widget::IconName::ChevronRight
                        };
                        crate::widget::draw_icon_centered(
                            context,
                            box_rect,
                            box_rect.width.min(10),
                            ink.blend(&surface, 0.35),
                            icon,
                        );
                    }
                    // The indented cell is the band: `y + row_h / 2` as a `draw_text` origin put
                    // the glyph box's *top* edge on the row's middle line, drawing every label
                    // half a line low. The band starts after the indent, so the tree's hierarchy
                    // still reads while the line box is derived correctly. Fitting keeps a deep
                    // node's value inside its column.
                    let mut text_x = match disclosure {
                        Some(box_rect) => box_rect.x + box_rect.width as i32 + 2,
                        None => x + 4 + indent,
                    };
                    // A node icon sits between the disclosure gutter and the label (RW-10).
                    // Column 0 is the tree column, so only it carries the icon.
                    if col == 0 {
                        let icon_name = self.row_path(row).and_then(|path| {
                            self.model.as_ref().and_then(|model| model.node_icon(path))
                        });
                        if let Some(name) = icon_name {
                            let side = self.row_height.saturating_sub(6).clamp(1, 20);
                            let icon_rect = Rect::new(
                                text_x,
                                y + (self.row_height as i32 - side as i32) / 2,
                                side,
                                side,
                            );
                            crate::widget::draw_icon_named(context, icon_rect, ink, name);
                            text_x = text_x.saturating_add(side as i32 + 4);
                        }
                    }
                    let band = Rect::new(
                        text_x,
                        y,
                        (x + width as i32 - text_x).max(0) as u32,
                        self.row_height,
                    );
                    context.draw_text_fitted_ellipsis(
                        crate::widget::base_widgets::measure_cache::text_line(
                            context, band, cell_font,
                        ),
                        &cell_text,
                        cell_font,
                        ink,
                        if col == 0 {
                            crate::widget::view_widgets::rtl_columns::leading_alignment()
                        } else {
                            self.column_alignment(col)
                        },
                    );
                }
            }
        }

        // The loading placeholder occupies the row immediately below the branch being fetched,
        // which is where its first child will appear. Without it an expanded lazy branch is
        // indistinguishable from an empty one until the host's fetch completes.
        if self.loading_indicator_visible {
            if let Some(path) = self.loading_paths.first() {
                let slot = match self.visible_rows.iter().position(|row| &row.path == path) {
                    Some(row) if row >= self.scroll_row => (row - self.scroll_row + 1) as i32,
                    Some(_) => 0,
                    None => self.visible_rows.len().saturating_sub(self.scroll_row) as i32,
                };
                let y = top + slot * row_h;
                if y + row_h <= rect.y + rect.height as i32 {
                    let band = Rect::new(rect.x, y, rect.width, self.row_height);
                    context.fill_rect(band, surface.blend(&accent, 0.06));
                    context.draw_rect(band, cell_border);
                    let indent = path.len() as i32 * self.indent as i32;
                    let text_x = rect.x + 4 + indent;
                    let text_band = Rect::new(
                        text_x,
                        y,
                        (rect.right() - text_x).max(0) as u32,
                        self.row_height,
                    );
                    context.draw_text_fitted_ellipsis(
                        crate::widget::base_widgets::measure_cache::text_line(
                            context, text_band, cell_font,
                        ),
                        "Loading...",
                        cell_font,
                        ink.with_alpha_f32(0.65),
                        crate::widget::view_widgets::rtl_columns::leading_alignment(),
                    );
                }
            }
        }

        // Tab and Shortcut focus must be visible on the tree table as on every other control (U3-04).
        let radius = self.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring_if_needed(context, rect, radius, surface);
    }
}

impl crate::event::EventHandler for TreeTable {
    fn handle_event(&mut self, event: &Event) {
        self.poll_tree_find_bar();
        let _ = self.poll_list_state_host();
        // The same companion polls as `draw`, so a click on a bound strip, chooser or crumb is
        // applied by the interaction that produced it rather than by a later frame (W5-11b/c).
        self.poll_column_chooser();
        self.poll_header_menu();
        self.poll_grid_status_bar();
        self.poll_summary_row();
        self.poll_path_bar();
        // The base keeps the control-level facts (`hovered`, `pressed`, `focus_reason`) and its
        // `MouseEnter`/`MouseLeave` arms are what make `widget_state()` answer `Hover` here. This
        // handler did not forward to it at all, so the theme's `"tree_table:hover"` override could
        // never fire — the same defect `list_view` records, in the sibling that never inherited it.
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }

        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                if let Some(column) = self.header_column_at(*pos) {
                    self.toggle_sort_column(column);
                    return;
                }
                if let Some(row) = self.row_at(pos.y) {
                    // A press on the disclosure glyph toggles the branch; the rest of the first
                    // cell keeps selecting the row (V-12).
                    if self.row_disclosure_rect(row).is_some_and(|glyph| glyph.contains_point(*pos))
                    {
                        let _ = self.toggle_row_expanded(row);
                        return;
                    }
                    let _ = self.select_row(row);
                }
            }
            Event::ContextMenu { .. } => {
                // Answered by `Widget::context_menu_event`, which selects the row under the pointer
                // before emitting; an arm here would emit a second, unselected request first.
            }
            Event::MousePress { pos, button, .. } if *button == 2 => {
                if self.middle_click_expands {
                    if let Some(row) = self.row_at(pos.y) {
                        let _ = self.toggle_row_expanded(row);
                    }
                }
            }
            Event::MouseDoubleClick { pos, button: 1, .. } => {
                if let Some(row) = self.row_at(pos.y) {
                    let _ = self.select_row(row);
                    self.row_activated.emit(row);
                    if self.expands_on_double_click && self.is_row_expanded(row).is_some() {
                        let _ = self.toggle_row_expanded(row);
                    }
                }
            }
            // Row hover, derived from the same `row_at` the clicks use, so the row that is
            // highlighted is the row a click would affect.
            Event::MouseMove { pos } => {
                let hovered = self.row_at(pos.y);
                if hovered != self.hovered_row {
                    self.hovered_row = hovered;
                    self.base.request_redraw();
                }
            }
            // The leave is tested in the arm's **pattern**: `take()` both clears the row and tells
            // whether there was one to clear, so "leaving a highlighted row" is one condition.
            Event::MouseLeave { .. } if self.hovered_row.take().is_some() => {
                self.base.request_redraw();
            }
            // A leave with nothing highlighted still runs `take()`, which is what the bare arm is
            // for: it must not fall through to the catch-all and leave a stale row set.
            Event::MouseLeave { .. } => {}
            Event::Wheel { delta, modifiers } => {
                let scroll = crate::event::WheelScroll::from_event(*delta, *modifiers, 1);
                let (lines_y, columns_x) = scroll.axis_lines();
                let before = (self.scroll_row, self.scroll_column);
                let next = self.scroll_row as isize - lines_y as isize;
                self.set_scroll_row(next.max(0) as usize);
                // A horizontal notch, and Shift+wheel, move the scrolling column band (V-006).
                if columns_x != 0 {
                    let next = self.scroll_column.saturating_add_signed(columns_x as isize);
                    self.set_scroll_column(next);
                }
                crate::widget::claim_wheel_if_moved(
                    &before,
                    &(self.scroll_row, self.scroll_column),
                );
            }
            // Drag pans the viewport, the same single-finger gesture the zoom/pan companion
            // implements for touch hosts (W14-03, W25-43).
            #[cfg(feature = "touch")]
            Event::TouchBegin { pos, .. } => self.drag_last = Some(*pos),
            #[cfg(feature = "touch")]
            Event::TouchMove { pos, .. } => {
                if let Some(last) = self.drag_last.replace(*pos) {
                    let row_height = self.row_height.max(1) as i32;
                    let column_width = self.column_width_at(self.scroll_column).max(1) as i32;
                    let rows = -((pos.y - last.y) / row_height);
                    let columns = -((pos.x - last.x) / column_width);
                    if rows != 0 {
                        let next = (self.scroll_row as isize + rows as isize).max(0) as usize;
                        self.set_scroll_row(next);
                    }
                    if columns != 0 {
                        let next = self.scroll_column.saturating_add_signed(columns as isize);
                        self.set_scroll_column(next);
                    }
                }
            }
            #[cfg(feature = "touch")]
            Event::TouchEnd { .. } => self.drag_last = None,
            #[cfg(feature = "touch")]
            event if crate::event::translator::is_touch_cancel(event) => self.drag_last = None,
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                let page = (self.base.geometry().height / self.row_height.max(1)) as usize;
                let last = self.visible_rows.len().saturating_sub(1);
                let current = self.selected_row.unwrap_or(0);
                let next = match *key {
                    crate::event::key_codes::UP => current.saturating_sub(1),
                    crate::event::key_codes::DOWN => current.saturating_add(1).min(last),
                    crate::event::key_codes::HOME => 0,
                    crate::event::key_codes::END => last,
                    crate::event::key_codes::PAGE_UP => current.saturating_sub(page.max(1)),
                    crate::event::key_codes::PAGE_DOWN => {
                        current.saturating_add(page.max(1)).min(last)
                    }
                    // LEFT collapses an open branch, or moves to the parent row when it is
                    // already closed. RIGHT opens the current branch (V-15).
                    crate::event::key_codes::LEFT => {
                        if let Some(row) = self.selected_row {
                            if self.is_row_expanded(row) == Some(true) {
                                let _ = self.collapse_row(row);
                                row
                            } else {
                                self.parent_row(row).unwrap_or(row)
                            }
                        } else {
                            current
                        }
                    }
                    crate::event::key_codes::RIGHT => {
                        if self.selected_row.is_some() {
                            let _ = self.expand_row(current);
                        }
                        current
                    }
                    crate::event::key_codes::ENTER | crate::event::key_codes::SPACE => {
                        if self.selected_row.is_some() {
                            let _ = self.toggle_row_expanded(current);
                        }
                        current
                    }
                    _ => current,
                };
                if self.select_row(next) {
                    if next < self.scroll_row {
                        self.set_scroll_row(next);
                    } else if next >= self.scroll_row + page.max(1) {
                        self.set_scroll_row(next + 1 - page.max(1));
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
    use crate::widget::view_widgets::collection_state::CollectionState;

    /// UX-03: an empty tree table paints the caption the collection family publishes.
    ///
    /// The empty branch used to `return` on the first line, so a table with no rows painted the
    /// frame and nothing else. The comment that claimed an "empty caption" existed had no code
    /// behind it.
    #[test]
    fn an_empty_tree_table_paints_its_empty_caption() {
        let mut table = TreeTable::new(Rect::new(0, 0, 200, 120));
        let bare = crate::widget::svg::render_to_svg(&mut table);
        table.set_empty_text("No rows");
        let captioned = crate::widget::svg::render_to_svg(&mut table);
        assert_ne!(bare, captioned, "the empty caption must reach the painted picture");
    }

    struct SampleTreeTableModel;

    impl TreeTableModel for SampleTreeTableModel {
        fn root_count(&self) -> usize {
            2
        }

        fn child_count(&self, path: &[usize]) -> usize {
            match path {
                [0] => 2,
                [1] => 1,
                [0, 0] => 1,
                _ => 0,
            }
        }

        fn column_count(&self) -> usize {
            2
        }

        fn data(&self, path: &[usize], column: usize) -> Option<String> {
            let id = path.iter().map(|part| part.to_string()).collect::<Vec<_>>().join("/");
            Some(format!("{}:{}", id, column))
        }
    }

    /// W5-11b: an attached `HeaderMenu` reaches the tree table's sort and hide state.
    #[test]
    fn the_header_menu_requests_reach_the_tree_table() {
        use crate::widget::companions::{Direction, HeaderMenu};

        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 160));
        tree.set_model(std::sync::Arc::new(SampleTreeTableModel));
        tree.set_header_labels(&["Name", "Size"]);
        let anchor = Rect::new(100, 0, 120, 22);
        let mut menu = HeaderMenu::new(Rect::new(0, 0, 320, 240));

        tree.attach_header_menu(&menu);
        assert!(tree.is_header_menu_attached());
        assert!(!tree.poll_header_menu(), "nothing is queued");

        menu.open_for("Name", anchor);
        assert!(menu.activate_selected(), "the first row is Sort ascending");
        assert!(tree.poll_header_menu());
        assert_eq!(tree.sort_column(), Some(0));
        assert!(!tree.sort_descending());
        assert!(!tree.poll_header_menu(), "the queue is drained");

        // With a sort active the rows are Asc, Desc, Clear, Filter, Hide, Choose.
        menu.open_for("Name", anchor);
        for _ in 0..4 {
            menu.move_selection(Direction::Next);
        }
        assert!(menu.activate_selected());
        assert!(tree.poll_header_menu());
        assert!(tree.is_column_hidden(0), "the Hide request reaches the table");

        tree.detach_header_menu();
        assert!(!tree.is_header_menu_attached());
    }

    /// A menu request selects the row under the pointer before it is emitted (C-9).
    #[test]
    fn a_menu_request_selects_the_row_under_the_pointer() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 160));
        tree.set_model(std::sync::Arc::new(SampleTreeTableModel));
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = std::sync::Arc::clone(&seen);
        tree.context_menu_requested.connect(move |pos| {
            if let Ok(mut slot) = sink.lock() {
                *slot = Some(*pos);
            }
        });

        let rect = tree.geometry();
        let point =
            Point::new(rect.x + 4, rect.y + tree.header_offset() + tree.row_height as i32 + 2);
        assert_eq!(tree.row_index_at(point), Some(1));
        assert_eq!(tree.selected_row(), None);
        assert!(Widget::context_menu_event(&mut tree, point));
        assert_eq!(tree.selected_row(), Some(1));
        assert_eq!(*seen.lock().expect("the test slot locks"), Some(point));
    }

    #[test]
    fn out_of_range_row_is_reported_as_out_of_range_not_unsupported() {
        // Same misreport as `list_view`/`tree_view`: the empty-table case is already
        // accepted, so the only remaining `false` is a row past the last visible one —
        // an argument fault, not a capability gap.
        use crate::widget::capability::types::CapabilityAccessError;

        let mut table = TreeTable::new(Rect::new(0, 0, 200, 120));
        table.set_model(std::sync::Arc::new(SampleTreeTableModel));
        assert!(table.row_count() > 0, "the fixture must have rows to be out of range of");

        assert_eq!(
            table.set("selected_row", CapabilityValue::UInt(9999)),
            Err(CapabilityAccessError::OutOfRange),
            "a row past the last visible one is the caller's argument"
        );
        // A valid row still works, which is what separates the two errors.
        assert_eq!(table.set("selected_row", CapabilityValue::UInt(0)), Ok(()));
        assert_eq!(table.selected_row(), Some(0));
    }

    #[test]
    fn projection_expands_and_collapses_hierarchical_rows() {
        let mut tree_table = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree_table.set_model(Arc::new(SampleTreeTableModel));

        assert_eq!(tree_table.row_count(), 2);
        assert_eq!(tree_table.row_path(0), Some([0].as_slice()));
        assert_eq!(tree_table.row_path(1), Some([1].as_slice()));

        assert!(tree_table.expand_row(0));
        assert_eq!(tree_table.row_count(), 4);
        assert_eq!(tree_table.row_path(1), Some([0, 0].as_slice()));
        assert_eq!(tree_table.row_depth(1), Some(1));

        assert!(tree_table.expand_row(1));
        assert_eq!(tree_table.row_count(), 5);
        assert_eq!(tree_table.row_path(2), Some([0, 0, 0].as_slice()));

        assert!(tree_table.collapse_row(0));
        assert_eq!(tree_table.row_count(), 2);
    }

    /// Collapsing the row that holds the selection must announce the cleared selection.
    ///
    /// # The defect this pins (BLUE-issue E-20)
    ///
    /// Collapsing a row rebuilds the visible projection and drops a now-invisible `selected_row`,
    /// but only `projection_changed` was emitted. A subscriber saw `selected_row` go from `Some` to
    /// `None` with **zero** `selection_changed` notifications \u2014 inconsistent with `clear_model`,
    /// which does announce it. This pins that the clear is reported with the `Null` payload an absent
    /// optional selection uses.
    #[test]
    fn collapsing_the_selected_row_announces_the_cleared_selection() {
        // A single root with one child, so collapsing the root shrinks the projection to just the
        // root and the previously-selected child (row 1) is no longer a valid index \u2014 the exact
        // shape the issue reproduced.
        struct OneBranch;
        impl TreeTableModel for OneBranch {
            fn root_count(&self) -> usize {
                1
            }
            fn child_count(&self, path: &[usize]) -> usize {
                match path {
                    [0] => 1,
                    _ => 0,
                }
            }
            fn column_count(&self) -> usize {
                1
            }
            fn data(&self, path: &[usize], _column: usize) -> Option<String> {
                Some(format!("{path:?}"))
            }
        }

        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(OneBranch));

        // Expand the root and select its child (visible row 1).
        assert!(tree.expand_row(0));
        assert!(tree.select_row(1));
        assert_eq!(tree.selected_row(), Some(1));

        let seen = Arc::new(std::sync::Mutex::new(Vec::<Option<usize>>::new()));
        let sink = Arc::clone(&seen);
        tree.selection_changed.connect(move |value: Arc<Option<usize>>| {
            sink.lock().expect("lock").push(*value);
        });

        // Collapsing the root hides the selected child, so the selection must clear **and** be reported.
        assert!(tree.collapse_row(0));
        assert_eq!(tree.selected_row(), None, "the hidden selection must be cleared");
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![None],
            "clearing the selection on collapse must emit exactly one `selection_changed(None)`"
        );
    }

    /// Replacing the model must announce the cleared selection, not drop it silently.
    #[test]
    fn replacing_the_model_announces_the_cleared_selection() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(SampleTreeTableModel));
        assert!(tree.select_row(1));

        let seen = Arc::new(std::sync::Mutex::new(Vec::<Option<usize>>::new()));
        let sink = Arc::clone(&seen);
        tree.selection_changed.connect(move |value: Arc<Option<usize>>| {
            sink.lock().expect("lock").push(*value);
        });

        tree.set_model(Arc::new(SampleTreeTableModel));
        assert_eq!(tree.selected_row(), None);
        assert_eq!(
            *seen.lock().expect("lock"),
            vec![None],
            "a model swap that clears the selection must announce it"
        );
    }

    #[test]
    fn row_selection_and_item_lookup_follow_visible_projection() {
        let mut tree_table = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree_table.set_model(Arc::new(SampleTreeTableModel));

        assert!(tree_table.select_row(1));
        assert_eq!(tree_table.selected_row(), Some(1));
        assert_eq!(tree_table.item(1, 0), Some("1:0".to_string()));

        assert!(tree_table.expand_row(0));
        assert_eq!(tree_table.item(1, 0), Some("0/0:0".to_string()));
        assert!(!tree_table.select_row(99));
    }

    #[test]
    fn clear_model_resets_projection_and_selection() {
        let mut tree_table = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree_table.set_model(Arc::new(SampleTreeTableModel));
        assert!(tree_table.select_row(0));

        tree_table.clear_model();
        assert_eq!(tree_table.row_count(), 0);
        assert_eq!(tree_table.selected_row(), None);
        assert!(!tree_table.has_model());
    }

    #[test]
    fn new_creates_default_state() {
        let tree = TreeTable::new(Rect::new(0, 0, 800, 600));
        assert!(!tree.has_model());
        assert_eq!(tree.row_count(), 0);
        assert_eq!(tree.column_count(), 0);
        assert_eq!(tree.selected_row(), None);
        assert_eq!(tree.row_height(), 20);
        assert_eq!(tree.column_width(), 140);
        assert!(tree.row_path(0).is_none());
        assert!(tree.row_depth(0).is_none());
        assert!(tree.is_row_expanded(0).is_none());
    }

    #[test]
    fn has_model_before_and_after() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 800, 600));
        assert!(!tree.has_model());

        tree.set_model(Arc::new(SampleTreeTableModel));
        assert!(tree.has_model());

        tree.clear_model();
        assert!(!tree.has_model());
    }

    #[test]
    fn set_model_resets_expansion_and_selection() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(SampleTreeTableModel));
        tree.expand_row(0);
        tree.select_row(2);
        assert_eq!(tree.row_count(), 4);

        // Re-binding should reset
        tree.set_model(Arc::new(SampleTreeTableModel));
        assert_eq!(tree.row_count(), 2);
        assert_eq!(tree.selected_row(), None);
    }

    #[test]
    fn toggle_row_expanded_works() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(SampleTreeTableModel));

        // Toggle expands
        assert!(tree.toggle_row_expanded(0));
        assert!(tree.is_row_expanded(0) == Some(true));
        assert_eq!(tree.row_count(), 4);

        // Toggle collapses
        assert!(tree.toggle_row_expanded(0));
        assert!(tree.is_row_expanded(0) == Some(false));
        assert_eq!(tree.row_count(), 2);

        // Toggle on leaf node (no children)
        tree.expand_row(0);
        tree.expand_row(1); // path [0,0] has 1 child
        assert_eq!(tree.row_count(), 5);
        // Row with path [0,0,0] has no children
        assert!(!tree.toggle_row_expanded(2));
    }

    #[test]
    fn row_depth_returns_correct_values() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(SampleTreeTableModel));

        assert_eq!(tree.row_depth(0), Some(0));
        assert_eq!(tree.row_depth(1), Some(0));

        tree.expand_row(0);
        assert_eq!(tree.row_depth(0), Some(0));
        assert_eq!(tree.row_depth(1), Some(1)); // child of root 0
        assert_eq!(tree.row_depth(2), Some(1)); // child of root 0
        assert_eq!(tree.row_depth(3), Some(0)); // root 1
    }

    #[test]
    fn signal_emission_on_projection_and_selection() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));

        let proj_emitted = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sel_emitted = Arc::new(std::sync::Mutex::new(Vec::new()));

        let p_sink = proj_emitted.clone();
        tree.projection_changed.connect(move |count| {
            p_sink.lock().unwrap().push(*count);
        });

        let s_sink = sel_emitted.clone();
        tree.selection_changed.connect(move |sel| {
            s_sink.lock().unwrap().push(*sel);
        });

        tree.set_model(Arc::new(SampleTreeTableModel));
        assert!(proj_emitted.lock().unwrap().contains(&2));

        tree.select_row(0);
        assert!(sel_emitted.lock().unwrap().contains(&Some(0)));

        tree.clear_model();
        assert!(proj_emitted.lock().unwrap().contains(&0));
    }

    #[test]
    fn invalid_row_indices_handled_gracefully() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(SampleTreeTableModel));

        // Out-of-bounds row operations
        assert!(!tree.expand_row(999));
        assert!(!tree.collapse_row(999));
        assert!(!tree.select_row(999));
        assert_eq!(tree.row_path(999), None);
        assert_eq!(tree.row_depth(999), None);
        assert_eq!(tree.is_row_expanded(999), None);
        assert_eq!(tree.item(999, 0), None);
    }

    #[test]
    fn empty_model_handled_gracefully() {
        struct EmptyModel;
        impl TreeTableModel for EmptyModel {
            fn root_count(&self) -> usize {
                0
            }
            fn child_count(&self, _: &[usize]) -> usize {
                0
            }
            fn column_count(&self) -> usize {
                0
            }
            fn data(&self, _: &[usize], _: usize) -> Option<String> {
                None
            }
        }

        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(EmptyModel));

        assert_eq!(tree.row_count(), 0);
        assert_eq!(tree.column_count(), 0);
        assert_eq!(tree.selected_row(), None);
        assert!(!tree.select_row(0));
        assert!(!tree.expand_row(0));
        assert!(!tree.collapse_row(0));
    }

    #[test]
    fn item_lookup_on_expanded_rows() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(SampleTreeTableModel));

        // Root child full path
        assert_eq!(tree.item(0, 0), Some("0:0".to_string()));
        assert_eq!(tree.item(1, 1), Some("1:1".to_string()));

        tree.expand_row(0);
        // Expanded rows use full path
        assert_eq!(tree.item(1, 0), Some("0/0:0".to_string()));
        assert_eq!(tree.item(2, 1), Some("0/1:1".to_string()));

        // Row out of bounds returns None (model handles column)
        assert_eq!(tree.item(999, 0), None);
    }

    #[test]
    fn set_row_and_column_width() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 800, 600));

        tree.set_row_height(30);
        assert_eq!(tree.row_height(), 30);

        tree.set_row_height(0);
        assert_eq!(tree.row_height(), 1);

        tree.set_column_width(200);
        assert_eq!(tree.column_width(), 200);

        tree.set_column_width(0);
        assert_eq!(tree.column_width(), 1);
    }

    #[test]
    fn collapse_descendants_are_removed() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(SampleTreeTableModel));

        // Expand root 0 -> shows children
        tree.expand_row(0);
        // Expand [0,0] -> shows [0,0,0]
        tree.expand_row(1);
        assert_eq!(tree.row_count(), 5);

        // Collapse root 0 -> all descendants removed
        tree.collapse_row(0);
        assert_eq!(tree.row_count(), 2);
        assert_eq!(tree.row_path(0), Some([0].as_slice()));
        assert_eq!(tree.row_path(1), Some([1].as_slice()));
    }

    /// The row under the pointer is highlighted, and its hover reaches the base.
    ///
    /// This handler never forwarded to the base, so `widget_state()` answered `Normal` throughout
    /// and the theme's `"tree_table:hover"` override could never fire — the same defect
    /// `list_view` records, in a sibling control that never inherited its fix. It also kept no row
    /// hover, so a hierarchical table gave no feedback about which row a click would act on.
    #[test]
    fn the_row_under_the_pointer_is_highlighted_and_reaches_the_base() {
        use crate::core::Point;
        use crate::event::{Event, EventHandler};
        use crate::style::WidgetState;

        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(Arc::new(SampleTreeTableModel));

        // The fixture's rows are 20 px tall, so y = 22 is inside the second row.
        let probe = Point::new(8, 22);
        let row = tree.row_at(probe.y).expect("the second row is under this point");
        assert_eq!(row, 1);

        tree.handle_event(&Event::MouseEnter { pos: probe });
        tree.handle_event(&Event::MouseMove { pos: probe });
        assert_eq!(tree.hovered_row, Some(row), "the row under the pointer is the one lit");
        assert_eq!(
            tree.widget_state(),
            WidgetState::Hover,
            "the base must have been told the pointer arrived"
        );

        let below = Point::new(8, 1000);
        assert_eq!(tree.row_at(below.y), None);
        tree.handle_event(&Event::MouseLeave { pos: below });
        assert_eq!(tree.hovered_row, None, "leaving clears the row rather than latching it");
        assert_eq!(tree.widget_state(), WidgetState::Normal);
    }

    /// Scroll, keyboard paging, the header row, indent and the expansion signal are wired.
    #[test]
    fn scrolling_header_keyboard_and_expansion_signal_are_wired() {
        use crate::event::EventHandler;
        let mut tree = TreeTable::new(Rect::new(0, 0, 300, 100));
        tree.set_model(Arc::new(SampleTreeTableModel));
        tree.set_row_height(24);
        tree.set_indent(20);
        assert_eq!(tree.indent(), 20);
        tree.set_show_header(true);
        assert!(tree.show_header());
        let expansion = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = std::sync::Arc::clone(&expansion);
        tree.expansion_changed.connect(move |event| {
            if let Ok(mut slot) = sink.lock() {
                *slot = Some((*event).clone());
            }
        });
        assert!(tree.expand_row(0));
        assert!(
            expansion.lock().map(|slot| slot.is_some()).unwrap_or(false),
            "opening a row broadcasts its path"
        );

        tree.handle_event(&Event::Wheel { delta: crate::core::Point::new(0, -1), modifiers: 0 });
        assert!(tree.scroll_row() > 0 || tree.row_count() < 2);
        tree.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });
        tree.handle_event(&Event::KeyPress { key: crate::event::key_codes::END, modifiers: 0 });
        assert!(tree.selected_row().is_some());
        let _ = crate::widget::svg::render_to_svg(&mut tree);
    }

    /// A windowed projection stops at the viewport and extends on demand.
    #[test]
    fn a_windowed_projection_stops_at_the_viewport_and_extends() {
        struct ManyRoots;
        impl TreeTableModel for ManyRoots {
            fn root_count(&self) -> usize {
                2_000
            }
            fn child_count(&self, _path: &[usize]) -> usize {
                0
            }
            fn column_count(&self) -> usize {
                1
            }
            fn data(&self, path: &[usize], _column: usize) -> Option<String> {
                Some(std::format!("{:04}", path[0]))
            }
        }

        let mut tree = TreeTable::new(Rect::new(0, 0, 300, 200));
        tree.set_row_height(24);
        tree.set_model(Arc::new(ManyRoots));
        // Windowed is the default; prove the eager projection still reports the whole tree.
        tree.set_windowed_projection(false);
        assert!(!tree.windowed_projection());
        assert_eq!(tree.row_count(), 2_000, "the eager projection is complete");

        tree.set_windowed_projection(true);
        assert!(tree.windowed_projection());
        assert!(tree.projection_truncated());
        let materialized = tree.row_count();
        assert!(materialized < 2_000, "only the window is materialized: {materialized}");

        tree.set_scroll_row(900);
        assert!(tree.row_count() > 900, "scrolling extends the projection");
        assert_eq!(tree.scroll_row(), 900);
        assert_eq!(tree.row_path(900).map(|path| path.to_vec()), Some(vec![900]));
    }

    /// Clicking a header sorts siblings and broadcasts the new direction.
    #[test]
    fn a_header_click_sorts_siblings_and_broadcasts() {
        use crate::event::EventHandler;
        let mut tree = TreeTable::new(Rect::new(0, 0, 300, 200));
        tree.set_rows(vec!["charlie".to_string(), "alpha".to_string(), "bravo".to_string()]);
        tree.set_show_header(true);
        let sorted = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = std::sync::Arc::clone(&sorted);
        tree.sort_changed.connect(move |spec| {
            if let Ok(mut slot) = sink.lock() {
                *slot = Some(*spec);
            }
        });
        tree.handle_event(&Event::MousePress {
            pos: crate::core::Point::new(10, 5),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(tree.sort_column(), Some(0));
        assert_eq!(tree.item(0, 0), Some("alpha".to_string()));
        assert_eq!(tree.item(2, 0), Some("charlie".to_string()));
        assert_eq!(sorted.lock().map(|slot| *slot).unwrap_or(None), Some((0, false)));

        tree.handle_event(&Event::MousePress {
            pos: crate::core::Point::new(10, 5),
            button: 1,
            modifiers: 0,
        });
        assert!(tree.sort_descending());
        assert_eq!(tree.item(0, 0), Some("charlie".to_string()));

        let context = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = std::sync::Arc::clone(&context);
        tree.context_menu_requested.connect(move |point| {
            if let Ok(mut slot) = sink.lock() {
                *slot = Some(*point);
            }
        });
        // The runtime answers a secondary press with a synthesized `ContextMenu`, then calls the
        // hook; the hook selects the row under the pointer before emitting (feedback C-9).
        let rect = tree.geometry();
        let point = crate::core::Point::new(rect.x + 40, rect.y + tree.header_offset() + 2);
        assert!(Widget::context_menu_event(&mut tree, point));
        assert!(context.lock().map(|slot| slot.is_some()).unwrap_or(false));
        assert_eq!(tree.selected_row(), Some(0), "the menu acts on the pointed-at row");
    }

    /// A lazy model: child_count reports nothing until `fetch_more` loads the children. The
    /// model owns its storage behind a `Mutex`, which is the shape `&self` fetch hooks require.
    struct LazyTreeTableModel {
        loaded: std::sync::Mutex<bool>,
    }

    impl TreeTableModel for LazyTreeTableModel {
        fn root_count(&self) -> usize {
            1
        }

        fn child_count(&self, path: &[usize]) -> usize {
            match path {
                [0] if *self.loaded.lock().expect("lazy lock") => 2,
                _ => 0,
            }
        }

        fn column_count(&self) -> usize {
            1
        }

        fn data(&self, path: &[usize], _column: usize) -> Option<String> {
            Some(path.iter().map(|part| part.to_string()).collect::<Vec<_>>().join("/"))
        }

        fn can_fetch_more(&self, path: &[usize]) -> bool {
            path == [0] && !*self.loaded.lock().expect("lazy lock")
        }

        fn fetch_more(&self, path: &[usize]) -> bool {
            if path != [0] {
                return false;
            }
            let mut loaded = self.loaded.lock().expect("lazy lock");
            if *loaded {
                return false;
            }
            *loaded = true;
            true
        }
    }

    #[test]
    fn lazy_fetch_more_expands_signals_and_properties_are_wired() {
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::capability::WidgetProperties;

        let model =
            std::sync::Arc::new(LazyTreeTableModel { loaded: std::sync::Mutex::new(false) });
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 120));
        tree.set_model(model.clone());

        let started = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Vec<usize>>::new()));
        let finished = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(Vec<usize>, bool)>::new()));
        let started_sink = std::sync::Arc::clone(&started);
        let finished_sink = std::sync::Arc::clone(&finished);
        tree.fetch_started.connect(move |path| {
            if let Ok(mut seen) = started_sink.lock() {
                seen.push(path.as_ref().clone());
            }
        });
        tree.fetch_finished.connect(move |payload| {
            if let Ok(mut seen) = finished_sink.lock() {
                seen.push((*payload).clone());
            }
        });

        assert!(!tree.can_fetch_more(&[0]), "lazy loading is off by default");
        tree.set("lazy_loading", CapabilityValue::Bool(true)).expect("writable");
        assert!(tree.lazy_loading());
        assert!(tree.can_fetch_more(&[0]));

        assert_eq!(tree.row_count(), 1, "the root is the only known row");
        assert!(tree.expand_row(0), "a fetchable branch is expandable before its children exist");
        assert_eq!(tree.row_count(), 3, "the fetch revealed the two children");
        assert_eq!(*started.lock().expect("started lock"), vec![vec![0]]);
        assert_eq!(*finished.lock().expect("finished lock"), vec![(vec![0], true)]);
        assert!(!tree.loading_indicator_visible(), "a synchronous fetch settles immediately");
        assert!(tree.loading_paths().is_empty());

        assert_eq!(tree.fetch_timeout_ms(), 5000);
        tree.set("fetch_timeout_ms", CapabilityValue::UInt(1500)).expect("writable");
        assert_eq!(tree.fetch_timeout_ms(), 1500);
    }

    /// V-12: a branch paints a disclosure glyph and a press on it toggles the branch.
    #[test]
    fn disclosure_glyph_targets_the_branch() {
        use crate::event::types::EventHandler;
        let mut tree = TreeTable::new(Rect::new(0, 0, 240, 200));
        tree.set_model(Arc::new(SampleTreeTableModel));

        let root = tree.row_disclosure_rect(0).expect("the first root is a branch");
        assert!(tree.expand_row(0));
        let leaf = (0..tree.row_count())
            .find(|row| !tree.row_has_children(*row))
            .expect("the fixture has a leaf");
        assert_eq!(tree.row_disclosure_rect(leaf), None, "a leaf has no glyph");
        assert!(tree.collapse_row(0));
        assert_eq!(tree.is_row_expanded(0), Some(false));

        let centre = Rect::new(root.x, root.y, root.width, root.height);
        tree.handle_event(&Event::MousePress {
            pos: Point::new(centre.x + 2, centre.y + 2),
            button: 1,
            modifiers: 0,
        });
        assert_eq!(tree.is_row_expanded(0), Some(true), "clicking the glyph opens the branch");
        assert_eq!(tree.selected_row(), None, "the glyph is not a selection target");
    }

    /// V-13: per-column widths override the shared default and are honoured by hit testing.
    #[test]
    fn per_column_widths_override_the_default() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 300, 200));
        tree.set_model(Arc::new(SampleTreeTableModel));
        assert_eq!(tree.column_width_at(0), 140);
        tree.set_column_width_at(0, 60);
        assert_eq!(tree.column_width_at(0), 60);
        assert_eq!(tree.column_width_at(1), 140, "the other column keeps the default");

        // Hit testing follows the second column's real start (60), not 140.
        tree.set_show_header(true);
        let header = Rect::new(100, 2, 20, 10);
        assert_eq!(tree.header_column_at(Point::new(header.x, header.y)), Some(1));

        // The default entry point still sets every column that has no override.
        tree.set_column_width(200);
        assert_eq!(tree.column_width_at(2), 200);
        assert_eq!(tree.column_width_at(0), 60);
    }

    /// V-14: a sorted column is reported and its header reserves the arrow slot.
    #[test]
    fn sort_indicator_is_drawn_for_the_sorted_column() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 300, 200));
        tree.set_model(Arc::new(SampleTreeTableModel));
        tree.set_show_header(true);
        tree.set_sort_column(Some(0));
        assert_eq!(tree.sort_column(), Some(0));
        assert!(!tree.sort_descending());
        let _ = crate::widget::svg::render_to_svg(&mut tree);
        tree.toggle_sort_column(0);
        assert!(tree.sort_descending());
        let _ = crate::widget::svg::render_to_svg(&mut tree);
    }

    /// V-15: LEFT collapses or walks to the parent, RIGHT expands.
    #[test]
    fn left_and_right_navigate_the_hierarchy() {
        use crate::event::key_codes::{LEFT, RIGHT};
        use crate::event::types::EventHandler;

        let mut tree = TreeTable::new(Rect::new(0, 0, 240, 240));
        tree.set_model(Arc::new(SampleTreeTableModel));
        tree.handle_event(&Event::FocusGained { reason: crate::event::FocusReason::Tab });

        // Open the first root and put the selection on its first child.
        assert!(tree.expand_row(0));
        assert!(tree.select_row(1));
        tree.handle_event(&Event::KeyPress { key: LEFT, modifiers: 0 });
        assert_eq!(tree.selected_row(), Some(0), "LEFT walks to the parent row");

        tree.handle_event(&Event::KeyPress { key: LEFT, modifiers: 0 });
        assert_eq!(tree.is_row_expanded(0), Some(false), "LEFT collapses an open branch");

        tree.handle_event(&Event::KeyPress { key: RIGHT, modifiers: 0 });
        assert_eq!(tree.is_row_expanded(0), Some(true), "RIGHT expands the branch");
    }

    /// V-011: a rebuild looks its sort keys up by borrowed path and reuses the cache.
    ///
    /// The old form allocated a fresh parent path per child; the observable part that survives
    /// is the cache contract: the first sort asks the model once per child, a second rebuild with
    /// unchanged inputs asks it no further.
    #[test]
    fn sort_keys_are_cached_by_a_borrowed_path() {
        struct CountingModel {
            calls: Arc<std::sync::atomic::AtomicUsize>,
        }
        impl TreeTableModel for CountingModel {
            fn root_count(&self) -> usize {
                10
            }
            fn child_count(&self, path: &[usize]) -> usize {
                let _ = path;
                0
            }
            fn column_count(&self) -> usize {
                1
            }
            fn data(&self, path: &[usize], column: usize) -> Option<String> {
                let _ = column;
                path.last().map(|index| std::format!("{index:02}"))
            }
            fn sort_key(&self, path: &[usize], column: usize) -> Option<String> {
                self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.data(path, column)
            }
        }

        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut tree = TreeTable::new(Rect::new(0, 0, 240, 240));
        tree.set_model(Arc::new(CountingModel { calls: Arc::clone(&calls) }));
        tree.set_sort_column(Some(0));
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 10);

        tree.rebuild_projection();
        assert_eq!(
            calls.load(std::sync::atomic::Ordering::Relaxed),
            10,
            "the second rebuild reuses the cache"
        );
    }

    // ── RW-10: node icons ──

    struct IconModel;

    impl TreeTableModel for IconModel {
        fn root_count(&self) -> usize {
            2
        }

        fn child_count(&self, _path: &[usize]) -> usize {
            0
        }

        fn column_count(&self) -> usize {
            2
        }

        fn data(&self, path: &[usize], column: usize) -> Option<String> {
            Some(format!("{column}:{}", path.first().copied().unwrap_or(0)))
        }

        fn node_icon(&self, path: &[usize]) -> Option<&str> {
            (path.first() == Some(&0)).then_some("folder")
        }
    }

    #[test]
    fn a_tree_table_paints_a_node_icon_from_its_model() {
        use crate::render::{PaintBackend, SoftwarePaintBackend};

        let mut tree = TreeTable::new(Rect::new(0, 0, 240, 120));
        tree.set_model(Arc::new(IconModel));
        assert_eq!(tree.row_count(), 2);
        assert_eq!(tree.row_path(0), Some(&[0usize][..]));

        let mut backend = SoftwarePaintBackend::new(crate::core::Size::new(240, 120), 1.0);
        backend.begin_frame(Color::WHITE);
        {
            let mut context = RenderContext::new(&mut backend);
            tree.draw(&mut context);
        }
        backend.end_frame();
        // Painting a row with an icon must not disturb the projection.
        assert_eq!(tree.row_count(), 2);
    }

    // ── RW-18: in-place editing ──

    struct EditDelegate;

    impl ItemDelegate for EditDelegate {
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
    fn begin_edit_on_a_tree_table_uses_the_table_delegate_protocol() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 240, 120));
        tree.set_model(Arc::new(IconModel));
        assert!(!tree.has_delegate());
        assert!(tree.begin_edit(0, 0).is_none(), "no delegate, no editor");

        tree.set_delegate(Arc::new(EditDelegate));
        assert!(tree.has_delegate());
        assert!(tree.delegate_ref().is_some());

        let editor = tree.begin_edit(0, 1).expect("the delegate builds an editor");
        assert_eq!(tree.editing_cell(), Some((0, 1)));
        assert!(tree.begin_edit(9, 0).is_none(), "there is no row 9");
        assert!(tree.begin_edit(0, 9).is_none(), "there is no column 9");
        assert_eq!(tree.commit_edit(editor.as_ref()).as_deref(), Some("committed"));
        assert_eq!(tree.editing_cell(), None);

        let editor = tree.begin_edit(1, 0).expect("row 1 exists");
        drop(editor);
        tree.cancel_edit();
        assert_eq!(tree.editing_cell(), None);
    }

    /// Writing `Null` to `selected_row` clears the selection and tells subscribers.
    #[test]
    fn clearing_the_selection_property_clears_and_announces() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 320, 160));
        tree.set_model(Arc::new(SampleTreeTableModel));
        assert!(tree.select_row(1));

        let seen = Arc::new(std::sync::Mutex::new(Vec::<Option<usize>>::new()));
        let sink = Arc::clone(&seen);
        tree.selection_changed.connect(move |row| {
            sink.lock().expect("the test slot locks").push(*row);
        });

        assert_eq!(tree.set("selected_row", CapabilityValue::Null), Ok(()));
        assert_eq!(tree.selected_row(), None, "Null means no selection, not the same row");
        assert_eq!(*seen.lock().expect("the test slot locks"), vec![None]);

        // The payload-free command mirrors the property write.
        assert!(tree.select_row(1));
        assert_eq!(tree.command("clear_selection"), Ok(()));
        assert_eq!(tree.selected_row(), None);
    }

    struct ThreeColumnModel;

    impl TreeTableModel for ThreeColumnModel {
        fn root_count(&self) -> usize {
            1
        }
        fn child_count(&self, _path: &[usize]) -> usize {
            0
        }
        fn column_count(&self) -> usize {
            3
        }
        fn data(&self, path: &[usize], column: usize) -> Option<String> {
            Some(std::format!("{}:{}:{column}", path[0], 0))
        }
    }

    /// U2-06: an RTL page puts the frozen tree column on the right and mirrors the hit test.
    #[test]
    fn rtl_mirrors_the_column_spans() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 300, 120));
        tree.set_model(Arc::new(ThreeColumnModel));
        tree.set_show_header(true);
        tree.set_column_width(120);
        let rect = tree.geometry();
        crate::widget::view_widgets::rtl_columns::tests::with_rtl(|| {
            assert_eq!(tree.column_span(0).0, rect.x + 180, "the frozen column is rightmost");
            assert_eq!(tree.header_column_at(Point::new(rect.x + 299, 2)), Some(0));
            // The leftmost 60 px of the 300 px band belong to the last column.
            assert_eq!(tree.header_column_at(Point::new(rect.x + 1, 2)), Some(2));
        });
    }

    /// A scrolling column left of `scroll_column` cannot paint over the frozen tree column.
    ///
    /// # The defect this pins
    ///
    /// `column_span` positions a pre-`scroll_column` column at or left of the frozen edge, which is
    /// correct arithmetic (it is scrolled out), but the paint loops only skipped spans entirely
    /// left of `rect.x`. With equal widths column 1 started exactly at `rect.x`, so it painted its
    /// cells and header title over the frozen column after column 0 had already painted there.
    #[test]
    fn scrolled_columns_never_paint_into_the_frozen_column() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 300, 120));
        tree.set_model(Arc::new(ThreeColumnModel));
        tree.set_show_header(true);
        tree.set_column_width(120);
        tree.set_scroll_column(2);

        let frozen_end = tree.column_span(0).0 + tree.column_width_at(0) as i32;
        assert!(tree.visible_column_span(1).is_none(), "column 1 is scrolled completely out");
        for column in tree.frozen_columns()..3 {
            if let Some((x, _)) = tree.visible_column_span(column) {
                assert!(x >= frozen_end, "column {column} would overwrite the frozen column");
            }
        }
        assert_eq!(
            tree.header_column_at(Point::new(frozen_end + 1, 2)),
            Some(2),
            "the scrolling region names the first visible scrolling column"
        );

        tree.set_delegate(Arc::new(EditDelegate));
        assert!(
            tree.begin_edit(0, 1).is_none(),
            "an editor cannot be opened on a cell hidden behind the frozen column"
        );
        let editor = tree.begin_edit(0, 2).expect("column 2 is visible");
        drop(editor);
        tree.cancel_edit();
    }

    struct WideTree;

    impl TreeTableModel for WideTree {
        fn root_count(&self) -> usize {
            1
        }
        fn child_count(&self, path: &[usize]) -> usize {
            if path == [0] {
                100
            } else {
                0
            }
        }
        fn column_count(&self) -> usize {
            1
        }
        fn data(&self, path: &[usize], _column: usize) -> Option<String> {
            Some(std::format!("{path:?}"))
        }
    }

    /// A full rebuild re-clamps the row-unit scroll offset.
    #[test]
    fn collapsing_all_reclamps_a_deep_scroll_offset() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 300, 200));
        tree.set_model(Arc::new(WideTree));
        assert!(tree.expand_row(0));
        assert!(tree.row_count() > 10, "the fixture must have room to scroll");

        tree.set_scroll_row(40);
        assert_eq!(tree.scroll_row(), 40);

        assert!(tree.collapse_all() > 0);
        assert_eq!(tree.row_count(), 1);
        assert_eq!(tree.scroll_row(), 0, "the offset cannot point past the collapsed tree");
    }

    struct SortableRoots;

    impl TreeTableModel for SortableRoots {
        fn root_count(&self) -> usize {
            3
        }
        fn child_count(&self, _path: &[usize]) -> usize {
            0
        }
        fn column_count(&self) -> usize {
            1
        }
        fn data(&self, path: &[usize], _column: usize) -> Option<String> {
            Some(
                match path[0] {
                    0 => "charlie",
                    1 => "alpha",
                    _ => "bravo",
                }
                .to_string(),
            )
        }
    }

    /// A rebuild keeps the selected, hovered and edited records on their model paths.
    ///
    /// # The defect this pins
    ///
    /// `rebuild_projection` kept `selected_row`/`hovered_row`/`editing` as raw visible indices and
    /// only filtered them for range. Sorting permutes the projection, so the same index named a
    /// different node: the highlight, hover wash and open editor all moved to another record while
    /// the host still believed the original was selected.
    #[test]
    fn a_rebuild_keeps_addressed_rows_on_their_paths() {
        let mut tree = TreeTable::new(Rect::new(0, 0, 300, 200));
        tree.set_model(Arc::new(SortableRoots));
        assert!(tree.select_row(0));
        tree.hovered_row = Some(0);
        tree.set_delegate(Arc::new(EditDelegate));
        let editor = tree.begin_edit(0, 0).expect("row 0 is painted");
        assert_eq!(tree.editing_cell(), Some((0, 0)));

        // Ascending order becomes alpha, bravo, charlie: `charlie` (path 0) moves to row 2.
        tree.set_sort_column(Some(0));

        assert_eq!(tree.row_path(2), Some([0].as_slice()));
        assert_eq!(tree.selected_row(), Some(2), "the selection followed its path");
        assert_eq!(tree.hovered_row, Some(2), "the hover wash followed its path");
        assert_eq!(tree.editing_cell(), Some((2, 0)), "the editor followed its path");

        drop(editor);
        tree.cancel_edit();
    }

    /// W5-09: the tree table can be driven by the shared find bar.
    #[test]
    fn an_attached_tree_find_bar_moves_the_selection() {
        let mut table = TreeTable::new(Rect::new(0, 0, 240, 200));
        table.set_model(std::sync::Arc::new(SampleTreeTableModel));
        let bar = crate::widget::companions::TreeFindBar::new(Rect::new(0, 0, 200, 28));
        table.attach_tree_find_bar(&bar);
        assert!(table.is_tree_find_bar_attached());

        bar.match_changed.emit(0);
        assert!(table.poll_tree_find_bar(), "the reported row must be applied");
        assert_eq!(table.selected_row(), Some(0));

        table.detach_tree_find_bar();
        bar.match_changed.emit(1);
        assert!(!table.poll_tree_find_bar(), "a detached bar moves nothing");
        assert_eq!(table.selected_row(), Some(0));
    }

    /// The table itself is a `TreeSearchSource` over its visible rows, attach binds it (W10-02),
    /// and `closed` drops any queued match (W10-09).
    #[test]
    fn an_attached_tree_find_bar_binds_the_visible_rows_and_clears_on_close() {
        use crate::widget::companions::TreeSearchSource;

        let mut table = TreeTable::new(Rect::new(0, 0, 240, 200));
        table.set_model(Arc::new(SampleTreeTableModel));
        assert_eq!(TreeSearchSource::row_count(&table), 2);
        assert_eq!(TreeSearchSource::row_label(&table, 1), "1:0");

        let mut bar = crate::widget::companions::TreeFindBar::new(Rect::new(0, 0, 200, 28));
        table.attach_tree_find_bar(&bar);
        bar.open();
        bar.set_query("1:0");
        assert_eq!(bar.match_count(), 1);
        assert_eq!(bar.find_next(), Some(1), "attach bound the table's visible rows");
        assert!(table.poll_tree_find_bar());
        assert_eq!(table.selected_row(), Some(1));

        bar.match_changed.emit(0);
        bar.close();
        assert!(!table.poll_tree_find_bar(), "closing the bar clears the queued match");
        assert_eq!(table.selected_row(), Some(1), "the earlier selection stays");
    }

    struct EmptyTreeTableModel;

    impl TreeTableModel for EmptyTreeTableModel {
        fn root_count(&self) -> usize {
            0
        }

        fn child_count(&self, _path: &[usize]) -> usize {
            0
        }

        fn column_count(&self) -> usize {
            1
        }

        fn data(&self, _path: &[usize], _column: usize) -> Option<String> {
            None
        }
    }

    #[test]
    fn the_list_state_host_follows_a_tree_table_row_count() {
        use crate::widget::companions::ListState;

        let mut table = TreeTable::new(Rect::new(0, 0, 320, 120));
        table.attach_list_state_host(ListStateHost::new(Rect::new(0, 0, 320, 120)));
        assert!(table.is_list_state_host_attached());
        assert_eq!(table.list_state_host().expect("attached").state(), ListState::Idle);
        table.set_model(Arc::new(EmptyTreeTableModel));
        assert!(table.poll_list_state_host(), "a bound empty table is empty");
        assert_eq!(table.list_state_host().expect("attached").state(), ListState::Empty);
        assert!(!table.poll_list_state_host(), "an unchanged row count is not re-applied");

        table.set_model(Arc::new(SampleTreeTableModel));
        assert!(table.poll_list_state_host(), "rows leave the empty state");
        assert_eq!(table.list_state_host().expect("attached").state(), ListState::Idle);
        table.list_state_host_mut().expect("attached").set_state(ListState::Loading);
        assert!(!table.poll_list_state_host(), "loading is not overwritten by a row count");
        assert!(table.detach_list_state_host().is_some());
        assert!(!table.is_list_state_host_attached());
    }
}
