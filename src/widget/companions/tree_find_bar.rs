// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `TreeFindBar` — the query surface the tree family was missing (CMP4-01).
//!
//! # Why a companion
//!
//! `TreeView` and `TreeTable` publish selection, activation and expansion, and load children
//! incrementally, but they own no query surface: a host with a large resource tree had to build
//! its own search UI. The grid family already has [`GridFindBar`], and the editor family has
//! [`FindReplaceBar`]; this is the same partner for a hierarchical row list.
//!
//! # What the bar owns, and what the host owns
//!
//! The bar owns the query, the matching predicate and the match cursor. It does not own the
//! tree: [`TreeSearchSource`] supplies the row count and the label of each row, and the bar
//! reports every landed match through [`TreeFindBar::match_changed`]. The host applies that
//! index through its existing selection / focus / `ensure_visible` API, which is the same
//! division [`GridFindBar`] uses for tables.
//!
//! # Matching
//!
//! [`FilterOperator`] is reused, so a tree find and the grid find cannot disagree about what
//! "contains" means. Navigation wraps at both ends, which is the default the grid bar shipped
//! with.

use crate::compat::{Arc, Rc, RefCell, String};
use crate::core::{Color, HorizontalAlignment, Point, Rect, Size};
use crate::event::key_codes::{BACKSPACE, ENTER, ESCAPE};
use crate::event::{Event, EventHandler};
use crate::impl_draw_bridge;
use crate::impl_widget_property_hooks;
use crate::property_names_of;
use crate::render::RenderContext;
use crate::signal::{EventSignalRef, Signal1};
use crate::widget::capability::coercion::{expect_bool, expect_string};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::metrics::effective_font;
use crate::widget::view_widgets::filter_expr::FilterOperator;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};

/// The flattened rows a tree find bar searches.
///
/// The host projects its tree onto the rows it is currently willing to search (for a lazily
/// loaded tree, the rows it has loaded). The bar never walks the tree itself: doing so would
/// duplicate the host's loading policy and could ask for children it has not fetched.
pub trait TreeSearchSource {
    /// How many rows are currently searchable.
    fn row_count(&self) -> usize;
    /// The label searched for `row`, or `""` when the row has no text.
    fn row_label(&self, row: usize) -> &str;
}

/// A cached match-counter label with its measured width (W14-09).
type CountCacheEntry = (u64, Option<usize>, usize, u64, String, u32);

/// An incremental find bar bound to a tree's flattened row source.
pub struct TreeFindBar {
    base: BaseWidget,
    /// The shared row source cell, so an attached tree can bind itself through `&TreeFindBar`.
    ///
    /// A tree implements [`TreeSearchSource`] itself, so the source is a UI-thread handle
    /// rather than a cross-thread one: `Rc<RefCell<...>>` states that ownership honestly.
    source: Rc<RefCell<Option<Arc<dyn TreeSearchSource>>>>,
    query: String,
    case_sensitive: bool,
    match_mode: FilterOperator,
    /// The row the last `find_next` / `find_previous` landed on.
    current_match: crate::compat::Cell<Option<usize>>,
    /// The one-based ordinal of `current_match` among the current matches (W14-09).
    current_ordinal: crate::compat::Cell<usize>,
    /// The cached number of rows matching the current query (W10-10).
    match_count: crate::compat::Cell<usize>,
    /// Bumped whenever the query or the source changes, invalidating the count cache.
    search_revision: crate::compat::Cell<u64>,
    /// The cached "n / m" match counter and its measured label width, keyed by
    /// `(revision, current_match, match_count, theme_revision)` (W14-09).
    count_cache: crate::compat::RefCell<Option<CountCacheEntry>>,
    /// Whether the host should scroll the matched row into view.
    ///
    /// The bar cannot scroll a tree it does not own; the flag travels as a published property so
    /// the host that receives `match_changed` can read the user's preference.
    auto_scroll: bool,
    visible: bool,
    placeholder: String,
    /// The uncommitted IME composition drawn inline after the query.
    preedit: String,
    /// The painted prompt/query text, keyed by the query it was built from.
    display_cache: crate::compat::RefCell<Option<(String, String)>>,
    /// Emitted with the matched row's index.
    pub match_changed: Signal1<usize>,
    /// Emitted when the bar closes, so the host can return focus to the tree.
    ///
    /// The sister find bars (`GridFindBar`, `FindReplaceBar`) publish the same `closed` signal;
    /// `match_changed` cannot answer "the bar went away" (W7-22).
    pub closed: Signal1<()>,
    /// Emitted when a search reaches the end without a match.
    pub no_match: Signal1<()>,
}

