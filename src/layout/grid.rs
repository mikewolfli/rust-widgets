// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Grid layout manager — arranges items in a fixed row/column grid.
#[cfg(all(alloc_frugal, bare_metal))]
use num_traits::Float;
use super::ChildInfo;
use super::Layout;
use super::LayoutContext;
use crate::compat::{vec, Any, Arc, HashMap, RefCell, Vec};
use crate::core::{Alignment, ObjectId, Rect};
use crate::style::EdgeOffsets;
/// How a grid decides each row's height.
///
/// The distinction exists because the two are both correct for different callers,
/// and the grid previously offered only the first:
///
/// * [`Self::Fill`] divides the whole available height across the rows by stretch
///   factor. Right for a grid whose cells should occupy the container eventually.
/// * [`Self::Fixed`] gives every row the same explicit height, and leaves the rest of
///   the container unused. Right for a grid of **controls**, which have a natural size:
///   a button stretched to a third of a page is not a taller button, it is a layout
///   mistake that reads as a blank panel.
///
/// The uniform-stretch default is [`Self::Fill`], so no existing caller changes
/// behaviour by this type's introduction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowSizing {
    /// Rows share the container height in proportion to their stretch factors.
    Fill,
    /// Every row is exactly this many pixels tall.
    Fixed(u32),
}

/// A child placed at an explicit cell, occupying `col_span` columns and `row_span` rows.
///
/// # Why a placement carries spans
///
/// The grid's cell array holds one widget per cell, so a widget that spans two columns
/// has no single cell to sit in. The span was previously expressible in JSON (`col_span`,
/// `row_span`) and parsed, but the layout had no way to receive it — so the keys were
/// read and dropped. Keeping the span next to the origin makes "this widget occupies
/// (row..row+row_span, col..col+col_span)" one fact rather than three that can disagree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GridPlacement {
    /// The widget placed at the origin cell.
    widget_id: ObjectId,
    /// Columns covered — at least 1, clamped to the grid's column count at insertion.
    col_span: u32,
    /// Rows covered — at least 1, clamped to the grid's row count at insertion.
    row_span: u32,
}

/// Which corner of the grid cell `(0, 0)` is anchored to.
///
/// The cell indices remain the caller's addressing scheme; only their physical placement
/// mirrors. This is the grid layout's `origin corner` setting.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GridOriginCorner {
    /// Row 0 at the top, column 0 at the left.
    #[default]
    TopLeft,
    /// Row 0 at the top, column 0 at the right.
    TopRight,
    /// Row 0 at the bottom, column 0 at the left.
    BottomLeft,
    /// Row 0 at the bottom, column 0 at the right.
    BottomRight,
}

/// One occupied cell, exported for callers that need the full placement map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridItemPosition {
    /// The widget occupying the cell.
    pub widget_id: ObjectId,
    /// Row of the placement's origin cell.
    pub row: u32,
    /// Column of the placement's origin cell.
    pub column: u32,
    /// Rows covered, at least 1.
    pub row_span: u32,
    /// Columns covered, at least 1.
    pub col_span: u32,
}

/// The inputs that decide a grid's track allocation.
///
/// The allocation is a pure function of these values: it does not read the widgets, the
/// origin corner, or the cell alignments. Comparing the key therefore lets a repeated solve
/// reuse the previous widths and offsets without being able to return a stale answer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct GridAllocationKey {
    width: u32,
    height: u32,
    rows: u32,
    cols: u32,
    margin: u32,
    margins: Option<EdgeOffsets>,
    spacing_x: u32,
    spacing_y: u32,
    available_width: u32,
    available_height: u32,
    row_sizing: RowSizing,
    column_stretches: Vec<u32>,
    row_stretches: Vec<u32>,
    column_fractions: Vec<Option<u32>>,
    row_fractions: Vec<Option<u32>>,
    column_minimums: Vec<u32>,
    row_minimums: Vec<u32>,
    hint_column_floors: Option<Vec<u32>>,
    hint_row_floors: Option<Vec<u32>>,
}

/// A solved track allocation: the widths/heights and their origins.
///
/// Held behind an `Arc` so `place` can read it while `&self` is borrowed, and so the cache
/// hands out a cheap clone instead of copying four vectors.
#[derive(Debug, Clone)]
struct GridAllocation {
    col_widths: Vec<u32>,
    col_x_offsets: Vec<i32>,
    row_heights: Vec<u32>,
    row_y_offsets: Vec<i32>,
    spacing_x: u32,
    spacing_y: u32,
}

// Floors buffers reused across grid arrangements (LAY-801).
//
// `arrange` runs on every relayout, so allocating two `Vec<u32>` per call made a nested grid
// pay allocation on each pass. The stack mirrors the painter's child-buffer pool so a re-entrant
// arrangement (a callback that lays out another grid) cannot hand the same buffers to two live
// calls.
thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static GRID_FLOOR_SCRATCH: RefCell<Vec<(Vec<u32>, Vec<u32>)>> = RefCell::new(Vec::new());
    /// Sorted ids already emitted in the current placement pass (ENG-E2).
    ///
    /// Same stack-of-buffers shape as [`GRID_FLOOR_SCRATCH`], for the same reason: `place` runs
    /// on every relayout, so a fresh `Vec<ObjectId>` per pass made a full grid pay an allocation
    /// each time. Depth 2 covers a `widgets` callback that lays out another grid.
    #[allow(clippy::missing_const_for_thread_local)]
    static GRID_EMITTED_SCRATCH: RefCell<Vec<Vec<ObjectId>>> = RefCell::new(Vec::new());
}

/// Takes a zeroed column/row floor pair of the requested lengths.
fn take_grid_floors(cols: usize, rows: usize) -> (Vec<u32>, Vec<u32>) {
    let mut floors = GRID_FLOOR_SCRATCH
        .try_with(|scratch| scratch.borrow_mut().pop())
        .ok()
        .flatten()
        .unwrap_or_else(|| (Vec::new(), Vec::new()));
    floors.0.clear();
    floors.0.resize(cols, 0);
    floors.1.clear();
    floors.1.resize(rows, 0);
    floors
}

/// Returns a floor pair to the scratch stack, keeping its capacity.
fn return_grid_floors(mut columns: Vec<u32>, mut rows: Vec<u32>) {
    let _ = GRID_FLOOR_SCRATCH.try_with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        if scratch.len() < 2 {
            columns.clear();
            rows.clear();
            scratch.push((columns, rows));
        }
    });
}

/// Takes an empty emitted-id buffer, keeping the capacity a previous pass grew.
fn take_grid_emitted() -> Vec<ObjectId> {
    let mut emitted = GRID_EMITTED_SCRATCH
        .try_with(|scratch| scratch.borrow_mut().pop())
        .ok()
        .flatten()
        .unwrap_or_default();
    emitted.clear();
    emitted
}

/// Returns an emitted-id buffer to the scratch stack.
fn return_grid_emitted(mut emitted: Vec<ObjectId>) {
    let _ = GRID_EMITTED_SCRATCH.try_with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        if scratch.len() < 2 {
            emitted.clear();
            scratch.push(emitted);
        }
    });
}

/// Fixed-grid layout manager with row/column cell placement.
pub struct GridLayout {
    rows: u32,
    cols: u32,
    spacing: u32,
    /// Row gap override; `None` falls back to [`Self::spacing`].
    row_spacing: Option<u32>,
    /// Column gap override; `None` falls back to [`Self::spacing`].
    column_spacing: Option<u32>,
    margin: u32,
    column_stretches: Vec<u32>,
    row_stretches: Vec<u32>,
    /// Per-column fractional weights (`fr`), or `None` for a stretch-sized column (RW-51).
    ///
    /// # Why a separate channel from `column_stretches`
    ///
    /// A stretch factor divides the *whole* available length; a fractional track divides only
    /// what is **left** after the non-fractional tracks have taken their floor. That is the CSS
    /// `1fr 1fr 100px` model, and it cannot be expressed by reweighting the stretch pass. The
    /// default is `None` everywhere, so a grid that never calls [`Self::set_column_fraction`]
    /// allocates exactly as it did before.
    column_fractions: Vec<Option<u32>>,
    /// Per-row fractional weights; see [`Self::column_fractions`].
    row_fractions: Vec<Option<u32>>,
    /// Per-column minimum widths, applied as a floor to the computed column width.
    ///
    /// the reference toolkit's `grid layout::setColumnMinimumWidth` and wx's per-column minimum are the
    /// equivalent: a column holding a control with a natural width must not be squeezed
    /// below it just because the other columns have larger stretch factors.
    column_minimums: Vec<u32>,
    /// Per-row minimum heights; see [`Self::column_minimums`].
    row_minimums: Vec<u32>,
    /// Per-widget alignment inside its cell.
    ///
    /// the reference toolkit's `layout::setAlignment(widget, 参考工具包::Alignment)` is the counterpart, and it is what
    /// makes a per-cell alignment possible at all: a grid cell is the slot a child is given,
    /// and without this the child always fills it. Only the hint-aware path
    /// ([`Layout::arrange`]) can act on it, because placing a child at its preferred size
    /// requires the child's own statement of that size.
    cell_alignments: HashMap<ObjectId, Alignment>,
    /// Four-way margins. `None` means the uniform [`Self::margin`] is used on every side.
    margins: Option<EdgeOffsets>,
    row_sizing: RowSizing,
    origin_corner: GridOriginCorner,
    cells: Vec<Option<GridPlacement>>,
    /// Reverse index from a widget to its origin cell.
    ///
    /// `cell_of` used to scan every cell, which made an arrange pass O(children x cells).
    /// Every write path keeps this table in step with `cells`.
    positions: HashMap<ObjectId, (u32, u32)>,
    /// The last solved track allocation, keyed by its inputs.
    allocation: RefCell<Option<(GridAllocationKey, Arc<GridAllocation>)>>,
}
impl GridLayout {
    /// The maximum number of cells the grid will allocate storage for.
    ///
    /// `rows`/`cols` may come from untrusted input (JSON) and their product can overflow
    /// `u32`, so the cell `Vec` is capped here. The cap is a property of the *storage*:
    /// the logical extent (`rows`/`cols`) must never exceed what this array can address,
    /// or a placement would pass the range check and then have no slot to be written to.
    const MAX_CELLS: usize = 1_000_000;

    /// Create a grid layout with fixed rows/columns.
    ///
    /// The logical extent is reduced until it is exactly addressable by the capped cell
    /// array, so `rows * cols` always equals the number of storage slots. A `rows × cols`
    /// product above `Self::MAX_CELLS` is therefore refused deterministically rather than
    /// leaving a logical range with no backing storage.
    pub fn new(rows: u32, cols: u32, spacing: u32, margin: u32) -> Self {
        let safe_rows = rows.max(1);
        let safe_cols = cols.max(1);
        let (safe_rows, safe_cols) = Self::fit_extent(safe_rows, safe_cols);
        let cell_count = safe_rows as usize * safe_cols as usize;
        Self {
            rows: safe_rows,
            cols: safe_cols,
            spacing,
            row_spacing: None,
            column_spacing: None,
            margin,
            column_stretches: vec![1; safe_cols as usize],
            row_stretches: vec![1; safe_rows as usize],
            column_fractions: vec![None; safe_cols as usize],
            row_fractions: vec![None; safe_rows as usize],
            column_minimums: vec![0; safe_cols as usize],
            row_minimums: vec![0; safe_rows as usize],
            cell_alignments: HashMap::new(),
            margins: None,
            row_sizing: RowSizing::Fill,
            origin_corner: GridOriginCorner::TopLeft,
            cells: vec![None; cell_count],
            positions: HashMap::new(),
            allocation: RefCell::new(None),
        }
    }

    /// Returns the origin corner.
    pub fn origin_corner(&self) -> GridOriginCorner {
        self.origin_corner
    }

    /// Sets the corner cell `(0, 0)` is anchored to.
    ///
    /// The default [`GridOriginCorner::TopLeft`] preserves every existing layout; a
    /// mirrored corner changes placement only when a caller opts in.
    pub fn set_origin_corner(&mut self, corner: GridOriginCorner) {
        self.origin_corner = corner;
    }

