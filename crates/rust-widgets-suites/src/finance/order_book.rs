// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The order book ladder — asks above, bids below, best prices at the middle.
//!
//! # What a reader does with it
//!
//! Reads toward the centre rule. By default the asks stack above the rule with the
//! lowest (best) ask in the bottom ask row, and the bids stack below it with the
//! highest (best) bid in the top bid row; [`OrderBookWidget::set_side_order`] mirrors
//! that for terminals that stack bids on top. The two rows adjacent to the rule are the spread; the size
//! sitting at each level says how much would have to trade to move the price past it.
//! A ladder is therefore read row by row, which is why the levels are drawn in a fixed
//! row order rather than scaled to their prices: the interesting comparison is between
//! adjacent rows, and a price-proportional layout compresses exactly where the rows are
//! interesting.
//!
//! # Why the size bars are anchored to the outer edge
//!
//! Bids grow leftward from the centre spine and asks grow rightward. That way the
//! visual length of a bar is its size, both sides share one scale, and the spine itself
//! marks the price of the best bid and offer. Anchoring both to the left instead would
//! make the two sides look like one series.

use alloc::vec::Vec;
use core::fmt::Write as _;

use crate::finance::layout::PlotArea;
use crate::finance::types::{
    book_levels_from_records, book_levels_to_records, BookLevel, OrderBook,
};
use crate::finance::volume_chart::draw_empty_pane;
use rust_widgets::core::{Color, HorizontalAlignment, Point, Rect};
use rust_widgets::render::RenderContext;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::metrics::role_font;
use rust_widgets::widget::view_widgets::rtl_columns::{is_rtl, leading_alignment, mirror_span};
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// Which ladder a level belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookSide {
    /// The bid ladder, highest price first.
    Bid,
    /// The ask ladder, lowest price first.
    Ask,
}

/// Which ladder is drawn above the spread rule.
///
/// Venues differ on whether the sell side sits above the buy side, so the order is
/// a display choice rather than part of the data model. The default keeps asks above
/// bids, which is the layout the widget has always drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BookSideOrder {
    /// Asks above the rule, bids below it.
    #[default]
    AsksAbove,
    /// Bids above the rule, asks below it.
    BidsAbove,
}

/// How many levels of each side the ladder shows.
///
/// Five is the depth Chinese and most European venues publish; ten is the common
/// Western default. The default here is five because it is the tighter reading and a
/// caller wanting more asks for it explicitly.
pub const DEFAULT_BOOK_DEPTH: usize = 5;

/// The order book control.
pub struct OrderBookWidget {
    base: BaseWidget,
    book: OrderBook,
    depth: usize,
    /// How many price decimals to draw. `None` infers them from the book.
    decimals: Option<usize>,
    bid_color: Color,
    ask_color: Color,
    hovered: Option<(BookSide, usize)>,
    /// Remaining flash alpha per level index, one entry per side. Zero means "no flash".
    ///
    /// An indexed collection rather than a list of `(side, index, alpha)` rows: `draw` asks
    /// "does this row flash?" once per level, and searching a list made that a linear scan
    /// per row. An index is O(1) and still carries the per-row alpha `tick` fades.
    flash_bid: Vec<u8>,
    flash_ask: Vec<u8>,
    /// Running quantity total from the touch outward, one entry per displayed level of each side.
    ///
    /// Rebuilt when the book or the depth changes rather than once per frame; the ladder is
    /// redrawn far more often than it is fed.
    cumulative_bid: Vec<f64>,
    cumulative_ask: Vec<f64>,
    /// The largest cumulative total across both sides, used to scale cumulative bars.
    cumulative_max: f64,
    /// Whether size bars show cumulative depth rather than the level's own quantity.
    cumulative_depth: bool,
    /// Which ladder is drawn above the spread rule.
    side_order: BookSideOrder,
    /// How many levels the visible window is scrolled past, from the touch outward.
    ///
    /// A book deeper than the pane used to be unreachable: `set_depth` truncated it and the
    /// rest was simply not drawn. The offset is shared by both ladders so they stay aligned
    /// across the spread rule (FIN-06).
    scroll_offset: usize,
    /// Bumped whenever the book, the visible depth or the resolved precision changes.
    data_generation: u64,
    /// `(generation, decimals, max level quantity)` for the current book.
    ///
    /// `decimals` is inferred from the visible window (a scrolled-to ticker's levels may
    /// print at their own precision), while `max` is the largest level quantity in the
    /// **whole** book: the size bars keep one scale as the ladder scrolls, so a bar's length
    /// is comparable across windows instead of rescaling each time. Both are read on every
    /// frame, and the generation is what makes the cache a cache and not a stale guess
    /// (J-P15).
    facts_cache: core::cell::Cell<Option<(u64, usize, f64)>>,
    /// Emitted with the side and the level index when a row is clicked.
    pub level_clicked: rust_widgets::signal::Signal1<(BookSide, usize)>,
    /// Emitted as the pointer moves onto a row.
    pub level_hovered: rust_widgets::signal::Signal1<(BookSide, usize)>,
    /// Emitted with the pointer leaves a row.
    pub level_unhovered: rust_widgets::signal::Signal1<(BookSide, usize)>,
}