impl TreeFindBar {
    /// Creates a closed find bar covering `geometry`.
    pub fn new(geometry: Rect) -> Self {
        // The capability table declares this host `visible` by default; `contains_point` keeps a
        // closed bar from taking a press, and `close` also clears the base flag.
        Self {
            base: BaseWidget::new(WidgetKind::Panel, geometry, "TreeFindBar"),
            source: Rc::new(RefCell::new(None)),
            query: String::new(),
            case_sensitive: false,
            match_mode: FilterOperator::Contains,
            current_match: crate::compat::Cell::new(None),
            current_ordinal: crate::compat::Cell::new(0),
            match_count: crate::compat::Cell::new(0),
            search_revision: crate::compat::Cell::new(0),
            count_cache: crate::compat::RefCell::new(None),
            auto_scroll: true,
            visible: false,
            placeholder: "Find…".to_string(),
            preedit: String::new(),
            display_cache: crate::compat::RefCell::new(None),
            match_changed: Signal1::new(),
            closed: Signal1::new(),
            no_match: Signal1::new(),
        }
    }

    /// Binds the flattened rows the bar searches.
    pub fn set_data_source(&mut self, source: Arc<dyn TreeSearchSource>) {
        self.set_source(source);
    }

    /// Binds a source through a shared reference, for an attached tree (W10-02).
    pub(crate) fn set_source(&self, source: Arc<dyn TreeSearchSource>) {
        *self.source.borrow_mut() = Some(source);
        self.invalidate_search();
    }

    /// The shared source cell an attached tree refreshes when its visible rows change.
    pub(crate) fn source_handle(&self) -> Rc<RefCell<Option<Arc<dyn TreeSearchSource>>>> {
        Rc::clone(&self.source)
    }

    /// The bound source, cloned out of the shared cell.
    fn source(&self) -> Option<Arc<dyn TreeSearchSource>> {
        self.source.borrow().clone()
    }

    /// Clears the cursor and recomputes the cached match count.
    fn invalidate_search(&self) {
        let revision = self.search_revision.get().wrapping_add(1);
        self.search_revision.set(revision);
        self.current_match.set(None);
        self.current_ordinal.set(0);
        self.recount_matches();
    }

    /// Scans the bound source once and caches how many rows match the current query.
    fn recount_matches(&self) {
        let count = match self.source() {
            Some(source) => {
                let rows = source.row_count();
                let mut count = 0usize;
                for row in 0..rows {
                    if self.matches_in(&source, row) {
                        count += 1;
                    }
                }
                count
            }
            None => 0,
        };
        self.match_count.set(count);
    }

    /// Opens the bar and focuses its query.
    pub fn open(&mut self) {
        if self.visible {
            return;
        }
        self.visible = true;
        self.base.show();
        let id = crate::widget::runtime::registry_id_of(self.base.id()).unwrap_or(self.base.id());
        let _ = crate::widget::runtime::focus_widget(id);
        self.base.request_redraw();
    }

    /// Closes the bar, clearing the query so a later open starts fresh.
    pub fn close(&mut self) {
        if !self.visible && self.query.is_empty() {
            return;
        }
        self.visible = false;
        self.query.clear();
        self.preedit.clear();
        self.invalidate_search();
        self.base.hide();
        self.base.request_redraw();
        self.closed.emit(());
    }

