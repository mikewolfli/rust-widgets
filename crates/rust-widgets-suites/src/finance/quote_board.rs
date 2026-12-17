// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The quote board — a watchlist table of instruments with price, change and volume.
//!
//! # Why it is not a `DataGrid`
//!
//! A grid draws whatever rows it is given and lets each column format itself. A quote
//! board's columns are not arbitrary: the number of decimals follows the instrument, the
//! change column is coloured by sign, and the change *value* is derived from two other
//! columns rather than stored. Encoding those as grid column formatters would mean a
//! `DataGrid` configured to know about previous closes — which is finance knowledge in a
//! generic control.
//!
//! The opposite direction is the real risk: a board built on a grid that then needs a
//! sorting key, a pinned first column and a row-colour rule usually ends up re-deciding
//! what a row is. This one decides once.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

use crate::finance::layout::PlotArea;
use crate::finance::types::Quote;
use crate::finance::volume_chart::draw_empty_pane;
use rust_widgets::core::{Color, Font, HorizontalAlignment, Point, Rect};
use rust_widgets::render::RenderContext;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::records::{RecordField, RecordSchema};
use rust_widgets::widget::capability::types::{
    CapabilityAccessError, CapabilityValue, PropertyValueKind,
};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::metrics::role_font;
use rust_widgets::widget::view_widgets::filter_expr::{FilterCondition, FilterOperator};
use rust_widgets::widget::view_widgets::rtl_columns::{is_rtl, leading_alignment, mirror_span};
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// The record schema for one quote-board row (RW-79).
///
/// `symbol` is the identity: a watchlist cannot hold two rows for one instrument, and a document
/// that names the same symbol twice is refused rather than silently showing one of them. Prices are
/// floats; a non-finite price is refused by the record validator, which is the same rule the
/// control's own setters apply.
pub const QUOTE_RECORD_SCHEMA: RecordSchema = RecordSchema {
    id_field: "symbol",
    ids_unique: true,
    ids_required: true,
    fields: &[
        RecordField::required("symbol", PropertyValueKind::String),
        RecordField::optional("name", PropertyValueKind::String),
        RecordField::required("last", PropertyValueKind::Float),
        RecordField::required("previous_close", PropertyValueKind::Float),
        RecordField::required("high", PropertyValueKind::Float),
        RecordField::required("low", PropertyValueKind::Float),
        RecordField::required("volume", PropertyValueKind::Float),
    ],
};

/// One quote as a record, in the schema's field order.
fn quote_record(quote: &Quote) -> rust_widgets::widget::capability::RecordValue {
    rust_widgets::widget::capability::RecordValue::new()
        .with("symbol", CapabilityValue::String(quote.symbol.clone()))
        .with("name", CapabilityValue::String(quote.name.clone()))
        .with("last", CapabilityValue::Float(quote.last))
        .with("previous_close", CapabilityValue::Float(quote.previous_close))
        .with("high", CapabilityValue::Float(quote.high))
        .with("low", CapabilityValue::Float(quote.low))
        .with("volume", CapabilityValue::Float(quote.volume))
}

/// The columns a quote board can show.
///
/// A list rather than four booleans, because it is ordered: the order of this vector is
/// the left-to-right order of the columns, which is what a caller actually wants to
/// control and what four flags could not express.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteColumn {
    /// The ticker symbol.
    Symbol,
    /// The display name.
    Name,
    /// The last traded price.
    Last,
    /// The change, in price units. Coloured by sign.
    Change,
    /// The change, as a percentage. Coloured by sign.
    ChangePercent,
    /// The session high.
    High,
    /// The session low.
    Low,
    /// The session volume.
    Volume,
}

impl QuoteColumn {
    /// The column heading.
    pub fn title(self) -> &'static str {
        match self {
            QuoteColumn::Symbol => "Symbol",
            QuoteColumn::Name => "Name",
            QuoteColumn::Last => "Last",
            QuoteColumn::Change => "Change",
            QuoteColumn::ChangePercent => "Chg%",
            QuoteColumn::High => "High",
            QuoteColumn::Low => "Low",
            QuoteColumn::Volume => "Volume",
        }
    }

    /// Whether this column's value is signed and therefore coloured.
    pub fn is_signed(self) -> bool {
        matches!(self, QuoteColumn::Change | QuoteColumn::ChangePercent)
    }

    /// Whether this column is right-aligned, as numbers are.
    pub fn is_numeric(self) -> bool {
        !matches!(self, QuoteColumn::Symbol | QuoteColumn::Name)
    }

    /// The factory spelling of this column.
    pub fn as_str(self) -> &'static str {
        match self {
            QuoteColumn::Symbol => "symbol",
            QuoteColumn::Name => "name",
            QuoteColumn::Last => "last",
            QuoteColumn::Change => "change",
            QuoteColumn::ChangePercent => "change_percent",
            QuoteColumn::High => "high",
            QuoteColumn::Low => "low",
            QuoteColumn::Volume => "volume",
        }
    }

    /// Parses a factory spelling into a column.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "symbol" => QuoteColumn::Symbol,
            "name" => QuoteColumn::Name,
            "last" => QuoteColumn::Last,
            "change" => QuoteColumn::Change,
            "change_percent" => QuoteColumn::ChangePercent,
            "high" => QuoteColumn::High,
            "low" => QuoteColumn::Low,
            "volume" => QuoteColumn::Volume,
            _ => return None,
        })
    }
}

/// Which column the rows are sorted by, and in which direction.
///
/// Every sortable column has a direction pair rather than one fixed order. Clicking a
/// column header cycles *that column's* preferred direction, then the opposite, then back
/// to the caller's own order — the three-state cycle every table uses, and the reason
/// `Symbol` used to be the only order a symbol sort could produce (FIN-07).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuoteSort {
    /// The order the caller supplied, which is often a watchlist's own order.
    #[default]
    None,
    /// By symbol, A to Z.
    SymbolAscending,
    /// By symbol, Z to A.
    SymbolDescending,
    /// By display name, A to Z. A row with no name sorts by its symbol.
    NameAscending,
    /// By display name, Z to A. A row with no name sorts by its symbol.
    NameDescending,
    /// By last price, low to high.
    LastAscending,
    /// By last price, high to low — the most active at the top.
    LastDescending,
    /// By absolute change, smallest move first.
    ChangeMagnitudeAscending,
    /// By absolute change, largest move first — the day's biggest movers.
    ChangeMagnitudeDescending,
    /// By session high, low to high.
    HighAscending,
    /// By session high, high to low.
    HighDescending,
    /// By session low, low to high.
    LowAscending,
    /// By session low, high to low.
    LowDescending,
    /// By traded volume, smallest first.
    VolumeAscending,
    /// By traded volume, largest first.
    VolumeDescending,
}

impl QuoteSort {
    /// The spelling used by the `sort` property and its parser.
    pub fn as_str(self) -> &'static str {
        match self {
            QuoteSort::None => "none",
            QuoteSort::SymbolAscending => "symbol_ascending",
            QuoteSort::SymbolDescending => "symbol_descending",
            QuoteSort::NameAscending => "name_ascending",
            QuoteSort::NameDescending => "name_descending",
            QuoteSort::LastAscending => "last_ascending",
            QuoteSort::LastDescending => "last_descending",
            QuoteSort::ChangeMagnitudeAscending => "change_magnitude_ascending",
            QuoteSort::ChangeMagnitudeDescending => "change_magnitude_descending",
            QuoteSort::HighAscending => "high_ascending",
            QuoteSort::HighDescending => "high_descending",
            QuoteSort::LowAscending => "low_ascending",
            QuoteSort::LowDescending => "low_descending",
            QuoteSort::VolumeAscending => "volume_ascending",
            QuoteSort::VolumeDescending => "volume_descending",
        }
    }

    /// Parses a property spelling.
    ///
    /// The pre-direction tokens (`symbol`, `change_magnitude`) still parse, each to the
    /// direction it used to mean, so a saved project keeps its ordering.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "none" => QuoteSort::None,
            "symbol" | "symbol_ascending" => QuoteSort::SymbolAscending,
            "symbol_descending" => QuoteSort::SymbolDescending,
            "name_ascending" => QuoteSort::NameAscending,
            "name_descending" => QuoteSort::NameDescending,
            "last_ascending" => QuoteSort::LastAscending,
            "last" | "last_descending" => QuoteSort::LastDescending,
            "change_magnitude" | "change_magnitude_descending" => {
                QuoteSort::ChangeMagnitudeDescending
            }
            "change_magnitude_ascending" => QuoteSort::ChangeMagnitudeAscending,
            "high_ascending" => QuoteSort::HighAscending,
            "high_descending" => QuoteSort::HighDescending,
            "low_ascending" => QuoteSort::LowAscending,
            "low_descending" => QuoteSort::LowDescending,
            "volume_ascending" => QuoteSort::VolumeAscending,
            "volume_descending" => QuoteSort::VolumeDescending,
            _ => return None,
        })
    }
}

/// The key the `Name` column sorts by: the display name, or the symbol when the feed
/// supplied none, so an unnamed row still has a stable place instead of sorting as empty.
fn name_key(quote: &Quote) -> &str {
    if quote.name.is_empty() {
        quote.symbol.as_str()
    } else {
        quote.name.as_str()
    }
}

/// The quote board control.
pub struct QuoteBoard {
    base: BaseWidget,
    /// The rows on screen, in display order: the caller's rows with the active filter
    /// applied and the active sort permuting them.
    quotes: Vec<Quote>,
    /// The caller's own order, carried as a rank per row rather than as a second copy of
    /// the rows: `caller_rank[i]` is the position `quotes[i]` held in the list passed to
    /// the last `set_quotes`. The two vectors are always the same length.
    ///
    /// The first version kept a copy of the quotes here and rebuilt the display list from
    /// it on every pass, which deep-cloned every row (two `String`s each, plus the row
    /// itself) twice per streaming snapshot. A rank travels with its row instead, so a sort
    /// permutes the rows the board already owns, and [`QuoteSort::None`] still restores *the
    /// caller's* order because the rank is an absolute position rather than an index into
    /// the permuted vector. See `apply_sort`.
    caller_rank: Vec<usize>,
    /// Rows the active filter excludes, each carrying the caller rank it keeps for the
    /// merge in `apply_sort`.
    ///
    /// Parked here rather than dropped so clearing the filter restores them, and moved
    /// rather than cloned so a filtered board holds no second copy of any row.
    excluded: Vec<(usize, Quote)>,
    columns: Vec<QuoteColumn>,
    sort: QuoteSort,
    hovered: Option<usize>,
    selected: Option<usize>,
    /// The first row drawn; keeps a long watchlist reachable.
    scroll_offset: usize,
    rising_color: Color,
    falling_color: Color,
    /// Bumped on every change to the data the column ranges are measured from
    /// (`set_quotes`, `set_columns`, `apply_sort`), so the cached ranges below can
    /// never outlive the data they were measured from.
    data_generation: u64,
    /// The last `column_ranges` result with the key it was measured under.
    ///
    /// `column_ranges` formats and measures a bounded sample of the watchlist on every
    /// call, and the draw calls it once per frame — far more often than column widths
    /// actually change, since ticking prices rarely change digit counts. The key holds
    /// everything that can move a column edge: geometry width, the inferred decimals,
    /// the sample size, the data generation, and the resolved font (a theme switch
    /// changes glyph advances). See `column_ranges`.
    ranges_cache: Option<(ColumnRangesKey, alloc::vec::Vec<(i32, i32)>)>,
    /// Rows whose last price changed, with the flash alpha and direction.
    flashes: alloc::vec::Vec<(String, bool, u8)>,
    /// Whether the header row responds to clicks by cycling the sort.
    sortable_headers: bool,
    /// Row predicates applied before the sort.
    ///
    /// Filtering, sorting and scrolling are kept orthogonal: the filter decides which rows
    /// exist, the sort decides their order, and the scroll offset is clamped to the filtered
    /// count (FIN-08).
    filters: alloc::vec::Vec<FilterCondition>,
    /// `(generation, decimals)` for [`Self::inferred_decimals`].
    ///
    /// The inference walks the quotes trying powers of ten, and it ran twice per frame (the
    /// column measurement and the draw). Caching it per data generation makes a still board
    /// pay nothing (J-P15).
    decimals_cache: core::cell::Cell<Option<(u64, usize)>>,
    /// Emitted with the symbol when a row is clicked.
    pub quote_clicked: Signal1<String>,
    /// Emitted with the symbol as the pointer moves onto a row.
    pub quote_hovered: Signal1<String>,
    /// Emitted with the symbol of the row the pointer left.
    ///
    /// Every path that removes a hover reports it: leaving the board, moving onto another
    /// row, scrolling the window, and replacing the rows with a list that no longer holds
    /// the hovered index. Without it a host could only infer the exit from the next
    /// `quote_hovered` or from the hover property, which the board does not publish.
    pub quote_unhovered: Signal1<String>,
    /// Emitted with the symbol when the selected row changes.
    pub selection_changed: Signal1<Option<String>>,
}

/// Everything the column-range measurement depends on, compared wholesale to decide
/// whether the cached ranges can be reused. Holds resolved `Font`s by value: `Font` is
/// `PartialEq`, so a theme or scale change is caught without enumerating its fields.
///
/// The comparison is written out field by field rather than derived: this is the
/// definition of "the same measurement inputs", and naming each member is what keeps a
/// newly added input from silently escaping the cache key. (`Font` carries an `f32` size,
/// so the type is not `Eq`.)
#[derive(Clone)]
struct ColumnRangesKey {
    /// The board's horizontal origin. The cached pairs are **absolute** x positions, so a board
    /// moved sideways without changing width (a docked sidebar, a splitter) would otherwise reuse
    /// them and paint every column where it used to be.
    origin_x: i32,
    width: i32,
    decimals: usize,
    quote_count: usize,
    data_generation: u64,
    heading_font: Font,
    body_font: Font,
    inset: i32,
}

impl PartialEq for ColumnRangesKey {
    fn eq(&self, other: &Self) -> bool {
        self.origin_x == other.origin_x
            && self.width == other.width
            && self.decimals == other.decimals
            && self.quote_count == other.quote_count
            && self.data_generation == other.data_generation
            && self.heading_font == other.heading_font
            && self.body_font == other.body_font
            && self.inset == other.inset
    }
}