impl OrderBookWidget {
    /// Creates an empty ladder.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::OrderBook, geometry, "OrderBook"),
            book: OrderBook::new(),
            depth: DEFAULT_BOOK_DEPTH,
            decimals: None,
            bid_color: Color::rgb(38, 166, 91),
            ask_color: Color::rgb(220, 68, 70),
            hovered: None,
            flash_bid: Vec::new(),
            flash_ask: Vec::new(),
            cumulative_bid: Vec::new(),
            cumulative_ask: Vec::new(),
            cumulative_max: 0.0,
            cumulative_depth: false,
            side_order: BookSideOrder::default(),
            scroll_offset: 0,
            data_generation: 0,
            facts_cache: core::cell::Cell::new(None),
            level_clicked: rust_widgets::signal::Signal1::new(),
            level_hovered: rust_widgets::signal::Signal1::new(),
            level_unhovered: rust_widgets::signal::Signal1::new(),
        }
    }

    /// The book being displayed.
    pub fn book(&self) -> &OrderBook {
        &self.book
    }

    /// Replaces the book and requests a repaint.
    ///
    /// The hovered row is re-validated rather than kept: a level index that existed in
    /// the previous book may be past the end of the new one, and a hover highlight on a
    /// row that is not there would point at nothing.
    pub fn set_book(&mut self, book: OrderBook) {
        // Rows whose size changed flash, so an update is visible without the caller diffing
        // two books itself. The comparison is per side and index against the whole side, not
        // the visible window: the window moves when the ladder is scrolled, and a flash must
        // stay attached to the level it describes.
        self.flash_bid.clear();
        self.flash_ask.clear();
        for side in [BookSide::Bid, BookSide::Ask] {
            let before = match side {
                BookSide::Bid => self.book.bids(),
                BookSide::Ask => self.book.asks(),
            };
            let after = match side {
                BookSide::Bid => book.bids(),
                BookSide::Ask => book.asks(),
            };
            let flashes = match side {
                BookSide::Bid => &mut self.flash_bid,
                BookSide::Ask => &mut self.flash_ask,
            };
            flashes.resize(after.len(), 0);
            for index in 0..after.len().min(before.len()) {
                if (before[index].quantity - after[index].quantity).abs() > f64::EPSILON {
                    flashes[index] = 255;
                }
            }
        }
        self.book = book;
        self.data_generation = self.data_generation.wrapping_add(1);
        self.clamp_scroll();
        self.rebuild_cumulative();
        self.revalidate_hover();
        self.base.request_redraw();
    }

    /// Applies one bid level edit, returning whether the ladder changed.
    ///
    /// The high-frequency counterpart of [`Self::set_book`]: a book tick usually changes one
    /// price, and rebuilding the whole ladder for it would copy every untouched level. A zero or
    /// non-finite quantity removes the level; a positive one updates or inserts it.
    pub fn apply_bid_level(&mut self, price: f64, quantity: f64) -> bool {
        self.apply_level(BookSide::Bid, price, quantity)
    }

    /// Applies one ask level edit, returning whether the ladder changed.
    pub fn apply_ask_level(&mut self, price: f64, quantity: f64) -> bool {
        self.apply_level(BookSide::Ask, price, quantity)
    }

    /// Applies one level edit and refreshes the derived tables around it.
    fn apply_level(&mut self, side: BookSide, price: f64, quantity: f64) -> bool {
        let changed = match side {
            BookSide::Bid => self.book.apply_bid_level(price, quantity),
            BookSide::Ask => self.book.apply_ask_level(price, quantity),
        };
        if !changed {
            return false;
        }
        self.data_generation = self.data_generation.wrapping_add(1);
        self.clamp_scroll();
        self.rebuild_cumulative();
        let levels = match side {
            BookSide::Bid => self.book.bids(),
            BookSide::Ask => self.book.asks(),
        };
        let changed_index = levels.iter().position(|level| level.price == price);
        let level_count = levels.len();
        let flashes = match side {
            BookSide::Bid => &mut self.flash_bid,
            BookSide::Ask => &mut self.flash_ask,
        };
        // A same-length update keeps the other rows' fading flashes; only an insert/remove shifts
        // the indices enough to invalidate them.
        if flashes.len() != level_count {
            flashes.clear();
            flashes.resize(level_count, 0);
        }
        if let Some(index) = changed_index {
            flashes[index] = 255;
        }
        self.revalidate_hover();
        self.base.request_redraw();
        true
    }

    /// Which ladder is drawn above the spread rule.
    pub fn side_order(&self) -> BookSideOrder {
        self.side_order
    }

    /// Sets which ladder is drawn above the spread rule.
    ///
    /// The best price of each block always sits against the rule, so swapping the blocks
    /// only changes which side a reader looks up for bids; it does not reorder either
    /// ladder's own levels.
    pub fn set_side_order(&mut self, order: BookSideOrder) {
        if self.side_order == order {
            return;
        }
        self.side_order = order;
        self.base.request_redraw();
    }

    /// How many levels per side are shown.
    pub fn depth(&self) -> usize {
        self.depth
    }

    /// Makes the size bars show cumulative depth rather than each level's own quantity.
    pub fn set_cumulative_depth(&mut self, cumulative: bool) {
        if self.cumulative_depth == cumulative {
            return;
        }
        self.cumulative_depth = cumulative;
        self.base.request_redraw();
    }

    /// Returns whether size bars show cumulative depth.
    pub fn cumulative_depth(&self) -> bool {
        self.cumulative_depth
    }

    /// Returns whether any row is still flashing.
    pub fn is_flashing(&self) -> bool {
        self.flash_bid.iter().any(|alpha| *alpha > 0)
            || self.flash_ask.iter().any(|alpha| *alpha > 0)
    }

    /// Sets how many levels per side to show.
    ///
    /// A stored `0` would mean a ladder that draws nothing, so it is treated as a request
    /// to show nothing and is honoured literally — the caller may genuinely want the pane
    /// blank while it waits for the first snapshot.
    pub fn set_depth(&mut self, depth: usize) {
        if self.depth == depth {
            return;
        }
        self.depth = depth;
        self.data_generation = self.data_generation.wrapping_add(1);
        self.clamp_scroll();
        self.rebuild_cumulative();
        self.revalidate_hover();
        self.base.request_redraw();
    }

    /// The first visible level's absolute index.
    pub fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    /// Scrolls the ladder to start at `offset` levels below the touch.
    ///
    /// The offset is shared by both sides and clamped to the deeper side's range, so the
    /// two ladders always start at the same depth step and the spread rule stays aligned
    /// (FIN-06).
    pub fn set_scroll_offset(&mut self, offset: usize) {
        let deepest = self.book.bids().len().max(self.book.asks().len());
        let max_offset = deepest.saturating_sub(self.depth);
        let offset = offset.min(max_offset);
        if offset == self.scroll_offset {
            return;
        }
        self.scroll_offset = offset;
        // The inferred precision reads the visible levels, so a new window is a new answer.
        self.data_generation = self.data_generation.wrapping_add(1);
        self.rebuild_cumulative();
        // A row that scrolled out of the window keeps its absolute index, but the hovered
        // marker should follow what is on screen; drop it rather than highlight a hidden row.
        self.clear_hover();
        self.base.request_redraw();
    }

    /// Drops the hovered row and reports the exit.
    ///
    /// Every other path that removes a hover emits `level_unhovered`; the scroll and revalidation
    /// paths cleared the field directly, so a host that closes a tooltip on the exit kept it open
    /// against a row that is no longer drawn. The quote board's `clear_hover` is the same rule.
    fn clear_hover(&mut self) {
        if let Some(previous) = self.hovered.take() {
            self.level_unhovered.emit(previous);
            self.base.request_redraw();
        }
    }

    /// Scrolls by `delta` levels.
    pub fn scroll_by(&mut self, delta: isize) {
        let next = (self.scroll_offset as isize + delta).max(0) as usize;
        self.set_scroll_offset(next);
    }

    fn clamp_scroll(&mut self) {
        let deepest = self.book.bids().len().max(self.book.asks().len());
        self.scroll_offset = self.scroll_offset.min(deepest.saturating_sub(self.depth));
    }

    /// Drops a hovered row that the visible window no longer holds.
    ///
    /// Hover, click and flash indices are absolute into the book side, so a hover can stay
    /// in range for the book while a shrunken depth or a moved window has taken its row off
    /// screen. Leaving it set would let `hovered()` and `hovered_summary()` name a row that
    /// is not drawn, and `hover_anchor()` return `None` for a hover that claims to exist.
    fn revalidate_hover(&mut self) {
        let Some((side, index)) = self.hovered else { return };
        let (start, count) = {
            let (start, levels) = self.level_window(side);
            (start, levels.len())
        };
        if index < start || index >= start + count {
            self.clear_hover();
        }
    }

    /// The explicit price precision, if one was set.
    pub fn decimals(&self) -> Option<usize> {
        self.decimals
    }

    /// Sets the price precision, or `None` to infer it from the book.
    ///
    /// Capped at six places, past which the column is wider than the price is meaningful.
    pub fn set_decimals(&mut self, decimals: Option<usize>) {
        let decimals = decimals.map(|value| value.min(6));
        if self.decimals == decimals {
            return;
        }
        self.decimals = decimals;
        // The resolved precision is part of the cached `(generation, decimals, max)` tuple;
        // the cache is keyed by the generation, so a write that changes the precision has
        // to advance it or the ladder keeps drawing the value it inferred before the write.
        self.data_generation = self.data_generation.wrapping_add(1);
        self.base.request_redraw();
    }

    /// The row colours.
    pub fn colors(&self) -> (Color, Color) {
        (self.bid_color, self.ask_color)
    }

    /// Sets the bid and ask row colours.
    pub fn set_colors(&mut self, bid: Color, ask: Color) {
        self.bid_color = bid;
        self.ask_color = ask;
        self.base.request_redraw();
    }

    /// The row under the pointer.
    pub fn hovered(&self) -> Option<(BookSide, usize)> {
        self.hovered
    }

    /// The hovered row's readings, ready for a `ChartTooltip`.
    ///
    /// Price, resting quantity and the cumulative depth at that level, taken from the same
    /// cached arrays the bars are drawn from (COMP-J02 / COMP-J05).
    pub fn hovered_summary(&self) -> Vec<rust_widgets::widget::companions::TooltipLine> {
        use rust_widgets::widget::companions::TooltipLine;
        let Some((side, index)) = self.hovered else { return Vec::new() };
        let (window_start, levels) = self.level_window(side);
        let Some(level) = index.checked_sub(window_start).and_then(|local| levels.get(local))
        else {
            return Vec::new();
        };
        let cumulative = match side {
            BookSide::Bid => self.cumulative_bid.get(index).copied(),
            BookSide::Ask => self.cumulative_ask.get(index).copied(),
        }
        .unwrap_or(0.0);
        let decimals = self.effective_decimals();
        let mut price = alloc::string::String::new();
        write_price(level.price, decimals, &mut price);
        let color = if side == BookSide::Bid { self.bid_color } else { self.ask_color };
        alloc::vec![
            TooltipLine::colored(
                match side {
                    BookSide::Bid => "bid",
                    BookSide::Ask => "ask",
                }
                .to_string(),
                color,
            ),
            TooltipLine::new(price),
            TooltipLine::new(alloc::format!("qty {:.0}", level.quantity)),
            TooltipLine::new(alloc::format!("cum {cumulative:.0}")),
        ]
    }

    /// The hovered row's anchor and suggested tooltip content, for an external read-out.
    ///
    /// The row's centre, computed from the same `side_order`/depth window the painter walks, so
    /// the bubble lands on the row the host is reading (gap 10).
    pub fn hover_anchor(
        &self,
    ) -> Option<(Point, Vec<rust_widgets::widget::companions::TooltipLine>)> {
        let (side, index) = self.hovered?;
        let geometry = self.base.geometry();
        if geometry.width == 0 || geometry.height == 0 {
            return None;
        }
        let upper = self.first_side();
        let (upper_start, upper_levels) = self.level_window(upper);
        let row = if side == upper {
            let offset = index.checked_sub(upper_start)?;
            upper_levels.len().checked_sub(1 + offset)?
        } else {
            let lower = self.second_side();
            let (lower_start, lower_levels) = self.level_window(lower);
            let offset = index.checked_sub(lower_start)?;
            if offset >= lower_levels.len() {
                return None;
            }
            upper_levels.len() + offset
        };
        let row_height = self.row_height();
        let x = geometry.x + geometry.width as i32 / 2;
        let y = geometry.y + row as i32 * row_height + row_height / 2;
        Some((Point::new(x, y), self.hovered_summary()))
    }

    /// The tooltip text for one absolute level index, for region-based hover.
    ///
    /// `TooltipManager` registers text by a key; a ladder row has no widget id, so the
    /// control supplies the text for `(side, index)` and the host maps its own region id to
    /// that pair (COMP-J05).
    pub fn region_text(&self, side: BookSide, index: usize) -> Option<alloc::string::String> {
        let levels = match side {
            BookSide::Bid => self.book.bids(),
            BookSide::Ask => self.book.asks(),
        };
        let level = levels.get(index)?;
        let cumulative = match side {
            BookSide::Bid => self.cumulative_bid.get(index).copied(),
            BookSide::Ask => self.cumulative_ask.get(index).copied(),
        }
        .unwrap_or(0.0);
        let decimals = self.effective_decimals();
        let mut price = alloc::string::String::new();
        write_price(level.price, decimals, &mut price);
        Some(alloc::format!("{price} × {:.0} × {cumulative:.0}", level.quantity))
    }

    /// The levels shown on one side, best first, capped at the depth.
    pub fn levels(&self, side: BookSide) -> Vec<BookLevel> {
        self.level_slice(side).to_vec()
    }

    /// A borrowed view of the levels drawn for `side`.
    ///
    /// The draw and hit-test paths only read the levels, so they must not pay for the `Vec`
    /// `levels()` builds. `row_at` called `levels()` four times per pointer move and `draw`
    /// five to six times per frame, copying the same handful of rows each time.
    fn level_slice(&self, side: BookSide) -> &[BookLevel] {
        self.level_window(side).1
    }

    /// The visible window of one side: the absolute index of its first row and the slice.
    ///
    /// Every index the control reports — hover, click, flash and cumulative — is an
    /// **absolute** index into the book side, so scrolling cannot make the same row answer to
    /// two different numbers (FIN-06).
    fn level_window(&self, side: BookSide) -> (usize, &[BookLevel]) {
        let levels = match side {
            BookSide::Bid => self.book.bids(),
            BookSide::Ask => self.book.asks(),
        };
        let max_start = levels.len().saturating_sub(self.depth);
        let start = self.scroll_offset.min(max_start);
        let end = (start + self.depth).min(levels.len());
        (start, &levels[start..end])
    }

    /// Recomputes the running depth totals the cumulative bars are scaled against.
    ///
    /// Called when the book or the visible depth changes. `draw` used to build a `BTreeMap`
    /// over every level on every frame just to look totals up by index; the totals are a
    /// prefix sum of the displayed levels, so two arrays hold them exactly.
    fn rebuild_cumulative(&mut self) {
        let window_end_bid = (self.scroll_offset + self.depth).min(self.book.bids().len());
        let window_end_ask = (self.scroll_offset + self.depth).min(self.book.asks().len());
        Self::fill_cumulative(&mut self.cumulative_bid, self.book.bids(), window_end_bid);
        Self::fill_cumulative(&mut self.cumulative_ask, self.book.asks(), window_end_ask);
        // The scale is the cumulative total at the deepest *visible* level, which is the last
        // entry of each prefix array. Only that level fills its bar (FIN-06).
        let peak = |totals: &[f64]| totals.last().copied().unwrap_or(0.0).max(0.0);
        self.cumulative_max = peak(&self.cumulative_bid).max(peak(&self.cumulative_ask));
    }

    /// Prefix sums the first `count` levels of `levels` into `out`.
    ///
    /// The arrays are indexed by the **absolute** level index, so a scrolled window reads the
    /// same numbers a full ladder would and the first visible row shows the depth already
    /// resting above it (FIN-06).
    fn fill_cumulative(out: &mut Vec<f64>, levels: &[BookLevel], count: usize) {
        out.clear();
        out.reserve(count);
        let mut running = 0.0f64;
        for level in levels.iter().take(count) {
            if level.quantity.is_finite() && level.quantity > 0.0 {
                running += level.quantity;
            }
            out.push(running);
        }
    }

    /// The precision to draw prices at.
    fn effective_decimals(&self) -> usize {
        self.visible_facts().0
    }

    /// The price precision and the size-bar scale for the current book.
    ///
    /// The precision is inferred from the **visible window**, so scrolling to a level with
    /// its own number of places follows the data. The scale is deliberately the **whole
    /// book's** largest level quantity rather than the visible slice's: a window that
    /// rescaled its bars on every scroll would make two windows incomparable, and the
    /// ladder's size bars are read as a stable proportion of the book. The trade is that a
    /// level outside the window still sets the scale for the visible bars, which is what
    /// keeps a bar's length meaning the same thing before and after a scroll. Both are read
    /// once per frame; the previous code inferred the decimals from every level and scanned
    /// every level for the maximum on each repaint, so a still ladder paid two full scans
    /// per frame (J-P15).
    fn visible_facts(&self) -> (usize, f64) {
        if let Some((generation, decimals, max)) = self.facts_cache.get() {
            if generation == self.data_generation {
                return (decimals, max);
            }
        }
        let decimals = self.decimals.unwrap_or_else(|| self.infer_decimals());
        let max = self.book.max_level_quantity();
        self.facts_cache.set(Some((self.data_generation, decimals, max)));
        (decimals, max)
    }

    /// Infers the precision from the visible levels.
    fn infer_decimals(&self) -> usize {
        // The precision is the widest the visible book needs, capped at what the column can show.
        // Falling back to 2 turned an 8-dp book (BTC/alt pairs) into two decimals: every level
        // printed the same and each was several percent away from its price.
        let mut widest = 0usize;
        let mut seen = false;
        for side in [BookSide::Bid, BookSide::Ask] {
            for level in self.level_slice(side) {
                if !level.price.is_finite() {
                    continue;
                }
                seen = true;
                let mut needed = 6;
                for decimals in 0..=6usize {
                    let scaled = level.price * 10f64.powi(decimals as i32);
                    if (scaled - scaled.round()).abs() < 1e-6 {
                        needed = decimals;
                        break;
                    }
                }
                widest = widest.max(needed);
                if widest == 6 {
                    return 6;
                }
            }
        }
        if seen {
            widest
        } else {
            2
        }
    }

    /// The height of one row.
    fn row_height(&self) -> i32 {
        let height = self.base.geometry().height as i32;
        // Both sides share the available height, so the two ladders stay aligned and the
        // pane does not scroll: a depth the pane cannot fit is clipped rather than
        // resized, because a changing row height between updates makes the ladder
        // unreadable.
        let rows = (self.depth * 2).max(1) as i32;
        (height / rows).max(1)
    }

    /// The ladder drawn above the rule.
    fn first_side(&self) -> BookSide {
        match self.side_order {
            BookSideOrder::AsksAbove => BookSide::Ask,
            BookSideOrder::BidsAbove => BookSide::Bid,
        }
    }

    /// The ladder drawn below the rule.
    fn second_side(&self) -> BookSide {
        match self.side_order {
            BookSideOrder::AsksAbove => BookSide::Bid,
            BookSideOrder::BidsAbove => BookSide::Ask,
        }
    }

    /// The row index under a screen y, if any.
    ///
    /// Bounded by the widget's own rectangle on both edges, matching `TreeTable::row_at`.
    ///
    /// The upper bound is defensive rather than a live fix: with today's `row_height`
    /// (which scales as `height / (depth * 2)`) a pointer below the widget always lands
    /// beyond the book's combined row count, so the data bound already rejected it. It is
    /// stated explicitly so the rejection does not depend on that coincidence surviving a
    /// future change to the row-height formula.
    ///
    /// The mapping follows the drawn layout: the upper block comes first (top to bottom,
    /// with that block's best price last because it is drawn reversed), then the lower
    /// block in its best-first order. The returned index always points into
    /// `level_slice(side)`, and which block is upper follows [`Self::side_order`].
    fn row_at(&self, y: i32) -> Option<(BookSide, usize)> {
        let geometry = self.base.geometry();
        if y < geometry.y || y >= geometry.y + geometry.height as i32 {
            return None;
        }
        let row_height = self.row_height();
        let offset = y - geometry.y;
        if offset < 0 {
            return None;
        }
        let row = (offset / row_height) as usize;
        let upper = self.first_side();
        let (upper_start, upper_levels) = self.level_window(upper);
        let upper_rows = upper_levels.len();
        if row < upper_rows {
            // The upper block is drawn from its deepest level down to the best one, so screen
            // row 0 is the last slice entry and the row adjacent to the middle is index 0.
            // The reported index is absolute, so a scrolled ladder names the level it shows.
            return Some((upper, upper_start + upper_rows - 1 - row));
        }
        let lower = self.second_side();
        let (lower_start, lower_levels) = self.level_window(lower);
        let lower_row = row - upper_rows;
        if lower_row < lower_levels.len() {
            return Some((lower, lower_start + lower_row));
        }
        None
    }
}