    /// Whether the bar is open.
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// The current query.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Replaces the query and restarts the search from the first row.
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
        self.invalidate_search();
        self.base.request_redraw();
    }

    /// Whether matching is case-sensitive.
    pub fn case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    /// Sets case sensitivity.
    pub fn set_case_sensitive(&mut self, case_sensitive: bool) {
        self.case_sensitive = case_sensitive;
        self.invalidate_search();
        self.base.request_redraw();
    }

    /// The match mode.
    pub fn match_mode(&self) -> FilterOperator {
        self.match_mode
    }

    /// Sets the match mode.
    pub fn set_match_mode(&mut self, mode: FilterOperator) {
        self.match_mode = mode;
        self.invalidate_search();
        self.base.request_redraw();
    }

    /// Whether the host should scroll a matched row into view.
    pub fn auto_scroll(&self) -> bool {
        self.auto_scroll
    }

    /// Sets whether the host should scroll a matched row into view.
    pub fn set_auto_scroll(&mut self, auto_scroll: bool) {
        if self.auto_scroll != auto_scroll {
            self.auto_scroll = auto_scroll;
            self.base.request_redraw();
        }
    }

    /// The row the last search landed on, if any.
    pub fn current_match(&self) -> Option<usize> {
        self.current_match.get()
    }

    /// The cached number of rows matching the current query (W10-10).
    pub fn match_count(&self) -> usize {
        self.match_count.get()
    }

    /// Whether `row` matches the current query.
    pub fn row_matches(&self, row: usize) -> bool {
        let Some(source) = self.source() else {
            return false;
        };
        self.matches_in(&source, row)
    }

    /// Whether `row` matches, using an already-cloned source.
    fn matches_in(&self, source: &Arc<dyn TreeSearchSource>, row: usize) -> bool {
        if self.query.is_empty() || row >= source.row_count() {
            return false;
        }
        let label = source.row_label(row);
        if self.case_sensitive {
            matches_case_sensitive(Some(label), &self.query, self.match_mode)
        } else {
            self.match_mode.accepts(Some(label), &self.query)
        }
    }

    /// Finds the next matching row after the current one, wrapping at the end.
    pub fn find_next(&mut self) -> Option<usize> {
        let Some(source) = self.source() else {
            self.no_match.emit(());
            return None;
        };
        let rows = source.row_count();
        if rows == 0 || self.query.is_empty() {
            self.no_match.emit(());
            return None;
        }
        let start = self.current_match.get().map_or(0, |row| row.saturating_add(1));
        // One ascending pass both finds the circular next match and accumulates its ordinal,
        // so the draw path does not need a second O(rows) scan (W14-09).
        let mut first_match = None;
        let mut ordinal = 0usize;
        let mut landed = None;
        for row in 0..rows {
            if self.matches_in(&source, row) {
                ordinal += 1;
                if first_match.is_none() {
                    first_match = Some(row);
                }
                if row >= start {
                    landed = Some((row, ordinal));
                    break;
                }
            }
        }
        let Some((row, ordinal)) = landed.or_else(|| first_match.map(|row| (row, 1))) else {
            self.no_match.emit(());
            return None;
        };
        self.current_match.set(Some(row));
        self.current_ordinal.set(ordinal);
        self.match_changed.emit(row);
        self.base.request_redraw();
        Some(row)
    }

    /// Finds the previous matching row before the current one, wrapping at the start.
    pub fn find_previous(&mut self) -> Option<usize> {
        let Some(source) = self.source() else {
            self.no_match.emit(());
            return None;
        };
        let rows = source.row_count();
        if rows == 0 || self.query.is_empty() {
            self.no_match.emit(());
            return None;
        }
        let start = self.current_match.get().unwrap_or(rows);
        // One ascending pass records the ordinal of every match, so the previous match and its
        // ordinal are picked together (W14-09).
        let mut ordinal = 0usize;
        let mut previous_before = None;
        let mut last_match = None;
        for row in 0..rows {
            if self.matches_in(&source, row) {
                ordinal += 1;
                if row < start {
                    previous_before = Some((row, ordinal));
                }
                last_match = Some((row, ordinal));
            }
        }
        let Some((row, ordinal)) = previous_before.or(last_match) else {
            self.no_match.emit(());
            return None;
        };
        self.current_match.set(Some(row));
        self.current_ordinal.set(ordinal);
        self.match_changed.emit(row);
        self.base.request_redraw();
        Some(row)
    }
}

/// The case-sensitive counterpart of [`FilterOperator::accepts`] for the text operators.
fn matches_case_sensitive(label: Option<&str>, operand: &str, mode: FilterOperator) -> bool {
    let Some(label) = label else {
        return mode == FilterOperator::NotContains;
    };
    match mode {
        FilterOperator::Contains => label.contains(operand),
        FilterOperator::Equals => label == operand,
        FilterOperator::StartsWith => label.starts_with(operand),
        FilterOperator::EndsWith => label.ends_with(operand),
        FilterOperator::NotContains => !label.contains(operand),
        // A numeric comparison has no case; the shared predicate is the only answer.
        other => other.accepts(Some(label), operand),
    }
}