    /// Every occupied cell, with its widget id and span.
    ///
    /// The placement map was previously write-only: a caller could place a widget but had
    /// no way to enumerate where the widgets ended up. This is the full export the grid's
    /// get-item-position query is built on.
    pub fn item_positions(&self) -> Vec<GridItemPosition> {
        let mut out = Vec::new();
        for (index, cell) in self.cells.iter().enumerate() {
            let Some(placement) = cell else { continue };
            if placement.widget_id == 0 {
                continue;
            }
            out.push(GridItemPosition {
                widget_id: placement.widget_id,
                row: (index as u32) / self.cols,
                column: (index as u32) % self.cols,
                row_span: placement.row_span.max(1),
                col_span: placement.col_span.max(1),
            });
        }
        out
    }

    /// Mirrors an origin cell and its span into the configured corner.
    fn mirrored_cell(&self, row: u32, col: u32, row_span: u32, col_span: u32) -> (u32, u32) {
        let row = match self.origin_corner {
            GridOriginCorner::TopLeft | GridOriginCorner::TopRight => row,
            GridOriginCorner::BottomLeft | GridOriginCorner::BottomRight => {
                self.rows.saturating_sub(row.saturating_add(row_span))
            }
        };
        let col = match self.origin_corner {
            GridOriginCorner::TopLeft | GridOriginCorner::BottomLeft => col,
            GridOriginCorner::TopRight | GridOriginCorner::BottomRight => {
                self.cols.saturating_sub(col.saturating_add(col_span))
            }
        };
        (row, col)
    }

    /// Reduces `(rows, cols)` until `rows * cols <= MAX_CELLS`, preserving the aspect
    /// ratio as far as the integer grid allows and never dropping below one row/column.
    ///
    /// Returns the reduced pair, guaranteed to satisfy `rows * cols <= MAX_CELLS`.
    fn fit_extent(rows: u32, cols: u32) -> (u32, u32) {
        let rows = rows.max(1);
        let cols = cols.max(1);
        if rows as u64 * cols as u64 <= Self::MAX_CELLS as u64 {
            return (rows, cols);
        }
        // The grid's dimensions start uniform, so scale both axes by the same factor that
        // brings the product within the cap, using the integer square root as the target.
        let allowed = (Self::MAX_CELLS as f64).sqrt() as u32;
        let scaled_rows = rows.min(allowed.max(1));
        let scaled_cols = cols.min((Self::MAX_CELLS as u64 / scaled_rows.max(1) as u64) as u32);
        (scaled_rows.max(1), scaled_cols.max(1))
    }

    /// Sets how rows are sized; see [`RowSizing`].
    ///
    /// Returns the grid so a caller can chain it onto [`Self::new`], matching the
    /// builder style of the rest of this module's callers.
    pub fn with_row_sizing(mut self, sizing: RowSizing) -> Self {
        self.row_sizing = sizing;
        self
    }

    /// Sets the minimum width of `col`.
    ///
    /// Returns `false` when `col` is not a column of this grid. The minimum is a floor on
    /// the width the stretch calculation produces; when the floors together exceed the
    /// container, the grid overflows and the parent clips, which is the same choice
    /// [`RowSizing::Fixed`] makes rather than silently shrinking a column below its floor.
    pub fn set_column_minimum_width(&mut self, col: u32, width: u32) -> bool {
        match self.column_minimums.get_mut(col as usize) {
            Some(slot) => {
                *slot = width;
                true
            }
            None => false,
        }
    }

    /// The minimum width of `col`, or `0` when `col` is not a column of this grid.
    pub fn column_minimum_width(&self, col: u32) -> u32 {
        self.column_minimums.get(col as usize).copied().unwrap_or(0)
    }

    /// Sets the minimum height of `row`; see [`Self::set_column_minimum_width`].
    pub fn set_row_minimum_height(&mut self, row: u32, height: u32) -> bool {
        match self.row_minimums.get_mut(row as usize) {
            Some(slot) => {
                *slot = height;
                true
            }
            None => false,
        }
    }

    /// The minimum height of `row`, or `0` when `row` is not a row of this grid.
    pub fn row_minimum_height(&self, row: u32) -> u32 {
        self.row_minimums.get(row as usize).copied().unwrap_or(0)
    }

    /// Aligns `widget_id` inside its cell, or clears the alignment with `None`.
    ///
    /// Returns `false` when the widget is not a child of this grid: an alignment stored for an
    /// id that is not placed would never be read, and accepting it would hide the mistake.
    ///
    /// The alignment only has an effect on the hint-aware path ([`Layout::arrange`]) and only on
    /// the axes the alignment names: [`Alignment::Left`]/[`Alignment::Right`] shrink the child
    /// horizontally and leave its height alone, [`Alignment::Top`]/[`Alignment::Bottom`] do the
    /// opposite, and [`Alignment::Center`] centres on both axes. A child that did not state a
    /// preferred extent on an axis keeps the full cell on that axis, because there is no size to
    /// centre.
    pub fn set_cell_alignment(
        &mut self,
        widget_id: ObjectId,
        alignment: Option<Alignment>,
    ) -> bool {
        if !self.has_child(widget_id) {
            return false;
        }
        match alignment {
            Some(alignment) => {
                self.cell_alignments.insert(widget_id, alignment);
            }
            None => {
                self.cell_alignments.remove(&widget_id);
            }
        }
        true
    }

    /// The alignment set for `widget_id`, if any.
    pub fn cell_alignment(&self, widget_id: ObjectId) -> Option<Alignment> {
        self.cell_alignments.get(&widget_id).copied()
    }

    /// Applies per-track floors, then withdraws their overflow from the tracks that can still
    /// give it up.
    ///
    /// A floor alone is not enough: raising column 0 to 180 in a 300 px, three-column grid leaves
    /// 180 + 100 + 100 = 380 px of tracks, so the last column would be placed past the parent's
    /// right edge. Withdrawing the excess from every track *above* its own floor keeps the sum at
    /// or under `available`, and only overflows when the floors themselves do not fit — the one
    /// case where no answer exists, which the parent's clip then owns.
    fn enforce_floors(
        tracks: &mut [u32],
        floors: &[u32],
        extra_floors: Option<&[u32]>,
        available: u32,
    ) {
        let floor_at = |index: usize| {
            let configured = floors.get(index).copied().unwrap_or(0);
            let hinted = extra_floors.and_then(|extra| extra.get(index).copied()).unwrap_or(0);
            configured.max(hinted)
        };
        for (index, track) in tracks.iter_mut().enumerate() {
            *track = (*track).max(floor_at(index));
        }
        let mut excess = tracks.iter().sum::<u32>().saturating_sub(available);
        while excess > 0 {
            let Some((index, surplus)) = tracks
                .iter()
                .enumerate()
                .map(|(index, track)| (index, track.saturating_sub(floor_at(index))))
                .filter(|(_, surplus)| *surplus > 0)
                .max_by_key(|(_, surplus)| *surplus)
            else {
                // Every track is at its floor and the floors do not fit: nothing else can
                // give, so the parent's clip owns the overflow (documented on the setters).
                break;
            };
            let take = excess.min(surplus);
            tracks[index] -= take;
            excess -= take;
        }
    }

    /// Sets four-way margins, overriding the uniform [`Self::margin`].
    ///
    /// `margin` stays the fallback so a document that only knows the uniform key keeps working;
    /// this is the 参考工具包 `setContentsMargins(l, t, r, b)` shape, which a layout needs as soon as a
    /// panel is flush with three edges and inset from one.
    pub fn set_margins(&mut self, margins: EdgeOffsets) {
        self.margins = Some(margins);
    }

    /// The four-way margins, or `None` when the uniform [`Self::margin`] applies.
    pub fn margins(&self) -> Option<EdgeOffsets> {
        self.margins
    }

    /// The left/top/right/bottom insets for `rect`, clamped to half the axis each.
    fn insets(&self, rect: Rect) -> (u32, u32, u32, u32) {
        let limit_x = rect.width / 2;
        let limit_y = rect.height / 2;
        match self.margins {
            Some(margins) => (
                margins.left.min(limit_x),
                margins.top.min(limit_y),
                margins.right.min(limit_x),
                margins.bottom.min(limit_y),
            ),
            None => {
                let uniform = self.margin.min(limit_x.min(limit_y));
                (uniform, uniform, uniform, uniform)
            }
        }
    }

    /// Sets how rows are sized, in place.
    pub fn set_row_sizing(&mut self, sizing: RowSizing) {
        self.row_sizing = sizing;
    }

    /// Grows the grid so `row` is addressable, if it is not already.
    ///
    /// # Why a grid needs this at all
    ///
    /// A `Grid` is constructed with one row and "the row count grows as children are added"
    /// — but the growth used to happen only inside `add_widget`'s own placement. A caller
    /// placing a widget at an **explicit** cell bypasses that path entirely, so a document
    /// saying `"row": 1` against the freshly built one-row grid was refused: the cell it named
    /// did not exist yet, and the widget silently vanished from the arrangement. That is the
    /// same class of defect as the dropped `col`/`row` keys — a placement the caller asked for
    /// and did not get, with nothing said about it.
    ///
    /// Existing children and their stretches are preserved; a new column's stretch defaults to
    /// the same `1` a fresh grid gives it. Shrinking is not offered, because discarding occupied
    /// cells is a decision the caller must make explicitly through `remove_widget`.
    ///
    /// The logical extent stays exactly addressable: a requested extent whose product would
    /// exceed `Self::MAX_CELLS` is **refused** rather than reduced. Reducing it (the previous
    /// behaviour) shrank the column count as well, which re-indexed every existing placement into
    /// a different cell and dropped stretch weights — a silent rewrite of the caller's layout
    /// rather than a refusal. `false` is the same deterministic answer [`Self::add_widget`] gives
    /// to a request that cannot fit.
    ///
    /// Returns whether the grid grew.
    pub fn grow_to_fit(&mut self, row: u32, col: u32) -> bool {
        let needed_rows = row.saturating_add(1);
        let needed_cols = col.saturating_add(1);
        if needed_rows <= self.rows && needed_cols <= self.cols {
            return false;
        }
        let new_rows = self.rows.max(needed_rows);
        let new_cols = self.cols.max(needed_cols);
        if new_rows as u64 * new_cols as u64 > Self::MAX_CELLS as u64 {
            return false;
        }
        if new_rows == self.rows && new_cols == self.cols {
            return false;
        }
        let mut grown = vec![None; new_rows as usize * new_cols as usize];
        for r in 0..self.rows {
            for c in 0..self.cols {
                let from = r.saturating_mul(self.cols).saturating_add(c) as usize;
                let to = r.saturating_mul(new_cols).saturating_add(c) as usize;
                if let (Some(placement), Some(slot)) =
                    (self.cells.get(from).copied().flatten(), grown.get_mut(to))
                {
                    *slot = Some(placement);
                }
            }
        }
        self.cells = grown;
        self.rows = new_rows;
        self.cols = new_cols;
        self.row_stretches.resize(new_rows as usize, 1);
        self.column_stretches.resize(new_cols as usize, 1);
        self.row_fractions.resize(new_rows as usize, None);
        self.column_fractions.resize(new_cols as usize, None);
        true
    }

    /// Returns the current row-sizing rule.
    pub fn row_sizing(&self) -> RowSizing {
        self.row_sizing
    }

    /// Assign widget to explicit cell, occupying one column and one row.
    pub fn set_widget(&mut self, row: u32, col: u32, widget_id: ObjectId) {
        self.set_widget_spanning(row, col, 1, 1, widget_id);
    }