/// Writes a price at a fixed number of decimals into `out`.
///
/// Written out rather than using a dynamic-precision formatter, which the `alloc`-backed
/// `format!` in this crate does not provide. Shared by the ladder's two columns so the
/// price and the size cannot disagree about their alignment.
fn write_price(value: f64, decimals: usize, out: &mut alloc::string::String) {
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
    let digits_len = price_digit_count(digits);
    if digits_len <= decimals {
        // A sub-unit price keeps its leading zero: `".8456"` does not line up with `1.0000` in a
        // column whose whole purpose is aligning the decimal points.
        out.push_str("0.");
        for _ in 0..(decimals - digits_len) {
            out.push('0');
        }
        let _ = write!(out, "{digits}");
    } else {
        let divisor = 10u64.pow(decimals as u32);
        let whole = digits / divisor;
        let fraction = digits % divisor;
        let _ = write!(out, "{whole}.");
        let fraction_digits = price_digit_count(fraction);
        for _ in 0..(decimals - fraction_digits) {
            out.push('0');
        }
        let _ = write!(out, "{fraction}");
    }
}

/// The number of decimal digits in `value` (`0` has one).
fn price_digit_count(mut value: u64) -> usize {
    let mut digits = 1;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

impl Widget for OrderBookWidget {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("order_book")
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

    /// Fades the quantity-change flashes.
    fn tick(&mut self, delta_ms: u32) -> bool {
        if !self.is_flashing() {
            return false;
        }
        let decay = (delta_ms / 4).clamp(1, 255) as u8;
        for alpha in &mut self.flash_bid {
            *alpha = alpha.saturating_sub(decay);
        }
        for alpha in &mut self.flash_ask {
            *alpha = alpha.saturating_sub(decay);
        }
        self.base.request_redraw();
        true
    }

    /// Whether a flash is still fading.
    fn is_animating(&self) -> bool {
        self.is_flashing()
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
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "level_clicked" => {
                Some(EventSignalRef::mapped("level_clicked", &self.level_clicked, |v| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::String(format!("{:?}", v.0)),
                        CapabilityValue::UInt(v.1 as u64),
                    ])
                }))
            }
            "level_hovered" => {
                Some(EventSignalRef::mapped("level_hovered", &self.level_hovered, |v| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::String(format!("{:?}", v.0)),
                        CapabilityValue::UInt(v.1 as u64),
                    ])
                }))
            }
            "level_unhovered" => {
                Some(EventSignalRef::mapped("level_unhovered", &self.level_unhovered, |v| {
                    CapabilityValue::Tuple(alloc::vec![
                        CapabilityValue::String(format!("{:?}", v.0)),
                        CapabilityValue::UInt(v.1 as u64),
                    ])
                }))
            }
            _ => None,
        }
    }
}