impl Widget for TreeFindBar {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    /// The query/replace fields edit text, so composition text belongs to this control even
    /// though its kind is the shared `Panel` (U3-02).
    fn accepts_ime_input(&self) -> bool {
        true
    }
    /// A closed bar paints nothing, so it must not accept a press over its rectangle.
    fn contains_point(&self, point: Point) -> bool {
        self.visible && self.base.contains_point_with_touch_expansion(point)
    }
    fn set_state_theme_hook(&mut self) {
        crate::style::reapply_active_theme_state(self);
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }
    fn size_hint(&self) -> Size {
        Size::new(260, 28)
    }
    /// A find bar owns the keyboard while it is open, so Tab must be able to reach it.
    ///
    /// Its kind is `Panel`, which `WidgetKind::wants_keyboard_focus` does not list; without this
    /// override the bar could not be focused by click or by Tab, and Ctrl+F left the keys in the
    /// document behind it.
    fn is_focusable(&self) -> bool {
        true
    }
    impl_draw_bridge!();
    impl_widget_property_hooks!();
    fn event_signal_dyn(&self, name: &str) -> Option<EventSignalRef> {
        match name {
            "match_changed" => {
                Some(EventSignalRef::mapped("match_changed", &self.match_changed, |row| {
                    CapabilityValue::UInt(*row as u64)
                }))
            }
            "closed" => {
                Some(EventSignalRef::mapped("closed", &self.closed, |_| CapabilityValue::Null))
            }
            "no_match" => {
                Some(EventSignalRef::mapped("no_match", &self.no_match, |_| CapabilityValue::Null))
            }
            _ => None,
        }
    }
}

impl Draw for TreeFindBar {
    fn draw(&mut self, context: &mut RenderContext) {
        if !self.visible {
            return;
        }
        let rect = self.base.geometry();
        let palette = crate::style::palette_shared();
        let surface =
            palette.as_ref().map(|colors| colors.surface_container).unwrap_or(Color::WHITE);
        let ink = palette.as_ref().map(|colors| colors.foreground).unwrap_or(Color::BLACK);
        let border = palette
            .as_ref()
            .map(|colors| colors.outline_variant)
            .unwrap_or_else(|| surface.blend(&ink, 0.25));
        context.fill_rounded_rect(rect, 4, surface);
        crate::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            border,
            1,
        );
        let font = effective_font(self.base.style());
        let query_empty = self.query.is_empty();
        // The displayed text changes only with the query, so a still bar reuses the last frame's
        // `String` instead of cloning the query on every paint.
        let mut cache = self.display_cache.borrow_mut();
        if cache.as_ref().is_none_or(|(query, _)| query != &self.query) {
            let text = if query_empty { self.placeholder.clone() } else { self.query.clone() };
            *cache = Some((self.query.clone(), text));
        }
        let label = cache.as_ref().map(|(_, text)| text.as_str()).unwrap_or_default();
        let mut count_cache = self.count_cache.borrow_mut();
        let current = self.current_match.get();
        let total = self.match_count.get();
        let revision = self.search_revision.get();
        let theme_revision = crate::style::theme_revision();
        if count_cache.as_ref().is_none_or(|(rev, cur, sum, theme, _, _)| {
            (*rev, *cur, *sum, *theme) != (revision, current, total, theme_revision)
        }) {
            let ordinal = if query_empty {
                0
            } else if current.is_some() {
                self.current_ordinal.get()
            } else {
                0
            };
            let text = crate::compat::format!("{ordinal} / {total}");
            let width = if query_empty { 0 } else { context.measure_text(&text, font).width };
            *count_cache = Some((revision, current, total, theme_revision, text, width));
        }
        let count_label = if query_empty {
            None
        } else {
            count_cache.as_ref().map(|(_, _, _, _, text, _)| text.as_str())
        };
        let count_width = if query_empty {
            0
        } else {
            count_cache.as_ref().map(|(_, _, _, _, _, width)| width + 10).unwrap_or(0)
        };
        let count_box = Rect::new(
            rect.right().saturating_sub(6 + count_width as i32),
            rect.y,
            count_width,
            rect.height,
        );
        let text_width = rect
            .width
            .saturating_sub(12)
            .saturating_sub(count_width)
            .saturating_sub(if count_width == 0 { 0 } else { 4 });
        let text_box = Rect::new(rect.x + 6, rect.y, text_width, rect.height);
        context.draw_text_fitted_ellipsis(
            text_box,
            label,
            font,
            if query_empty { ink.with_alpha(140) } else { ink },
            HorizontalAlignment::Left,
        );
        if let Some(count_label) = count_label {
            context.draw_text_fitted_ellipsis(
                count_box,
                count_label,
                font,
                ink.with_alpha(160),
                HorizontalAlignment::Right,
            );
        }
        drop(count_cache);
        // The uncommitted IME composition is painted after the query with an underline, so a
        // CJK composition is visible before it is confirmed. The anchor and the run are both
        // bounded by the query's own text box: `rect.x + 6 + query_width` ran past the bar for a
        // query longer than it, and the parent's clip then erased the composition the user was
        // still typing.
        if !self.preedit.is_empty() {
            let query_width = context.measure_text(&self.query, font).width as i32;
            let preedit_x = crate::widget::text_utils::composition_x(query_width, text_box);
            let line = context.text_line(rect, font);
            let preedit_width = (context.measure_text(&self.preedit, font).width as i32)
                .min(text_box.right() - preedit_x)
                .max(0);
            context.push_clip(text_box.x, text_box.y, text_box.width, text_box.height);
            context.draw_text(
                Point::new(preedit_x, line.y),
                &self.preedit,
                font,
                ink,
                HorizontalAlignment::Left,
            );
            let underline_y = line.y + line.height as i32 - 1;
            context.draw_line(
                Point::new(preedit_x, underline_y),
                Point::new(preedit_x + preedit_width, underline_y),
                ink,
            );
            context.pop_clip();
        }