    /// Assign widget to an explicit cell that spans `col_span` columns and `row_span` rows.
    ///
    /// A span is clamped to the space **still available** from the origin, not to the grid's
    /// total: a widget declared at the last column with a `col_span` of 3 cannot reach past the
    /// edge, and clamping to the total instead would silently place it over cells that belong to
    /// other widgets. A span of `0` is read as `1` — "span no columns" is not a placement, and the
    /// one honest reading of it is the single-cell default.
    ///
    /// A wide widget must occupy its whole rectangle, not just its origin cell, or a later
    /// `set_widget` would place a second widget in the area the first already covers.
    ///
    /// # An out-of-range cell grows the grid
    ///
    /// A grid starts as one row and grows as children arrive; a caller that places at an
    /// explicit cell is doing the growing itself, so an unreachable cell is grown up to rather
    /// than refused. Refusing was the behaviour that lost the widget entirely.
    ///
    /// A **uniform** grid must not grow — its dimensions are the point of the type — so
    /// [`UniformGridLayout`](crate::layout::UniformGridLayout) uses
    /// [`place_within_extent`](Self::place_within_extent) instead.
    pub fn set_widget_spanning(
        &mut self,
        row: u32,
        col: u32,
        col_span: u32,
        row_span: u32,
        widget_id: ObjectId,
    ) {
        // Explicit placement is a **move**, not an addition: the loader adds every child
        // through `add_widget` (which auto-places it) before it knows the cell the document
        // declared. Leaving the auto-placement in place meant a widget declared out of
        // declaration order occupied two cells, and `cell_of` — which reports the first
        // scan hit — could return the stale auto cell and place the widget in the wrong
        // column. Clearing the widget's own cells after the target cell is proven
        // addressable makes the declared cell the only one it occupies; cells owned by
        // another widget are untouched, and a placement that cannot be stored leaves the
        // widget where it was rather than deleting it.
        self.grow_to_fit(row, col);
        if !self.has_storage_slot(row, col) {
            // `grow_to_fit` failed to cover the cell because the requested extent's product
            // exceeds the cell cap, so there is no slot to write. The cell is genuinely
            // unaddressable, not merely out of the current logical range, so the placement
            // is refused and the caller is told through the log.
            log::warn!(
                "GridLayout: cell ({row}, {col}) is past the grid's cell cap of 1,000,000; the \
                 placement is dropped"
            );
            return;
        }
        self.remove_widget(widget_id);
        let col_span = col_span.max(1).min(self.cols - col);
        let row_span = row_span.max(1).min(self.rows - row);
        let placement = GridPlacement { widget_id, col_span, row_span };
        for r in row..row + row_span {
            for c in col..col + col_span {
                self.cells[Self::cell_index(self.cols, r, c)] = Some(placement);
            }
        }
        self.positions.insert(widget_id, (row, col));
    }

    /// The storage index of cell `(row, col)` under a given column count.
    ///
    /// `rows * cols == cells.len()` is an invariant of this type (enforced by
    /// [`Self::fit_extent`]), so this index is always in bounds for a logical cell.
    fn cell_index(cols: u32, row: u32, col: u32) -> usize {
        (row as usize) * (cols as usize) + (col as usize)
    }

    /// Whether `(row, col)` is inside the logical extent **and** has a storage slot.
    ///
    /// The two are one fact here: the logical extent never exceeds the capped array, so a
    /// cell inside `rows × cols` is always addressable. This predicate makes that explicit
    /// at every write site so a placement can never claim success without storing anything.
    fn has_storage_slot(&self, row: u32, col: u32) -> bool {
        row < self.rows
            && col < self.cols
            && Self::cell_index(self.cols, row, col) < self.cells.len()
    }

    /// Places a widget at an explicit cell that must already exist.
    ///
    /// # Why a caller would want the refusing variant
    ///
    /// [`set_widget_spanning`](Self::set_widget_spanning) grows the grid to reach the cell it was
    /// given, which is right for a grid whose row count is "as many as there are children". It is
    /// wrong for a grid whose dimensions are fixed by the caller — a uniform grid, where growing
    /// would silently undo the sizes the caller chose. This variant refuses an out-of-range cell so
    /// the fixed-dimension case can share the cell array without sharing the growth.
    ///
    /// Returns whether the placement was made. A cell with no storage slot — outside the
    /// logical extent, or (hypothetically) past the capped array — returns `false` rather
    /// than reporting a success that wrote nothing. A refusal leaves the layout unchanged.
    pub fn place_within_extent(
        &mut self,
        row: u32,
        col: u32,
        col_span: u32,
        row_span: u32,
        widget_id: ObjectId,
    ) -> bool {
        if !self.has_storage_slot(row, col) {
            return false;
        }
        // See `set_widget_spanning`: an explicit placement replaces the auto-placement
        // `add_widget` may already have made, so one widget occupies one rectangle.
        self.remove_widget(widget_id);
        let col_span = col_span.max(1).min(self.cols - col);
        let row_span = row_span.max(1).min(self.rows - row);
        let placement = GridPlacement { widget_id, col_span, row_span };
        for r in row..row + row_span {
            for c in col..col + col_span {
                self.cells[Self::cell_index(self.cols, r, c)] = Some(placement);
            }
        }
        self.positions.insert(widget_id, (row, col));
        true
    }

    /// Places a widget at the next free cell **without** growing the grid.
    ///
    /// Returns `false` when every cell is occupied. This is the fixed-dimension
    /// auto-placement a uniform grid needs: its row/column counts are the point of
    /// the type, so a full grid must refuse rather than grow (S-43).
    pub fn place_next_free_cell(&mut self, widget_id: ObjectId) -> bool {
        let Some(index) = self.cells.iter().position(|cell| cell.is_none()) else {
            log::warn!(
                "GridLayout: no free cell for widget {widget_id}; a fixed-dimension grid does \
                 not grow"
            );
            return false;
        };
        self.cells[index] = Some(GridPlacement { widget_id, col_span: 1, row_span: 1 });
        let cols = self.cols;
        self.positions.insert(widget_id, ((index as u32) / cols, (index as u32) % cols));
        true
    }

    /// The cell `widget_id` is anchored at, as `(row, col)`, when it was placed.
    ///
    /// A spanning widget occupies several cells; this reports the top-left one — the position
    /// its geometry is derived from — rather than whichever cell happens to be scanned first.
    pub fn cell_of(&self, widget_id: ObjectId) -> Option<(u32, u32)> {
        self.positions.get(&widget_id).copied()
    }
    /// Returns the number of occupied cells (widgets placed in grid).
    pub fn cell_count(&self) -> usize {
        self.cells.iter().filter(|cell| cell.is_some()).count()
    }
    /// Returns the total number of cells in the grid.
    pub fn total_cells(&self) -> usize {
        self.cells.len()
    }
    /// Returns the number of rows.
    pub fn rows(&self) -> u32 {
        self.rows
    }
    /// Returns the number of columns.
    pub fn cols(&self) -> u32 {
        self.cols
    }
    /// The spacing between cells.
    pub fn spacing(&self) -> u32 {
        self.spacing
    }

    /// Sets the gap between rows.
    ///
    /// `None` (the default) means the uniform [`Self::spacing`] applies, so a caller that
    /// never calls this keeps exactly the previous geometry. A table with denser rows than
    /// columns is the case the split exists for.
    pub fn set_row_spacing(&mut self, spacing: u32) {
        self.row_spacing = Some(spacing);
    }

    /// The effective gap between rows.
    pub fn row_spacing(&self) -> u32 {
        self.row_spacing.unwrap_or(self.spacing)
    }

    /// Clears the row-gap override, returning the row gap to [`Self::spacing`].
    pub fn clear_row_spacing(&mut self) {
        self.row_spacing = None;
    }

    /// Sets the gap between columns; see [`Self::set_row_spacing`].
    pub fn set_column_spacing(&mut self, spacing: u32) {
        self.column_spacing = Some(spacing);
    }

    /// The effective gap between columns.
    pub fn column_spacing(&self) -> u32 {
        self.column_spacing.unwrap_or(self.spacing)
    }

    /// Clears the column-gap override, returning the column gap to [`Self::spacing`].
    pub fn clear_column_spacing(&mut self) {
        self.column_spacing = None;
    }
    /// Returns the outer margin.
    pub fn margin(&self) -> u32 {
        self.margin
    }

    /// Returns the uniform column stretch factor (first column's value).
    pub fn column_stretch(&self) -> u32 {
        self.column_stretches.first().copied().unwrap_or(1)
    }

    /// Sets the uniform column stretch factor (applied to all columns).
    pub fn set_column_stretch(&mut self, stretch: u32) {
        let stretch = stretch.max(1);
        self.column_stretches.fill(stretch);
    }

    /// Returns the stretch factor for a specific column.
    pub fn column_stretch_for_col(&self, col: u32) -> u32 {
        self.column_stretches.get(col as usize).copied().unwrap_or(1)
    }

    /// Sets the stretch factor for a specific column.
    pub fn set_column_stretch_for_col(&mut self, col: u32, stretch: u32) {
        if col < self.cols {
            self.column_stretches[col as usize] = stretch.max(1);
        }
    }

    /// Returns a slice of all column stretch factors.
    pub fn column_stretches(&self) -> &[u32] {
        &self.column_stretches
    }

    /// Declares `col` as a fractional (`fr`) track with `parts` shares (RW-51).
    ///
    /// # What a fractional track means
    ///
    /// The non-fractional columns are first sized to their minimums (0 when none is declared),
    /// and the length **left over** after those floors and the gaps is divided among the
    /// fractional columns in proportion to `parts`. That is the CSS `1fr 2fr` model, and it is
    /// why this is not expressible through [`Self::set_column_stretch_for_col`]: a stretch factor
    /// divides the whole container, a fraction divides only the remainder.
    ///
    /// Returns `false` when `col` is not a column of this grid; nothing is changed in that case.
    /// `parts == 0` is a legal zero-width track, not "unset" — use
    /// [`Self::clear_column_fraction`] for that.
    pub fn set_column_fraction(&mut self, col: u32, parts: u32) -> bool {
        match self.column_fractions.get_mut(col as usize) {
            Some(slot) => {
                *slot = Some(parts);
                true
            }
            None => false,
        }
    }

    /// Returns `col` to stretch sizing, removing its fractional weight (RW-51).
    ///
    /// Returns `false` when `col` is not a column of this grid.
    pub fn clear_column_fraction(&mut self, col: u32) -> bool {
        match self.column_fractions.get_mut(col as usize) {
            Some(slot) => {
                *slot = None;
                true
            }
            None => false,
        }
    }

    /// The fractional weight of `col`, or `None` when it is a stretch-sized column (RW-51).
    pub fn column_fraction(&self, col: u32) -> Option<u32> {
        self.column_fractions.get(col as usize).copied().flatten()
    }

    /// Whether any column is a fractional track (RW-51).
    pub fn has_fractional_columns(&self) -> bool {
        self.column_fractions.iter().any(Option::is_some)
    }

    /// Declares `row` as a fractional (`fr`) track with `parts` shares (RW-51).
    ///
    /// Fractional rows apply under [`RowSizing::Fill`]. [`RowSizing::Fixed`] is an explicit
    /// statement that every row is one height, so a fraction is not consulted there; the setter
    /// still records the weight, so switching back to `Fill` restores the intended shares.
    pub fn set_row_fraction(&mut self, row: u32, parts: u32) -> bool {
        match self.row_fractions.get_mut(row as usize) {
            Some(slot) => {
                *slot = Some(parts);
                true
            }
            None => false,
        }
    }

    /// Returns `row` to stretch sizing, removing its fractional weight (RW-51).
    pub fn clear_row_fraction(&mut self, row: u32) -> bool {
        match self.row_fractions.get_mut(row as usize) {
            Some(slot) => {
                *slot = None;
                true
            }
            None => false,
        }
    }

    /// The fractional weight of `row`, or `None` when it is a stretch-sized row (RW-51).
    pub fn row_fraction(&self, row: u32) -> Option<u32> {
        self.row_fractions.get(row as usize).copied().flatten()
    }

    /// Whether any row is a fractional track (RW-51).
    pub fn has_fractional_rows(&self) -> bool {
        self.row_fractions.iter().any(Option::is_some)
    }

    /// Returns the uniform row stretch factor (first row's value).
    pub fn row_stretch(&self) -> u32 {
        self.row_stretches.first().copied().unwrap_or(1)
    }

    /// Sets the uniform row stretch factor (applied to all rows).
    pub fn set_row_stretch(&mut self, stretch: u32) {
        let stretch = stretch.max(1);
        self.row_stretches.fill(stretch);
    }

    /// Returns the stretch factor for a specific row.
    pub fn row_stretch_for_row(&self, row: u32) -> u32 {
        self.row_stretches.get(row as usize).copied().unwrap_or(1)
    }

    /// Sets the stretch factor for a specific row.
    pub fn set_row_stretch_for_row(&mut self, row: u32, stretch: u32) {
        if row < self.rows {
            self.row_stretches[row as usize] = stretch.max(1);
        }
    }

    /// Returns a slice of all row stretch factors.
    pub fn row_stretches(&self) -> &[u32] {
        &self.row_stretches
    }