impl rust_widgets::event::EventHandler for OrderBookWidget {
    fn handle_event(&mut self, event: &rust_widgets::event::Event) {
        use rust_widgets::event::Event;
        // A disabled ladder must not emit hover/click signals the visual state contradicts;
        // the same guard the K-line and volume panes carry (FIN-8).
        if !self.base.is_enabled() {
            return;
        }
        match event {
            Event::MouseMove { pos } | Event::PointerMove { pos, .. } => {
                let next = self.row_at(pos.y);
                if next != self.hovered {
                    if let Some(previous) = self.hovered {
                        self.level_unhovered.emit(previous);
                    }
                    if let Some(row) = next {
                        self.level_hovered.emit(row);
                    }
                    self.hovered = next;
                    self.base.request_redraw();
                }
            }
            Event::Wheel { delta, .. } if delta.y != 0 => {
                // One level per notch, the same direction the quote board scrolls. The
                // offset is clamped to the deeper side, so both ladders stay aligned.
                self.scroll_by(if delta.y > 0 { 1 } else { -1 });
            }
            Event::MouseLeave { .. } => {
                if let Some(previous) = self.hovered.take() {
                    self.level_unhovered.emit(previous);
                    self.base.request_redraw();
                }
            }
            Event::MousePress { pos, .. } | Event::PointerPress { pos, .. } => {
                if let Some(row) = self.row_at(pos.y) {
                    self.level_clicked.emit(row);
                }
            }
            #[cfg(feature = "touch")]
            Event::Tap { pos } => {
                // A tap is the touch equivalent of a primary press on a ladder row.
                if let Some(row) = self.row_at(pos.y) {
                    self.level_clicked.emit(row);
                }
            }
            _ => {}
        }
        self.base.handle_event(event);
    }
}

impl Draw for OrderBookWidget {
    fn draw(&mut self, context: &mut RenderContext) {
        let geometry = self.base.geometry();
        if geometry.width == 0 || geometry.height == 0 || self.depth == 0 {
            return;
        }

        // The panel is chrome and resolves the explicit style first, then the theme's resolved
        // style for this control, and only then a literal. It used to be a fixed near-black, so a
        // light/dark switch left the ladder's backdrop — its dominant colour — identical and the
        // rendering census reported the control as theme-blind. The bid/ask row colours and the
        // price text remain the caller's data colours; only the surface, the hover row and the
        // secondary chrome move with the theme.
        //
        // The theme read is a separate manager lock, taken and released inside
        // `resolved_theme_style`, so it is not held across the draw — the global manager's mutex
        // is not re-entrant.
        let style = self.base.style();
        let theme = rust_widgets::style::resolved_theme_style_shared("order_book");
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
        // `order_book` is absent from `WidgetRole::for_kind_name`'s table, so it classifies as
        // `Surface` and the active theme writes the window fill into `style.background_color`.
        // A panel painted in that colour would be byte-identical to the frame behind it, so a
        // resolved surface equal to the window fill is re-derived a visible step away from it,
        // while a colour the caller set still wins.
        let panel = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => window_fill.blend(&ink, 0.08),
        };
        context.fill_rect(geometry, panel);

        // A hovered row and the spread rule are raised from the panel, so they read on either
        // appearance rather than being a fixed slate that only worked on a dark backdrop.
        let hover_fill = panel.blend(&ink, 0.12);
        let rule_color = panel.blend(&secondary, 0.45);

        // BLUE23 §4.6 (BLUE21 D5): an empty book must still say so.
        //
        // The two loops below simply draw nothing for an empty side, which left the panel as a
        // bare slab — the same "silent gap" the finance siblings had. This reuses the shared
        // [`draw_empty_pane`], so the message and its contrast floor are one derivation across
        // every chart in this family rather than a second copy here.
        let has_levels =
            [BookSide::Bid, BookSide::Ask].iter().any(|side| !self.level_slice(*side).is_empty());
        if !has_levels {
            let area = PlotArea::of(geometry);
            // The empty pane's frame follows the table's own row rule rather than the plot
            // panes' ink-derived grid, so an empty book is chrome-identical to a full one.
            draw_empty_pane(
                context,
                &area,
                crate::finance::layout::PanelColors {
                    grid: rule_color,
                    ..crate::finance::layout::PanelColors::from_parts(panel, ink)
                },
                &role_font(style, 12.0),
            );
            return;
        }