impl QuoteBoard {
    /// Creates an empty board.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::QuoteBoard, geometry, "QuoteBoard"),
            quotes: Vec::new(),
            caller_rank: Vec::new(),
            excluded: Vec::new(),
            columns: alloc::vec![
                QuoteColumn::Symbol,
                QuoteColumn::Last,
                QuoteColumn::Change,
                QuoteColumn::ChangePercent,
                QuoteColumn::Volume,
            ],
            sort: QuoteSort::default(),
            hovered: None,
            selected: None,
            scroll_offset: 0,
            rising_color: Color::rgb(38, 166, 91),
            falling_color: Color::rgb(220, 68, 70),
            data_generation: 0,
            ranges_cache: None,
            flashes: alloc::vec::Vec::new(),
            sortable_headers: false,
            filters: alloc::vec::Vec::new(),
            decimals_cache: core::cell::Cell::new(None),
            quote_clicked: Signal1::new(),
            quote_hovered: Signal1::new(),
            quote_unhovered: Signal1::new(),
            selection_changed: Signal1::new(),
        }
    }

    /// The quotes, in display order.
    pub fn quotes(&self) -> &[Quote] {
        &self.quotes
    }

    /// Replaces the quotes and requests a repaint.
    ///
    /// The supplied order is remembered so a sort can be undone. What is remembered is each
    /// row's **position** in the supplied list, not an index into the live vector: an index
    /// would be invalidated by any intervening sort, and [`QuoteSort::None`] would then mean
    /// "the order that happens to be left over", which is not the caller's order. A rank
    /// survives every permutation because it travels with the row it names, and it costs no
    /// copy of the row — the incoming list is moved in once and never duplicated.
    pub fn set_quotes(&mut self, quotes: Vec<Quote>) {
        // The selection names a row of the order being replaced, so its identity has to be
        // read before the new snapshot lands; `apply_sort` is the pass that rebuilds the
        // order and would otherwise re-read the index against the wrong list. The hover is
        // captured for the same reason: a shorter list cannot resolve its old index.
        let selected_symbol = self.selected_symbol().map(String::from);
        let hovered_symbol = self.hovered_symbol();
        // A changed last price flashes in its direction, for the next few frames. The
        // previous snapshot is indexed by symbol once, so the comparison is linear rather
        // than the `O(n^2)` search the old form ran on every push (J-P14).
        self.flashes.clear();
        let mut previous: alloc::collections::BTreeMap<&str, f64> =
            alloc::collections::BTreeMap::new();
        for quote in &self.quotes {
            previous.insert(quote.symbol.as_str(), quote.last);
        }
        for quote in &quotes {
            if let Some(old) = previous.get(quote.symbol.as_str()) {
                if (quote.last - old).abs() > f64::EPSILON {
                    self.flashes.push((quote.symbol.clone(), quote.last >= *old, 200));
                }
            }
        }
        self.quotes = quotes;
        // The incoming rows become the board's own, and their positions in the caller's
        // list become their ranks; `apply_sort` below turns that into the display order.
        self.caller_rank.clear();
        self.caller_rank.extend(0..self.quotes.len());
        // The parked rows belonged to the snapshot that has just been replaced.
        self.excluded.clear();
        self.data_generation = self.data_generation.wrapping_add(1);
        // The incoming snapshot replaces the caller's order, so the active filter and sort are
        // re-applied to it rather than left describing the previous rows.
        self.apply_sort();
        self.restore_selection(selected_symbol);
        self.revalidate_selection(hovered_symbol);
        self.clamp_scroll();
        self.base.request_redraw();
    }

    /// Enables header clicks that cycle the sort.
    pub fn set_sortable_headers(&mut self, sortable: bool) {
        if self.sortable_headers == sortable {
            return;
        }
        self.sortable_headers = sortable;
        self.base.request_redraw();
    }

    /// Returns whether header clicks sort the board.
    pub fn sortable_headers(&self) -> bool {
        self.sortable_headers
    }

    /// Returns whether any row is still flashing.
    pub fn is_flashing(&self) -> bool {
        !self.flashes.is_empty()
    }

    /// The sort a click on `column` would apply next.
    ///
    /// Three states per column: its preferred direction, the opposite, then back to the
    /// caller's order. A second click on the same header therefore reverses it instead of
    /// clearing it, which is what a table user expects (FIN-07).
    fn next_sort_for(&self, column: QuoteColumn) -> QuoteSort {
        let (preferred, opposite) = match column {
            QuoteColumn::Symbol => (QuoteSort::SymbolAscending, QuoteSort::SymbolDescending),
            QuoteColumn::Name => (QuoteSort::NameAscending, QuoteSort::NameDescending),
            QuoteColumn::Change | QuoteColumn::ChangePercent => {
                (QuoteSort::ChangeMagnitudeDescending, QuoteSort::ChangeMagnitudeAscending)
            }
            QuoteColumn::Last => (QuoteSort::LastDescending, QuoteSort::LastAscending),
            QuoteColumn::High => (QuoteSort::HighDescending, QuoteSort::HighAscending),
            QuoteColumn::Low => (QuoteSort::LowDescending, QuoteSort::LowAscending),
            QuoteColumn::Volume => (QuoteSort::VolumeDescending, QuoteSort::VolumeAscending),
        };
        if self.sort == preferred {
            opposite
        } else if self.sort == opposite {
            QuoteSort::None
        } else {
            preferred
        }
    }

    /// Handles a press in the header row: finds the column and cycles the sort.
    fn sort_header_at(&mut self, pos: Point) -> bool {
        let geometry = self.base.geometry();
        if !self.sortable_headers || pos.y >= self.first_row_y() || pos.y < geometry.y {
            return false;
        }
        let ranges = self.column_ranges();
        for (index, (start, width)) in ranges.iter().enumerate() {
            // `column_ranges` yields `(start, width)`, the pair the painter uses to place a
            // heading and its cells. Comparing the pointer against the *width* treated it as a
            // right edge, so every column but the first became unreachable and a press could
            // sort a column it was not over.
            if pos.x >= *start && pos.x < *start + *width {
                if let Some(column) = self.columns.get(index).copied() {
                    let next = self.next_sort_for(column);
                    // Each click advances the three-state cycle; a fourth click on the same
                    // column starts it over at the preferred direction.
                    self.set_sort(next);
                    return true;
                }
            }
        }
        false
    }
    /// The visible columns, left to right.
    pub fn columns(&self) -> &[QuoteColumn] {
        &self.columns
    }

    /// Replaces the visible columns.
    ///
    /// An empty list is applied as given: a caller that has hidden every column gets an
    /// empty board rather than a silently restored default, because the default is a
    /// choice the caller may be deliberately making not to have.
    pub fn set_columns(&mut self, columns: Vec<QuoteColumn>) {
        self.columns = columns;
        self.data_generation = self.data_generation.wrapping_add(1);
        self.base.request_redraw();
    }

    /// The active sort.
    pub fn sort(&self) -> QuoteSort {
        self.sort
    }

    /// Sets the sort and requests a repaint.
    pub fn set_sort(&mut self, sort: QuoteSort) {
        let selected_symbol = self.selected_symbol().map(String::from);
        let hovered_symbol = self.hovered_symbol();
        self.sort = sort;
        self.apply_sort();
        self.restore_selection(selected_symbol);
        self.revalidate_selection(hovered_symbol);
        self.base.request_redraw();
    }

    /// The index of the selected row.
    pub fn selected_index(&self) -> Option<usize> {
        self.selected
    }

    /// The selected quote's symbol.
    pub fn selected_symbol(&self) -> Option<&str> {
        self.selected.and_then(|index| self.quotes.get(index)).map(|quote| quote.symbol.as_str())
    }

    /// Selects a row by index, emitting `selection_changed` when it moves.
    ///
    /// An out-of-range index clears the selection rather than being ignored, so a caller
    /// that has just replaced a shorter quote list and passes its old index gets a
    /// consistent "nothing is selected" rather than a stale highlight.
    pub fn select(&mut self, index: Option<usize>) {
        let next = index.filter(|value| *value < self.quotes.len());
        if next == self.selected {
            return;
        }
        self.selected = next;
        let symbol = self.selected_symbol().map(String::from);
        self.selection_changed.emit(symbol);
        self.base.request_redraw();
    }

    /// The index of the hovered row.
    pub fn hovered_index(&self) -> Option<usize> {
        self.hovered
    }

    /// The row colours.
    pub fn colors(&self) -> (Color, Color) {
        (self.rising_color, self.falling_color)
    }

    /// Sets the up and down row colours.
    pub fn set_colors(&mut self, rising: Color, falling: Color) {
        self.rising_color = rising;
        self.falling_color = falling;
        self.base.request_redraw();
    }

    /// Reorders the quotes according to the active sort.
    ///
    /// # Why the caller's order is carried as a rank, not as a copy or a live index
    ///
    /// `QuoteSort::None` promises to restore *the order the caller supplied*, so the
    /// natural implementation is to remember the indices and re-read them. That is what
    /// the first version did, and it was wrong: after `QuoteSort::SymbolAscending` the quotes are
    /// permuted, so a remembered index no longer points at the quote it named. The
    /// restore then produced a third order that was neither the caller's nor the sorted
    /// one — silent, because each step looked correct on its own.
    ///
    /// Keeping a snapshot of the quotes fixes that but pays for it twice: one deep clone to
    /// take the snapshot, another to rebuild the display list from it, on every streaming
    /// `set_quotes`. Each row owns two `String`s, so that is two full copies of the watchlist
    /// per update for an order that is just a list of positions.
    ///
    /// This pass instead merges the rows the board already owns — the visible ones and the
    /// ones the active filter parked in `excluded` — into their caller order by [`Self::caller_rank`],
    /// filters and sorts them in place, and hands them back. Rows are moved, never cloned, and
    /// the rank is an absolute position, so no permutation can invalidate it.
    /// `app::tests::the_watchlist_starts_in_the_supplied_order` is the test that found
    /// the index bug; it round-trips through two different sorts before checking.
    fn apply_sort(&mut self) {
        // Every pass rebuilds from the caller's own order, so filter → sort is a pure
        // function of the snapshot: toggling a direction twice cannot leave a third order
        // behind, and a filter change does not have to un-sort what it is looking at.
        debug_assert_eq!(
            self.caller_rank.len(),
            self.quotes.len(),
            "every display row carries exactly one caller rank"
        );
        // `condition_accepts` formats a cell at the board's inferred decimals. The rows are about
        // to be moved out of `quotes`, and measuring an empty list would answer with the
        // two-decimal fallback, so the inference is taken now — from exactly the rows the pass
        // that filtered a copy also saw, since `quotes` still holds the previous display order.
        if !self.filters.is_empty() {
            let _ = self.inferred_decimals();
        }
        let mut rows: Vec<(usize, Quote)> =
            Vec::with_capacity(self.quotes.len() + self.excluded.len());
        rows.extend(self.caller_rank.iter().copied().zip(self.quotes.drain(..)));
        rows.append(&mut self.excluded);
        // Restoring by rank *is* the caller's order, which is the input both the filter and
        // the stable sort below read — so their result cannot depend on what an earlier
        // pass left in `quotes`.
        rows.sort_unstable_by_key(|(rank, _)| *rank);

        let mut excluded: Vec<(usize, Quote)> = Vec::new();
        if !self.filters.is_empty() {
            let mut kept = Vec::with_capacity(rows.len());
            for (rank, quote) in rows {
                let accepted =
                    self.filters.iter().all(|condition| self.condition_accepts(&quote, condition));
                if accepted {
                    kept.push((rank, quote));
                } else {
                    excluded.push((rank, quote));
                }
            }
            rows = kept;
        }
        match self.sort {
            QuoteSort::None => {}
            QuoteSort::SymbolAscending => {
                rows.sort_by(|(_, left), (_, right)| left.symbol.cmp(&right.symbol))
            }
            QuoteSort::SymbolDescending => {
                rows.sort_by(|(_, left), (_, right)| right.symbol.cmp(&left.symbol))
            }
            QuoteSort::NameAscending => {
                rows.sort_by(|(_, left), (_, right)| name_key(left).cmp(name_key(right)))
            }
            QuoteSort::NameDescending => {
                rows.sort_by(|(_, left), (_, right)| name_key(right).cmp(name_key(left)))
            }
            QuoteSort::LastAscending => rows.sort_by(|(_, left), (_, right)| {
                left.last.partial_cmp(&right.last).unwrap_or(core::cmp::Ordering::Equal)
            }),
            QuoteSort::LastDescending => rows.sort_by(|(_, left), (_, right)| {
                right.last.partial_cmp(&left.last).unwrap_or(core::cmp::Ordering::Equal)
            }),
            QuoteSort::ChangeMagnitudeAscending => rows.sort_by(|(_, left), (_, right)| {
                let left_magnitude = left.change().abs();
                let right_magnitude = right.change().abs();
                left_magnitude.partial_cmp(&right_magnitude).unwrap_or(core::cmp::Ordering::Equal)
            }),
            QuoteSort::ChangeMagnitudeDescending => rows.sort_by(|(_, left), (_, right)| {
                let left_magnitude = left.change().abs();
                let right_magnitude = right.change().abs();
                right_magnitude.partial_cmp(&left_magnitude).unwrap_or(core::cmp::Ordering::Equal)
            }),
            QuoteSort::HighAscending => rows.sort_by(|(_, left), (_, right)| {
                left.high.partial_cmp(&right.high).unwrap_or(core::cmp::Ordering::Equal)
            }),
            QuoteSort::HighDescending => rows.sort_by(|(_, left), (_, right)| {
                right.high.partial_cmp(&left.high).unwrap_or(core::cmp::Ordering::Equal)
            }),
            QuoteSort::LowAscending => rows.sort_by(|(_, left), (_, right)| {
                left.low.partial_cmp(&right.low).unwrap_or(core::cmp::Ordering::Equal)
            }),
            QuoteSort::LowDescending => rows.sort_by(|(_, left), (_, right)| {
                right.low.partial_cmp(&left.low).unwrap_or(core::cmp::Ordering::Equal)
            }),
            QuoteSort::VolumeAscending => rows.sort_by(|(_, left), (_, right)| {
                left.volume.partial_cmp(&right.volume).unwrap_or(core::cmp::Ordering::Equal)
            }),
            QuoteSort::VolumeDescending => rows.sort_by(|(_, left), (_, right)| {
                right.volume.partial_cmp(&left.volume).unwrap_or(core::cmp::Ordering::Equal)
            }),
        }
        // Hand the rows back: the survivors in display order with their ranks alongside, and
        // the filtered-out ones parked for the next pass. `drain` kept `quotes`' allocation,
        // so a pass that keeps every row does not reallocate.
        self.caller_rank.clear();
        self.caller_rank.reserve(rows.len());
        for (rank, quote) in rows {
            self.caller_rank.push(rank);
            self.quotes.push(quote);
        }
        self.excluded = excluded;
        // The filter and the sort both change the measured sample and the row count, so the
        // cached ranges and the inferred decimals must not survive either.
        self.data_generation = self.data_generation.wrapping_add(1);
        self.clamp_scroll();
    }

    /// Re-finds the selected instrument after a pass that permuted `quotes`.
    ///
    /// `selected` is an index into the display order, so a filter or a sort makes it name a
    /// different instrument unless it is translated. The symbol is the row's identity (the
    /// record schema's id field), so it is what is carried across the reorder; a row the new
    /// order does not contain clears the selection, which the host has to hear about because
    /// `selection_changed` is the only notification the board publishes.
    fn restore_selection(&mut self, selected_symbol: Option<String>) {
        self.selected = selected_symbol
            .as_deref()
            .and_then(|symbol| self.quotes.iter().position(|quote| quote.symbol == symbol));
        let selection = self.selected_symbol().map(String::from);
        if selection != selected_symbol {
            self.selection_changed.emit(selection);
        }
    }

    /// Replaces the row filter, re-sorting the visible subset (FIN-08).
    ///
    /// `column` in a condition indexes [`Self::filter_columns`], which is a stable list
    /// independent of which columns are currently visible: hiding a column must not
    /// silently drop the filter that refers to it.
    pub fn set_filter(&mut self, conditions: &[FilterCondition]) {
        let selected_symbol = self.selected_symbol().map(String::from);
        let hovered_symbol = self.hovered_symbol();
        self.filters = conditions.to_vec();
        self.apply_sort();
        self.restore_selection(selected_symbol);
        self.revalidate_selection(hovered_symbol);
        self.base.request_redraw();
    }

    /// Removes every row filter.
    pub fn clear_filter(&mut self) {
        if self.filters.is_empty() {
            return;
        }
        let selected_symbol = self.selected_symbol().map(String::from);
        let hovered_symbol = self.hovered_symbol();
        self.filters.clear();
        self.apply_sort();
        self.restore_selection(selected_symbol);
        self.revalidate_selection(hovered_symbol);
        self.base.request_redraw();
    }

    /// The active row filters.
    pub fn filters(&self) -> &[FilterCondition] {
        &self.filters
    }

    /// The columns a [`FilterCondition`] may address, as `(name, is_numeric)`.
    ///
    /// This is the binding surface for `COMP-J04`: the host feeds these names to
    /// `FilterRow::set_columns` (as `<name> (<text|number>)` labels or its own field
    /// descriptors) and forwards `filter_changed` to [`Self::set_filter`]. The order is the
    /// index space of a condition's `column`.
    pub fn filter_columns(&self) -> Vec<(String, bool)> {
        Self::FILTER_COLUMNS
            .iter()
            .map(|column| (column.title().to_string(), column.is_numeric()))
            .collect()
    }

    /// The fixed column space a filter addresses.
    const FILTER_COLUMNS: [QuoteColumn; 8] = [
        QuoteColumn::Symbol,
        QuoteColumn::Name,
        QuoteColumn::Last,
        QuoteColumn::Change,
        QuoteColumn::ChangePercent,
        QuoteColumn::High,
        QuoteColumn::Low,
        QuoteColumn::Volume,
    ];

    /// Evaluates one filter condition against one quote.
    fn condition_accepts(&self, quote: &Quote, condition: &FilterCondition) -> bool {
        let Some(column) = Self::FILTER_COLUMNS.get(condition.column).copied() else {
            // A condition addressing no column cannot exclude anything; dropping every row
            // for a stale index would look like the board lost its data.
            return true;
        };
        if condition.operator.is_numeric() {
            let Some(value) = self.numeric_value(quote, column).filter(|value| value.is_finite())
            else {
                return false;
            };
            let Ok(target) = condition.operand.trim().parse::<f64>() else { return false };
            return match condition.operator {
                FilterOperator::EqualsNumber => (value - target).abs() <= 1e-9,
                FilterOperator::GreaterThan => value > target,
                FilterOperator::GreaterOrEqual => value >= target,
                FilterOperator::LessThan => value < target,
                FilterOperator::LessOrEqual => value <= target,
                _ => false,
            };
        }
        let mut text = String::new();
        self.write_cell_text(quote, column, self.inferred_decimals(), &mut text);
        condition.operator.accepts(Some(&text), &condition.operand)
    }

    /// The raw numeric value of a column, for numeric filter operators.
    fn numeric_value(&self, quote: &Quote, column: QuoteColumn) -> Option<f64> {
        Some(match column {
            QuoteColumn::Last => quote.last,
            QuoteColumn::Change => quote.change(),
            QuoteColumn::ChangePercent => quote.change_percent(),
            QuoteColumn::High => quote.high,
            QuoteColumn::Low => quote.low,
            QuoteColumn::Volume => quote.volume,
            // Text columns have no numeric reading; a numeric operator on one matches
            // nothing, which `accepts` documents as the one sensible answer.
            QuoteColumn::Symbol | QuoteColumn::Name => return None,
        })
    }

    /// Re-resolves the hover after the rows were rebuilt.
    ///
    /// `previous_hover` is the symbol the hover named before the rows were rebuilt. The index
    /// cannot be reused: `apply_sort` may have permuted the rows, so the row that moved into the
    /// old index is a different instrument. Re-resolving by symbol keeps the highlight on the row
    /// the pointer is over; when the symbol is gone, the exit is reported from the captured
    /// identity rather than looked up again.
    fn revalidate_selection(&mut self, previous_hover: Option<String>) {
        // `restore_selection` is the single owner of the selected index: every caller runs it
        // first, and it either clears the selection or leaves a valid index.
        let resolved = previous_hover
            .as_deref()
            .and_then(|symbol| self.quotes.iter().position(|quote| quote.symbol == symbol));
        if resolved != self.hovered {
            self.hovered = resolved;
            self.base.request_redraw();
        }
        if resolved.is_none() {
            if let Some(symbol) = previous_hover {
                self.quote_unhovered.emit(symbol);
            }
        }
    }

    /// The symbol of the hovered row, if the pointer is on one.
    fn hovered_symbol(&self) -> Option<String> {
        self.hovered.and_then(|index| self.quotes.get(index)).map(|quote| quote.symbol.clone())
    }

    /// Drops the hovered row and reports the symbol it named.
    ///
    /// The exit paths that still hold the row (leaving the board, moving off the rows,
    /// scrolling the window) share this one place, so a host hears about every exit through
    /// the same event.
    fn clear_hover(&mut self) {
        let Some(index) = self.hovered.take() else { return };
        if let Some(symbol) = self.quotes.get(index).map(|quote| quote.symbol.clone()) {
            self.quote_unhovered.emit(symbol);
        }
        self.base.request_redraw();
    }

    /// The height of one row.
    fn row_height(&self) -> i32 {
        // A fixed 22 pixels rather than a share of the pane: a watchlist is scanned
        // vertically and a row height that changed with the pane size would make the same
        // list read differently in two windows.
        22
    }

    /// The y of the first data row, after the header.
    fn first_row_y(&self) -> i32 {
        self.base.geometry().y + self.row_height() + 1
    }

    /// The index of the row at a screen y, accounting for the header.
    /// The row index under a screen y, if any.
    ///
    /// Bounded by the widget's own rectangle on both edges, matching `TreeTable::row_at`, and by
    /// the rows the painter actually draws: the last band of a board whose height is not a whole
    /// number of rows used to name a row that was never on screen.
    fn row_at(&self, y: i32) -> Option<usize> {
        let geometry = self.base.geometry();
        if y < geometry.y || y >= geometry.y + geometry.height as i32 {
            return None;
        }
        let offset = y - self.first_row_y();
        if offset < 0 {
            return None;
        }
        let index = self.scroll_offset + (offset / self.row_height()) as usize;
        if index < self.scroll_offset + self.visible_row_count() && index < self.quotes.len() {
            Some(index)
        } else {
            None
        }
    }

    /// The number of rows the board can show at once.
    fn visible_row_count(&self) -> usize {
        let geometry = self.base.geometry();
        ((geometry.height as i32 - self.row_height()) / self.row_height()).max(0) as usize
    }

    /// The first row drawn.
    pub fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    /// Sets the first row drawn, clamped so the last row can reach the top.
    pub fn set_scroll_offset(&mut self, offset: usize) {
        let max = self.quotes.len().saturating_sub(self.visible_row_count());
        let offset = offset.min(max);
        if self.scroll_offset == offset {
            return;
        }
        self.scroll_offset = offset;
        // The row under the pointer is a different one once the window moves, so the old
        // absolute index would highlight a row the pointer has left. Dropping it is the
        // same rule the order-book ladder applies to a scrolled window, and the exit is
        // reported as an unhover like every other path that removes a hover.
        self.clear_hover();
        self.base.request_redraw();
    }

    /// Scrolls by `delta` rows.
    pub fn scroll_by(&mut self, delta: isize) {
        let next = (self.scroll_offset as isize + delta).max(0) as usize;
        self.set_scroll_offset(next);
    }

    fn clamp_scroll(&mut self) {
        let max = self.quotes.len().saturating_sub(self.visible_row_count());
        self.scroll_offset = self.scroll_offset.min(max);
    }

    /// The horizontal range of each column, as `(start, width)` pairs.
    ///
    /// Computed once per frame and shared by the header and the rows, which is what keeps
    /// the two aligned. Computing them per row would let a row drift from its heading.
    ///
    /// # Why the slots are not equal
    ///
    /// They used to be `width / count`, which gives every column 48 px on the census board.
    /// A symbol is not as wide as a volume figure: `MSFT` measures wider than `AAPL` and was
    /// elided to `MS…` while the neighbouring numeric column kept empty room. Each column now
    /// asks for the width its own heading and values need, and the board's width is shared in
    /// proportion to those wishes — so a column that needs more gets more, and the last one
    /// still takes the rounding remainder so no strip at the right edge goes unpainted.
    fn column_ranges(&mut self) -> Vec<(i32, i32)> {
        let mut ranges = self.unmirrored_column_ranges();
        if is_rtl() {
            // The direction is read once per call and the whole band is reflected, so column 0
            // — the one a right-to-left reader starts at — lands on the right edge. Widths are
            // preserved, so the bands still tile the pane exactly and neither the width budget
            // nor the ordering of `self.columns` changes underneath the paint or the hit test.
            let band = self.base.geometry();
            for (start, width) in &mut ranges {
                *start = mirror_span(*start, (*width).max(0) as u32, band);
            }
        }
        ranges
    }

    /// The left-to-right column bands: what [`Self::column_ranges`] reflects in an RTL page.
    fn unmirrored_column_ranges(&mut self) -> Vec<(i32, i32)> {
        let geometry = self.base.geometry();
        let width = geometry.width as i32;
        if self.columns.is_empty() || width <= 0 {
            return Vec::new();
        }
        let style = self.style();
        let heading_font = role_font(style, HEADING_FONT_SIZE);
        let body_font = role_font(style, BODY_FONT_SIZE);
        let decimals = self.inferred_decimals();
        let inset = self.cell_inset();
        // The measurement pass below formats and measures a bounded sample of the
        // watchlist; the draw calls this once per frame, and ticking prices rarely
        // change a column's digit count. The cache skips the whole pass on frames that
        // only repaint; the key holds everything that can move a column edge (width,
        // decimals, sample size, data generation, resolved font), so a change to any of
        // them remeasures. One small `Vec` clone per frame is the price of the `&self`
        // signature — far below the pass it replaces.
        let key = ColumnRangesKey {
            origin_x: geometry.x,
            width,
            decimals,
            quote_count: self.quotes.len(),
            data_generation: self.data_generation,
            heading_font: heading_font.clone(),
            body_font: body_font.clone(),
            inset,
        };
        if let Some((cached_key, cached_ranges)) = &self.ranges_cache {
            if *cached_key == key {
                return cached_ranges.clone();
            }
        }
        let desired: Vec<i32> = self
            .columns
            .iter()
            .map(|column| {
                let mut widest = measure_body_text(column.title(), &heading_font) as i32;
                // A bounded sample, not the whole watchlist: this measured every cell of every
                // row on every frame (with a `String` per numeric cell), so a 200-instrument
                // board formatted and measured ~1,200 cells to paint ~20. The first rows are a
                // stable, data-ordered sample, so column widths do not shift while scrolling;
                // a value beyond it is ellipsized by the fitted draw.
                const MAX_MEASURED_ROWS: usize = 64;
                // One buffer for the whole sample: the formatted cell lives here instead of in a
                // fresh `String` per row per measure pass.
                let mut text = String::new();
                for quote in self.quotes.iter().take(MAX_MEASURED_ROWS) {
                    self.write_cell_text(quote, *column, decimals, &mut text);
                    widest = widest.max(measure_body_text(&text, &body_font) as i32);
                }
                widest + inset * 2
            })
            .collect();
        let total: i32 = desired.iter().sum();
        if total <= 0 {
            // Every heading and every cell is empty: an equal split is the only meaningful
            // division, and it keeps the header aligned with the (empty) rows.
            let count = self.columns.len() as i32;
            let slot = width / count;
            let ranges: Vec<(i32, i32)> = (0..count)
                .map(|index| {
                    let start = geometry.x + index * slot;
                    let w = if index == count - 1 { geometry.x + width - start } else { slot };
                    (start, w)
                })
                .collect();
            self.ranges_cache = Some((key, ranges.clone()));
            return ranges;
        }
        let mut ranges = Vec::with_capacity(self.columns.len());
        let mut x = geometry.x;
        let mut remaining = width;
        let mut remaining_desired = total;
        for (index, want) in desired.iter().enumerate() {
            let w = if index + 1 == self.columns.len() || remaining_desired <= 0 {
                remaining
            } else {
                ((*want as i64 * remaining as i64) / remaining_desired as i64) as i32
            };
            let w = w.clamp(0, remaining);
            ranges.push((x, w));
            x += w;
            remaining -= w;
            remaining_desired -= want;
        }
        self.ranges_cache = Some((key, ranges.clone()));
        ranges
    }

    /// The horizontal padding inside a cell.
    ///
    /// Eight pixels each side cannot fit five columns into a 240 px board; the symbol then had
    /// 32 px of text room and every four-letter ticker elided. A narrow board therefore uses
    /// half the inset, which is also what keeps a numeric cell's right alignment on its column.
    ///
    /// The width comes from the metric table rather than a literal: it is a fit decision, and a
    /// named threshold is the reviewed spelling (`check_breakpoints_are_not_in_draw.sh`).
    fn cell_inset(&self) -> i32 {
        if self.base.geometry().width
            < rust_widgets::widget::metrics::QUOTE_BOARD_COMPACT_CELL_WIDTH
        {
            4
        } else {
            8
        }
    }

    /// Writes the text for one cell into `out`.
    ///
    /// The caller owns the buffer so a whole row (or a whole measurement sample) formats into
    /// one reused allocation rather than one `String` per cell per frame. `out` is cleared first.
    fn write_cell_text(
        &self,
        quote: &Quote,
        column: QuoteColumn,
        decimals: usize,
        out: &mut String,
    ) {
        out.clear();
        match column {
            QuoteColumn::Symbol => out.push_str(&quote.symbol),
            QuoteColumn::Name => out.push_str(&quote.name),
            QuoteColumn::Last => write_decimal(quote.last, decimals, out),
            QuoteColumn::Change => {
                let change = quote.change();
                if change.is_finite() {
                    // The sign is part of the cell's text, so it is written before the magnitude.
                    if change >= 0.0 {
                        out.push('+');
                    }
                    write_decimal(change, decimals, out);
                } else {
                    out.push('—');
                }
            }
            QuoteColumn::ChangePercent => {
                let percent = quote.change_percent();
                if percent.is_finite() {
                    if percent >= 0.0 {
                        out.push('+');
                    }
                    let _ = write!(out, "{percent:.2}%");
                } else {
                    out.push('—');
                }
            }
            QuoteColumn::High => write_decimal(quote.high, decimals, out),
            QuoteColumn::Low => write_decimal(quote.low, decimals, out),
            QuoteColumn::Volume => write_volume(quote.volume, out),
        }
    }

    /// The decimals to draw prices at, inferred from the quotes.
    ///
    /// Cached per data generation: the inference tries powers of ten on the first finite
    /// price, and the paint path asked for it twice per frame (`column_ranges` and `draw`)
    /// (J-P15).
    fn inferred_decimals(&self) -> usize {
        if let Some((generation, decimals)) = self.decimals_cache.get() {
            if generation == self.data_generation {
                return decimals;
            }
        }
        let decimals = self.compute_decimals();
        self.decimals_cache.set(Some((self.data_generation, decimals)));
        decimals
    }

    fn compute_decimals(&self) -> usize {
        for quote in &self.quotes {
            if !quote.last.is_finite() {
                continue;
            }
            for decimals in 0..=4usize {
                let scaled = quote.last * 10f64.powi(decimals as i32);
                if (scaled - scaled.round()).abs() < 1e-6 {
                    return decimals;
                }
            }
        }
        2
    }
}