    /// The allocation for this rect, from the cache when its inputs are unchanged.
    ///
    /// The allocation is a pure function of `(rect size, margins, gaps, stretch factors,
    /// minimums, row sizing, hint floors)`. A grid normally resolves the same container
    /// several times per frame (measure, arrange, paint), and every solve used to redo the
    /// stretch division, the floor pass and two sorts. The key carries exactly those inputs,
    /// so a hit cannot return a stale width.
    fn allocation_for(
        &self,
        rect: Rect,
        hint_floors: Option<(&[u32], &[u32])>,
    ) -> Arc<GridAllocation> {
        // The margins and the inter-cell spacing are honoured only as far as the rect can
        // pay for them. When it cannot, the spacing is reduced *before* the available
        // extent is derived, so the cursor walk and the extent can never disagree: the
        // previous version saturated `available_width` to zero while still stepping by the
        // full spacing, which placed later columns outside a parent that had allocated
        // nothing for them. A control resized small is the case this exists for.
        let (left, top, right, bottom) = self.insets(rect);
        let inner_width = rect.width.saturating_sub(left).saturating_sub(right);
        let inner_height = rect.height.saturating_sub(top).saturating_sub(bottom);
        let spacing_x = if self.cols > 1 {
            self.column_spacing().min(inner_width / (self.cols - 1))
        } else {
            0
        };
        let spacing_y =
            if self.rows > 1 { self.row_spacing().min(inner_height / (self.rows - 1)) } else { 0 };
        let available_width = inner_width.saturating_sub(spacing_x * (self.cols - 1));
        let available_height = inner_height.saturating_sub(spacing_y * (self.rows - 1));

        {
            // Compare against the cached key without building one: a hit is the common case,
            // so it must not allocate six vectors just to prove equality. Every field is
            // compared against a local or a borrowed `self` field (`hint_floors` arrives as a
            // slice, so the floors need no copy either).
            let cache = self.allocation.borrow();
            if let Some((cached, allocation)) = cache.as_ref() {
                if cached.width == rect.width
                    && cached.height == rect.height
                    && cached.rows == self.rows
                    && cached.cols == self.cols
                    && cached.margin == self.margin
                    && cached.margins == self.margins
                    && cached.spacing_x == spacing_x
                    && cached.spacing_y == spacing_y
                    && cached.available_width == available_width
                    && cached.available_height == available_height
                    && cached.row_sizing == self.row_sizing
                    && cached.column_stretches == self.column_stretches
                    && cached.row_stretches == self.row_stretches
                    && cached.column_fractions == self.column_fractions
                    && cached.row_fractions == self.row_fractions
                    && cached.column_minimums == self.column_minimums
                    && cached.row_minimums == self.row_minimums
                    && cached.hint_column_floors.as_deref() == hint_floors.map(|(cols, _)| cols)
                    && cached.hint_row_floors.as_deref() == hint_floors.map(|(_, rows)| rows)
                {
                    return Arc::clone(allocation);
                }
            }
        }
        let allocation = Arc::new(self.compute_allocation(
            spacing_x,
            spacing_y,
            available_width,
            available_height,
            hint_floors,
        ));
        // Only the miss path pays for the owned key.
        let key = GridAllocationKey {
            width: rect.width,
            height: rect.height,
            rows: self.rows,
            cols: self.cols,
            margin: self.margin,
            margins: self.margins,
            spacing_x,
            spacing_y,
            available_width,
            available_height,
            row_sizing: self.row_sizing,
            column_stretches: self.column_stretches.clone(),
            row_stretches: self.row_stretches.clone(),
            column_fractions: self.column_fractions.clone(),
            row_fractions: self.row_fractions.clone(),
            column_minimums: self.column_minimums.clone(),
            row_minimums: self.row_minimums.clone(),
            hint_column_floors: hint_floors.map(|(cols, _)| cols.to_vec()),
            hint_row_floors: hint_floors.map(|(_, rows)| rows.to_vec()),
        };
        *self.allocation.borrow_mut() = Some((key, Arc::clone(&allocation)));
        allocation
    }

    /// Solves the track allocation; see [`Self::allocation_for`] for the cached entry point.
    fn compute_allocation(
        &self,
        spacing_x: u32,
        spacing_y: u32,
        available_width: u32,
        available_height: u32,
        hint_floors: Option<(&[u32], &[u32])>,
    ) -> GridAllocation {
        // Calculate column widths and x-offsets based on per-column stretch factors.
        // The total is summed in `u64`: two columns of weight `u32::MAX` must not overflow a
        // `u32` (a debug panic today, and a wrapped total that over-allocated two ~100px columns
        // into a 100px container in release).
        let total_col_stretch: u64 = self.column_stretches.iter().map(|&s| s as u64).sum();
        // Calculate row heights and y-offsets based on per-row stretch factors.
        let total_row_stretch: u64 = self.row_stretches.iter().map(|&s| s as u64).sum();

        // Precompute cumulative column width sums for x-offsets (fraction-aware)
        let mut col_widths: Vec<u32> = Vec::with_capacity(self.cols as usize);
        let mut col_x_offsets: Vec<i32> = Vec::with_capacity(self.cols as usize);
        let mut current_x: i32 = 0;
        for col in 0..self.cols {
            let cell_width = (available_width as u64 * self.column_stretches[col as usize] as u64)
                .checked_div(total_col_stretch)
                .map(|width| width as u32)
                .unwrap_or_else(|| available_width / self.cols);
            col_widths.push(cell_width);
            col_x_offsets.push(current_x);
            current_x += cell_width as i32 + spacing_x as i32;
        }

        // RW-51: a fractional track divides the space left after the non-fractional columns'
        // floors and the gaps, not the whole container. When no column declares a fraction the
        // block is skipped, so the stretch path above is exactly what it was.
        if self.has_fractional_columns() {
            let spacing_total = u64::from(spacing_x) * u64::from(self.cols.saturating_sub(1));
            let mut fixed_total = 0u64;
            for (col, fraction) in self.column_fractions.iter().enumerate().take(self.cols as usize)
            {
                if fraction.is_none() {
                    // A stretch share is not a base size. In the fractional model a
                    // non-fractional track is its floor (0 when none was declared), exactly as
                    // a `100px` track in CSS takes 100px before `1fr` divides the rest.
                    col_widths[col] = self.column_minimums[col];
                    fixed_total += u64::from(self.column_minimums[col]);
                }
            }
            let free = u64::from(available_width).saturating_sub(fixed_total + spacing_total);
            let total_parts: u64 =
                self.column_fractions.iter().flatten().map(|parts| u64::from(*parts)).sum();
            for (col, fraction) in self.column_fractions.iter().enumerate().take(self.cols as usize)
            {
                let Some(parts) = *fraction else { continue };
                // Every fraction is `0`: the tracks take no space, which is what `0fr` says.
                col_widths[col] =
                    (free * u64::from(parts)).checked_div(total_parts).unwrap_or(0) as u32;
            }
        }

        // Apply the per-column floors after the stretch pass, so a minimum is not diluted by
        // the other columns' weights, then take back any overflow from the columns that are
        // still above their floor.
        Self::enforce_floors(
            &mut col_widths,
            &self.column_minimums,
            hint_floors.map(|(cols, _)| cols),
            available_width,
        );

        // Precompute cumulative row height sums for y-offsets (fraction-aware)
        let mut row_heights: Vec<u32> = Vec::with_capacity(self.rows as usize);
        let mut row_y_offsets: Vec<i32> = Vec::with_capacity(self.rows as usize);
        let mut current_y: i32 = 0;
        for row in 0..self.rows {
            // A fixed row height is taken as given: the caller has said what a row is,
            // so the grid does not divide the container among the rows. It is clamped to
            // the height **still available**, not to the container's total: clamping each
            // row independently let every row claim the full height, so the later rows
            // were placed past the bottom edge (a 60px container with two 500px rows
            // put the second row at y=60 with a height of 60).
            let cell_height = match self.row_sizing {
                RowSizing::Fixed(height) => {
                    // The clamp is in `u32`: `height as i32` inverted for a height above
                    // `i32::MAX` (it became negative, so `.min` selected it and the cast back
                    // returned the full height), which skipped this clamp entirely.
                    height.min(available_height.saturating_sub(current_y.max(0) as u32))
                }
                RowSizing::Fill => (available_height as u64
                    * self.row_stretches[row as usize] as u64)
                    .checked_div(total_row_stretch)
                    .map(|height| height as u32)
                    .unwrap_or_else(|| available_height / self.rows),
            };
            row_heights.push(cell_height);
            row_y_offsets.push(current_y);
            current_y += cell_height as i32 + spacing_y as i32;
        }

        // Same floor for rows. In `Fixed` mode this is a floor on the explicit height; in
        // `Fill` mode it is a floor on the share the stretch pass produced.
        Self::enforce_floors(
            &mut row_heights,
            &self.row_minimums,
            hint_floors.map(|(_, rows)| rows),
            available_height,
        );

        // RW-51: fractional rows, under `Fill` only (see `set_row_fraction`).
        if self.row_sizing == RowSizing::Fill && self.has_fractional_rows() {
            let spacing_total = u64::from(spacing_y) * u64::from(self.rows.saturating_sub(1));
            let mut fixed_total = 0u64;
            for (row, fraction) in self.row_fractions.iter().enumerate().take(self.rows as usize) {
                if fraction.is_none() {
                    row_heights[row] = self.row_minimums[row];
                    fixed_total += u64::from(self.row_minimums[row]);
                }
            }
            let free = u64::from(available_height).saturating_sub(fixed_total + spacing_total);
            let total_parts: u64 =
                self.row_fractions.iter().flatten().map(|parts| u64::from(*parts)).sum();
            for (row, fraction) in self.row_fractions.iter().enumerate().take(self.rows as usize) {
                let Some(parts) = *fraction else { continue };
                row_heights[row] =
                    (free * u64::from(parts)).checked_div(total_parts).unwrap_or(0) as u32;
            }
        }

        // Distribute the remainder width/height across columns/rows (biggest-bucket algorithm)
        let total_width: u32 = col_widths.iter().sum::<u32>() + spacing_x * (self.cols - 1);
        let remainder_w = available_width.saturating_sub(total_width);
        if remainder_w > 0 && !col_widths.is_empty() {
            // Distribute remainder to columns with largest stretch first, or — when the grid is
            // fraction-driven — to the fractional tracks in proportion (RW-51). A non-fractional
            // column must not absorb the rounding remainder of a fraction allocation.
            let mut indices: Vec<usize> = (0..self.cols as usize).collect();
            if self.has_fractional_columns() {
                indices.retain(|&col| self.column_fractions[col].is_some());
                // An all-`0fr` row of tracks takes no space at all, so there is no bucket to
                // hand the rounding remainder to; leaving it unused is what `0fr` means.
                let total_parts: u64 =
                    self.column_fractions.iter().flatten().map(|parts| u64::from(*parts)).sum();
                if total_parts == 0 {
                    indices.clear();
                }
                indices.sort_by(|&a, &b| self.column_fractions[b].cmp(&self.column_fractions[a]));
            } else {
                indices.sort_by(|&a, &b| self.column_stretches[b].cmp(&self.column_stretches[a]));
            }
            let mut remaining = remainder_w;
            for (slot, &idx) in indices.iter().enumerate() {
                // Divide by the number of buckets still to be served, not by the column index: with
                // four equal columns and 3 px left, `cols - idx` gave the first (largest-stretch)
                // column nothing and the last column one, the opposite of the intent.
                let buckets_left = (indices.len() - slot) as u32;
                let add = remaining / buckets_left.max(1);
                if add > 0 {
                    col_widths[idx] += add;
                    remaining -= add;
                }
            }
            if remaining > 0 {
                if let Some(first) = indices.first() {
                    col_widths[*first] += remaining;
                }
            }
        }

        let total_height: u32 = row_heights.iter().sum::<u32>() + spacing_y * (self.rows - 1);
        let remainder_h = available_height.saturating_sub(total_height);
        // The remainder is only shared out in `Fill` mode. In `Fixed` mode the leftover
        // height is deliberately left unused: distributing it is exactly the stretch
        // that mode exists to avoid, and doing it here would silently undo the caller's
        // choice on every frame the container grew.
        if remainder_h > 0 && !row_heights.is_empty() && self.row_sizing == RowSizing::Fill {
            let mut indices: Vec<usize> = (0..self.rows as usize).collect();
            if self.has_fractional_rows() {
                indices.retain(|&row| self.row_fractions[row].is_some());
                let total_parts: u64 =
                    self.row_fractions.iter().flatten().map(|parts| u64::from(*parts)).sum();
                if total_parts == 0 {
                    indices.clear();
                }
                indices.sort_by(|&a, &b| self.row_fractions[b].cmp(&self.row_fractions[a]));
            } else {
                indices.sort_by(|&a, &b| self.row_stretches[b].cmp(&self.row_stretches[a]));
            }
            let mut remaining = remainder_h;
            for (slot, &idx) in indices.iter().enumerate() {
                // Same divisor rule as the column twin above: buckets still to be served,
                // not the row's absolute index.
                let buckets_left = (indices.len() - slot) as u32;
                let add = remaining / buckets_left.max(1);
                if add > 0 {
                    row_heights[idx] += add;
                    remaining -= add;
                }
            }
            if remaining > 0 {
                if let Some(first) = indices.first() {
                    row_heights[*first] += remaining;
                }
            }
        }

        // Recompute offsets after remainder distribution
        current_x = 0;
        for col in 0..self.cols {
            col_x_offsets[col as usize] = current_x;
            current_x += col_widths[col as usize] as i32 + spacing_x as i32;
        }
        current_y = 0;
        for row in 0..self.rows {
            row_y_offsets[row as usize] = current_y;
            current_y += row_heights[row as usize] as i32 + spacing_y as i32;
        }

        GridAllocation {
            col_widths,
            col_x_offsets,
            row_heights,
            row_y_offsets,
            spacing_x,
            spacing_y,
        }
    }