        // Tab and Shortcut focus must be visible here as on every other control (U3-04). The bar
        // opens focused, so without a ring "open and focused" painted the same constant surface as
        // "open and unfocused". A closed bar returns before this point and is unchanged.
        let ring_radius = self.base.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring(context, rect, ring_radius);
    }
}

impl EventHandler for TreeFindBar {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() || !self.visible {
            return;
        }
        match event {
            Event::KeyPress { key: ESCAPE, .. } => self.close(),
            Event::KeyPress { key: ENTER, modifiers } => {
                // Enter advances; the shift bit means "go back", matching the grid bar.
                if *modifiers & 1 != 0 {
                    let _ = self.find_previous();
                } else {
                    let _ = self.find_next();
                }
            }
            Event::KeyPress { key: BACKSPACE, .. } => {
                if self.query.pop().is_some() {
                    self.invalidate_search();
                    self.base.request_redraw();
                }
            }
            Event::TextInput { text } => {
                self.preedit.clear();
                self.query.push_str(text);
                self.invalidate_search();
                self.base.request_redraw();
            }
            Event::ImeCommit { text } => {
                self.preedit.clear();
                self.query.push_str(text);
                self.invalidate_search();
                self.base.request_redraw();
            }
            Event::ImePreedit { text, .. } => {
                self.preedit = text.clone();
                self.base.request_redraw();
            }
            _ => {}
        }
    }
}