        let (decimals, max_quantity) = self.visible_facts();
        // Cumulative depth per side is cached when the book or depth changes (see
        // `rebuild_cumulative`), so a repaint only reads the two prefix-sum arrays. The bar
        // answers "how much is available up to this price" when the mode is on.
        let row_height = self.row_height();
        // The size column occupies the middle band; prices sit outside it, so a long bar
        // cannot run under a price and make it unreadable.
        let spine = geometry.x + geometry.width as i32 / 2;
        // The two text columns come **out of** the bar's share, not out of the price's.
        //
        // The span used to be `width / 2 - 40`, which let the bar run to within 40 px of the
        // panel's edge — where the price already lives. On the demo's 480 px ladder the price was
        // left 30 px, so every bid showed `12...`: the numbers the ladder exists for were elided
        // away. Reserving the price and quantity columns first is what keeps `121.30` readable at
        // any width; a narrow ladder gets a shorter bar, which is the dimension that can afford it.
        const PRICE_COLUMN: i32 = 44;
        const QUANTITY_COLUMN: i32 = 42;
        const COLUMN_GAP: i32 = 6;
        let bar_span =
            (geometry.width as i32 / 2 - PRICE_COLUMN - QUANTITY_COLUMN - COLUMN_GAP * 2).max(8);
        // Direction is read once for the frame. The ladder's two sides are already mirror images
        // of each other, so the whole control is reflected about its vertical centre: the bid
        // price, bars and quantities move to the right edge and the ask's to the left, keeping the
        // spread rule in the middle where the two blocks meet.
        let rtl = is_rtl();
        let leading = leading_alignment();

        // The upper block is drawn first, stacked above the middle; the lower block follows.
        // The upper block is drawn from its deepest level up to its best one, so the best
        // price lands in the row touching the spread rule; the lower block keeps its
        // best-first order, so its best price lands in the row just below the rule.
        // One font for the ladder: `role_font` allocates its family `String`, and it was rebuilt
        // twice per level per frame.
        let level_font = role_font(self.style(), 11.0);
        // Two buffers for the whole ladder: formatting a price and a quantity into them reuses
        // the allocations instead of building two fresh `String`s for every level per frame.
        let mut price_text = alloc::string::String::new();
        let mut quantity_text = alloc::string::String::new();
        // The spread band's 10 px face and its label buffer, hoisted for the same reason: the
        // label used to rebuild the font family and `format!` a fresh `String` every frame
        // (FIN-9).
        let spread_font = role_font(self.style(), 10.0);
        let mut spread_text = alloc::string::String::new();
        let mut row = 0;
        for (block, side) in [self.first_side(), self.second_side()].into_iter().enumerate() {
            let (window_start, levels) = self.level_window(side);
            let color = if side == BookSide::Bid { self.bid_color } else { self.ask_color };
            let level_count = levels.len();
            // The upper block runs deepest-to-best while the lower block runs best-first. One
            // reverse-aware index keeps a single row body for both sides; splitting into
            // `.iter()` and `.iter().rev()` would duplicate the row painter.
            #[allow(clippy::needless_range_loop)]
            for step in 0..level_count {
                let local = if block == 0 { level_count - 1 - step } else { step };
                let index = window_start + local;
                let level = &levels[local];
                let y = geometry.y + row * row_height;
                let is_hovered = self.hovered == Some((side, index));
                if is_hovered {
                    context.fill_rect(
                        Rect::new(geometry.x, y, geometry.width, row_height as u32),
                        hover_fill,
                    );
                }
                // A changed quantity flashes in its side's colour, fading as `tick` runs. The
                // alpha is indexed by level, so this is a lookup rather than a scan per row.
                let flash_alpha = match side {
                    BookSide::Bid => self.flash_bid.get(index).copied(),
                    BookSide::Ask => self.flash_ask.get(index).copied(),
                };
                if let Some(alpha) = flash_alpha.filter(|alpha| *alpha > 0) {
                    let flash = if side == BookSide::Bid { self.bid_color } else { self.ask_color };
                    context.fill_rect(
                        Rect::new(geometry.x, y, geometry.width, row_height as u32),
                        flash.with_alpha(alpha),
                    );
                }

                // The size bar, growing outward from the spine.
                let cumulative = match side {
                    BookSide::Bid => &self.cumulative_bid,
                    BookSide::Ask => &self.cumulative_ask,
                };
                let size = if self.cumulative_depth {
                    cumulative.get(index).copied().unwrap_or(level.quantity)
                } else {
                    level.quantity
                };
                let scale = if self.cumulative_depth { self.cumulative_max } else { max_quantity };
                if scale > 0.0 && size.is_finite() && size > 0.0 {
                    let length = ((size / scale) * bar_span as f64).round().max(1.0) as i32;
                    let (bar_x, bar_width) = match side {
                        BookSide::Bid => (spine - length, length as u32),
                        BookSide::Ask => (spine, length as u32),
                    };
                    // A bar is a span of known width, so the reflection keeps its length and moves
                    // it to the matching half of the panel.
                    let bar_x = if rtl { mirror_span(bar_x, bar_width, geometry) } else { bar_x };
                    context.fill_rect(
                        Rect::new(bar_x, y + 1, bar_width, (row_height - 2).max(1) as u32),
                        color,
                    );
                }

                price_text.clear();
                write_price(level.price, decimals, &mut price_text);
                quantity_text.clear();
                if level.quantity.is_finite() {
                    let _ = write!(quantity_text, "{:.0}", level.quantity);
                } else {
                    quantity_text.push('—');
                }

                // Price on the outer edge, quantity beside the bar, so the two columns
                // align vertically across every row. Each is bounded to the gap it owns:
                // the price to the spine/bar (bids) or the panel edge (asks), and the
                // quantity to the space between the bar and the price column. On the
                // narrow ladders where those two would collide, the quantity is omitted —
                // the bar already encodes size, and painting a number over the price (or
                // past the panel edge) was the defect this bound removes.
                let (price_x, quantity_x) = match side {
                    BookSide::Bid => {
                        (geometry.x + COLUMN_GAP, spine - bar_span - QUANTITY_COLUMN - 4)
                    }
                    // Mirrored, not a fixed 58 px inset: the ask side's price column has to be the
                    // same width as the bid side's, or the two ladders show numbers in two
                    // different font sizes' worth of space and the longer one elides.
                    BookSide::Ask => (
                        geometry.x + geometry.width as i32 - PRICE_COLUMN - COLUMN_GAP,
                        spine + bar_span + 4,
                    ),
                };
                let text_y = y + (row_height - 12) / 2;
                // The quantity column stops short of the bar on the bid side, and short
                // of the price column on the ask side.
                let quantity_right = match side {
                    BookSide::Bid => spine - bar_span - 4,
                    BookSide::Ask => price_x - 4,
                };
                let quantity_drawn = quantity_x > geometry.x
                    && quantity_right > quantity_x
                    && quantity_x < geometry.x + geometry.width as i32 - 8;
                let price_right = match side {
                    BookSide::Bid => {
                        if quantity_drawn {
                            quantity_x - 4
                        } else {
                            spine - bar_span - 4
                        }
                    }
                    BookSide::Ask => geometry.x + geometry.width as i32 - 2,
                };
                let price_width = ((price_right - price_x).max(0)) as u32;
                // Each text column is a span of known width, so it is reflected with the rest of
                // the row and the guard above keeps measuring the layout it was written against.
                let price_x =
                    if rtl { mirror_span(price_x, price_width.max(1), geometry) } else { price_x };
                context.draw_text_fitted_ellipsis(
                    Rect::new(price_x, text_y, price_width.max(1), 12),
                    &price_text,
                    &level_font,
                    color,
                    leading,
                );
                if quantity_drawn {
                    // The quantity is neutral body text. It used to read a light-on-dark
                    // literal stored at construction, so on a light theme the ladder's
                    // sizes were painted in a colour barely distinguishable from the panel.
                    let quantity_width = (quantity_right - quantity_x) as u32;
                    let quantity_x = if rtl {
                        mirror_span(quantity_x, quantity_width.max(1), geometry)
                    } else {
                        quantity_x
                    };
                    context.draw_text_fitted_ellipsis(
                        Rect::new(quantity_x, text_y, quantity_width.max(1), 12),
                        &quantity_text,
                        &level_font,
                        secondary,
                        leading,
                    );
                }
                row += 1;
            }
        }