    /// The one placement body. `hint_floors` are the per-column/per-row minima derived from
    /// the children's own size hints; `None` means the layout's configured minimums alone.
    fn place(
        &self,
        rect: Rect,
        hint_floors: Option<(&[u32], &[u32])>,
        children: Option<&[ChildInfo]>,
        widgets: &mut dyn FnMut(ObjectId, Rect),
    ) {
        let allocation = self.allocation_for(rect, hint_floors);
        let (left, top, _, _) = self.insets(rect);
        let col_widths = &allocation.col_widths;
        let col_x_offsets = &allocation.col_x_offsets;
        let row_heights = &allocation.row_heights;
        let row_y_offsets = &allocation.row_y_offsets;
        let spacing_x = allocation.spacing_x;
        let spacing_y = allocation.spacing_y;

        // A spanning widget covers several cells and therefore appears in each of them; it is
        // emitted once, from its origin (top-left) cell, with the widths and heights of the
        // cells it covers summed plus the spacing it bridges. Emitting it from every covered
        // cell would report one widget several times at several positions, and the last write
        // would win arbitrarily.
        //
        // `emitted` is kept sorted so the duplicate test is a binary search: the previous
        // `Vec::contains` was linear, and this loop runs once per cell (a grid may hold up
        // to `MAX_CELLS`). The row-major walk meets a widget **first** at its top-left
        // cell — the only cell a spanning placement can start from — so "not emitted yet"
        // is exactly "this is the origin cell" and no second scan (`cell_of`, itself a
        // linear search over every cell) is needed.
        //
        // The buffer is taken from a scratch stack rather than allocated per pass, following
        // the floors above (ENG-E2).
        let mut emitted = take_grid_emitted();
        for row in 0..self.rows {
            for col in 0..self.cols {
                let Some(placement) =
                    self.cells.get((row * self.cols + col) as usize).copied().flatten()
                else {
                    continue;
                };
                if placement.widget_id == 0 {
                    continue;
                }
                let position = match emitted.binary_search(&placement.widget_id) {
                    Ok(_) => continue,
                    Err(position) => position,
                };
                emitted.insert(position, placement.widget_id);

                let last_col = (col + placement.col_span - 1).min(self.cols - 1);
                let last_row = (row + placement.row_span - 1).min(self.rows - 1);
                let (origin_row, origin_col) = self.mirrored_cell(
                    row,
                    col,
                    placement.row_span.max(1),
                    placement.col_span.max(1),
                );
                let cell_width: u32 = (col..=last_col).map(|c| col_widths[c as usize]).sum::<u32>()
                    + spacing_x * (last_col - col);
                let cell_height: u32 =
                    (row..=last_row).map(|r| row_heights[r as usize]).sum::<u32>()
                        + spacing_y * (last_row - row);
                let x = rect.x + left as i32 + col_x_offsets[origin_col as usize];
                let y = rect.y + top as i32 + row_y_offsets[origin_row as usize];
                // Per-cell alignment (the reference toolkit's `setAlignment`): a cell is the slot, the hint's
                // preferred extent is what the child wants inside it. An axis the alignment
                // does not name keeps the full cell, and an unconstrained axis has no size to
                // shrink to.
                let (mut x, mut y) = (x, y);
                let (mut width, mut height) = (cell_width, cell_height);
                if let Some(alignment) = self.cell_alignments.get(&placement.widget_id) {
                    if let Some(info) =
                        children.and_then(|infos| ChildInfo::find(infos, placement.widget_id))
                    {
                        let prefers_horizontal = matches!(
                            alignment,
                            Alignment::Left | Alignment::Right | Alignment::Center
                        );
                        if prefers_horizontal && info.hints.width.pref > 0 {
                            width = info.hints.width.pref.min(cell_width);
                            x += match alignment {
                                Alignment::Center => (cell_width - width) / 2,
                                Alignment::Right => cell_width - width,
                                _ => 0,
                            } as i32;
                        }
                        let prefers_vertical = matches!(
                            alignment,
                            Alignment::Top | Alignment::Bottom | Alignment::Center
                        );
                        if prefers_vertical && info.hints.height.pref > 0 {
                            height = info.hints.height.pref.min(cell_height);
                            y += match alignment {
                                Alignment::Center => (cell_height - height) / 2,
                                Alignment::Bottom => cell_height - height,
                                _ => 0,
                            } as i32;
                        }
                    }
                }
                widgets(placement.widget_id, Rect::new(x, y, width, height));
            }
        }
        return_grid_emitted(emitted);
    }
}

impl Layout for GridLayout {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    /// Auto-placement: the next free cell, one cell in size. A child that wants an explicit
    /// cell or a span is placed with `set_widget`/`set_widget_spanning` before the layout runs;
    /// the declarative loader does exactly that for `col`/`row`/`col_span`/`row_span`.
    ///
    /// # Why this grows the grid
    ///
    /// A grid of `columns` columns and one row grows as children arrive, so a sixth child in a
    /// two-column grid needs a third row to exist. Without the growth the cell it should occupy
    /// is outside the array, and the child would be reported in `child_ids` (which reads the
    /// array, so no) — it would simply disappear from the arrangement. The growth is here rather
    /// than in the caller because auto-placement is the one path that *chooses* the cell.
    fn add_widget(&mut self, widget_id: ObjectId, _stretch: u32) {
        if let Some(index) = self.cells.iter().position(|cell| cell.is_none()) {
            self.cells[index] = Some(GridPlacement { widget_id, col_span: 1, row_span: 1 });
            let cols = self.cols;
            self.positions.insert(widget_id, ((index as u32) / cols, (index as u32) % cols));
            return;
        }
        // Every existing cell is taken: append a fresh row and use its first cell. The new row
        // is one cell wide per column, so the widget lands at `(rows - 1, 0)` after the grow.
        let grown = self.grow_to_fit(self.rows, 0);
        if !grown {
            log::warn!(
                "GridLayout: no free cell for widget {widget_id} and the grid cannot grow past its \
                 cell cap; the widget was not placed"
            );
            return;
        }
        let row = self.rows.saturating_sub(1);
        let index = row.saturating_mul(self.cols) as usize;
        if let Some(slot) = self.cells.get_mut(index) {
            *slot = Some(GridPlacement { widget_id, col_span: 1, row_span: 1 });
            self.positions.insert(widget_id, (row, 0));
        }
    }
    fn remove_widget(&mut self, widget_id: ObjectId) {
        // Every cell the widget occupies is cleared, not just its origin: a spanning widget
        // would otherwise leave its other cells holding a placement for a widget that is no
        // longer a child, so the cell would never be offered to an auto-placed sibling.
        for cell in &mut self.cells {
            if cell.is_some_and(|placement| placement.widget_id == widget_id) {
                *cell = None;
            }
        }
        self.positions.remove(&widget_id);
        // The alignment belongs to the placement, so a removed widget must not leave a stale
        // entry behind that would apply to a later widget reusing the id.
        self.cell_alignments.remove(&widget_id);
    }
    fn child_ids(&self) -> Vec<ObjectId> {
        // One id per **widget**, not per occupied cell: a spanning widget covers several cells
        // and must not be reported several times, which is what turns a child count into a
        // number larger than the number of children. `seen` is kept sorted so the duplicate
        // test is a binary search rather than a linear scan over the ids seen so far.
        let mut ids: Vec<ObjectId> = Vec::new();
        let mut seen: Vec<ObjectId> = Vec::new();
        for cell in self.cells.iter().flatten() {
            match seen.binary_search(&cell.widget_id) {
                Ok(_) => {}
                Err(position) => {
                    seen.insert(position, cell.widget_id);
                    ids.push(cell.widget_id);
                }
            }
        }
        ids
    }
    fn has_child(&self, id: ObjectId) -> bool {
        self.positions.contains_key(&id)
    }
    fn widget_count(&self) -> usize {
        self.positions.len()
    }
    fn clear(&mut self) {
        self.cells.fill(None);
        self.positions.clear();
    }
    fn update(&self, rect: Rect, widgets: &mut dyn FnMut(ObjectId, Rect)) {
        self.place(rect, None, None, widgets);
    }

    // G-403: the trait no longer defaults these entries; each forward reproduces the previous fallback behaviour.
    fn update_with_context(
        &self,
        rect: Rect,
        context: &LayoutContext,
        widgets: &mut dyn FnMut(ObjectId, Rect),
    ) {
        let min_touch = context.min_touch_size;
        self.update(rect, &mut |id, child| {
            widgets(id, crate::layout::types::grow_to_min_touch_size(child, min_touch))
        });
    }

    fn arrange_with_context(
        &self,
        rect: Rect,
        children: &[ChildInfo],
        context: &LayoutContext,
        out: &mut dyn FnMut(ObjectId, Rect),
    ) {
        let _ = context;
        self.arrange(rect, children, out);
    }

    /// The hint-aware path: a column's size hint becomes a floor under its stretched share,
    /// so a grid of controls is as wide as its widest cell in each column (LAY-N01).
    ///
    /// By default a child fills its cell: the cell is the slot the grid gave it. A child whose
    /// placement was given an alignment through [`GridLayout::set_cell_alignment`] is instead
    /// laid out at its preferred extent on the axes that alignment names, which is the per-cell
    /// half of LAY-N10.
    fn arrange(&self, rect: Rect, children: &[ChildInfo], out: &mut dyn FnMut(ObjectId, Rect)) {
        let (mut column_floors, mut row_floors) =
            take_grid_floors(self.cols as usize, self.rows as usize);
        for info in children {
            let Some((row, col)) = self.cell_of(info.id) else {
                continue;
            };
            // A spanning placement contributes its share of the span, rounded up, so a widget
            // spanning two columns still raises each of them by what it needs.
            let (col_span, row_span) = self
                .cells
                .get((row * self.cols + col) as usize)
                .copied()
                .flatten()
                .map(|placement| (placement.col_span.max(1), placement.row_span.max(1)))
                .unwrap_or((1, 1));
            let per_col = info.hints.width.pref.div_ceil(col_span);
            let per_row = info.hints.height.pref.div_ceil(row_span);
            for offset in 0..col_span {
                if let Some(slot) = column_floors.get_mut((col + offset) as usize) {
                    *slot = (*slot).max(per_col);
                }
            }
            for offset in 0..row_span {
                if let Some(slot) = row_floors.get_mut((row + offset) as usize) {
                    *slot = (*slot).max(per_row);
                }
            }
        }
        self.place(rect, Some((&column_floors, &row_floors)), Some(children), out);
        return_grid_floors(column_floors, row_floors);
    }