impl WidgetProperties for TreeFindBar {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "query" => Ok(CapabilityValue::String(self.query.clone())),
            "case_sensitive" => Ok(CapabilityValue::Bool(self.case_sensitive)),
            "match_mode" => Ok(CapabilityValue::String(self.match_mode.as_str().to_string())),
            "current_match" => {
                Ok(CapabilityValue::UInt(self.current_match.get().map_or(0, |row| row as u64)))
            }
            "match_count" => Ok(CapabilityValue::UInt(self.match_count.get() as u64)),
            "auto_scroll" => Ok(CapabilityValue::Bool(self.auto_scroll)),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "query" => {
                self.set_query(expect_string(value)?);
                Ok(())
            }
            "case_sensitive" => {
                self.set_case_sensitive(expect_bool(value)?);
                Ok(())
            }
            "match_mode" => {
                let token = expect_string(value)?;
                let mode =
                    FilterOperator::from_name(&token).ok_or(CapabilityAccessError::OutOfRange)?;
                self.set_match_mode(mode);
                Ok(())
            }
            "current_match" => {
                // Read-only: the match cursor is the search's own output. Answer the read-only
                // verdict before inspecting the payload, which is what the declaration test
                // expects from a property marked read-only.
                let _ = value;
                Err(CapabilityAccessError::ReadOnlyProperty)
            }
            "match_count" => {
                // Read-only: the total is recomputed from the bound source, never assigned.
                let _ = value;
                Err(CapabilityAccessError::ReadOnlyProperty)
            }
            "auto_scroll" => {
                self.set_auto_scroll(expect_bool(value)?);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "query",
            "case_sensitive",
            "match_mode",
            "current_match",
            "match_count",
            "auto_scroll",
            BASE_PROPERTY_NAMES
        ]
    }

    fn property_tokens(&self, name: &str) -> &'static [&'static str] {
        match name {
            "match_mode" => FilterOperator::TOKENS,
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rows(Vec<&'static str>);

    impl TreeSearchSource for Rows {
        fn row_count(&self) -> usize {
            self.0.len()
        }
        fn row_label(&self, row: usize) -> &str {
            self.0.get(row).copied().unwrap_or("")
        }
    }

    fn bar() -> TreeFindBar {
        let mut bar = TreeFindBar::new(Rect::new(0, 0, 260, 28));
        bar.set_data_source(Arc::new(Rows(vec!["alpha", "beta", "alphabet", "gamma"])));
        bar.open();
        bar
    }

    #[test]
    fn find_next_wraps_and_reports_each_match() {
        let mut bar = bar();
        bar.set_query("alpha");
        assert_eq!(bar.find_next(), Some(0));
        assert_eq!(bar.find_next(), Some(2));
        assert_eq!(bar.find_next(), Some(0), "navigation wraps at the end");
    }

    /// Navigation maintains the one-based ordinal without a second scan (W14-09).
    #[test]
    fn navigation_tracks_the_match_ordinal() {
        // Searching backwards from no cursor lands on the last match with the total ordinal.
        let mut fresh = bar();
        fresh.set_query("alpha");
        assert_eq!(fresh.find_previous(), Some(2));
        assert_eq!(fresh.current_ordinal.get(), 2);

        let mut bar = bar();
        bar.set_query("alpha");
        assert_eq!(bar.find_next(), Some(0));
        assert_eq!(bar.current_ordinal.get(), 1);
        assert_eq!(bar.find_next(), Some(2));
        assert_eq!(bar.current_ordinal.get(), 2);
        assert_eq!(bar.find_previous(), Some(0));
        assert_eq!(bar.current_ordinal.get(), 1);
        assert_eq!(bar.find_previous(), Some(2), "backward navigation wraps too");
        assert_eq!(bar.current_ordinal.get(), 2);

        // A new query clears the cursor and its ordinal.
        bar.set_query("beta");
        assert_eq!(bar.current_ordinal.get(), 0);
    }

    /// The count cache keys the measured label width alongside the text (W14-09).
    #[test]
    fn the_count_label_width_is_cached_with_the_label() {
        let _guard = crate::style::theme_test_guard();
        let mut bar = bar();
        bar.set_query("alpha");
        assert_eq!(bar.find_next(), Some(0));
        crate::widget::svg::render_to_svg(&mut bar);
        let (text, width) = {
            let cache = bar.count_cache.borrow();
            let (_, _, _, _, text, width) = cache.as_ref().expect("count cache populated");
            (text.clone(), *width)
        };
        assert_eq!(text, "1 / 2");
        assert!(width > 0, "the cached width comes from the measured label");

        // A second paint reuses the cached label and width unchanged.
        crate::widget::svg::render_to_svg(&mut bar);
        {
            let cache = bar.count_cache.borrow();
            let (_, _, _, _, text2, width2) = cache.as_ref().expect("count cache populated");
            assert_eq!(text2, &text);
            assert_eq!(*width2, width);
        }

        // Moving to the next match rewrites the cached label and keeps its width cached.
        assert_eq!(bar.find_next(), Some(2));
        crate::widget::svg::render_to_svg(&mut bar);
        let cache = bar.count_cache.borrow();
        let (_, _, _, _, text3, width3) = cache.as_ref().expect("count cache populated");
        assert_eq!(text3, "2 / 2");
        assert_eq!(*width3, width);
    }

    #[test]
    fn find_previous_wraps_and_case_sensitivity_is_honoured() {
        let mut bar = bar();
        bar.set_query("alpha");
        assert_eq!(bar.find_previous(), Some(2));
        bar.set_query("ALPHA");
        assert_eq!(bar.find_next(), Some(0), "default matching folds case");
        bar.set_case_sensitive(true);
        assert_eq!(bar.find_next(), None);
    }

    #[test]
    fn the_published_properties_route_through_the_bar() {
        let mut bar = bar();
        bar.set("query", CapabilityValue::String("beta".into())).unwrap();
        bar.set("match_mode", CapabilityValue::String("starts_with".into())).unwrap();
        assert_eq!(bar.get("match_mode").unwrap(), CapabilityValue::String("starts_with".into()));
        assert_eq!(
            bar.set("current_match", CapabilityValue::UInt(1)),
            Err(CapabilityAccessError::ReadOnlyProperty)
        );
    }

    /// `match_count` is published read-only so a runtime or designer can read the painted
    /// total (W14-08).
    #[test]
    fn match_count_is_a_published_read_only_property() {
        let mut bar = bar();
        bar.set_query("alpha");
        assert!(bar.property_names().contains(&"match_count"));
        assert_eq!(bar.get("match_count").unwrap(), CapabilityValue::UInt(2));
        assert_eq!(
            bar.set("match_count", CapabilityValue::UInt(9)),
            Err(CapabilityAccessError::ReadOnlyProperty)
        );
    }

    /// A Tab-focused bar paints a different frame from an open but unfocused one (W5-28).
    ///
    /// The bar opens focused and painted a constant surface, so the two states were visually
    /// identical. This compares two renders of the same open bar and fails if the ring is not
    /// painted for keyboard focus.
    #[test]
    fn keyboard_focus_changes_the_painted_bar() {
        use crate::event::{Event, EventHandler, FocusReason};

        let _guard = crate::style::theme_test_guard();
        let mut bar = bar();
        let resting = crate::widget::svg::render_to_svg(&mut bar);

        bar.handle_event(&Event::FocusGained { reason: FocusReason::Tab });
        let focused = crate::widget::svg::render_to_svg(&mut bar);
        assert_ne!(resting, focused, "a Tab-focused find bar must paint a distinct frame");
    }
    /// S3-08: hiding the bar is not closing it.
    #[test]
    fn hiding_a_find_bar_does_not_emit_closed() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut bar = TreeFindBar::new(Rect::new(0, 0, 240, 28));
        let closes = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&closes);
        bar.closed.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        bar.open();
        crate::widget::Widget::set_visible(&mut bar, false);
        assert_eq!(closes.load(Ordering::SeqCst), 0, "a visibility switch is not a close");
        bar.close();
        assert_eq!(closes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn no_match_emits_and_match_count_tracks_the_query() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut bar = bar();
        bar.set_query("alpha");
        assert_eq!(bar.match_count(), 2, "two rows match the initial query");
        assert_eq!(bar.find_next(), Some(0));
        assert_eq!(bar.find_next(), Some(2));

        let misses = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&misses);
        bar.no_match.connect(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        });

        bar.set_query("missing");
        assert_eq!(bar.match_count(), 0);
        assert_eq!(bar.find_next(), None);
        assert_eq!(bar.find_previous(), None);
        assert_eq!(misses.load(Ordering::SeqCst), 2, "both directions report no match");

        bar.set_query("beta");
        assert_eq!(bar.match_count(), 1);
        bar.set_case_sensitive(true);
        bar.set_query("BETA");
        assert_eq!(bar.match_count(), 0, "case sensitivity invalidates the cached count");

        let mut empty = TreeFindBar::new(Rect::new(0, 0, 240, 28));
        let empty_misses = Arc::new(AtomicUsize::new(0));
        let empty_sink = Arc::clone(&empty_misses);
        empty.no_match.connect(move |_| {
            empty_sink.fetch_add(1, Ordering::SeqCst);
        });
        empty.set_query("x");
        assert_eq!(empty.find_next(), None);
        assert_eq!(empty.find_previous(), None);
        assert_eq!(empty_misses.load(Ordering::SeqCst), 2);
    }
}