        // The spread, drawn across the middle where the two blocks meet.
        if let Some(spread) = self.book.spread() {
            let upper_rows = self.level_slice(self.first_side()).len();
            let y = geometry.y + upper_rows as i32 * row_height;
            context.draw_line_stroke(
                Point { x: geometry.x, y },
                Point { x: geometry.x + geometry.width as i32, y },
                rule_color,
                1,
            );
            // Written into the hoisted buffer: the value is a pure function of the book, so
            // this reuses the allocation once the ladder has drawn one frame (FIN-9).
            spread_text.clear();
            spread_text.push_str("spread ");
            write_price(spread, decimals, &mut spread_text);
            // Centred on the spine rather than started at the frame's left margin: at that
            // margin the label sat on top of the last bid's price (the census sample read
            // `99.5spread 0.1`), because the row above the rule still owns that column. The
            // spine is the one place in the middle band that neither side's text occupies —
            // and because the size bars do reach it, the label is laid on a piece of the panel
            // first, so it is never read against a bid or an ask colour.
            let label_w = context.measure_text(&spread_text, &spread_font).width as i32;
            context.fill_rect(
                Rect::new(spine - label_w / 2 - 3, y - 14, (label_w + 6).max(1) as u32, 13),
                panel,
            );
            context.draw_text(
                Point { x: spine, y: y - 13 },
                &spread_text,
                &spread_font,
                ink.blend(&panel, 0.45),
                HorizontalAlignment::Center,
            );
        }
        crate::veil_if_disabled(&self.base, context);
    }
}

/// Test module for the order book ladder.
impl WidgetProperties for OrderBookWidget {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            // RW-106: the two ladders as record lists, so a design document can carry a book.
            "bids" => Ok(CapabilityValue::Records(book_levels_to_records(self.book.bids()))),
            "asks" => Ok(CapabilityValue::Records(book_levels_to_records(self.book.asks()))),
            "depth" => Ok(CapabilityValue::UInt(self.depth as u64)),
            "decimals" => match self.decimals {
                Some(decimals) => Ok(CapabilityValue::UInt(decimals as u64)),
                // `Null` rather than a sentinel integer: "infer it" is not a number of
                // decimals, and reporting a zero would read as "no decimals".
                None => Ok(CapabilityValue::Null),
            },
            "show_spread" => Ok(CapabilityValue::Bool(true)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            // RW-106: writing a ladder replaces that side and keeps the other, so a document can
            // set the two sides independently. `set_book` re-sorts, re-flashes and re-validates,
            // exactly as it does for a host that built the book itself.
            "bids" => {
                let CapabilityValue::Records(list) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let levels = book_levels_from_records(&list, "bids")?;
                let mut book = self.book.clone();
                book.set_bids(levels);
                self.set_book(book);
                Ok(())
            }
            "asks" => {
                let CapabilityValue::Records(list) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                let levels = book_levels_from_records(&list, "asks")?;
                let mut book = self.book.clone();
                book.set_asks(levels);
                self.set_book(book);
                Ok(())
            }
            "depth" => {
                let CapabilityValue::UInt(depth) = value else {
                    return Err(CapabilityAccessError::TypeMismatch);
                };
                self.set_depth(depth as usize);
                Ok(())
            }
            "decimals" => match value {
                CapabilityValue::UInt(decimals) => {
                    self.set_decimals(Some(decimals as usize));
                    Ok(())
                }
                // Writing `Null` is the documented way to ask for inference again.
                CapabilityValue::Null => {
                    self.set_decimals(None);
                    Ok(())
                }
                _ => Err(CapabilityAccessError::TypeMismatch),
            },
            "show_spread" => {
                // The spread separator is part of what makes the ladder readable, so it
                // is not switchable; the property exists so a caller can confirm it is
                // on, and **every** write is refused as read-only.
                //
                // The type is deliberately not inspected first. Checking it and answering
                // `TypeMismatch` for a non-bool made the control's answer depend on the
                // *value* of a write that can never succeed: a caller writing `Null` (or
                // any other type) was told "wrong type", which invites them to retry with
                // a bool — and only then learn the name is read-only. The declaration says
                // `writable: false`, so `ReadOnlyProperty` is the one honest answer and it
                // must not depend on what was passed.
                Err(CapabilityAccessError::ReadOnlyProperty)
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of!["bids", "asks", "depth", "decimals", "show_spread", BASE_PROPERTY_NAMES]
    }

    /// Runs one of the commands `order_book` publishes.
    ///
    /// Every published name is a `set_*` command that carries a value, so the convention answers
    /// [`CapabilityAccessError::OutOfRange`] for a bare invocation — the caller writes the
    /// property instead. There is no payload-free verb on this control, so the default is the
    /// whole implementation.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        self.default_command(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finance::types::fixtures;
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use rust_widgets::event::{Event, EventHandler};

    /// The ladder carries the book it was given.
    #[test]
    fn a_ladder_carries_its_book() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        assert!(ladder.book().bids().is_empty());
        ladder.set_book(fixtures::sample_book(5));
        assert_eq!(ladder.book().bids().len(), 5);
    }