    /// A single-cell query without running the whole arrangement.
    ///
    /// The default trait body performs a full [`Layout::update`] and keeps one result, so a
    /// hit test that asks about one child pays for every child. The grid's cell map and the
    /// cached allocation answer the same question directly.
    fn child_rect(&self, id: ObjectId, rect: Rect) -> Option<Rect> {
        let (row, col) = self.cell_of(id)?;
        let placement = self.cells.get(Self::cell_index(self.cols, row, col)).copied().flatten()?;
        let allocation = self.allocation_for(rect, None);
        let (left, top, _, _) = self.insets(rect);
        let last_col = (col + placement.col_span - 1).min(self.cols - 1);
        let last_row = (row + placement.row_span - 1).min(self.rows - 1);
        let (origin_row, origin_col) =
            self.mirrored_cell(row, col, placement.row_span.max(1), placement.col_span.max(1));
        let cell_width: u32 =
            (col..=last_col).map(|c| allocation.col_widths[c as usize]).sum::<u32>()
                + allocation.spacing_x * (last_col - col);
        let cell_height: u32 =
            (row..=last_row).map(|r| allocation.row_heights[r as usize]).sum::<u32>()
                + allocation.spacing_y * (last_row - row);
        Some(Rect::new(
            rect.x + left as i32 + allocation.col_x_offsets[origin_col as usize],
            rect.y + top as i32 + allocation.row_y_offsets[origin_row as usize],
            cell_width,
            cell_height,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::Vec;

    /// Collects the rects a layout produces, keyed by widget id.
    fn placed(layout: &GridLayout, rect: Rect) -> Vec<(ObjectId, Rect)> {
        let mut out = Vec::new();
        layout.update(rect, &mut |id, r| out.push((id, r)));
        out
    }

    fn rect_of(out: &[(ObjectId, Rect)], id: ObjectId) -> Rect {
        out.iter().find(|(i, _)| *i == id).map(|(_, r)| *r).expect("the id was placed")
    }

    /// **The defect this pins.** A grid of controls in a tall container.
    ///
    /// `Fill` (the default) divides the container height across the rows, so a
    /// two-row grid in a 582px page gives every control a 291px cell and stretches it
    /// to fill — a button becomes a tall blank panel. `Fixed` preserves the row height
    /// the caller asked for and leaves the surplus unused.
    #[test]
    fn fixed_row_sizing_does_not_stretch_controls_to_fill_the_container() {
        let mut fill = GridLayout::new(2, 3, 6, 0);
        for col in 0..3 {
            fill.set_widget(0, col, 10 + col as ObjectId);
            fill.set_widget(1, col, 20 + col as ObjectId);
        }
        let mut fixed = GridLayout::new(2, 3, 6, 0).with_row_sizing(RowSizing::Fixed(30));
        for col in 0..3 {
            fixed.set_widget(0, col, 10 + col as ObjectId);
            fixed.set_widget(1, col, 20 + col as ObjectId);
        }

        // A page-sized rect: the case the control demo hits.
        let page = Rect::new(8, 82, 1144, 582);
        let fill_out = placed(&fill, page);
        let fixed_out = placed(&fixed, page);

        // `Fill` gives a row half the page, which is what stretches a control.
        assert!(
            rect_of(&fill_out, 10).height > 200,
            "the default must still fill, or this test would not be pinning the defect: {:?}",
            rect_of(&fill_out, 10)
        );

        // `Fixed` keeps the requested height on every row.
        for id in [10, 11, 12, 20, 21, 22] {
            assert_eq!(
                rect_of(&fixed_out, id).height,
                30,
                "a fixed row must be exactly the requested height for id {id}"
            );
        }

        // The rows stay inside the container: the surplus is left unused, not pushed
        // past the bottom edge.
        for id in [10, 20] {
            let r = rect_of(&fixed_out, id);
            assert!(
                r.y + r.height as i32 <= page.y + page.height as i32,
                "a fixed row must stay inside the rect: {r:?}"
            );
        }
    }

    /// The rows must not drift apart as the container grows: a fixed row's height is
    /// a property of the row, not of how much room happens to be available.
    #[test]
    fn fixed_rows_keep_their_height_across_container_sizes() {
        let mut grid = GridLayout::new(3, 1, 6, 0).with_row_sizing(RowSizing::Fixed(24));
        grid.set_widget(0, 0, 1);
        grid.set_widget(1, 0, 2);
        grid.set_widget(2, 0, 3);

        for height in [200u32, 400, 900] {
            let out = placed(&grid, Rect::new(0, 0, 300, height));
            for id in [1, 2, 3] {
                assert_eq!(
                    rect_of(&out, id).height,
                    24,
                    "row height must not follow the container at height {height}"
                );
            }
        }
    }

    /// A fixed row taller than the container is clamped, so it cannot place later rows
    /// outside the rect.
    #[test]
    fn a_fixed_row_taller_than_the_container_is_clamped() {
        let mut grid = GridLayout::new(2, 1, 0, 0).with_row_sizing(RowSizing::Fixed(500));
        grid.set_widget(0, 0, 1);
        grid.set_widget(1, 0, 2);

        let rect = Rect::new(0, 0, 100, 60);
        let out = placed(&grid, rect);
        for id in [1, 2] {
            let r = rect_of(&out, id);
            assert!(
                r.y + r.height as i32 <= rect.y + rect.height as i32,
                "a clamped row must stay inside the rect: {r:?}"
            );
        }
    }

    /// The default is unchanged, so introducing the mode did not alter existing
    /// callers.
    #[test]
    fn the_default_row_sizing_is_fill() {
        assert_eq!(GridLayout::new(2, 2, 0, 0).row_sizing(), RowSizing::Fill);
    }

    /// An explicit cell must move the widget, not add a second placement.
    #[test]
    fn explicit_placement_moves_a_widget_instead_of_duplicating_it() {
        // The loader registers every child with `add_widget` (auto-placement) before it
        // learns the declared cell. A declared cell must therefore replace that
        // auto-placement, not add a second one: a widget present in two cells makes
        // `cell_of` return whichever cell is scanned first, which can be the stale one.
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.add_widget(7, 1);
        assert_eq!(grid.cell_of(7), Some((0, 0)), "auto-placement starts at the origin");

        grid.set_widget(1, 1, 7);
        assert_eq!(grid.cell_of(7), Some((1, 1)), "the declared cell wins");
        assert_eq!(grid.cell_count(), 1, "the widget occupies exactly one cell");

        // The stale cell is free: a second widget may take it.
        grid.set_widget(0, 0, 8);
        assert_eq!(grid.cell_of(8), Some((0, 0)));
        assert_eq!(grid.cell_count(), 2);
    }

    #[test]
    fn a_declared_cell_out_of_declaration_order_lands_in_the_declared_cell() {
        // Regression: the second child declared (0,0) after the first declared (1,1).
        // Without clearing the auto-placement, the first child remained at (0,0) too and
        // the second over-inherited it; `cell_of` reported the stale cell.
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.add_widget(1, 1);
        grid.add_widget(2, 1);
        grid.set_widget(1, 1, 1);
        grid.set_widget(0, 0, 2);

        assert_eq!(grid.cell_of(1), Some((1, 1)));
        assert_eq!(grid.cell_of(2), Some((0, 0)));
        assert_eq!(grid.cell_count(), 2);
    }

    /// **The defect this pins.** A widget placed with `col_span` must be as wide as the
    /// cells it covers, plus the spacing it bridges.
    ///
    /// The span was previously unrepresentable: a cell held one `ObjectId`, so the only
    /// possible answer for a spanning child was the width of its origin cell. A document
    /// could write `col_span: 3` and get a third of the width it asked for, with nothing
    /// reporting that the key had been discarded.
    #[test]
    fn a_spanning_widget_covers_every_cell_it_was_given() {
        let spacing = 10;
        let mut grid = GridLayout::new(2, 3, spacing, 0);
        grid.set_widget_spanning(0, 0, 3, 1, 7);
        grid.set_widget_spanning(1, 0, 1, 1, 8);
        grid.set_widget_spanning(1, 1, 1, 1, 9);
        grid.set_widget_spanning(1, 2, 1, 1, 10);

        let page = Rect::new(0, 0, 320, 100);
        let out = placed(&grid, page);

        let span = rect_of(&out, 7);
        let single_a = rect_of(&out, 8);
        let single_c = rect_of(&out, 10);

        assert_eq!(span.x, single_a.x, "a span starts at the left edge of its origin cell");
        // Three cells plus the two gaps they bridge: the right edge of the last covered
        // cell. Comparing edges rather than widths is what makes this a statement about
        // coverage instead of about arithmetic that could be wrong in one place only.
        assert_eq!(
            span.x + span.width as i32,
            single_c.x + single_c.width as i32,
            "a three-column span must reach the right edge of the third column"
        );
        assert_eq!(
            span.width,
            3 * single_a.width + 2 * spacing,
            "the span bridges the spacing between the cells it covers"
        );
    }

    /// A widget is reported once, at its origin, however many cells it covers.
    ///
    /// A spanning widget occupies several cells; emitting it from each of them would
    /// report one widget several times at overlapping positions, and whichever write
    /// landed last would win arbitrarily.
    #[test]
    fn a_spanning_widget_is_reported_once_at_its_origin() {
        let mut grid = GridLayout::new(2, 2, 0, 0);
        grid.set_widget_spanning(0, 0, 2, 2, 42);

        let out = placed(&grid, Rect::new(0, 0, 200, 200));
        assert_eq!(out.len(), 1, "one widget, one geometry: {out:?}");
        assert_eq!(out[0].0, 42);
        assert_eq!(out[0].1, Rect::new(0, 0, 200, 200), "a 2x2 span fills the whole rect");

        assert_eq!(grid.child_ids(), vec![42], "a spanning widget is one child, not four");
        assert!(grid.has_child(42));
        assert_eq!(grid.cell_of(42), Some((0, 0)));
    }

    /// A span is clamped to the space still available from its origin.
    ///
    /// Clamping to the grid's total instead let a widget at the last column claim three
    /// columns' worth of width, so it overlapped cells that belong to other widgets.
    #[test]
    fn a_span_is_clamped_to_the_remaining_cells() {
        let mut grid = GridLayout::new(1, 3, 0, 0);
        grid.set_widget_spanning(0, 2, 5, 1, 5);
        grid.set_widget(0, 0, 1);
        grid.set_widget(0, 1, 2);

        let out = placed(&grid, Rect::new(0, 0, 300, 100));
        assert_eq!(rect_of(&out, 5), Rect::new(200, 0, 100, 100), "one column was left");
        assert_eq!(rect_of(&out, 2).x + rect_of(&out, 2).width as i32, 200, "no overlap");
    }

    /// A zero span is read as one cell: "cover no cells" is not a placement.
    #[test]
    fn a_zero_span_is_read_as_one_cell() {
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.set_widget_spanning(0, 0, 0, 0, 3);
        let out = placed(&grid, Rect::new(0, 0, 200, 50));
        assert_eq!(rect_of(&out, 3).width, 100);
        assert_eq!(grid.cell_of(3), Some((0, 0)));
    }

    /// Removing a spanning widget frees every cell it covered.
    ///
    /// Clearing only the origin left the other cells holding a placement for a widget
    /// that is no longer a child, so the cell was never offered to an auto-placed sibling.
    #[test]
    fn removing_a_spanning_widget_frees_all_of_its_cells() {
        let mut grid = GridLayout::new(1, 3, 0, 0);
        grid.set_widget_spanning(0, 0, 3, 1, 77);
        grid.remove_widget(77);

        assert_eq!(grid.cell_count(), 0, "every covered cell must be free again");
        assert!(!grid.has_child(77));
        assert!(grid.child_ids().is_empty());

        // The freed cells are usable: an auto-placed child lands in the first of them.
        grid.add_widget(78, 0);
        assert_eq!(grid.cell_of(78), Some((0, 0)));
    }

    /// A placement past the current extent **grows** the grid rather than being refused.
    ///
    /// # The defect this pins
    ///
    /// A grid is built with one row and grows as children arrive — but the growth lived only in
    /// `add_widget`'s auto-placement. A caller placing at an **explicit** cell bypasses that path,
    /// so `"row": 1` against the freshly built one-row grid named a cell that did not exist and
    /// the widget vanished from the arrangement without a diagnostic. That is the same failure as
    /// the dropped `col`/`row` keys: a placement that was asked for and not delivered.
    #[test]
    fn a_placement_past_the_extent_grows_the_grid_instead_of_vanishing() {
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.set_widget_spanning(3, 1, 1, 1, 99);

        assert_eq!(grid.rows(), 4, "the grid must reach row 3");
        assert_eq!(grid.cols(), 2, "the column count is already sufficient");
        assert_eq!(grid.cell_of(99), Some((3, 1)), "the widget lands where it was asked to");
        assert!(grid.has_child(99));
        assert_eq!(grid.child_ids(), vec![99]);
    }

    /// The defect this pins: `cells` was capped at 1,000,000 while `rows`/`cols` kept the
    /// larger logical range, so a placement inside the logical range could have no storage
    /// slot — `place_within_extent` returned `true` having written nothing. The logical
    /// extent is now reduced to exactly what the capped array addresses, and a cell with no
    /// slot is refused.
    #[test]
    fn an_oversized_extent_is_reduced_to_exactly_addressable_storage() {
        // 1 × 1,000,001 would need more slots than the cap allows.
        let grid = GridLayout::new(1, 1_000_001, 0, 0);
        assert_eq!(grid.total_cells(), grid.rows() as usize * grid.cols() as usize);
        assert!(grid.total_cells() <= 1_000_000, "the extent must fit the cap");

        // An oversized square is reduced on both axes while staying addressable.
        let grid = GridLayout::new(2000, 2000, 0, 0);
        assert_eq!(grid.total_cells(), grid.rows() as usize * grid.cols() as usize);
        assert!(grid.total_cells() <= 1_000_000);
    }

    /// A `place_within_extent` at a cell that has no storage slot must report `false` and
    /// leave the layout unchanged — the success it used to report wrote nothing.
    #[test]
    fn place_within_extent_refuses_a_cell_with_no_storage_slot() {
        let mut grid = GridLayout::new(2, 2, 0, 0);
        // Out of the logical extent: refused, and no cell is touched.
        assert!(!grid.place_within_extent(5, 5, 1, 1, 99));
        assert_eq!(grid.cell_count(), 0, "a refusal must not mutate the layout");
        assert!(!grid.has_child(99));

        // In extent: accepted, and the storage slot is written.
        assert!(grid.place_within_extent(1, 1, 1, 1, 7));
        assert_eq!(grid.cell_count(), 1);
        assert!(grid.has_child(7));
    }

    /// The far side of the cap: a grid just under the cap keeps its full extent and stores
    /// a placement at its last addressable cell.
    #[test]
    fn the_cell_cap_boundary_is_consistent() {
        // Exactly under the cap: 1000 × 1000 = 1,000,000 slots.
        let mut grid = GridLayout::new(1000, 1000, 0, 0);
        assert_eq!(grid.total_cells(), 1_000_000);
        assert_eq!(grid.rows(), 1000);
        assert_eq!(grid.cols(), 1000);
        assert!(grid.place_within_extent(999, 999, 1, 1, 5), "the last slot must be writable");
        assert_eq!(grid.cell_of(5), Some((999, 999)));

        // Just over the cap: the extent is reduced so no logical cell lacks a slot.
        let grid = GridLayout::new(1001, 1000, 0, 0);
        assert!(grid.total_cells() <= 1_000_000);
        assert_eq!(grid.total_cells(), grid.rows() as usize * grid.cols() as usize);
    }

    /// Growth never shrinks an axis to satisfy the cell cap.
    ///
    /// `grow_to_fit` routed the requested extent through `fit_extent`, which reduces **both**
    /// axes. A 1×600 000 grid asked for a second row therefore came back 2×500 000: every
    /// placement at column ≥ 500 000 was re-indexed into a different cell by the copy loop and
    /// 100 000 column stretch weights were discarded — a silent rewrite rather than a refusal.
    #[test]
    fn growing_a_grid_at_the_cell_cap_never_drops_columns() {
        let mut grid = GridLayout::new(1, 600_000, 0, 0);
        grid.set_widget(0, 599_999, 7);
        assert_eq!(grid.cell_of(7), Some((0, 599_999)));

        // A second row would need 1 200 000 slots, past the 1 000 000 cap.
        grid.set_widget(1, 0, 8);

        assert_eq!(grid.cols(), 600_000, "growth may not shrink a column count the caller set");
        assert_eq!(grid.rows(), 1, "the refused growth must leave the row count alone");
        assert_eq!(grid.cell_of(7), Some((0, 599_999)), "the existing placement must not move");
        assert_eq!(grid.cell_of(8), None, "the refused placement must not be stored elsewhere");
    }

    /// A `RowSizing::Fixed` height is clamped in `u32`, not through `i32`.
    ///
    /// `height as i32` inverted for a height above `i32::MAX` (it became negative), so `.min`
    /// selected it and the cast back returned the full height: the clamp to the room still
    /// available was skipped entirely and every row claimed billions of pixels.
    #[test]
    fn a_fixed_row_above_i32_max_is_still_clamped_to_the_container() {
        let mut grid = GridLayout::new(1, 1, 0, 0).with_row_sizing(RowSizing::Fixed(3_000_000_000));
        grid.set_widget(0, 0, 1);

        let out = placed(&grid, Rect::new(0, 0, 40, 50));

        assert_eq!(rect_of(&out, 1), Rect::new(0, 0, 40, 50));
    }

    /// A growing placement cannot silently drop a widget: after `set_widget_spanning` the
    /// widget is either placed somewhere addressable or refused outright.
    #[test]
    fn a_placement_that_cannot_be_stored_is_not_claimed_as_placed() {
        let mut grid = GridLayout::new(1, 1, 0, 0);
        // A request reaching column 1,000,001 exceeds the capped storage; the reduced
        // extent has no slot for it, so the widget must not be reported as placed.
        grid.set_widget_spanning(0, 1_000_001, 1, 1, 42);
        assert!(!grid.has_child(42), "a placement with no slot must be refused");
        assert_eq!(grid.cell_count(), 0);
    }

    /// Auto-placement appends a row when every existing cell is occupied.
    ///
    /// A six-child two-column grid needs three rows, and used to drop the children that had no
    /// cell left — `add_widget`'s `find(|cell| cell.is_none())` simply found nothing and returned.
    #[test]
    fn auto_placement_grows_a_row_when_the_grid_is_full() {
        let mut grid = GridLayout::new(1, 2, 0, 0);
        for id in 1..=6 {
            grid.add_widget(id, 1);
        }

        assert_eq!(grid.child_ids(), vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(grid.rows(), 3, "six children in two columns need three rows");
        assert_eq!(grid.cell_of(5), Some((2, 0)));
        assert_eq!(grid.cell_of(6), Some((2, 1)));
    }

    /// Two columns of weight `u32::MAX` must not overflow the stretch sum.
    ///
    /// The sum was a `u32`, so this case panicked in debug and, in release, wrapped to a total
    /// just under `2 * u32::MAX` — which over-allocated two ~100px columns into a 100px container.
    #[test]
    fn max_column_stretches_do_not_overflow_or_overrun_the_container() {
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.set_widget(0, 0, 1);
        grid.set_widget(0, 1, 2);
        grid.set_column_stretch(u32::MAX);

        let rect = Rect::new(0, 0, 100, 50);
        let out = placed(&grid, rect);

        let left = rect_of(&out, 1);
        let right = rect_of(&out, 2);
        assert_eq!(left.width, 50, "equal max weights split the container evenly");
        assert_eq!(right.width, 50, "equal max weights split the container evenly");
        assert_eq!(left.width + right.width, 100, "the columns must not exceed the container");
        assert!(
            right.x + right.width as i32 <= rect.x + rect.width as i32,
            "right column: {right:?}"
        );
    }

    /// Mixed max and minimal row weights must share the container without overrunning it.
    #[test]
    fn mixed_row_stretches_do_not_overflow_or_overrun_the_container() {
        let mut grid = GridLayout::new(2, 1, 0, 0);
        grid.set_widget(0, 0, 1);
        grid.set_widget(1, 0, 2);
        grid.set_row_stretch_for_row(0, u32::MAX);
        grid.set_row_stretch_for_row(1, 1);

        let rect = Rect::new(0, 0, 50, 60);
        let out = placed(&grid, rect);

        let top = rect_of(&out, 1);
        let bottom = rect_of(&out, 2);
        assert!(top.height >= bottom.height, "the max-weight row gets the larger share");
        assert_eq!(top.height + bottom.height, 60, "the rows must not exceed the container");
        assert!(top.y + top.height as i32 <= rect.y + rect.height as i32, "top row: {top:?}");
        assert!(
            bottom.y + bottom.height as i32 <= rect.y + rect.height as i32,
            "bottom row: {bottom:?}"
        );
    }

    /// The row-remainder distribution divides by the buckets still to be served, not by the
    /// row's absolute index: with four rows and 2 px left, the top-stretch row must not
    /// swallow the whole remainder.
    #[test]
    fn row_remainder_is_shared_across_buckets_not_swallowed_by_the_largest_row() {
        let mut grid = GridLayout::new(4, 1, 0, 0);
        for row in 0..4 {
            grid.set_widget(row, 0, row as ObjectId + 1);
            grid.set_row_stretch_for_row(row, if row == 3 { 5 } else { 1 });
        }

        // 83 = 8*10 + 3: the stretch pass floors to [10, 10, 10, 51] and leaves 2 px.
        let out = placed(&grid, Rect::new(0, 0, 40, 83));
        let heights: Vec<u32> =
            (0..4).map(|row| rect_of(&out, row as ObjectId + 1).height).collect();
        assert_eq!(heights.iter().sum::<u32>(), 83, "the rows must fill the container");
        assert_eq!(
            heights[3], 51,
            "the top-stretch row must keep its stretched share: {heights:?}"
        );
        assert!(
            heights[1] >= 11 || heights[2] >= 11,
            "some smaller row receives the remainder: {heights:?}"
        );
    }

    /// A column minimum raises that column above its stretched share, and the other columns
    /// share what is left.
    #[test]
    fn a_column_minimum_is_a_floor_under_the_stretched_width() {
        let mut layout = GridLayout::new(1, 3, 0, 0);
        for col in 0..3 {
            layout.set_widget(0, col, col as ObjectId + 1);
        }
        assert!(layout.set_column_minimum_width(0, 180));
        assert_eq!(layout.column_minimum_width(0), 180);

        let out = placed(&layout, Rect::new(0, 0, 300, 40));
        let first = rect_of(&out, 1);
        assert!(first.width >= 180, "the floor must win over the equal share: {first:?}");
        assert!(
            first.width + rect_of(&out, 2).width + rect_of(&out, 3).width <= 300,
            "the columns must still fit the container"
        );
    }

    /// A row minimum raises a `Fill` row above its stretch share.
    #[test]
    fn a_row_minimum_is_a_floor_under_the_stretched_height() {
        let mut layout = GridLayout::new(2, 1, 0, 0);
        layout.set_widget(0, 0, 1);
        layout.set_widget(1, 0, 2);
        assert!(layout.set_row_minimum_height(0, 50));
        assert_eq!(layout.row_minimum_height(0), 50);

        let out = placed(&layout, Rect::new(0, 0, 40, 100));
        assert!(rect_of(&out, 1).height >= 50, "the floor must win: {:?}", rect_of(&out, 1));
    }

    /// An out-of-range minimum is refused rather than silently stored.
    #[test]
    fn a_minimum_outside_the_grid_is_refused() {
        let mut layout = GridLayout::new(2, 2, 0, 0);
        assert!(!layout.set_column_minimum_width(2, 40));
        assert!(!layout.set_row_minimum_height(2, 40));
        assert_eq!(layout.column_minimum_width(2), 0);
        assert_eq!(layout.row_minimum_height(2), 0);
    }

    /// A child's width hint becomes a column floor in the hint-aware path.
    #[test]
    fn arrange_raises_a_column_to_its_widest_child() {
        let mut layout = GridLayout::new(1, 2, 0, 0);
        layout.set_widget(0, 0, 1);
        layout.set_widget(0, 1, 2);

        let children = [
            ChildInfo::new(1, crate::layout::Hints::fixed(150, 10)),
            ChildInfo::new(2, crate::layout::Hints::fixed(50, 10)),
        ];
        let mut out = Vec::new();
        layout.arrange(Rect::new(0, 0, 200, 20), &children, &mut |id, rect| out.push((id, rect)));

        let width_of = |id: ObjectId| out.iter().find(|(i, _)| *i == id).unwrap().1.width;
        assert_eq!(width_of(1), 150, "the first column takes its child's preferred width");
        assert_eq!(width_of(2), 50, "the second column keeps the remainder");
    }

    // ── LAY-N10: per-cell alignment ────────────────────────────────────────────────

    #[test]
    fn cell_alignment_centres_a_child_inside_its_cell() {
        let mut layout = GridLayout::new(1, 1, 0, 0);
        layout.set_widget(0, 0, 1);
        assert!(layout.set_cell_alignment(1, Some(Alignment::Center)));
        assert_eq!(layout.cell_alignment(1), Some(Alignment::Center));

        let children = [ChildInfo::new(1, crate::layout::Hints::fixed(20, 10))];
        let mut out = Vec::new();
        layout.arrange(Rect::new(0, 0, 100, 50), &children, &mut |id, rect| out.push((id, rect)));

        assert_eq!(rect_of(&out, 1), Rect::new(40, 20, 20, 10));
    }

    #[test]
    fn a_horizontal_cell_alignment_leaves_the_height_filled() {
        let mut layout = GridLayout::new(1, 1, 0, 0);
        layout.set_widget(0, 0, 1);
        layout.set_cell_alignment(1, Some(Alignment::Right));

        let children = [ChildInfo::new(1, crate::layout::Hints::fixed(20, 10))];
        let mut out = Vec::new();
        layout.arrange(Rect::new(0, 0, 100, 50), &children, &mut |id, rect| out.push((id, rect)));

        // `Right` names the horizontal axis only: width shrinks to 20 and moves to x=80, while
        // the cell's full height is kept.
        assert_eq!(rect_of(&out, 1), Rect::new(80, 0, 20, 50));
    }

    #[test]
    fn a_child_without_an_alignment_still_fills_its_cell() {
        let mut layout = GridLayout::new(1, 1, 0, 0);
        layout.set_widget(0, 0, 1);

        let children = [ChildInfo::new(1, crate::layout::Hints::fixed(20, 10))];
        let mut out = Vec::new();
        layout.arrange(Rect::new(0, 0, 100, 50), &children, &mut |id, rect| out.push((id, rect)));

        assert_eq!(rect_of(&out, 1), Rect::new(0, 0, 100, 50));
    }

    #[test]
    fn cell_alignment_is_rejected_for_a_non_child_and_cleared_on_removal() {
        let mut layout = GridLayout::new(1, 1, 0, 0);
        assert!(!layout.set_cell_alignment(9, Some(Alignment::Center)));

        layout.set_widget(0, 0, 1);
        layout.set_cell_alignment(1, Some(Alignment::Center));
        layout.remove_widget(1);
        assert_eq!(layout.cell_alignment(1), None, "a stale alignment must not outlive the child");
    }

    /// The origin corner mirrors physical placement without changing cell indices, and the
    /// placement map can be exported in full.
    #[test]
    fn a_bottom_right_origin_mirrors_placement_and_the_map_is_exported() {
        let mut grid = GridLayout::new(2, 2, 0, 0);
        grid.set_widget(0, 0, 1);
        grid.set_widget(1, 1, 2);
        assert_eq!(grid.origin_corner(), GridOriginCorner::TopLeft);
        assert_eq!(grid.item_positions().len(), 2);
        assert_eq!(
            grid.item_positions().iter().find(|p| p.widget_id == 2).map(|p| (p.row, p.column)),
            Some((1, 1))
        );

        grid.set_origin_corner(GridOriginCorner::BottomRight);
        let out = placed(&grid, Rect::new(0, 0, 100, 50));
        assert_eq!(rect_of(&out, 1), Rect::new(50, 25, 50, 25), "cell (0, 0) mirrors");
        assert_eq!(rect_of(&out, 2), Rect::new(0, 0, 50, 25), "cell (1, 1) mirrors");
    }

    // ── LAY-01: row and column gaps are independent ────────────────────────────────

    #[test]
    fn row_and_column_spacing_are_independent() {
        let mut grid = GridLayout::new(2, 2, 0, 0);
        grid.set_row_spacing(4);
        grid.set_column_spacing(20);
        assert_eq!(grid.row_spacing(), 4);
        assert_eq!(grid.column_spacing(), 20);
        for row in 0..2 {
            for col in 0..2 {
                grid.set_widget(row, col, (row * 2 + col + 1) as ObjectId);
            }
        }

        let out = placed(&grid, Rect::new(0, 0, 120, 44));
        // Columns: (120 - 20) / 2 = 50; rows: (44 - 4) / 2 = 20.
        assert_eq!(rect_of(&out, 1), Rect::new(0, 0, 50, 20));
        assert_eq!(rect_of(&out, 2), Rect::new(70, 0, 50, 20), "column gap is 20");
        assert_eq!(rect_of(&out, 3), Rect::new(0, 24, 50, 20), "row gap is 4");
        assert_eq!(rect_of(&out, 4), Rect::new(70, 24, 50, 20));
    }

    #[test]
    fn the_uniform_spacing_is_the_fallback_for_both_axes() {
        let mut grid = GridLayout::new(2, 2, 10, 0);
        assert_eq!(grid.row_spacing(), 10);
        assert_eq!(grid.column_spacing(), 10);
        grid.set_widget(0, 0, 1);
        grid.set_widget(0, 1, 2);
        grid.set_widget(1, 0, 3);
        grid.set_widget(1, 1, 4);
        let out = placed(&grid, Rect::new(0, 0, 130, 70));
        // Same geometry the single-spacing grid produced before the split existed.
        assert_eq!(rect_of(&out, 1), Rect::new(0, 0, 60, 30));
        assert_eq!(rect_of(&out, 2), Rect::new(70, 0, 60, 30));
        assert_eq!(rect_of(&out, 3), Rect::new(0, 40, 60, 30));
    }

    #[test]
    fn clearing_a_spacing_override_restores_the_uniform_gap() {
        let mut grid = GridLayout::new(2, 2, 7, 0);
        grid.set_row_spacing(1);
        grid.set_column_spacing(2);
        grid.clear_row_spacing();
        grid.clear_column_spacing();
        assert_eq!(grid.row_spacing(), 7);
        assert_eq!(grid.column_spacing(), 7);
    }

    // ── G-151 / G-152: reverse index and cached allocation ─────────────────────────

    #[test]
    fn the_reverse_index_tracks_every_placement_write_path() {
        let mut grid = GridLayout::new(2, 2, 0, 0);
        grid.add_widget(1, 0);
        assert_eq!(grid.cell_of(1), Some((0, 0)));
        assert_eq!(grid.widget_count(), 1);

        grid.set_widget(1, 1, 1);
        assert_eq!(grid.cell_of(1), Some((1, 1)), "an explicit placement moves the index");

        grid.add_widget(2, 0);
        assert_eq!(grid.cell_of(2), Some((0, 0)), "auto-placement updates the index");

        grid.remove_widget(1);
        assert_eq!(grid.cell_of(1), None, "a removal drops the index entry");
        assert_eq!(grid.widget_count(), 1);

        grid.clear();
        assert_eq!(grid.cell_of(2), None);
        assert_eq!(grid.widget_count(), 0);
    }

    #[test]
    fn the_cached_allocation_never_outlives_a_mutation() {
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.set_widget(0, 0, 1);
        grid.set_widget(0, 1, 2);
        let rect = Rect::new(0, 0, 100, 20);
        let first = placed(&grid, rect);
        let second = placed(&grid, rect);
        assert_eq!(first, second, "a repeated solve reuses the allocation");

        grid.set_column_stretch_for_col(0, 3);
        let after = placed(&grid, rect);
        let mut fresh = GridLayout::new(1, 2, 0, 0);
        fresh.set_widget(0, 0, 1);
        fresh.set_widget(0, 1, 2);
        fresh.set_column_stretch_for_col(0, 3);
        assert_eq!(after, placed(&fresh, rect), "a mutated grid matches a fresh one");
    }

    #[test]
    fn child_rect_matches_the_full_arrangement() {
        let mut grid = GridLayout::new(2, 3, 6, 4);
        grid.set_widget_spanning(0, 0, 1, 2, 7);
        grid.set_widget(1, 1, 8);
        grid.set_widget(1, 2, 9);
        let rect = Rect::new(5, 7, 320, 180);
        let out = placed(&grid, rect);
        for (id, expected) in out {
            assert_eq!(grid.child_rect(id, rect), Some(expected), "id {id}");
        }
        assert_eq!(grid.child_rect(999, rect), None);
    }

    /// RW-51: without a fractional track the allocation is exactly the old equal split.
    #[test]
    fn a_grid_without_fractions_keeps_the_stretch_allocation() {
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.set_widget(0, 0, 1);
        grid.set_widget(0, 1, 2);
        let out = placed(&grid, Rect::new(0, 0, 300, 20));
        assert_eq!(rect_of(&out, 1).width, 150);
        assert_eq!(rect_of(&out, 2).width, 150);
        assert!(!grid.has_fractional_columns());
    }

    /// RW-51: `1fr 2fr` splits the leftover two-to-one.
    #[test]
    fn fractional_columns_divide_the_remainder_by_parts() {
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.set_widget(0, 0, 1);
        grid.set_widget(0, 1, 2);
        assert!(grid.set_column_fraction(0, 1));
        assert!(grid.set_column_fraction(1, 2));
        assert_eq!(grid.column_fraction(0), Some(1));
        assert_eq!(grid.column_fraction(1), Some(2));

        let out = placed(&grid, Rect::new(0, 0, 300, 20));
        assert_eq!(rect_of(&out, 1).width, 100, "1fr of 300 with 3 total parts");
        assert_eq!(rect_of(&out, 2).width, 200);
        assert_eq!(rect_of(&out, 2).x, 100, "the tracks stay contiguous");

        // The cache must notice the track model changed.
        assert!(grid.clear_column_fraction(1));
        assert_eq!(grid.column_fraction(1), None);
        assert!(!grid.set_column_fraction(5, 1), "out-of-range column is refused");
    }

    /// RW-51: a non-fractional track takes its floor first, and only the leftover is divided.
    #[test]
    fn a_fixed_track_takes_its_width_before_the_fraction() {
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.set_widget(0, 0, 1);
        grid.set_widget(0, 1, 2);
        assert!(grid.set_column_minimum_width(0, 120));
        assert!(grid.set_column_fraction(1, 1));

        let out = placed(&grid, Rect::new(0, 0, 300, 20));
        assert_eq!(rect_of(&out, 1).width, 120, "the fixed track keeps its floor");
        assert_eq!(rect_of(&out, 2).width, 180, "the fr track takes the remainder");
    }

    /// RW-51: rows use the same fraction model under `Fill`.
    #[test]
    fn fractional_rows_divide_the_remainder_by_parts() {
        let mut grid = GridLayout::new(2, 1, 0, 0);
        grid.set_widget(0, 0, 1);
        grid.set_widget(1, 0, 2);
        assert!(grid.set_row_fraction(0, 1));
        assert!(grid.set_row_fraction(1, 3));

        let out = placed(&grid, Rect::new(0, 0, 20, 400));
        assert_eq!(rect_of(&out, 1).height, 100);
        assert_eq!(rect_of(&out, 2).height, 300);
        assert_eq!(rect_of(&out, 2).y, 100);

        assert!(grid.clear_row_fraction(0));
        assert_eq!(grid.row_fraction(0), None);
        assert!(!grid.set_row_fraction(9, 1), "out-of-range row is refused");
    }

    /// RW-51: `0fr` is a zero-width track, not "unset".
    #[test]
    fn a_zero_fraction_track_takes_no_space() {
        let mut grid = GridLayout::new(1, 2, 0, 0);
        grid.set_widget(0, 0, 1);
        grid.set_widget(0, 1, 2);
        assert!(grid.set_column_fraction(0, 0));
        assert!(grid.set_column_fraction(1, 1));
        let out = placed(&grid, Rect::new(0, 0, 300, 20));
        assert_eq!(rect_of(&out, 1).width, 0);
        assert_eq!(rect_of(&out, 2).width, 300);
    }
}