/// Writes a price at a fixed precision into `out`, matching the previous `format!` output
/// byte for byte.
fn write_decimal(value: f64, decimals: usize, out: &mut String) {
    if !value.is_finite() {
        out.push('—');
        return;
    }
    let factor = 10f64.powi(decimals as i32);
    let scaled = (value * factor).round() as i64;
    if scaled < 0 {
        out.push('-');
    }
    let digits = scaled.unsigned_abs();
    if decimals == 0 {
        let _ = write!(out, "{digits}");
        return;
    }
    let digits_len = digit_count(digits);
    if digits_len <= decimals {
        // Matches the padded form: "." followed by enough zeros to reach `decimals` places.
        out.push('.');
        for _ in 0..(decimals - digits_len) {
            out.push('0');
        }
        let _ = write!(out, "{digits}");
    } else {
        let divisor = 10u64.pow(decimals as u32);
        let whole = digits / divisor;
        let fraction = digits % divisor;
        let _ = write!(out, "{whole}.");
        let fraction_digits = digit_count(fraction);
        for _ in 0..(decimals - fraction_digits) {
            out.push('0');
        }
        let _ = write!(out, "{fraction}");
    }
}

/// The number of decimal digits in `value` (`0` has one).
fn digit_count(mut value: u64) -> usize {
    let mut digits = 1;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

/// Writes a volume with a magnitude suffix into `out`.
///
/// A quote board shows volumes in the millions, where the exact digits are unreadable
/// and the magnitude is the whole message. A suffix is what every platform does, and a
/// caller wanting exact figures reads them from `Quote::volume` rather than the cell.
fn write_volume(volume: f64, out: &mut String) {
    if !volume.is_finite() {
        out.push('—');
        return;
    }
    if volume.abs() >= 1_000_000_000.0 {
        let _ = write!(out, "{:.2}B", volume / 1_000_000_000.0);
    } else if volume.abs() >= 1_000_000.0 {
        let _ = write!(out, "{:.2}M", volume / 1_000_000.0);
    } else if volume.abs() >= 1_000.0 {
        let _ = write!(out, "{:.2}K", volume / 1_000.0);
    } else {
        let _ = write!(out, "{volume:.0}");
    }
}

impl Widget for QuoteBoard {
    /// Fades the price-change flashes.
    fn tick(&mut self, delta_ms: u32) -> bool {
        if self.flashes.is_empty() {
            return false;
        }
        let decay = (delta_ms / 3).clamp(1, 255) as u8;
        for (_, _, alpha) in &mut self.flashes {
            *alpha = alpha.saturating_sub(decay);
        }
        self.flashes.retain(|(_, _, alpha)| *alpha > 0);
        self.base.request_redraw();
        true
    }

    /// Whether a price-change flash is still fading.
    fn is_animating(&self) -> bool {
        !self.flashes.is_empty()
    }
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("quote_board")
    }
    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn as_draw_mut(&mut self) -> Option<&mut dyn Draw> {
        Some(self)
    }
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
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "quote_clicked" => {
                Some(EventSignalRef::mapped("quote_clicked", &self.quote_clicked, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "quote_hovered" => {
                Some(EventSignalRef::mapped("quote_hovered", &self.quote_hovered, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "quote_unhovered" => {
                Some(EventSignalRef::mapped("quote_unhovered", &self.quote_unhovered, |v| {
                    CapabilityValue::String(v.clone())
                }))
            }
            "selection_changed" => {
                Some(EventSignalRef::mapped("selection_changed", &self.selection_changed, |v| {
                    match v {
                        Some(value) => CapabilityValue::String(value.clone()),
                        None => CapabilityValue::Null,
                    }
                }))
            }
            _ => None,
        }
    }
}

impl rust_widgets::event::EventHandler for QuoteBoard {
    fn handle_event(&mut self, event: &rust_widgets::event::Event) {
        use rust_widgets::event::{key_codes, Event};
        // A disabled board must not emit `quote_hovered`/`quote_clicked` or move its selection
        // for a picture that is drawn as disabled; the same guard the K-line and volume panes
        // carry (FIN-8).
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
                let next = self.row_at(pos.y);
                if next != self.hovered {
                    // Moving off a row — onto another row, or off the rows into the header —
                    // leaves the previous one, and the host is told before the new row is
                    // reported.
                    if let Some(previous) = self.hovered_symbol() {
                        self.quote_unhovered.emit(previous);
                    }
                    self.hovered = next;
                    if let Some(index) = next {
                        if let Some(quote) = self.quotes.get(index) {
                            self.quote_hovered.emit(quote.symbol.clone());
                        }
                    }
                    self.base.request_redraw();
                }
            }
            Event::MouseLeave { .. } => self.clear_hover(),
            Event::MousePress { pos, .. } | Event::PointerPress { pos, .. } => {
                // A header press still reaches the base widget below: returning here consumed it,
                // so a header click emitted no `mouse_down` and never focused the board, while a
                // row press two lines down routed normally.
                if !self.sort_header_at(*pos) {
                    if let Some(index) = self.row_at(pos.y) {
                        if let Some(quote) = self.quotes.get(index) {
                            self.quote_clicked.emit(quote.symbol.clone());
                        }
                        self.select(Some(index));
                    }
                }
            }
            #[cfg(feature = "touch")]
            Event::Tap { pos } => {
                // A tap sorts the header column or selects the quote row under the contact.
                if !self.sort_header_at(*pos) {
                    if let Some(index) = self.row_at(pos.y) {
                        if let Some(quote) = self.quotes.get(index) {
                            self.quote_clicked.emit(quote.symbol.clone());
                        }
                        self.select(Some(index));
                    }
                }
            }
            Event::KeyPress { key, .. } if self.base.focus_reason().is_some() => {
                // Navigation keys belong to the focused board only, matching the list controls.
                match *key {
                    key_codes::UP => {
                        if !self.quotes.is_empty() {
                            let next = self.selected.map_or(0, |index| index.saturating_sub(1));
                            self.select(Some(next));
                        }
                    }
                    key_codes::DOWN => {
                        if !self.quotes.is_empty() {
                            let next = self
                                .selected
                                .map_or(0, |index| (index + 1).min(self.quotes.len() - 1));
                            self.select(Some(next));
                        }
                    }
                    key_codes::HOME => {
                        if !self.quotes.is_empty() {
                            self.select(Some(0));
                        }
                    }
                    key_codes::END => {
                        if !self.quotes.is_empty() {
                            self.select(Some(self.quotes.len() - 1));
                        }
                    }
                    key_codes::ENTER => {
                        if let Some(quote) = self.selected.and_then(|index| self.quotes.get(index))
                        {
                            self.quote_clicked.emit(quote.symbol.clone());
                        }
                    }
                    _ => {}
                }
            }
            Event::Wheel { delta, .. } if delta.y != 0 => {
                self.scroll_by(if delta.y > 0 { 3 } else { -3 });
            }
            _ => {}
        }
        self.base.handle_event(event);
    }
}

impl Draw for QuoteBoard {
    fn draw(&mut self, context: &mut RenderContext) {
        let geometry = self.base.geometry();
        if geometry.width == 0 || geometry.height == 0 {
            return;
        }
        // The scroll maximum depends on how many rows the *current* height shows, and there is no
        // resize hook: without this a board made taller keeps an offset `set_scroll_offset` would
        // reject, paints the tail at the top and leaves blank, unclickable bands below.
        self.clamp_scroll();

        // Column ranges first, before the style borrow below: the cached-range path
        // needs `&mut self`, and the measurement inputs are `self`-derived either way.
        let ranges = self.column_ranges();

        // The pane, the header band and the row states are chrome and resolve the explicit style
        // first, then the theme's resolved style for this control, and only then a literal. Every
        // one of them used to be a fixed dark slate, so a light/dark switch left the board's
        // dominant colour unchanged and the rendering census reported it as theme-blind. The
        // rising/falling colours stay the caller's data colours: red and green encode price
        // direction, so remapping them by theme would erase which way the market moved.
        //
        // The theme read is a separate manager lock, taken and released inside
        // `resolved_theme_style`, so it is not held across the draw — the global manager's mutex
        // is not re-entrant.
        let style = self.base.style();
        let theme = rust_widgets::style::resolved_theme_style_shared("quote_board");
        // Read once from the palette snapshot and copied out as values; `palette_shared()` holds
        // no manager guard, so the manager is free for the rest of the draw.
        let (window_fill, foreground, secondary) = {
            match rust_widgets::style::palette_shared() {
                Some(colors) => (colors.background, colors.foreground, colors.secondary),
                None => (Color::rgb(240, 240, 240), Color::BLACK, Color::rgb(158, 158, 158)),
            }
        };
        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(foreground);
        // `quote_board` is absent from `WidgetRole::for_kind_name`'s table, so it classifies as
        // `Surface` and the active theme writes the window fill into `style.background_color`.
        // A pane painted in that colour would be byte-identical to the frame behind it, so a
        // resolved surface equal to the window fill is re-derived a visible step away from it,
        // while a colour the caller set still wins.
        let panel = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => window_fill.blend(&ink, 0.08),
        };
        context.fill_rect(geometry, panel);
        if self.columns.is_empty() {
            return;
        }

        // Chrome raised from the panel: the header band, the selected/hovered rows and the
        // ordinary column text all read on a light backdrop and on a dark one.
        let header_fill = panel.blend(&ink, 0.10);
        let selected_fill = panel.blend(&foreground, 0.24);
        let hovered_fill = panel.blend(&ink, 0.10);
        let header_text = ink.blend(&secondary, 0.45);
        let body_text = secondary;

        let row_height = self.row_height();
        let decimals = self.inferred_decimals();

        // The header, on a slightly lighter band so it reads as a heading rather than as
        // a first data row.
        context.fill_rect(
            Rect::new(geometry.x, geometry.y, geometry.width, row_height as u32),
            header_fill,
        );
        // The header face is the **effective font** at its role size, so the theme family and the
        // user's text scale reach the board's headings (D09-STYLE-01). Resolved once outside the
        // column loop: `role_font` rebuilt (and re-cloned its family) once per heading per frame.
        let heading_font = role_font(style, HEADING_FONT_SIZE);
        // Direction is read once for the frame, not once per heading or per cell: the value is a
        // thread-local, but a per-cell read would make the cost scale with the visible rows.
        let rtl = is_rtl();
        let leading = leading_alignment();
        for (column, (start, width)) in self.columns.iter().zip(ranges.iter()) {
            let title = column.title();
            let label_x = heading_origin(*start, *width, title, &heading_font);
            if heading_fits(*width, title, &heading_font) {
                // `heading_origin` measures the label's inset from the column's leading edge. In
                // RTL that edge is the column's right one, so the same inset is taken from there
                // and the label is drawn right-aligned at that edge.
                let origin_x = if rtl { *start + *width - (label_x - *start) } else { label_x };
                context.draw_text(
                    Point { x: origin_x, y: geometry.y + 5 },
                    title,
                    &heading_font,
                    header_text,
                    leading,
                );
            } else {
                // The column is narrower than its own heading. Left unwrapped, the glyphs
                // would run across the next column's heading, and two headings overlapping
                // is a picture that reads as corruption rather than as truncation. Fit it to
                // the column instead, so the overflow shows as the ellipsis it is.
                let band = Rect::new(
                    *start,
                    geometry.y + 5,
                    (*width).max(1) as u32,
                    heading_font.size().max(1.0) as u32,
                );
                // The band spans the whole column, so reflecting it about its own centre is the
                // identity; only the alignment has to follow the leading edge.
                context.draw_text_fitted_ellipsis(band, title, &heading_font, header_text, leading);
            }
        }

        // The rows, clipped to the pane by the loop bound rather than by a clip push:
        // a board taller than its frame simply does not draw the rows past the end.
        let available = ((geometry.height as i32 - row_height) / row_height).max(0) as usize;

        // BLUE23 §4.6 (BLUE21 D5): a board with columns but no quotes drew its header over an
        // empty body, which reads as a rendering failure rather than as "no data yet". The header
        // is kept — it is what tells a reader what the missing rows would mean — and the body gets
        // the same shared message its finance siblings use.
        if self.quotes.is_empty() {
            let body = Rect::new(
                geometry.x,
                geometry.y + row_height,
                geometry.width,
                geometry.height.saturating_sub(row_height as u32),
            );
            if body.height > 0 {
                draw_empty_pane(
                    context,
                    &PlotArea::of(body),
                    crate::finance::layout::PanelColors {
                        grid: panel.blend(&secondary, 0.45),
                        ..crate::finance::layout::PanelColors::from_parts(panel, ink)
                    },
                    &role_font(style, 12.0),
                );
            }
            return;
        }

        // One resolved body font for the whole board: `role_font` re-derives the font
        // (cloning the family string) per call, and this used to sit inside the cell
        // loop — once per cell per frame.
        let cell_font = role_font(style, BODY_FONT_SIZE);
        // One text buffer for every cell: formatting into it reuses the allocation instead of
        // building a fresh `String` for each of the visible cells on every frame.
        let mut cell_text = String::new();
        // One symbol index for the flash lookup. `set_quotes` rebuilds `flashes` on every push,
        // so the old linear `find` per row cost O(rows × flashes) string comparisons a frame.
        // Built once per frame, the row loop is a single probe; the buffer borrows the flash
        // symbols, so it adds no field and no clone.
        let mut flash_lookup: rust_widgets::compat::HashMap<&str, (bool, u8)> =
            rust_widgets::compat::HashMap::new();
        for (symbol, rising, alpha) in &self.flashes {
            // First match wins, as `find` did, so a repeated symbol keeps its first flash.
            flash_lookup.entry(symbol.as_str()).or_insert((*rising, *alpha));
        }
        for (index, quote) in
            self.quotes.iter().enumerate().skip(self.scroll_offset).take(available)
        {
            let y = self.first_row_y() + (index - self.scroll_offset) as i32 * row_height;
            if self.selected == Some(index) {
                context.fill_rect(
                    Rect::new(geometry.x, y, geometry.width, row_height as u32),
                    selected_fill,
                );
            } else if self.hovered == Some(index) {
                context.fill_rect(
                    Rect::new(geometry.x, y, geometry.width, row_height as u32),
                    hovered_fill,
                );
            }
            // A changed price flashes in the direction it moved, fading as `tick` runs.
            if let Some((rising, alpha)) = flash_lookup.get(quote.symbol.as_str()) {
                let flash = if *rising { self.rising_color } else { self.falling_color };
                context.fill_rect(
                    Rect::new(geometry.x, y, geometry.width, row_height as u32),
                    flash.with_alpha(*alpha),
                );
            }

            for (column, (start, width)) in self.columns.iter().zip(ranges.iter()) {
                let start = *start;
                let width = *width;
                self.write_cell_text(quote, *column, decimals, &mut cell_text);
                let text = cell_text.as_str();
                // A signed column is coloured by the quote's direction, not by the text's
                // own sign, so a change and its percentage can never disagree about colour.
                let color = if column.is_signed() {
                    if quote.is_up() {
                        self.rising_color
                    } else {
                        self.falling_color
                    }
                } else if *column == QuoteColumn::Symbol {
                    // The symbol is body text too. It used to read `self.text_color`, a
                    // light-on-dark literal stored at construction, which made every symbol
                    // nearly invisible in a light theme (the theme's ink never reached it).
                    ink
                } else {
                    body_text
                };
                let font = &cell_font;
                // The advance model the renderer draws with, not a per-character guess: a
                // right-aligned number whose reserved width was a guess lands short of its
                // column edge by the difference, and the guess drifts with every glyph that
                // is not one em wide. See `estimate_width`'s removal for the measurement.
                //
                // # Why the cell is fitted rather than placed
                //
                // `cell_text` returns the quote's own `symbol` and `name` unbounded, and
                // `draw_text` places a string without asking whether it fits. A symbol longer
                // than its column therefore painted straight through the next column — the
                // same defect the *heading* had, in the row below it. The heading was fixed by
                // keeping the label inside its column; this is that fix's other half. Fitting
                // is the honest reading: a clipped value reads as truncated, one that has run
                // into its neighbour reads as a corrupted table.
                let text_width = measure_body_text(text, font) as i32;
                let inset = self.cell_inset();
                // A number wider than its column used to be placed from
                // `start + width - inset - text_width`, i.e. starting inside the previous column.
                // It is fitted like a text cell in that case.
                let numeric_fits = text_width <= width - inset * 2;
                let band = if column.is_numeric() && numeric_fits {
                    // Reserved from the trailing edge so the digits line up column-wise.
                    Rect::new(start + width - inset - text_width, y, text_width.max(1) as u32, 0)
                } else if column.is_numeric() {
                    Rect::new(start + inset, y, (width - inset * 2).max(1) as u32, 0)
                } else {
                    // Reserved from the leading inset to the column's edge.
                    Rect::new(start + inset, y, (width - inset * 2).max(1) as u32, 0)
                };
                // A cell is reflected **inside its own column band**, so it keeps its width and
                // stays in the column it belongs to. Column order was mirrored by
                // `column_ranges`; this is the other half, and together they are the reflection
                // of the whole row. A symmetric band (the fitted text cells) maps to itself,
                // which is why the numeric span is the one that visibly moves.
                let band = if rtl {
                    Rect::new(
                        mirror_span(
                            band.x,
                            band.width,
                            Rect::new(start, y, width.max(1) as u32, 0),
                        ),
                        band.y,
                        band.width,
                        band.height,
                    )
                } else {
                    band
                };
                let line = context.text_line(Rect { height: ROW_TEXT_HEIGHT, ..band }, font);
                if column.is_numeric() && numeric_fits {
                    // A numeric cell is already exactly as wide as its measured text. Fitting
                    // it again subtracts `draw_text_fitted`'s inset at each end from that
                    // measured width, so every value was truncated to `248...` even though
                    // the column had room. Placing the measured line is what keeps the value
                    // whole and still trailing-aligned — which is the column's left edge in
                    // RTL, so the alignment stays `Left` on the already-mirrored span.
                    context.draw_text(
                        Point { x: line.x, y: line.y },
                        text,
                        font,
                        color,
                        HorizontalAlignment::Left,
                    );
                } else {
                    // The band is symmetric about its column's centre, so the mirrored text cell
                    // is anchored by the alignment alone: leading-edge aligned in this direction.
                    context.draw_text_fitted_ellipsis(line, text, font, color, leading);
                }
            }
        }
        crate::veil_if_disabled(&self.base, context);
    }
}

/// The font size the board draws both its headings and its values at.
///
/// One size for the whole board: a heading larger than the column it identifies is what
/// made the first column's label leave the pane, and a heading smaller than the values it
/// titles reads as a caption on the value rather than as its name.
const BODY_FONT_SIZE: f32 = 11.0;

/// The same size, named for the header row so the two call sites state one fact twice.
const HEADING_FONT_SIZE: f32 = BODY_FONT_SIZE;

/// The height of one row's text band, used to derive a value's line box.
///
/// The row pitch (`row_height`) is what the rows are spaced by; a value's *line box* is the
/// font's own, so the two are separate facts and a band equal to the pitch would centre the
/// text on the pitch rather than on the line.
const ROW_TEXT_HEIGHT: u32 = 16;

/// The drawn width of `text` at `font`.
///
/// `RenderContext::draw_text` positions by origin, so this control has to know a
/// right-aligned value's width **before** it calls. The measurement is
/// [`rust_widgets::widget::metrics::estimate_text_width`], the crate's single advance model — the
/// same `for_each_cluster` traversal and the same `estimate_cluster_advance` the renderer
/// uses — so measuring here cannot drift from what is painted. The scale is 1.0 because
/// `draw_text` takes the board's rectangle in device pixels already.
fn measure_body_text(text: &str, font: &Font) -> u32 {
    rust_widgets::widget::metrics::estimate_text_width(text, font, 1.0)
}

/// The left edge `title` is drawn at, inside the column that occupies `[start, start + width)`.
///
/// # The defect this replaced
///
/// A heading is one string drawn at one origin, so "where it starts" and "how wide it is"
/// describe the same object. The board nevertheless derived the origin *from the width*, as
/// `start + 8 - title_width` — the arithmetic a **right**-aligned label needs — and then drew
/// the glyphs left-aligned from that origin. Every heading was therefore a whole
/// heading-width to the left of its column's inset, and the clamp that was supposed to keep
/// it in the column floored at the **control's** left edge rather than the column's.
///
/// Measured on the census geometry — five columns of 48 px — the old form put `Change` at
/// x 64 inside a column that starts at 96, and `Volume` at 160 inside a column that starts
/// at 192: each heading sat over the *previous* column's values.
///
/// # Why the inset is not always 8 px
///
/// A column can be narrower than its own heading plus the inset on both sides — the census
/// board's 48 px columns hold `"Symbol"`, which measures 40 px. Insisting on the 8 px inset
/// there rejects the margin before the heading and keeps the frame margin instead, pinning
/// the label to `start`. When both cannot fit, the margin that keeps the heading off the
/// **frame** is the one to give up: the pane has a border of its own, and a heading flush
/// with its own column's edge still reads as that column's heading, whereas one flush with
/// the pane's edge reads as the pane's title.
///
/// # Why it is a free function
///
/// So that the placement can be asserted directly. A test that re-states the formula rather
/// than calling it passes with the defect re-injected — which is how the first version of
/// this test was written, and why it was rewritten.
///
/// # Why a heading is always left-aligned
///
/// It is an identifying label, so it belongs at the column's inset whether the column holds
/// numbers or not. Right-aligning it would move the heading every time a value gained a
/// digit.
fn heading_origin(start: i32, width: i32, title: &str, font: &Font) -> i32 {
    let title_width = measure_body_text(title, font) as i32;
    let inset = start + 8;
    let right_most = start + width - 8 - title_width;
    if right_most >= inset {
        // The usual case: the column holds the heading and the inset on both sides.
        inset
    } else {
        // A column too narrow for both. Give up the frame margin, keep the heading inside
        // its own column, and never push it off the column's left edge.
        right_most.max(start)
    }
}

/// Whether `title` fits inside a column `width` px wide with the inset on both sides.
///
/// A caller that paints a heading which does **not** fit should truncate it rather than let
/// it cross into the next column; see `measure_body_text` for the width to fit it to.
fn heading_fits(width: i32, title: &str, font: &Font) -> bool {
    measure_body_text(title, font) as i32 + 16 <= width
}

/// Test module for the quote board.
impl WidgetProperties for QuoteBoard {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "sort" => Ok(CapabilityValue::String(alloc::string::String::from(self.sort.as_str()))),
            "selected_index" => match self.selected {
                Some(index) => Ok(CapabilityValue::UInt(index as u64)),
                None => Ok(CapabilityValue::Null),
            },
            "row_height" => Ok(CapabilityValue::UInt(self.row_height() as u64)),
            "scroll_offset" => {
                // The property reports what the paint uses, which is the clamped offset.
                let max = self.quotes.len().saturating_sub(self.visible_row_count());
                Ok(CapabilityValue::UInt(self.scroll_offset().min(max) as u64))
            }
            // RW-79: the quote rows as typed records. The schema's field order is the order a
            // designer offers them, and the symbol is the identity a row keeps across a reorder.
            "quotes" => Ok(CapabilityValue::Records(
                rust_widgets::widget::capability::RecordList::from_items(
                    &QUOTE_RECORD_SCHEMA,
                    self.quotes().iter().map(quote_record).collect(),
                ),
            )),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "sort" => {
                let CapabilityValue::String(text) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let sort = match QuoteSort::from_name(text.as_str()) {
                    Some(sort) => sort,
                    None => return Err(CapabilityAccessError::OutOfRange),
                };
                self.set_sort(sort);
                Ok(())
            }
            "selected_index" => {
                match value {
                    CapabilityValue::UInt(index) => {
                        // An out-of-range index is refused here rather than silently
                        // clearing: the property contract reports what was asked for, and
                        // "select row 99 of 3" is a caller error, not a request to
                        // deselect.
                        if index as usize >= self.quotes.len() {
                            return Err(CapabilityAccessError::OutOfRange);
                        }
                        self.select(Some(index as usize));
                    }
                    CapabilityValue::Null => self.select(None),
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                }
                Ok(())
            }
            "row_height" => Err(CapabilityAccessError::ReadOnlyProperty),
            "scroll_offset" => {
                let CapabilityValue::UInt(offset) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_scroll_offset(usize::try_from(offset).unwrap_or(usize::MAX));
                Ok(())
            }
            "quotes" => {
                let CapabilityValue::Records(list) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                list.validate_against(&QUOTE_RECORD_SCHEMA).map_err(|violation| {
                    CapabilityAccessError::ConstraintViolation {
                        property: rust_widgets::compat::String::from("quotes"),
                        reason: rust_widgets::compat::format!("{violation}"),
                    }
                })?;
                let mut quotes = Vec::with_capacity(list.items().len());
                for record in list.items() {
                    let text = |field: &str| -> Result<String, CapabilityAccessError> {
                        match record.get(field) {
                            Some(CapabilityValue::String(value)) => Ok(value.clone()),
                            None => Ok(String::new()),
                            _ => Err(CapabilityAccessError::TypeMismatch),
                        }
                    };
                    let number = |field: &str| -> Result<f64, CapabilityAccessError> {
                        match record.get(field) {
                            Some(value) => rust_widgets::widget::capability::coercion::expect_f64(
                                value.clone(),
                            ),
                            None => Err(CapabilityAccessError::TypeMismatch),
                        }
                    };
                    quotes.push(Quote {
                        symbol: text("symbol")?,
                        name: text("name")?,
                        last: number("last")?,
                        previous_close: number("previous_close")?,
                        high: number("high")?,
                        low: number("low")?,
                        volume: number("volume")?,
                    });
                }
                self.set_quotes(quotes);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "quotes",
            "sort",
            "selected_index",
            "row_height",
            "scroll_offset",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `quote_board` publishes.
    ///
    /// `set_quotes` carries its value through the property route, so a bare invocation is
    /// [`CapabilityAccessError::OutOfRange`] and the caller writes the property instead.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        self.default_command(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finance::types::{fixtures, Quote};
    use rust_widgets::event::{Event, EventHandler};

    /// RW-79: the quote rows round-trip as typed records.
    #[test]
    fn quotes_round_trip_as_records() {
        use rust_widgets::widget::capability::WidgetProperties;
        let mut board = QuoteBoard::new(Rect::new(0, 0, 320, 180));
        board.set_quotes(vec![Quote::new("AAA", 10.0, 9.0), Quote::new("BBB", 20.0, 21.0)]);
        let CapabilityValue::Records(records) = board.get("quotes").expect("readable") else {
            panic!("quotes must be records");
        };
        assert_eq!(records.items().len(), 2);
        assert_eq!(records.items()[0].get("symbol"), Some(&CapabilityValue::String("AAA".into())));
        board
            .set("quotes", CapabilityValue::Records(records))
            .expect("the same records are writable");
        assert_eq!(board.quotes().len(), 2);
        assert_eq!(board.quotes()[1].symbol, "BBB");
    }
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// The board carries the quotes it was given.
    /// A scrolled board draws and hit-tests the same rows.
    #[test]
    fn scrolling_reaches_rows_past_the_first_window() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 240, 120));
        let quotes: Vec<Quote> = (0..20)
            .map(|index| Quote {
                symbol: format!("S{index}"),
                name: format!("Name {index}"),
                last: 10.0 + index as f64,
                ..Quote::default()
            })
            .collect();
        board.set_quotes(quotes);
        assert_eq!(board.visible_row_count(), 4);

        board.set_scroll_offset(10);
        assert_eq!(board.scroll_offset(), 10);
        let first_row_y = board.first_row_y();
        assert_eq!(board.row_at(first_row_y + 1), Some(10));
        assert_eq!(board.row_at(first_row_y + 22 + 1), Some(11));

        // The wheel moves the window, clamped to the last full page.
        board.handle_event(&Event::wheel(0, 1, 0));
        assert_eq!(board.scroll_offset(), 13);
        board.handle_event(&Event::wheel(0, -1, 0));
        assert_eq!(board.scroll_offset(), 10);

        assert!(board.set("scroll_offset", CapabilityValue::UInt(12)).is_ok());
        assert_eq!(board.scroll_offset(), 12);
    }

    #[test]
    fn a_board_carries_its_quotes() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        assert!(board.quotes().is_empty());
        board.set_quotes(fixtures::sample_quotes(8));
        assert_eq!(board.quotes().len(), 8);
    }

    /// The default columns are the ones a watchlist is read by.
    #[test]
    fn the_default_columns_are_the_usual_set() {
        let board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        assert_eq!(
            board.columns(),
            &[
                QuoteColumn::Symbol,
                QuoteColumn::Last,
                QuoteColumn::Change,
                QuoteColumn::ChangePercent,
                QuoteColumn::Volume,
            ]
        );
    }

    /// Columns can be replaced, including with nothing.
    #[test]
    fn columns_can_be_replaced() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_columns(alloc::vec![QuoteColumn::Symbol, QuoteColumn::Name]);
        assert_eq!(board.columns().len(), 2);
        board.set_columns(alloc::vec![]);
        assert!(board.columns().is_empty(), "an empty list is honoured as given");
    }

    /// Every column spelling round-trips.
    #[test]
    fn column_names_round_trip() {
        for column in [
            QuoteColumn::Symbol,
            QuoteColumn::Name,
            QuoteColumn::Last,
            QuoteColumn::Change,
            QuoteColumn::ChangePercent,
            QuoteColumn::High,
            QuoteColumn::Low,
            QuoteColumn::Volume,
        ] {
            let name = column.as_str();
            assert_eq!(QuoteColumn::from_name(name), Some(column), "{name} must round-trip");
            assert!(!column.title().is_empty(), "every column needs a heading");
        }
        assert_eq!(QuoteColumn::from_name("nonsense"), None);
    }

    /// The change columns are the signed ones, and the text columns are the non-numeric.
    #[test]
    fn column_roles_are_classified() {
        assert!(QuoteColumn::Change.is_signed());
        assert!(QuoteColumn::ChangePercent.is_signed());
        assert!(!QuoteColumn::Last.is_signed(), "a price is not signed");
        assert!(!QuoteColumn::Symbol.is_numeric());
        assert!(!QuoteColumn::Name.is_numeric());
        assert!(QuoteColumn::Volume.is_numeric());
    }

    /// Sorting by symbol orders the rows.
    #[test]
    fn sorting_by_symbol_orders_the_rows() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(fixtures::sample_quotes(6));
        board.set_sort(QuoteSort::SymbolAscending);
        let symbols: alloc::vec::Vec<&str> =
            board.quotes().iter().map(|quote| quote.symbol.as_str()).collect();
        let mut expected = symbols.clone();
        expected.sort_unstable();
        assert_eq!(symbols, expected);
    }

    /// Sorting by last price is descending.
    #[test]
    fn sorting_by_price_puts_the_highest_first() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(fixtures::sample_quotes(6));
        board.set_sort(QuoteSort::LastDescending);
        let prices: alloc::vec::Vec<f64> = board.quotes().iter().map(|quote| quote.last).collect();
        for window in prices.windows(2) {
            assert!(window[0] >= window[1], "the highest price must come first");
        }
    }

    /// Sorting by change magnitude puts the biggest movers first, either direction.
    #[test]
    fn sorting_by_magnitude_ignores_direction() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(fixtures::sample_quotes(6));
        board.set_sort(QuoteSort::ChangeMagnitudeDescending);
        let magnitudes: alloc::vec::Vec<f64> =
            board.quotes().iter().map(|quote| quote.change().abs()).collect();
        for window in magnitudes.windows(2) {
            assert!(window[0] >= window[1], "the biggest movers must come first");
        }
    }

    /// Returning to no sort restores the caller's own order.
    ///
    /// This is why the board stores the original order rather than reversing whatever a
    /// previous sort left behind: a watchlist's order is the caller's, and "unsorted"
    /// has to mean theirs.
    ///
    /// # Why this round-trips through *two* sorts
    ///
    /// The first version checked a single sort, which was not enough to catch the bug it
    /// was written for. The board used to remember the caller's order as **indices** into
    /// the live vector; one sort permutes that vector, so a second sort made the indices
    /// point at the wrong quotes and the restore produced a third order that was neither
    /// the caller's nor the sorted one. With one sort, the permutation happened to be
    /// the identity for this fixture and the test passed.
    ///
    /// Sorting twice with two different keys applies two different permutations, so an
    /// index-based restore cannot coincide with the correct answer by luck.
    ///
    /// The board now carries each row's **caller rank** instead of a second copy of the
    /// rows, which is still index-free in the sense that matters: the rank is an absolute
    /// position in the caller's list, attached to its row, so no permutation can point it
    /// at a different quote.
    #[test]
    fn clearing_the_sort_restores_the_supplied_order() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        // A fixture whose order is deliberately *not* any of the sorts, so each sort
        // below really permutes it. `fixtures::sample_quotes` is already symbol-ordered
        // (`SYM0`, `SYM1`, …), which would make the symbol sort a no-op and weaken this
        // test to one real permutation.
        let mut quotes = fixtures::sample_quotes(6);
        quotes.reverse();
        board.set_quotes(quotes);

        let original: alloc::vec::Vec<alloc::string::String> =
            board.quotes().iter().map(|quote| quote.symbol.clone()).collect();
        let mut by_symbol = original.clone();
        by_symbol.sort();
        assert_ne!(by_symbol, original, "the fixture must not already be symbol-sorted");

        board.set_sort(QuoteSort::LastDescending);
        board.set_sort(QuoteSort::SymbolAscending);
        board.set_sort(QuoteSort::ChangeMagnitudeDescending);
        board.set_sort(QuoteSort::None);
        let restored: alloc::vec::Vec<alloc::string::String> =
            board.quotes().iter().map(|quote| quote.symbol.clone()).collect();
        assert_eq!(restored, original, "the caller's order must come back exactly");
    }

    /// A sorted snapshot must carry exactly the rows — contents and order — that the
    /// row-copy implementation produced.
    ///
    /// The display list is now the board's only copy of the rows: a pass merges the visible
    /// rows with the ones a filter parked, restores the caller's order by each row's rank,
    /// and sorts that list in place. These pinned orders are what guards the change, because
    /// every one of them is what the old "sort a clone of the snapshot" pass returned.
    #[test]
    fn a_sorted_snapshot_keeps_the_row_contents_and_the_caller_order_ties() {
        let quotes = alloc::vec![
            Quote { name: "Microsoft".into(), ..Quote::new("MSFT", 420.0, 410.0) },
            // `AAPL` and `GOOG` tie on `last` deliberately: the required sort is stable, so
            // their relative order must stay the caller's, not become whatever a rebuild
            // over an unordered input happens to produce.
            Quote { name: "Apple".into(), ..Quote::new("AAPL", 190.0, 192.0) },
            Quote { name: "Alphabet".into(), ..Quote::new("GOOG", 190.0, 188.0) },
            Quote { name: "Tesla".into(), ..Quote::new("TSLA", 250.0, 240.0) },
        ];
        // The expectation's own copy; the board holds none of its own beyond the rows.
        let supplied = quotes.clone();
        type Row = (alloc::string::String, alloc::string::String, f64, f64, f64, f64, f64);
        let describe = |source: &[Quote]| -> alloc::vec::Vec<Row> {
            source
                .iter()
                .map(|quote| {
                    (
                        quote.symbol.clone(),
                        quote.name.clone(),
                        quote.last,
                        quote.previous_close,
                        quote.high,
                        quote.low,
                        quote.volume,
                    )
                })
                .collect()
        };
        let order = |board: &QuoteBoard| -> alloc::vec::Vec<alloc::string::String> {
            board.quotes().iter().map(|quote| quote.symbol.clone()).collect()
        };
        let mut board = QuoteBoard::new(Rect::new(0, 0, 480, 240));
        board.set_quotes(quotes);
        let caller_rows = describe(&supplied);
        assert_eq!(order(&board), alloc::vec!["MSFT", "AAPL", "GOOG", "TSLA"]);
        assert_eq!(describe(board.quotes()), caller_rows, "no sort returns the rows as given");

        board.set_sort(QuoteSort::LastAscending);
        assert_eq!(order(&board), alloc::vec!["AAPL", "GOOG", "TSLA", "MSFT"]);
        assert_eq!(
            describe(board.quotes()),
            alloc::vec![
                caller_rows[1].clone(),
                caller_rows[2].clone(),
                caller_rows[3].clone(),
                caller_rows[0].clone(),
            ],
            "the tie keeps the caller's order and every field travels with its row"
        );

        board.set_sort(QuoteSort::SymbolAscending);
        assert_eq!(order(&board), alloc::vec!["AAPL", "GOOG", "MSFT", "TSLA"]);
        assert_eq!(
            describe(board.quotes()),
            alloc::vec![
                caller_rows[1].clone(),
                caller_rows[2].clone(),
                caller_rows[0].clone(),
                caller_rows[3].clone(),
            ]
        );

        // Back to no sort: the caller's order, and every row intact.
        board.set_sort(QuoteSort::None);
        assert_eq!(describe(board.quotes()), caller_rows);

        // A filter parks rows out of the way; clearing it brings all of them back, still in
        // the caller's order, which is what the parked (`excluded`) rows exist for.
        board.set_filter(&[FilterCondition::new(2, FilterOperator::GreaterOrEqual, "200")]);
        assert_eq!(order(&board), alloc::vec!["MSFT", "TSLA"]);
        assert_eq!(
            describe(board.quotes()),
            alloc::vec![caller_rows[0].clone(), caller_rows[3].clone()]
        );
        board.clear_filter();
        assert_eq!(describe(board.quotes()), caller_rows);
    }

    /// A text filter on a price column compares against the cell text the board actually draws.
    ///
    /// `condition_accepts` formats the cell at the board's inferred decimals, and the row list is
    /// moved out of `quotes` while the filter runs — so measuring the decimals from the emptied
    /// `quotes` would answer with the two-decimal fallback and match text that is not on screen.
    #[test]
    fn a_text_filter_on_a_price_column_uses_the_precision_the_board_shows() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 480, 240));
        board
            .set_quotes(
                alloc::vec![Quote::new("AAA", 10.5, 10.0), Quote::new("BBB", 20.25, 20.0),],
            );
        // `10.5` is one decimal, so the board draws `10.5`, never `10.50`.
        board.set_filter(&[FilterCondition::new(2, FilterOperator::Contains, "0.50")]);
        assert!(board.quotes().is_empty(), "the filter must read the drawn cell, not a padded one");
        board.clear_filter();
        board.set_filter(&[FilterCondition::new(2, FilterOperator::Contains, ".5")]);
        assert_eq!(board.quotes().len(), 1);
        assert_eq!(board.quotes()[0].symbol, "AAA");
    }

    /// Sorting keeps the selected instrument selected; losing it is reported.
    ///
    /// Regression: `selected` is an index into `quotes`, which `apply_sort` permutes, so a
    /// sort left the highlight on whatever row landed at the old position and
    /// `selected_symbol()` silently changed without a `selection_changed` emission.
    #[test]
    fn sorting_and_filtering_keep_the_selected_instrument_selected() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 480, 240));
        board.set_quotes(alloc::vec![
            Quote::new("B", 20.0, 10.0),
            Quote::new("A", 10.0, 10.0),
            Quote::new("C", 30.0, 10.0),
        ]);
        board.select(Some(0));
        assert_eq!(board.selected_symbol(), Some("B"));

        // A fresh snapshot in a different order keeps the selected instrument selected.
        board.set_quotes(alloc::vec![
            Quote::new("C", 30.0, 10.0),
            Quote::new("B", 20.0, 10.0),
            Quote::new("A", 10.0, 10.0),
        ]);
        assert_eq!(board.selected_symbol(), Some("B"), "a new order keeps the identity");
        assert_eq!(board.selected_index(), Some(1), "its position in the new order");

        let seen = Arc::new(std::sync::Mutex::new(alloc::vec::Vec::<Option<String>>::new()));
        let sink = Arc::clone(&seen);
        board.selection_changed.connect(move |value| sink.lock().unwrap().push((*value).clone()));

        board.set_sort(QuoteSort::SymbolAscending);
        assert_eq!(board.selected_symbol(), Some("B"), "the identity must follow the row");
        assert_eq!(board.selected_index(), Some(1), "its new position in the sorted order");
        assert!(seen.lock().unwrap().is_empty(), "a preserved selection is not a change");

        // `Last` is filter column 2; only C remains, so B is gone and the host must be told.
        board.set_filter(&[FilterCondition::new(2, FilterOperator::GreaterOrEqual, "25")]);
        assert_eq!(board.selected_symbol(), None);
        assert_eq!(*seen.lock().unwrap(), alloc::vec![None]);
    }

    /// Every header cell is a sort target, not just the first.
    ///
    /// `column_ranges` yields `(start, width)`; the hit test compared the pointer with that
    /// width as if it were a right edge, so on a normal multi-column board a press over column 1
    /// or later landed outside every range (or, when the board sat at a non-zero x, inside
    /// column 0's).
    #[test]
    fn every_header_column_is_a_sort_target() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(alloc::vec![
            Quote::new("A", 10.0, 10.0),
            Quote::new("B", 20.0, 20.0),
            Quote::new("C", 30.0, 30.0),
        ]);
        board.set_sortable_headers(true);
        board.set_columns(alloc::vec![QuoteColumn::Symbol, QuoteColumn::Last, QuoteColumn::Volume]);

        for column in [QuoteColumn::Last, QuoteColumn::Volume] {
            let index = board.columns().iter().position(|entry| *entry == column).expect("column");
            let (start, width) = board.column_ranges()[index];
            let expected = board.next_sort_for(column);
            let before = board.sort();
            board.handle_event(&Event::MousePress {
                pos: Point::new(start + width / 2, 10),
                button: 1,
                modifiers: 0,
            });
            assert_ne!(board.sort(), before, "{column:?} header must be pressable");
            assert_eq!(board.sort(), expected, "{column:?} header sorts by its own column");
        }
    }

    /// A header press still reaches the base widget.
    ///
    /// The header branch used to `return` before `self.base.handle_event`, so a header click
    /// emitted no `mouse_down` and never armed the board's own gesture state.
    #[test]
    fn a_header_press_still_reaches_the_base_state() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 320, 240));
        board.set_quotes(alloc::vec![Quote::new("A", 10.0, 10.0)]);
        board.set_sortable_headers(true);
        assert!(!board.base().is_pressed());

        board.handle_event(&Event::MousePress { pos: Point::new(20, 10), button: 1, modifiers: 0 });
        assert!(board.base().is_pressed(), "the base routed the press");
    }

    /// A header click sorts by the column it names.
    ///
    /// Regression: `next_sort_for` fell back to the last-price pair for `High`, `Low` and
    /// `Volume`, so clicking the volume header ordered the rows by price while reporting a
    /// price sort.
    #[test]
    fn header_clicks_sort_by_the_column_they_name() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 320, 240));
        let quote = |symbol: &str, name: &str, last: f64, high: f64, low: f64, volume: f64| {
            let mut quote = Quote::new(symbol, last, last);
            quote.name = alloc::string::String::from(name);
            quote.high = high;
            quote.low = low;
            quote.volume = volume;
            quote
        };
        board.set_quotes(alloc::vec![
            quote("A", "Zulu", 10.0, 30.0, 5.0, 100.0),
            quote("B", "Alpha", 20.0, 25.0, 4.0, 300.0),
            quote("C", "Mike", 30.0, 20.0, 3.0, 200.0),
        ]);
        board.set_sortable_headers(true);
        // A single visible column spans the board, so a press near the left edge is on its
        // header whatever the measurement model says its exact width is.
        board.set_columns(alloc::vec![QuoteColumn::High]);
        board.handle_event(&Event::MousePress { pos: Point::new(20, 10), button: 1, modifiers: 0 });
        assert_eq!(board.sort(), QuoteSort::HighDescending);
        let highs: alloc::vec::Vec<f64> = board.quotes().iter().map(|quote| quote.high).collect();
        assert_eq!(highs, alloc::vec![30.0, 25.0, 20.0], "the highest high comes first");

        board.set_columns(alloc::vec![QuoteColumn::Volume]);
        board.handle_event(&Event::MousePress { pos: Point::new(20, 10), button: 1, modifiers: 0 });
        assert_eq!(board.sort(), QuoteSort::VolumeDescending);
        let volumes: alloc::vec::Vec<f64> =
            board.quotes().iter().map(|quote| quote.volume).collect();
        assert_eq!(volumes, alloc::vec![300.0, 200.0, 100.0], "the largest volume comes first");

        // `Name` orders by the display name, not by the symbol (which would be A, B, C).
        board.set_columns(alloc::vec![QuoteColumn::Name]);
        board.handle_event(&Event::MousePress { pos: Point::new(20, 10), button: 1, modifiers: 0 });
        assert_eq!(board.sort(), QuoteSort::NameAscending);
        let names: alloc::vec::Vec<&str> =
            board.quotes().iter().map(|quote| quote.name.as_str()).collect();
        assert_eq!(names, alloc::vec!["Alpha", "Mike", "Zulu"]);

        board.handle_event(&Event::MousePress { pos: Point::new(20, 10), button: 1, modifiers: 0 });
        assert_eq!(board.sort(), QuoteSort::NameDescending);
        let names: alloc::vec::Vec<&str> =
            board.quotes().iter().map(|quote| quote.name.as_str()).collect();
        assert_eq!(names, alloc::vec!["Zulu", "Mike", "Alpha"]);
    }

    /// Sorting by name falls back to the symbol when the feed supplied no name.
    #[test]
    fn sorting_by_name_uses_the_symbol_for_unnamed_rows() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 480, 240));
        let mut alpha = Quote::new("AAA", 10.0, 10.0);
        alpha.name = alloc::string::String::from("Zeta");
        // The other two rows have no display name (`Quote::new` leaves it empty).
        board.set_quotes(alloc::vec![
            alpha,
            Quote::new("BBB", 20.0, 20.0),
            Quote::new("CCC", 30.0, 30.0)
        ]);
        board.set_sort(QuoteSort::NameAscending);
        let keys: alloc::vec::Vec<&str> = board.quotes().iter().map(name_key).collect();
        assert_eq!(keys, alloc::vec!["BBB", "CCC", "Zeta"], "an unnamed row sorts by its symbol");
    }

    /// Every path that removes a hover reports the symbol it left.
    ///
    /// `quote_unhovered` is the only notification for a pointer exit: the board publishes no
    /// hover property, so without it a host could not clear a tooltip on leave, on a scroll
    /// that moves the row away, or on a replacement list that no longer holds the row.
    #[test]
    fn hover_exits_are_published_on_quote_unhovered() {
        use rust_widgets::widget::Widget as _;
        let mut board = QuoteBoard::new(Rect::new(0, 0, 240, 120));
        board.set_quotes(fixtures::sample_quotes(20));
        let seen = Arc::new(std::sync::Mutex::new(alloc::vec::Vec::<String>::new()));
        let sink = Arc::clone(&seen);
        board.quote_unhovered.connect(move |symbol| sink.lock().unwrap().push((*symbol).clone()));
        assert!(
            board.event_signal_dyn("quote_unhovered").is_some(),
            "the published event must resolve to the control's own signal"
        );

        let first_row = board.first_row_y();
        // 1. Leaving the board.
        board.handle_event(&Event::MouseMove { pos: Point::new(100, first_row + 1) });
        board.handle_event(&Event::MouseLeave { pos: Point::new(0, 0) });

        // 2. Scrolling the window out from under the pointer.
        board.handle_event(&Event::MouseMove { pos: Point::new(100, first_row + 22 + 1) });
        board.set_scroll_offset(5);

        // 3. A replacement list that no longer holds the hovered index.
        board.set_scroll_offset(0);
        board.handle_event(&Event::MouseMove { pos: Point::new(100, first_row + 22 + 1) });
        board.set_quotes(fixtures::sample_quotes(1));

        assert_eq!(
            *seen.lock().unwrap(),
            alloc::vec![String::from("SYM0"), String::from("SYM1"), String::from("SYM1")],
            "each exit reports the symbol the pointer actually left"
        );
    }

    /// Scrolling moves the rows out from under the pointer, so the hover is dropped.
    ///
    /// Regression: `set_scroll_offset` kept `hovered`, leaving a highlight on a row that had
    /// moved away from the pointer (the order-book ladder already cleared its hover here).
    #[test]
    fn scrolling_drops_the_hover_that_the_window_moved_away_from() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 240, 120));
        board.set_quotes(fixtures::sample_quotes(20));
        let first_row = board.first_row_y();
        board.handle_event(&Event::MouseMove { pos: Point::new(100, first_row + 1) });
        assert_eq!(board.hovered_index(), Some(0));

        board.set_scroll_offset(5);
        assert_eq!(board.hovered_index(), None, "the pointer no longer names a visible row");
    }

    /// Arrow keys, Home/End and Enter navigate and activate the selected quote.
    #[test]
    fn keyboard_navigation_selects_and_activates_rows() {
        use rust_widgets::event::{key_codes, FocusReason};

        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(fixtures::sample_quotes(4));

        // An unfocused board must not consume navigation keys meant for another control.
        board.handle_event(&Event::key_press(key_codes::DOWN, 0));
        assert_eq!(board.selected_index(), None, "an unfocused board ignores arrows");

        board.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        board.handle_event(&Event::key_press(key_codes::DOWN, 0));
        assert_eq!(board.selected_index(), Some(0), "down from no selection picks row 0");
        board.handle_event(&Event::key_press(key_codes::DOWN, 0));
        assert_eq!(board.selected_index(), Some(1));
        board.handle_event(&Event::key_press(key_codes::UP, 0));
        assert_eq!(board.selected_index(), Some(0));
        board.handle_event(&Event::key_press(key_codes::UP, 0));
        assert_eq!(board.selected_index(), Some(0), "up clamps at the first row");
        board.handle_event(&Event::key_press(key_codes::END, 0));
        assert_eq!(board.selected_index(), Some(3));
        board.handle_event(&Event::key_press(key_codes::DOWN, 0));
        assert_eq!(board.selected_index(), Some(3), "down clamps at the last row");
        board.handle_event(&Event::key_press(key_codes::HOME, 0));
        assert_eq!(board.selected_index(), Some(0));

        let clicks = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&clicks);
        board.quote_clicked.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        board.handle_event(&Event::key_press(key_codes::ENTER, 0));
        assert_eq!(clicks.load(Ordering::SeqCst), 1, "Enter activates the selected quote");
        assert_eq!(board.selected_symbol(), Some("SYM0"));
    }

    /// Selecting a row emits its symbol, and selecting again does nothing.
    #[test]
    fn selection_emits_and_is_idempotent() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(fixtures::sample_quotes(4));
        let count = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&count);
        board.selection_changed.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        board.select(Some(1));
        assert_eq!(count.load(Ordering::SeqCst), 1, "a real move emits once");
        assert_eq!(board.selected_symbol(), Some("SYM1"));
        board.select(Some(1));
        assert_eq!(count.load(Ordering::SeqCst), 1, "re-selecting the same row is a no-op");
        board.select(None);
        assert_eq!(count.load(Ordering::SeqCst), 2, "clearing emits");
        assert_eq!(board.selected_symbol(), None);
    }

    /// A four-letter ticker keeps its whole column at the census width.
    ///
    /// # The defect this pins
    ///
    /// The columns were `width / count` wide: five 48 px slots on the 240 px census board.
    /// Each cell reserved 8 px on both sides, so a symbol had 32 px of text room and `MSFT`
    /// (40 px) elided to `MS…` while the numeric column beside it kept empty room. The
    /// ranges now come from what each column's heading and values measure, and a narrow
    /// board halves the inset, so the symbol column is at least as wide as its widest ticker.
    #[test]
    fn a_four_letter_symbol_keeps_its_whole_column_at_the_census_width() {
        // Holds the theme guard: `column_ranges` reads the resolved font.
        let _theme_guard = rust_widgets::style::theme_test_guard();
        let mut board = QuoteBoard::new(rust_widgets::widget::census::CENSUS_RECT);
        let mut quote = Quote::new("MSFT", 412.8, 416.1);
        quote.volume = 21_400_000.0;
        board.set_quotes(alloc::vec![quote]);

        let style = board.style().clone();
        let font = role_font(&style, BODY_FONT_SIZE);
        let inset = board.cell_inset();
        let ranges = board.column_ranges();
        let (_, symbol_width) = ranges[0];
        let needed = measure_body_text("MSFT", &font) as i32 + inset * 2;
        assert!(
            symbol_width >= needed,
            "the symbol column is {symbol_width} px but `MSFT` plus its insets needs {needed}"
        );
        // And the split still tiles the control exactly.
        let total: i32 = ranges.iter().map(|(_, width)| *width).sum();
        assert_eq!(total, rust_widgets::widget::census::CENSUS_RECT.width as i32);
    }

    /// An out-of-range selection clears rather than pointing at nothing.
    #[test]
    fn an_out_of_range_selection_clears() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(fixtures::sample_quotes(3));
        board.select(Some(99));
        assert_eq!(board.selected_index(), None, "there is no row 99 to select");
    }

    /// An empty board draws without panicking.
    #[test]
    fn an_empty_board_draws_without_panicking() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 480, 240));
        let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
            rust_widgets::core::Size::new(480, 240),
            1.0,
        );
        let mut context = RenderContext::new(&mut backend);
        board.draw(&mut context);
    }

    /// A board with columns but no quotes draws a **`No data` message** over the empty body.
    ///
    /// BLUE23 §4.6 (BLUE21 D5). Before this, the header drew and the body was empty: a reader saw
    /// a labelled grid of nothing, which reads as a rendering failure rather than as "no data
    /// yet".
    ///
    /// # Why the assertion is on the body's y-band, not on the total ink
    ///
    /// The header is deliberately kept (it is what gives the missing rows their meaning), so
    /// "some text was drawn" is already true on the broken version — measured: a mutation that
    /// deletes the message still passed a total-ink assertion. Isolating by y is what makes the
    /// check about the *body*: the message is centred in the region below the header, while the
    /// header's own labels sit inside the first row band.
    #[test]
    fn an_empty_board_draws_the_no_data_message() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 480, 240));
        let empty_svg =
            rust_widgets::widget::svg::render_widget_to_svg(&mut board, Rect::new(0, 0, 480, 240));
        // The header occupies row 0; anything at or below the second row is body ink.
        let header_height = board.row_height();
        let body_runs = rust_widgets::widget::svg::text_ink_boxes(&empty_svg)
            .into_iter()
            .filter(|(_, top, _, _)| *top >= header_height)
            .count();
        assert!(
            body_runs > 0,
            "the empty body must say so rather than showing a header over nothing: \
             {body_runs} body text runs, header height {header_height}"
        );

        // And a populated board puts *rows* there instead, so the two states are distinguishable.
        let mut filled = QuoteBoard::new(Rect::new(0, 0, 480, 240));
        filled.set_quotes(fixtures::sample_quotes(8));
        let filled_svg =
            rust_widgets::widget::svg::render_widget_to_svg(&mut filled, Rect::new(0, 0, 480, 240));
        let filled_runs = rust_widgets::widget::svg::text_ink_boxes(&filled_svg)
            .into_iter()
            .filter(|(_, top, _, _)| *top >= header_height)
            .count();
        assert!(
            filled_runs > body_runs,
            "eight quotes must draw more body runs ({filled_runs}) than the message ({body_runs})"
        );
    }

    /// A board with every column selected draws without panicking.
    ///
    /// The column widths are a division of the pane by the column count, so this is the
    /// narrowest-column case.
    #[test]
    fn every_column_draws() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(fixtures::sample_quotes(4));
        board.set_columns(alloc::vec![
            QuoteColumn::Symbol,
            QuoteColumn::Name,
            QuoteColumn::Last,
            QuoteColumn::Change,
            QuoteColumn::ChangePercent,
            QuoteColumn::High,
            QuoteColumn::Low,
            QuoteColumn::Volume,
        ]);
        let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
            rust_widgets::core::Size::new(640, 240),
            1.0,
        );
        let mut context = RenderContext::new(&mut backend);
        board.draw(&mut context);
    }

    /// A heading is placed on the advance model the board draws with, so its origin is the
    /// one the renderer will paint from.
    ///
    /// # The defect this pins
    ///
    /// A heading is one string drawn at one origin, so "where it starts" and "how wide it
    /// is" describe the same object. The board nevertheless computed both, and computed them
    /// from two different facts: the origin came from `estimate_width` (7 px per character)
    /// **subtracted** from `start + 8`, and the glyphs were then painted **left-aligned**
    /// from that origin. The subtraction is what a *right*-aligned label needs. Nothing was
    /// right-aligned, so the subtraction moved every heading a whole heading-width to the
    /// left, and the trailing clamp — which floored at the **control's** left edge rather
    /// than the column's — hid the worst case by pinning `"Symbol"` to x=0, where it ran
    /// into the pane's own frame.
    ///
    /// # Why the assertion names the advance model
    ///
    /// Measured with the board's own `Sans`-11 model, every heading here is within 2 px of
    /// the 7 px-per-character guess (checked below), so replacing the guess with a
    /// measurement on its own moves almost nothing — that is *not* what was wrong, and a
    /// test asserting "the guess is too small" would be pinning a fact that is not a defect.
    /// What was wrong is that the origin was derived as though the label were right-aligned.
    /// The assertion therefore names the *width* the placement must use: the renderer's own
    /// `estimate_text_width`, which is what makes `start + 8` an origin rather than a
    /// right edge. An assertion on the drawn pixel would move with any column-geometry
    /// change; this one fails only if the two facts are re-merged.
    #[test]
    fn a_heading_is_placed_with_the_advance_model_it_is_drawn_with() {
        let font = Font::simple("Sans", BODY_FONT_SIZE);
        for title in ["Symbol", "Name", "Last", "Change", "Chg%", "High", "Low", "Volume"] {
            let measured = measure_body_text(title, &font);
            assert_eq!(
                measured,
                rust_widgets::widget::metrics::estimate_text_width(title, &font, 1.0),
                "the heading {title:?} must be measured with the renderer's own advance model"
            );
            assert!(measured > 0, "the heading {title:?} must have a positive width");
        }
        // The 7 px-per-character guess this replaced was **not** the main error: at this font
        // size it happened to be within 2 px of the honest measurement for every heading the
        // board ships. It is still the wrong ruler to keep — it charges an em per cluster, so
        // a narrow glyph and a CJK scalar get the same width — but recording the size of the
        // error here keeps the next reader from mistaking the guess for the root cause and
        // "fixing" only the arithmetic, which would have moved four pixels and left the
        // headings where they were.
        //
        // # Why this no longer asserts "within 2 px"
        //
        // That tolerance held while `estimate_text_width` used the flat model — the guess and
        // the measurement were the *same* arithmetic, so of course they agreed. Now that the
        // measurement reads the real face's advances, they legitimately differ (`"Symbol"` is
        // 39 px, the guess is 42), which is exactly the divergence this comment predicted: the
        // guess is a second, separate ruler. Asserting the tolerance would now forbid the
        // honest measurement.
        //
        // The property worth pinning is the one that motivated the replacement: the guess
        // charges the **same** width to a narrow glyph and a wide one, the real measurement
        // does not. Keep that as the evidence that the two are different rulers.
        let narrow = measure_body_text("i", &font);
        let wide = measure_body_text("W", &font);
        assert!(
            wide > narrow,
            "a proportional face must advance `W` past `i` ({wide} vs {narrow}); a flat \
             per-character guess cannot express this"
        );
    }

    /// A heading starts at its column's left inset, not a heading-width to the left of it.
    ///
    /// This is the visible half of the defect, and it is asserted at the *narrowest* geometry
    /// the board can be built at — the one in `snapshots/svg/quote_board.svg`, whose columns
    /// are 60 px wide. At a comfortable column width the clamp hides the error by pushing the
    /// heading to the column's left edge, which is only 8 px from the correct answer; the
    /// defect and the clamp are 8 px apart there and a passing assertion proves little. At
    /// 60 px the same defect is visible as "the heading ran into the pane's frame".
    ///
    /// # Why this calls `heading_origin` rather than re-stating the formula
    ///
    /// The first version of this test re-stated `(start + 8).min(..).max(..)` inline. It
    /// passed with the defect re-injected into `draw`, because it was asserting against its
    /// own copy of the formula and never touched the shipped one. Calling the function the
    /// control calls is what makes the assertion load-bearing.
    #[test]
    fn a_heading_starts_at_its_columns_inset() {
        let font = Font::simple("Sans", BODY_FONT_SIZE);
        for title in ["Symbol", "Name", "Last", "Change", "Chg%", "High", "Low", "Volume"] {
            let title_width = measure_body_text(title, &font) as i32;
            // A column is `width` px starting at `start`.
            for (start, width) in [(0, 60), (60, 60), (120, 60), (180, 60), (0, 48), (0, 80)] {
                let label_x = heading_origin(start, width, title, &font);
                assert!(
                    label_x >= start,
                    "the heading {title:?} starts at {label_x}, left of its column at {start}"
                );
                assert!(
                    label_x + title_width <= start + width,
                    "the heading {title:?} ends at {}, past its column's right edge {} \
                     (it starts at {label_x} and measures {title_width})",
                    label_x + title_width,
                    start + width
                );
                // The inset is the point: a heading that fits sits on it. The old form could
                // not reach it, because it subtracted the heading's width from the inset.
                if title_width + 16 <= width {
                    assert_eq!(
                        label_x,
                        start + 8,
                        "the heading {title:?} fits {width} px and must start at its inset"
                    );
                }
            }
        }
    }

    /// The shipped placement keeps `"Symbol"` inside its own 48 px column.
    ///
    /// The concrete case from `snapshots/svg/quote_board.svg`, whose board is the census
    /// rectangle and ships the **five** default columns — so every column is 48 px and the
    /// first one holds `"Symbol"`, which measures 40 px. The heading cannot have an 8 px
    /// inset there and still fit; the assertion is that it nevertheless stays in its own
    /// column rather than being pushed to the pane's edge, and never crosses into the next
    /// column, which is what the old form did for `Change` and `Volume`.
    #[test]
    fn the_first_heading_stays_inside_a_narrow_first_column() {
        let font = Font::simple("Sans", BODY_FONT_SIZE);
        let title = QuoteColumn::Symbol.title();
        let label_x = heading_origin(0, 48, title, &font);
        let title_width = measure_body_text(title, &font) as i32;
        assert!(label_x >= 0, "'Symbol' must not start left of its column, got {label_x}");
        assert!(
            title_width + 2 * 8 > 48,
            "this case is only interesting while the heading cannot hold both insets: \
             '{title}' measures {title_width} in a 48 px column"
        );
        assert!(
            label_x + title_width <= 48,
            "'Symbol' ends at {} in a 48 px column (starts at {label_x}, measures {title_width})",
            label_x + title_width
        );
    }

    /// No heading is ever drawn outside the column it names.
    ///
    /// This is the property that the old form broke on the census geometry: `Change` and
    /// `Volume` were placed over the column to their left, because their origin was derived
    /// from a width that a previous, narrower heading had contributed to.
    ///
    /// The width asserted against is the width the board will **paint**, which is why this
    /// goes through `heading_fits` rather than assuming the nominal measurement: a column too
    /// narrow for its heading at all is truncated to an ellipsis, and asserting the nominal
    /// width there would be asserting a number the board never draws.
    #[test]
    fn no_heading_escapes_its_own_column() {
        let font = Font::simple("Sans", BODY_FONT_SIZE);
        // The census board: 240 px, five default columns, so 48 px each — plus widths a host
        // could set, including two no heading can fit into.
        for (start, width) in [(0, 48), (48, 48), (96, 48), (144, 48), (192, 48), (0, 30), (0, 200)]
        {
            for column in [
                QuoteColumn::Symbol,
                QuoteColumn::Name,
                QuoteColumn::Last,
                QuoteColumn::Change,
                QuoteColumn::ChangePercent,
                QuoteColumn::High,
                QuoteColumn::Low,
                QuoteColumn::Volume,
            ] {
                let title = column.title();
                let label_x = heading_origin(start, width, title, &font);
                assert!(
                    label_x >= start,
                    "{title:?} starts at {label_x}, left of its column at {start}"
                );
                // What the board paints: the measured heading when it fits, otherwise the
                // fitted (truncated) string, which is never wider than the column.
                let painted = if heading_fits(width, title, &font) {
                    measure_body_text(title, &font) as i32
                } else {
                    // `draw_text_fitted` fits inside `width` less one inset at each end.
                    (width - 16).max(0)
                };
                assert!(
                    label_x + painted <= start + width,
                    "{title:?} ends at {} past its column's right edge {} (starts at {label_x}, \
                     paints {painted} px of a {width} px column)",
                    label_x + painted,
                    start + width
                );
            }
        }
    }

    /// A malformed quote draws without panicking.
    #[test]
    fn a_malformed_quote_draws_without_panicking() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 480, 240));
        let mut quote = Quote::new("BAD", f64::NAN, 0.0);
        quote.high = f64::INFINITY;
        quote.low = f64::NEG_INFINITY;
        quote.volume = f64::NAN;
        board.set_quotes(alloc::vec![quote]);
        let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
            rust_widgets::core::Size::new(480, 240),
            1.0,
        );
        let mut context = RenderContext::new(&mut backend);
        board.draw(&mut context);
    }

    /// Colours are stored and returned.
    #[test]
    fn colours_round_trip() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 480, 240));
        let (up, down) = board.colors();
        assert_ne!(up, down);
        board.set_colors(
            rust_widgets::core::Color::rgb(1, 2, 3),
            rust_widgets::core::Color::rgb(4, 5, 6),
        );
        assert_eq!(
            board.colors(),
            (rust_widgets::core::Color::rgb(1, 2, 3), rust_widgets::core::Color::rgb(4, 5, 6))
        );
    }

    /// Clicking a row emits its symbol and selects it.
    #[test]
    fn clicking_a_row_emits_and_selects() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(fixtures::sample_quotes(5));
        let count = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&count);
        board.quote_clicked.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        board.handle_event(&rust_widgets::event::Event::MousePress {
            pos: rust_widgets::core::Point { x: 100, y: 40 },
            button: 0,
            modifiers: 0,
        });
        assert_eq!(count.load(Ordering::SeqCst), 1, "a press on a row emits its symbol");
        assert!(board.selected_index().is_some(), "and selects it");
    }
    /// Hover never resolves outside the board's own rectangle.
    ///
    /// The sibling `TreeTable::row_at` checks both edges; this one checked neither the top nor
    /// the bottom. Today the data bound makes a below-the-board pointer resolve to `None`
    /// anyway, so this pins the property rather than a live misbehaviour.
    #[test]
    fn quote_board_hover_is_bounded_by_the_geometry() {
        let geometry = Rect::new(0, 20, 400, 120);
        let hover_at = |y: i32| {
            let mut board = QuoteBoard::new(geometry);
            board.set_quotes(fixtures::sample_quotes(3));
            board.handle_event(&Event::MouseMove { pos: Point::new(150, y) });
            board.hovered_index()
        };

        assert_eq!(hover_at(19), None, "above the widget");
        assert_eq!(hover_at(140), None, "the bottom edge is outside");
        assert_eq!(hover_at(500), None, "far below the widget");
    }

    /// The band below the last painted row names no row.
    ///
    /// `row_at` bounded only by the data: a board whose height is not a whole number of rows has
    /// a leftover band that resolved to the next row, which the painter never draws.
    #[test]
    fn the_unpainted_band_below_the_last_row_names_no_row() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 240, 100));
        board.set_quotes(fixtures::sample_quotes(20));
        assert_eq!(board.visible_row_count(), 3);

        let first_row = board.first_row_y();
        assert_eq!(board.row_at(first_row + 2 * 22 + 1), Some(2));
        assert_eq!(board.row_at(first_row + 3 * 22 + 1), None, "row 3 is past the painted window");
    }

    /// A reorder keeps the hover on the instrument the pointer is over.
    ///
    /// `set_sort` permuted the rows while `hovered` kept its index, so the highlight named a
    /// different instrument and the next exit reported a symbol that was never hovered.
    #[test]
    fn a_reorder_keeps_the_hover_on_the_same_instrument() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 320, 200));
        board.set_quotes(vec![Quote::new("AAA", 10.0, 9.0), Quote::new("BBB", 20.0, 21.0)]);
        let first_row = board.first_row_y();
        board.handle_event(&Event::MouseMove { pos: Point::new(100, first_row + 1) });
        assert_eq!(board.hovered_index(), Some(0));

        board.set_sort(QuoteSort::SymbolDescending);
        assert_eq!(board.quotes()[0].symbol, "BBB", "the order really changed");
        assert_eq!(board.hovered_index(), Some(1), "the hover follows AAA to its new index");
    }

    /// An RTL page mirrors the column run, and the header hit test moves with it (W5-15).
    ///
    /// Both the paint and `sort_header_at` read `column_ranges`, so the reflection lives there
    /// and this asserts the one derivation they share rather than each call site.
    #[test]
    fn rtl_mirrors_the_column_run_and_its_header_hit_test() {
        let geometry = Rect::new(0, 0, 320, 120);
        let mut board = QuoteBoard::new(geometry);
        board.set_quotes(fixtures::sample_quotes(3));
        board.set_sortable_headers(true);

        let ltr = board.column_ranges();
        assert_eq!(ltr.first().map(|(x, _)| *x), Some(geometry.x), "LTR starts at the left edge");
        let widths: Vec<i32> = ltr.iter().map(|(_, width)| *width).collect();

        let previous = rust_widgets::core::default_text_direction();
        rust_widgets::core::set_default_text_direction(
            rust_widgets::core::TextDirection::RightToLeft,
        );
        let rtl = board.column_ranges();
        // Column 0 is where a right-to-left reader starts, so it is anchored to the right edge
        // and the last column ends at the pane's left edge.
        assert_eq!(
            rtl.first().map(|(x, _)| *x),
            Some(geometry.x + geometry.width as i32 - ltr[0].1),
            "column 0 must be anchored at the right edge"
        );
        assert_eq!(rtl.last().map(|(x, _)| *x), Some(geometry.x));
        assert_eq!(
            rtl.iter().map(|(_, width)| *width).collect::<Vec<i32>>(),
            widths,
            "a mirror keeps every width, so the run still tiles the pane"
        );

        // A press on the rightmost heading now sorts column 0, because the hit test reads the
        // same bands the paint does.
        assert!(board.sort_header_at(Point::new(geometry.x + geometry.width as i32 - 2, 5)));
        assert_eq!(board.sort(), QuoteSort::SymbolAscending);

        rust_widgets::core::set_default_text_direction(previous);
    }

    /// A touch tap selects a quote row and sorts a header column.
    #[cfg(feature = "touch")]
    #[test]
    fn touch_tap_sorts_a_header_and_selects_a_row() {
        let mut board = QuoteBoard::new(Rect::new(0, 0, 640, 240));
        board.set_quotes(fixtures::sample_quotes(5));
        board.set_sortable_headers(true);
        let count = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&count);
        board.quote_clicked.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        let first_row = board.first_row_y();
        board.handle_event(&Event::tap(100, first_row + 1));
        assert_eq!(count.load(Ordering::SeqCst), 1, "a tap on a row emits its symbol");
        assert_eq!(board.selected_index(), Some(0), "and selects it");

        board.set_columns(alloc::vec![QuoteColumn::Symbol]);
        let before = board.sort();
        board.handle_event(&Event::tap(20, 10));
        assert_ne!(board.sort(), before, "a tap on a header sorts its column");
    }
}