    /// Scrolling a hovered row away reports the exit.
    ///
    /// `set_scroll_offset` cleared the hover directly, so a host that closes a tooltip on
    /// `level_unhovered` kept it open against a row that was no longer drawn. Every other path
    /// that removes a hover emits it.
    #[test]
    fn scrolling_away_from_a_hovered_row_reports_the_exit() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(10));
        ladder.set_depth(3);

        let exited = Arc::new(std::sync::Mutex::new(Vec::<(BookSide, usize)>::new()));
        let sink = Arc::clone(&exited);
        ladder.level_unhovered.connect(move |row| sink.lock().unwrap().push(*row));

        ladder.handle_event(&Event::MouseMove { pos: Point::new(10, 2) });
        let hovered = ladder.hovered().expect("the first row is hovered");
        assert!(exited.lock().unwrap().is_empty());

        ladder.scroll_by(1);
        assert_eq!(ladder.hovered(), None);
        assert_eq!(*exited.lock().unwrap(), vec![hovered], "the dropped hover is reported");
    }

    /// The default depth is five, matching the conventional published depth.
    #[test]
    fn the_default_depth_is_five() {
        let ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        assert_eq!(ladder.depth(), DEFAULT_BOOK_DEPTH);
        assert_eq!(ladder.depth(), 5);
    }

    /// The levels shown are capped at the depth on each side.
    #[test]
    fn levels_are_capped_at_the_depth() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(10));
        assert_eq!(ladder.levels(BookSide::Bid).len(), 5);
        assert_eq!(ladder.levels(BookSide::Ask).len(), 5);
        ladder.set_depth(2);
        assert_eq!(ladder.levels(BookSide::Bid).len(), 2);
        assert_eq!(ladder.levels(BookSide::Ask).len(), 2);
    }

    /// The bids are best-first (highest price) and the asks best-first (lowest).
    ///
    /// This is the property the whole ladder is read by: the top row of each side is the
    /// spread. If the book held arrival order instead, the top row would be arbitrary.
    #[test]
    fn both_sides_are_ordered_best_first() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        let mut book = crate::finance::types::OrderBook::new();
        // Deliberately out of order, as a feed delivers them.
        book.set_bids(alloc::vec![
            crate::finance::types::BookLevel::new(97.0, 1.0),
            crate::finance::types::BookLevel::new(99.0, 1.0),
            crate::finance::types::BookLevel::new(98.0, 1.0),
        ]);
        book.set_asks(alloc::vec![
            crate::finance::types::BookLevel::new(103.0, 1.0),
            crate::finance::types::BookLevel::new(101.0, 1.0),
            crate::finance::types::BookLevel::new(102.0, 1.0),
        ]);
        ladder.set_book(book);
        let bids = ladder.levels(BookSide::Bid);
        let asks = ladder.levels(BookSide::Ask);
        assert!((bids[0].price - 99.0).abs() < 1e-9, "the best bid is the highest");
        assert!(bids[0].price > bids[1].price && bids[1].price > bids[2].price);
        assert!((asks[0].price - 101.0).abs() < 1e-9, "the best ask is the lowest");
        assert!(asks[0].price < asks[1].price && asks[1].price < asks[2].price);
    }

    /// An explicit precision overrides the inference and is capped.
    #[test]
    fn decimals_can_be_forced_and_are_capped() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(5));
        assert_eq!(ladder.decimals(), None, "inferred by default");
        ladder.set_decimals(Some(2));
        assert_eq!(ladder.decimals(), Some(2));
        ladder.set_decimals(Some(99));
        assert_eq!(ladder.decimals(), Some(6), "capped at the readable maximum");
        ladder.set_decimals(None);
        assert_eq!(ladder.decimals(), None);
    }

    /// Colours are stored and returned.
    #[test]
    fn colours_round_trip() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        let (bid, ask) = ladder.colors();
        assert_ne!(bid, ask);
        ladder.set_colors(
            rust_widgets::core::Color::rgb(1, 2, 3),
            rust_widgets::core::Color::rgb(4, 5, 6),
        );
        assert_eq!(
            ladder.colors(),
            (rust_widgets::core::Color::rgb(1, 2, 3), rust_widgets::core::Color::rgb(4, 5, 6))
        );
    }

    /// An empty book draws without panicking.
    #[test]
    fn an_empty_book_draws_without_panicking() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
            rust_widgets::core::Size::new(320, 240),
            1.0,
        );
        let mut context = RenderContext::new(&mut backend);
        ladder.draw(&mut context);
    }

    /// An empty book draws the **`No data` message**, not just a panel.
    ///
    /// BLUE23 §4.6 (BLUE21 D5). "Draws without panicking" is satisfied by a bare slab, which is
    /// exactly what this control used to produce: the two row loops iterate over an empty book and
    /// paint nothing. So the assertion is on the ink the message leaves, through the SVG backend —
    /// the same backend the snapshot gate reads, so what this proves is what a reviewer sees.
    ///
    /// The signal is the **message**, which `text_line` centres in the pane: measured, it lands at
    /// y `108..118` in a 240 px pane — the *ink* band, which sits just above the geometric middle
    /// because `text_line` offsets by whole glyph boxes. So the band is asserted as "in the middle
    /// third", which is what distinguishes a centred message from rows drawn from the top down.
    #[test]
    fn an_empty_book_draws_the_no_data_message() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        let empty_svg =
            rust_widgets::widget::svg::render_widget_to_svg(&mut ladder, Rect::new(0, 0, 320, 240));
        // The middle third of a 240 px pane: 80..=160. A message is centred here; the rows of a
        // populated book start at the top (bids first) and never land here for a 5-level book.
        let (low, high) = (80, 160);
        let centred_runs = rust_widgets::widget::svg::text_ink_boxes(&empty_svg)
            .into_iter()
            .filter(|(_, top, _, bottom)| *top >= low && *bottom <= high)
            .count();
        assert!(
            centred_runs > 0,
            "an empty book must say so: the pane owes the reader a centred message, \
             got {centred_runs} runs in y {low}..={high}"
        );

        // And the message is a *message*: one short run, not a table's worth of cells.
        assert_eq!(
            rust_widgets::widget::svg::text_ink_boxes(&empty_svg).len(),
            1,
            "the empty state is one message, not a grid"
        );

        let mut filled = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        filled.set_book(fixtures::sample_book(5));
        let filled_svg =
            rust_widgets::widget::svg::render_widget_to_svg(&mut filled, Rect::new(0, 0, 320, 240));
        assert!(
            rust_widgets::widget::svg::text_subpath_count(&filled_svg)
                > rust_widgets::widget::svg::text_subpath_count(&empty_svg),
            "a populated book must draw more ink than the empty-state message"
        );
    }

    /// A zero depth draws nothing rather than panicking on a division by zero.
    #[test]
    fn a_zero_depth_draws_nothing() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(5));
        ladder.set_depth(0);
        assert!(ladder.levels(BookSide::Bid).is_empty());
        let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
            rust_widgets::core::Size::new(320, 240),
            1.0,
        );
        let mut context = RenderContext::new(&mut backend);
        ladder.draw(&mut context);
    }

    /// A malformed book draws without panicking.
    #[test]
    fn a_malformed_book_draws_without_panicking() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        let mut book = crate::finance::types::OrderBook::new();
        book.set_bids(alloc::vec![
            crate::finance::types::BookLevel::new(f64::NAN, f64::NAN),
            crate::finance::types::BookLevel::new(99.0, f64::INFINITY),
        ]);
        ladder.set_book(book);
        let mut backend = rust_widgets::render::SoftwarePaintBackend::new(
            rust_widgets::core::Size::new(320, 240),
            1.0,
        );
        let mut context = RenderContext::new(&mut backend);
        ladder.draw(&mut context);
    }

    /// Clicking a row emits its side and index.
    #[test]
    fn clicking_a_row_emits_its_position() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(5));
        let count = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&count);
        ladder.level_clicked.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        ladder.handle_event(&rust_widgets::event::Event::MousePress {
            pos: rust_widgets::core::Point { x: 100, y: 10 },
            button: 0,
            modifiers: 0,
        });
        assert_eq!(count.load(Ordering::SeqCst), 1, "a press on a row emits it");
    }

    /// The hovered row clears when the book shrinks past it.
    #[test]
    fn replacing_a_shorter_book_clears_a_stale_hover() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(5));
        ladder.handle_event(&rust_widgets::event::Event::MouseMove {
            pos: rust_widgets::core::Point { x: 100, y: 10 },
        });
        ladder.set_book(fixtures::sample_book(1));
        assert!(
            ladder.hovered().is_none_or(|(_, index)| index < 1),
            "a hover must not survive past the book it pointed into"
        );
    }
    /// Hover is bounded by the widget's own rectangle, not only by the book's depth.
    ///
    /// `row_at` rejected a negative offset but had no upper bound, so whether a pointer below
    /// the ladder resolved was left to the book's depth. Today the row-height formula makes
    /// that coincidentally safe (a row below the widget always exceeds the book's row count),
    /// and this pins the property so it does not depend on that coincidence: the widget is
    /// short and the book far deeper than it can show.
    #[test]
    fn order_book_hover_is_bounded_by_the_geometry() {
        let geometry = Rect::new(0, 50, 300, 100);
        let hover_at = |y: i32| {
            let mut ladder = OrderBookWidget::new(geometry);
            ladder.set_depth(64);
            ladder.set_book(fixtures::sample_book(64));
            ladder.handle_event(&Event::MouseMove { pos: Point::new(150, y) });
            ladder.hovered()
        };

        assert_eq!(hover_at(49), None, "above the widget");
        assert!(hover_at(60).is_some(), "the top rows are inside the widget");
        assert_eq!(hover_at(150), None, "the bottom edge is outside");
        assert_eq!(hover_at(200), None, "below the widget");
        assert_eq!(hover_at(2000), None, "far below the widget");
    }

    /// The ask row touching the middle is the best (lowest) ask.
    ///
    /// Five levels per side in a 240 px ladder give 24 px rows: ask rows 0..=4,
    /// so row 4 (y 96..120) is the bottom ask row and must hold `asks()[0]`.
    #[test]
    fn the_ask_row_touching_the_middle_is_the_best_ask() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(5));

        ladder.handle_event(&Event::MouseMove { pos: Point::new(100, 108) });
        let (side, index) = ladder.hovered().expect("the best ask row is inside the widget");
        assert_eq!(side, BookSide::Ask);
        assert_eq!(
            ladder.levels(BookSide::Ask)[index].price,
            ladder.book().asks()[0].price,
            "the ask row adjacent to the middle must be the lowest ask"
        );
    }

    /// Clicking the first row below the middle reports the best bid.
    #[test]
    fn clicking_the_first_row_below_the_middle_selects_the_best_bid() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(5));

        let side = Arc::new(AtomicUsize::new(usize::MAX));
        let index = Arc::new(AtomicUsize::new(usize::MAX));
        let side_sink = Arc::clone(&side);
        let index_sink = Arc::clone(&index);
        ladder.level_clicked.connect(move |value| {
            side_sink.store(
                match value.0 {
                    BookSide::Ask => 0,
                    BookSide::Bid => 1,
                },
                Ordering::SeqCst,
            );
            index_sink.store(value.1, Ordering::SeqCst);
        });

        // Ask rows occupy 0..=4; y 120..144 is the first bid row.
        ladder.handle_event(&Event::MousePress {
            pos: Point::new(100, 132),
            button: 0,
            modifiers: 0,
        });
        assert_eq!(side.load(Ordering::SeqCst), 1, "the row below the middle is a bid");
        assert_eq!(index.load(Ordering::SeqCst), 0, "it is the best bid");
    }

    /// Hover payload indices stay aligned with `levels(side)`'s best-first order.
    #[test]
    fn hover_indices_follow_the_level_order() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(5));

        let mut ask_indices = alloc::vec::Vec::new();
        let mut bid_indices = alloc::vec::Vec::new();
        for row in 0..10 {
            let y = row * 24 + 12;
            ladder.handle_event(&Event::MouseMove { pos: Point::new(100, y) });
            let (side, index) = ladder.hovered().expect("every ladder row maps to a level");
            match side {
                BookSide::Ask => ask_indices.push(index),
                BookSide::Bid => bid_indices.push(index),
            }
        }

        assert_eq!(ask_indices, alloc::vec![4, 3, 2, 1, 0], "asks run deepest to best");
        assert_eq!(bid_indices, alloc::vec![0, 1, 2, 3, 4], "bids run best first");
    }

    /// The side order can put bids on top while each ladder keeps its own ordering.
    #[test]
    fn side_order_can_stack_bids_above_asks() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(3));
        ladder.set_depth(3);
        assert_eq!(ladder.side_order(), BookSideOrder::AsksAbove);
        assert_eq!(ladder.row_at(1).map(|(side, _)| side), Some(BookSide::Ask));

        ladder.set_side_order(BookSideOrder::BidsAbove);
        assert_eq!(ladder.side_order(), BookSideOrder::BidsAbove);
        // The upper block is drawn deepest-first, so its best level is its last row.
        assert_eq!(ladder.row_at(1), Some((BookSide::Bid, 2)));
        // The lower block is drawn best-first, so its best level touches the rule.
        let rule_row = 3 * ladder.row_height();
        assert_eq!(ladder.row_at(rule_row + 1), Some((BookSide::Ask, 0)));
    }

    /// An explicit precision must be the one the ladder measures and draws with.
    ///
    /// Regression: `set_decimals` did not advance `data_generation`, so the `visible_facts`
    /// cache kept the precision inferred before the write and the ladder drew the old one
    /// while `decimals()` reported the new one.
    #[test]
    fn forcing_the_decimals_reaches_the_drawn_precision() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(5));
        assert_eq!(ladder.effective_decimals(), 1, "99.9 infers one place");

        ladder.set_decimals(Some(4));
        assert_eq!(
            ladder.effective_decimals(),
            4,
            "the cached inference must not outlive the precision write"
        );

        ladder.set_decimals(None);
        assert_eq!(ladder.effective_decimals(), 1, "inference is available again");
    }

    /// Shrinking the depth drops a hover whose row is no longer drawn.
    ///
    /// The hover is an absolute index, so it stayed in range for the book while the visible
    /// window no longer held its row; `hovered_summary` then named a row that was not on
    /// screen and `hover_anchor` refused the hover it had just reported.
    #[test]
    fn shrinking_the_depth_drops_a_hover_that_is_no_longer_drawn() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_depth(8);
        ladder.set_book(fixtures::sample_book(8));
        // 240 px over 16 rows is 15 px a row; the top row is the deepest level of the upper
        // block, so it is absolute index 7 on that side.
        ladder.handle_event(&Event::MouseMove { pos: Point::new(100, 5) });
        let (side, index) = ladder.hovered().expect("the top row is inside the ladder");
        assert_eq!(side, BookSide::Ask, "asks are drawn above the rule by default");
        assert_eq!(index, 7, "the upper block is drawn deepest-first");

        ladder.set_depth(2);
        assert_eq!(
            ladder.hovered(),
            None,
            "a row outside the visible window must not stay hovered"
        );
        assert!(ladder.hover_anchor().is_none());
    }

    /// RW-80: a book tick can edit one level without a full snapshot.
    #[test]
    fn levels_can_be_applied_incrementally() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(2));

        assert!(ladder.apply_bid_level(100.5, 42.0));
        assert_eq!(ladder.book().bids().len(), 3);
        assert_eq!(ladder.book().bids()[0].price, 100.5);
        assert_eq!(ladder.book().bids()[0].quantity, 42.0);

        assert!(ladder.apply_ask_level(100.1, 0.0));
        assert_eq!(ladder.book().asks().len(), 1, "a zero quantity removes the level");

        assert!(!ladder.apply_bid_level(f64::NAN, 1.0), "a non-finite price is refused");
        assert!(!ladder.apply_bid_level(99.0, 0.0), "removing an absent level changes nothing");
    }

    /// A sub-unit price keeps its leading zero so the column still aligns.
    #[test]
    fn a_sub_unit_price_keeps_its_leading_zero() {
        let mut out = String::new();
        write_price(0.8456, 4, &mut out);
        assert_eq!(out, "0.8456");
        out.clear();
        write_price(-0.5, 2, &mut out);
        assert_eq!(out, "-0.50", "the sign comes before the zero");
        out.clear();
        write_price(12.5, 2, &mut out);
        assert_eq!(out, "12.50");
    }

    /// Writing the quantity a level already holds is not a change.
    #[test]
    fn a_same_quantity_tick_is_not_a_change() {
        let mut book = OrderBook::new();
        book.set_bids(vec![BookLevel::new(100.0, 1.0)]);
        assert!(!book.apply_bid_level(100.0, 1.0), "nothing moved");
        assert!(book.apply_bid_level(100.0, 2.0));
    }

    /// A book with more precision than the column can show infers the cap, not two decimals.
    #[test]
    fn an_eight_decimal_book_infers_the_six_place_cap() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        let mut book = OrderBook::new();
        book.set_bids(vec![BookLevel::new(0.12345678, 1.0)]);
        book.set_asks(vec![BookLevel::new(0.12345679, 1.0)]);
        ladder.set_book(book);
        assert_eq!(ladder.effective_decimals(), 6);
    }

    /// A same-length update keeps the other rows' flashes, and a 1 ms tick still advances.
    #[test]
    fn a_same_length_update_keeps_the_other_flashes() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        let mut book = OrderBook::new();
        book.set_bids(vec![BookLevel::new(100.0, 1.0), BookLevel::new(99.0, 1.0)]);
        ladder.set_book(book);

        assert!(ladder.apply_bid_level(100.0, 2.0));
        assert!(ladder.apply_bid_level(99.0, 2.0));
        assert_eq!(ladder.flash_bid, vec![255, 255], "both edits stay visible");

        assert!(Widget::tick(&mut ladder, 1));
        assert_eq!(ladder.flash_bid, vec![254, 254], "a sub-4 ms tick still decays");
    }

    /// The ink boxes one draw leaves.
    fn ink_boxes(widget: &mut impl Draw, geometry: Rect) -> Vec<(i32, i32, i32, i32)> {
        let svg = rust_widgets::widget::svg::render_widget_to_svg(widget, geometry);
        rust_widgets::widget::svg::text_ink_boxes(&svg)
    }

    /// An RTL page reflects the ladder about its spine (W5-15).
    ///
    /// A bids-only book has no spread label, so every text run in the pane belongs to a ladder
    /// column and the whole draw is expected to mirror: the price and the quantity move from the
    /// panel's left edge to its right one, keeping their measured widths.
    #[test]
    fn rtl_mirrors_the_ladder_columns() {
        let geometry = Rect::new(0, 0, 320, 120);
        let build = || {
            let mut ladder = OrderBookWidget::new(geometry);
            let mut book = OrderBook::new();
            book.set_bids(vec![BookLevel::new(99.0, 12.0)]);
            ladder.set_book(book);
            ladder
        };
        let spine = geometry.x + geometry.width as i32 / 2;

        let mut ltr_ladder = build();
        let ltr = ink_boxes(&mut ltr_ladder, geometry);
        assert!(!ltr.is_empty(), "the ladder draws its price and quantity");
        assert!(
            ltr.iter().all(|&(_, _, right, _)| right <= spine),
            "LTR puts the bid columns left of the spine: {ltr:?}"
        );

        let previous = rust_widgets::core::default_text_direction();
        rust_widgets::core::set_default_text_direction(
            rust_widgets::core::TextDirection::RightToLeft,
        );
        let mut rtl_ladder = build();
        let rtl = ink_boxes(&mut rtl_ladder, geometry);
        rust_widgets::core::set_default_text_direction(previous);

        assert_eq!(rtl.len(), ltr.len(), "the same runs are drawn in both directions");
        assert!(
            rtl.iter().all(|&(left, _, _, _)| left >= spine),
            "RTL puts the bid columns right of the spine: {rtl:?}"
        );
    }

    /// A touch tap emits the ladder row under the contact.
    #[cfg(feature = "touch")]
    #[test]
    fn touch_tap_clicks_a_ladder_row() {
        let mut ladder = OrderBookWidget::new(Rect::new(0, 0, 320, 240));
        ladder.set_book(fixtures::sample_book(5));
        let count = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&count);
        ladder.level_clicked.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
        ladder.handle_event(&rust_widgets::event::Event::tap(100, 10));
        assert_eq!(count.load(Ordering::SeqCst), 1, "a tap on a row emits it");
    }
}
