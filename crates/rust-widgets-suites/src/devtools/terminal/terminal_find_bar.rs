// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! `TerminalFindBar` — a find strip for [`TerminalView`] (COMP-A2).
//!
//! # Why this is a companion
//!
//! A terminal's scrollback is its log, and the first thing a reader does with a failing log is
//! search it. `TerminalView` owns the buffer but has no search UI; the web view, the markdown
//! editor and the data grid each grew their own strip. This control is the terminal's.
//!
//! The bar owns the query and the navigation cursor. The terminal owns the text, and exposes
//! [`TerminalView::find_matches`] so the bar scans the real scrollback rather than a copy. A
//! widget cannot hold a borrow of another, so [`TerminalFindBar::attach`] snapshots the match set
//! and the rows for display, while the navigation methods take the terminal explicitly and
//! rescan it.
//!
//! # Regex
//!
//! The crate has no `regex` dependency, so this build has no regular-expression engine. The
//! `use_regex` flag is accepted for API parity and matching stays literal;
//! [`TerminalFindBar::regex_supported`] reports `false` so a host can disable the toggle rather
//! than assume it works.

use crate::devtools::terminal::terminal_view::TerminalView;
use rust_widgets::core::{Color, HorizontalAlignment, Rect, Size};
use rust_widgets::event::key_codes::{BACKSPACE, ENTER, ESCAPE};
use rust_widgets::event::{Event, EventHandler};
use rust_widgets::impl_draw_bridge;
use rust_widgets::impl_widget_property_hooks;
use rust_widgets::property_names_of;
use rust_widgets::render::RenderContext;
use rust_widgets::signal::{EventSignalRef, Signal1};
use rust_widgets::widget::capability::coercion::{expect_bool, expect_string};
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::metrics::effective_font;
use rust_widgets::widget::{BaseWidget, Draw, Widget, WidgetKind};

/// Inset around the strip's content.
const BAR_INSET: i32 = 4;
/// Gap between the query field and the match counter.
const BAR_GAP: i32 = 4;
/// Width reserved for the match counter.
const COUNTER_WIDTH: u32 = 64;
/// The width of the accent stripe that carries the highlight colour.
const ACCENT_STRIPE: u32 = 3;

/// Whether this build can interpret `use_regex` as a regular expression.
///
/// Always `false`: the crate compiles no regex engine, so matching is literal. Exposed as a
/// constant and through [`TerminalFindBar::regex_supported`] so a host disables the option
/// instead of discovering the limitation from results.
pub const REGEX_SUPPORTED: bool = false;

/// Resolves the strip's surface, border and ink.
fn find_bar_palette(style: &rust_widgets::style::WidgetStyle) -> (Color, Color, Color) {
    let theme = rust_widgets::style::resolved_theme_style_shared("terminal_find_bar");
    let ink = style
        .text_color
        .or_else(|| theme.as_ref().and_then(|t| t.text_color))
        .unwrap_or(Color::rgb(45, 58, 74));
    let border = style
        .border_color
        .or_else(|| theme.as_ref().and_then(|t| t.border_color))
        .unwrap_or(Color::rgb(168, 184, 201));
    let surface = style
        .background_color
        .or_else(|| theme.as_ref().and_then(|t| t.background_color))
        .unwrap_or(Color::rgb(245, 247, 250));
    (surface, border, ink)
}

/// The strip's `current/total` counter label and the reported pair it was formatted from.
///
/// The text is a pure function of `(match_count, current_match)`, so a repaint re-formats it
/// only when one of the two moved — the same keyed-cache shape as
/// `crate::devtools::diff_viewer::file_list::FileCountsCache`. An empty key means "never built".
#[derive(Default)]
struct CounterCache {
    key: Option<(usize, Option<usize>)>,
    text: String,
}

impl CounterCache {
    /// Returns the label for `counts`, rebuilding the string only when the pair changed.
    fn label(&mut self, counts: (usize, Option<usize>)) -> &str {
        if self.key != Some(counts) {
            let (total, current) = counts;
            self.text = if total == 0 {
                String::from("0/0")
            } else {
                format!("{}/{}", current.map_or(0, |index| index + 1), total)
            };
            self.key = Some(counts);
        }
        &self.text
    }
}

/// A search strip for a terminal's scrollback.
///
/// The bar is hidden until [`Self::open`]. Hiding it does not touch the terminal, and neither
/// does showing it: only [`Self::attach`], [`Self::find_next_in`] and
/// [`Self::find_previous_in`] read the terminal, and none of them writes to it.
pub struct TerminalFindBar {
    base: BaseWidget,
    query: String,
    case_sensitive: bool,
    use_regex: bool,
    match_count: usize,
    /// The zero-based index of the match the bar last selected, if any.
    current_match: Option<usize>,
    /// The colour painted in the accent stripe and used for the current match.
    highlight_color: Option<Color>,
    /// Whether navigation wraps at the ends.
    wrap_search: bool,
    visible: bool,
    /// Whether [`Self::attach`] has seen a terminal.
    attached: bool,
    /// The match set from the last scan, as `(row, column)` pairs.
    matches: Vec<(usize, usize)>,
    /// The plain text of every scrollback row at the last scan.
    rows: Vec<String>,
    /// What [`Self::matches`] and [`Self::rows`] were scanned from: the terminal revision plus
    /// the query, case-sensitivity, and regex flags.
    ///
    /// Navigation compares this key before rescanning, so a repeated next/previous over an
    /// unchanged terminal reuses the match set instead of re-stripping every line.
    rescan_key: Option<(u64, String, bool, bool)>,
    /// The counter label, rebuilt only when the reported pair moves.
    counter_cache: CounterCache,
    /// Emitted with `(total, current)` whenever a scan changes or reports the match set.
    ///
    /// `current` is zero-based and is `0` when there is no current match (including when the
    /// total is `0`).
    pub matches_changed: Signal1<(usize, usize)>,
}

impl TerminalFindBar {
    /// Creates a closed bar with an empty query.
    pub fn new(geometry: Rect) -> Self {
        Self {
            // `TerminalView` has no dedicated `WidgetKind` variant yet, so the bar registers under
            // the existing find-strip kind, exactly as `FindReplaceBar` does.
            base: BaseWidget::new(WidgetKind::SearchBar, geometry, "TerminalFindBar"),
            query: String::new(),
            case_sensitive: false,
            use_regex: false,
            match_count: 0,
            current_match: None,
            highlight_color: None,
            wrap_search: true,
            visible: false,
            attached: false,
            matches: Vec::new(),
            rows: Vec::new(),
            rescan_key: None,
            counter_cache: CounterCache::default(),
            matches_changed: Signal1::new(),
        }
    }

    /// Shows the bar.
    pub fn open(&mut self) {
        if self.visible {
            return;
        }
        self.visible = true;
        self.base.show();
        self.base.request_redraw();
    }

    /// Hides the bar.
    ///
    /// The terminal is untouched; the match set and cursor stay where they were, so reopening
    /// resumes the same search.
    pub fn close(&mut self) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.base.hide();
        self.base.request_redraw();
    }

    /// Whether the bar is showing.
    pub fn is_open(&self) -> bool {
        self.visible
    }

    /// Replaces the query.
    ///
    /// The previously reported counts are invalidated, because they describe the old query. The
    /// next [`Self::attach`] or navigation call scans the terminal again.
    pub fn set_query(&mut self, query: impl Into<String>) {
        let query = query.into();
        if self.query == query {
            return;
        }
        self.query = query;
        self.invalidate_matches();
    }

    /// Returns the query.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Sets whether matching is case-sensitive.
    pub fn set_case_sensitive(&mut self, case_sensitive: bool) {
        if self.case_sensitive == case_sensitive {
            return;
        }
        self.case_sensitive = case_sensitive;
        self.invalidate_matches();
    }

    /// Returns whether matching is case-sensitive.
    pub fn case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    /// Sets whether the query is interpreted as a regular expression.
    ///
    /// The flag is stored and published, but this build has no regex engine, so matching stays
    /// literal. See [`Self::regex_supported`].
    pub fn set_use_regex(&mut self, use_regex: bool) {
        if self.use_regex == use_regex {
            return;
        }
        self.use_regex = use_regex;
        self.invalidate_matches();
    }

    /// Returns whether the query was asked to be a regular expression.
    pub fn use_regex(&self) -> bool {
        self.use_regex
    }

    /// Whether this build can interpret [`Self::use_regex`] as a regular expression.
    ///
    /// Always `false`; see [`REGEX_SUPPORTED`].
    pub const fn regex_supported() -> bool {
        REGEX_SUPPORTED
    }

    /// Reports the total match count and the zero-based current match.
    ///
    /// The current index is clamped into the total; a total of zero clears it. A host that runs
    /// its own search engine uses this to feed the strip, exactly as `FindReplaceBar` does.
    pub fn set_match_count(&mut self, count: usize, current: usize) {
        let current = if count == 0 { None } else { Some(current.min(count - 1)) };
        if self.match_count == count && self.current_match == current {
            return;
        }
        self.match_count = count;
        self.current_match = current;
        // The cached scan describes the terminal, not this host-supplied pair. Dropping its key
        // makes the next navigation scan the terminal again; otherwise a cached hit reported the
        // host's total while `select` indexed a match set that no longer agreed with it.
        self.rescan_key = None;
        self.base.request_redraw();
        // The host-facing route reports its match set like every other path: a host mirroring the
        // counter in its own chrome would otherwise keep the old pair while the bar repaints.
        self.emit_matches();
    }

    /// Returns the reported total match count.
    pub fn match_count(&self) -> usize {
        self.match_count
    }

    /// Returns the zero-based current match, if one has been selected.
    pub fn current_match(&self) -> Option<usize> {
        self.current_match
    }

    /// Sets the colour painted for the search result.
    pub fn set_highlight_color(&mut self, color: Color) {
        if self.highlight_color == Some(color) {
            return;
        }
        self.highlight_color = Some(color);
        self.base.request_redraw();
    }

    /// Returns the explicit highlight colour, or `None` while the accent colour is used.
    pub fn highlight_color(&self) -> Option<Color> {
        self.highlight_color
    }

    /// Sets whether navigation wraps at the ends.
    pub fn set_wrap_search(&mut self, wrap: bool) {
        if self.wrap_search == wrap {
            return;
        }
        self.wrap_search = wrap;
    }

    /// Returns whether navigation wraps at the ends.
    pub fn wrap_search(&self) -> bool {
        self.wrap_search
    }

    /// The match set from the last scan.
    pub fn matches(&self) -> &[(usize, usize)] {
        &self.matches
    }

    /// The plain text of one snapshotted scrollback row.
    pub fn attached_row_text(&self, row: usize) -> Option<&str> {
        self.rows.get(row).map(String::as_str)
    }

    /// Whether [`Self::attach`] has seen a terminal.
    pub fn is_attached(&self) -> bool {
        self.attached
    }

    /// Scans `terminal` for the current query and snapshot its matches and rows.
    ///
    /// The result is reported through [`Self::matches_changed`] even when it is empty, so a
    /// host that attaches a pre-filled bar always receives a count. The terminal's content is
    /// not read into a document that can be modified: only the text is copied.
    pub fn attach(&mut self, terminal: &mut TerminalView) {
        self.attached = true;
        // The scan key carries no terminal identity, and two fresh terminals both report revision
        // 0: reattaching to a different one reused the previous terminal's matches and row
        // snapshot. Attaching is rare, so forcing the scan is cheaper than carrying an identity.
        self.rescan_key = None;
        let _ = self.rescan(terminal);
        self.emit_matches();
        self.base.request_redraw();
    }

    /// Stops describing the attached terminal and clears the snapshot.
    ///
    /// The query is kept, so re-attaching resumes it.
    pub fn detach(&mut self) {
        if !self.attached {
            return;
        }
        self.attached = false;
        self.matches.clear();
        self.rows.clear();
        self.rescan_key = None;
        self.match_count = 0;
        self.current_match = None;
        self.emit_matches();
        self.base.request_redraw();
    }

    /// Rescans `terminal` when the cached scan no longer describes it and selects the next match,
    /// wrapping when [`Self::set_wrap_search`] is on.
    ///
    /// Returns the selected `(row, column)` or `None` when there is no match. A terminal's
    /// content is never changed.
    pub fn find_next_in(&mut self, terminal: &mut TerminalView) -> Option<(usize, usize)> {
        let before = (self.match_count, self.current_match);
        let total = self.rescan(terminal);
        if total == 0 {
            self.report_if_changed(before);
            return None;
        }
        let next = match self.current_match {
            Some(index) if index + 1 < total => index + 1,
            Some(_) if self.wrap_search => 0,
            // A refused step still compares the rescanned counts: the scan may have changed them
            // even though the cursor cannot advance, and a subscriber must hear about that.
            Some(_) => {
                self.report_if_changed(before);
                return None;
            }
            None => 0,
        };
        self.select(next)
    }

    /// Rescans `terminal` when the cached scan no longer describes it and selects the previous
    /// match, wrapping when [`Self::set_wrap_search`] is on.
    ///
    /// With no current match the last match is selected, mirroring
    /// [`Self::find_next_in`] starting at the first.
    pub fn find_previous_in(&mut self, terminal: &mut TerminalView) -> Option<(usize, usize)> {
        let before = (self.match_count, self.current_match);
        let total = self.rescan(terminal);
        if total == 0 {
            self.report_if_changed(before);
            return None;
        }
        let previous = match self.current_match {
            Some(0) if self.wrap_search => total - 1,
            Some(0) => {
                self.report_if_changed(before);
                return None;
            }
            Some(index) => index - 1,
            None => total - 1,
        };
        self.select(previous)
    }

    /// Advances the cursor over the cached match set for the keyboard Enter path.
    ///
    /// The handler cannot rescan a terminal it does not hold, so this walks the snapshot
    /// captured by [`Self::attach`], honouring [`Self::wrap_search`]. Returns whether the
    /// cursor moved.
    fn step_cached(&mut self, forward: bool) -> bool {
        let total = self.matches.len();
        if total == 0 {
            return false;
        }
        let next = if forward {
            match self.current_match {
                Some(index) if index + 1 < total => index + 1,
                Some(_) if self.wrap_search => 0,
                Some(_) => return false,
                None => 0,
            }
        } else {
            match self.current_match {
                Some(0) if self.wrap_search => total - 1,
                Some(0) => return false,
                Some(index) => index - 1,
                None => total - 1,
            }
        };
        self.select(next).is_some()
    }

    /// The rectangle the query text occupies.
    pub fn query_rect(&self) -> Rect {
        let rect = self.geometry();
        let inset = BAR_INSET;
        let available = (rect.width as i32 - inset * 2).max(0);
        let counter_width = COUNTER_WIDTH.min(available as u32);
        let counter_x = rect.x + inset + (available - counter_width as i32);
        let width = (counter_x - BAR_GAP - (rect.x + inset)).max(0) as u32;
        let height = (rect.height as i32 - inset * 2).max(0) as u32;
        Rect::new(rect.x + inset, rect.y + inset, width, height)
    }

    /// The rectangle the match counter occupies.
    pub fn counter_rect(&self) -> Rect {
        let rect = self.geometry();
        let inset = BAR_INSET;
        let available = (rect.width as i32 - inset * 2).max(0);
        let width = COUNTER_WIDTH.min(available as u32);
        let x = rect.x + inset + (available - width as i32);
        let height = (rect.height as i32 - inset * 2).max(0) as u32;
        Rect::new(x, rect.y + inset, width, height)
    }

    /// Replaces the match set and the row snapshot from `terminal` and returns the match count.
    ///
    /// The scan is skipped while the terminal revision and the query options still describe the
    /// cached scan, which is what makes repeated navigation on a large scrollback cheap.
    fn rescan(&mut self, terminal: &TerminalView) -> usize {
        let revision = terminal.revision();
        // Compared field by field so a cache hit does not have to clone the query.
        let cached = self.rescan_key.as_ref().is_some_and(
            |(key_revision, key_query, key_case, key_regex)| {
                *key_revision == revision
                    && key_query == &self.query
                    && *key_case == self.case_sensitive
                    && *key_regex == self.use_regex
            },
        );
        if cached {
            return self.match_count;
        }
        self.matches = terminal.find_matches(&self.query, self.case_sensitive, self.use_regex);
        self.rows.clear();
        for row in 0..terminal.lines().len() {
            if let Some(text) = terminal.plain_row_text(row) {
                self.rows.push(text);
            }
        }
        self.match_count = self.matches.len();
        self.current_match = match self.current_match {
            Some(current) if self.match_count > 0 => Some(current.min(self.match_count - 1)),
            _ => None,
        };
        self.rescan_key = Some((revision, self.query.clone(), self.case_sensitive, self.use_regex));
        self.match_count
    }

    /// Selects match `index`, reporting it and returning its location.
    fn select(&mut self, index: usize) -> Option<(usize, usize)> {
        let location = *self.matches.get(index)?;
        self.current_match = Some(index);
        self.emit_matches();
        self.base.request_redraw();
        Some(location)
    }

    /// Clears the counts and snapshot because the query or its options moved.
    fn invalidate_matches(&mut self) {
        let before = (self.match_count, self.current_match);
        self.match_count = 0;
        self.current_match = None;
        self.matches.clear();
        // The cached scan describes the old query options; dropping the key forces a rescan.
        self.rescan_key = None;
        self.base.request_redraw();
        // The published count is part of the control's state, not just a paint detail: a host that
        // mirrors `matches_changed` would otherwise keep showing the old total.
        self.report_if_changed(before);
    }

    /// Emits the current report.
    fn emit_matches(&self) {
        self.matches_changed.emit((self.match_count, self.current_match.unwrap_or(0)));
    }

    /// Emits only when the counts or the cursor moved.
    fn report_if_changed(&self, before: (usize, Option<usize>)) {
        if before != (self.match_count, self.current_match) {
            self.emit_matches();
        }
    }
}

impl Widget for TerminalFindBar {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("terminal_find_bar")
    }
    /// A closed bar paints nothing, so it must not accept a press over its rectangle.
    fn contains_point(&self, point: rust_widgets::core::Point) -> bool {
        self.visible && self.base.contains_point_with_touch_expansion(point)
    }
    /// A find bar owns the keyboard while it is open, so Tab must be able to reach it.
    fn is_focusable(&self) -> bool {
        true
    }

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }

    fn size_hint(&self) -> Size {
        rust_widgets::widget::metrics::ControlMetrics::implicit_size(
            Size::new(0, 0),
            rust_widgets::style::EdgeOffsets::all(0),
            Size::new(320, 30),
        )
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();

    fn event_signal_dyn(&self, name: &str) -> Option<EventSignalRef> {
        match name {
            "matches_changed" => {
                // DEV-1: the reference must declare the name it was requested under. The bridge
                // refuses a reference whose declared name differs from the one requested, so each
                // spelling gets its own arm and both point at the same signal.
                Some(EventSignalRef::mapped("matches_changed", &self.matches_changed, |value| {
                    CapabilityValue::Tuple(vec![
                        CapabilityValue::UInt(value.0 as u64),
                        CapabilityValue::UInt(value.1 as u64),
                    ])
                }))
            }
            // Legacy spelling (DX-10): the name published before the `on_` prefix was removed.
            "on_matches_changed" => {
                Some(EventSignalRef::mapped("on_matches_changed", &self.matches_changed, |value| {
                    CapabilityValue::Tuple(vec![
                        CapabilityValue::UInt(value.0 as u64),
                        CapabilityValue::UInt(value.1 as u64),
                    ])
                }))
            }
            _ => None,
        }
    }
}

impl WidgetProperties for TerminalFindBar {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "query" => Ok(CapabilityValue::String(self.query.clone())),
            "case_sensitive" => Ok(CapabilityValue::Bool(self.case_sensitive)),
            "use_regex" => Ok(CapabilityValue::Bool(self.use_regex)),
            "wrap_search" => Ok(CapabilityValue::Bool(self.wrap_search)),
            "match_count" => Ok(CapabilityValue::UInt(self.match_count as u64)),
            "visible" => Ok(CapabilityValue::Bool(self.visible)),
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
            "use_regex" => {
                self.set_use_regex(expect_bool(value)?);
                Ok(())
            }
            "wrap_search" => {
                self.set_wrap_search(expect_bool(value)?);
                Ok(())
            }
            // The count is produced by a scan of the terminal, not set by a host: a write here
            // would be overwritten by the next `attach` or navigation call.
            "match_count" => Err(CapabilityAccessError::ReadOnlyProperty),
            // The bar keeps its own visibility flag, and `draw`/`handle_event` read it directly.
            // `open`/`close` are the two halves of the switch and each requests a redraw, so a
            // property write repaints without the host forwarding a frame.
            "visible" => {
                if expect_bool(value)? {
                    self.open();
                } else {
                    self.close();
                }
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "query",
            "case_sensitive",
            "use_regex",
            "wrap_search",
            "match_count",
            "visible",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl EventHandler for TerminalFindBar {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() || !self.visible {
            return;
        }
        match event {
            Event::KeyPress { key: ESCAPE, .. } => self.close(),
            Event::KeyPress { key: ENTER, modifiers } => {
                // Enter advances and Shift+Enter goes back, mirroring `GridFindBar`.
                let shift = rust_widgets::shortcut::Modifiers::from_event_bits(*modifiers)
                    .contains(rust_widgets::shortcut::Modifiers::SHIFT);
                self.step_cached(!shift);
            }
            Event::TextInput { text } => {
                if text.is_empty() {
                    return;
                }
                self.query.push_str(text);
                self.invalidate_matches();
            }
            Event::KeyPress { key: BACKSPACE, .. } => {
                if self.query.pop().is_none() {
                    return;
                }
                self.invalidate_matches();
            }
            _ => { /* Other events are not relevant. */ }
        }
    }
}

impl Draw for TerminalFindBar {
    fn draw(&mut self, context: &mut RenderContext) {
        if !self.visible {
            return;
        }
        let rect = self.geometry();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        let style = self.base.style();
        let (surface, border, ink) = find_bar_palette(style);
        let accent = self.highlight_color.unwrap_or_else(|| {
            rust_widgets::style::palette_shared()
                .as_ref()
                .map(|colors| colors.primary)
                .unwrap_or(Color::PRIMARY)
        });
        let font = effective_font(style);

        context.fill_rounded_rect(rect, 2, surface);
        rust_widgets::widget::draw::stroke_surface_border(context, rect, [2, 2, 2, 2], border, 1);
        context.fill_rect(Rect::new(rect.x, rect.y, ACCENT_STRIPE, rect.height), accent);

        let query_rect = self.query_rect();
        if self.query.is_empty() {
            // A muted prompt rather than an empty field, so an open bar says what it wants.
            context.draw_text_line_ellipsis(
                query_rect,
                "Find in scrollback",
                font,
                ink.with_alpha(120),
                HorizontalAlignment::Left,
            );
        } else {
            context.draw_text_line_ellipsis(
                query_rect,
                &self.query,
                font,
                ink,
                HorizontalAlignment::Left,
            );
        }

        let counter_rect = self.counter_rect();
        let counts = (self.match_count, self.current_match);
        let counter = self.counter_cache.label(counts);
        context.draw_text_line_ellipsis(
            counter_rect,
            counter,
            font,
            accent,
            HorizontalAlignment::Right,
        );
        crate::veil_if_disabled(&self.base, context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn terminal_with(lines: &[&str]) -> TerminalView {
        let mut terminal = TerminalView::new(Rect::new(0, 0, 500, 260));
        for line in lines {
            terminal.append_output(*line);
        }
        terminal
    }

    fn reports(bar: &mut TerminalFindBar) -> Arc<Mutex<Vec<(usize, usize)>>> {
        let emitted = Arc::new(Mutex::new(Vec::<(usize, usize)>::new()));
        let sink = emitted.clone();
        bar.matches_changed.connect(move |value| {
            if let Ok(mut guard) = sink.lock() {
                guard.push((value.0, value.1));
            }
        });
        emitted
    }

    /// Attaching to a different terminal rescans it, even at the same revision.
    ///
    /// The scan key records the revision and the query options but no terminal identity, and two
    /// fresh terminals both report revision 0 — reattaching reused the first terminal's matches and
    /// row snapshot.
    #[test]
    fn attaching_to_another_terminal_rescans_it() {
        let mut first = terminal_with(&["error here", "error again"]);
        let mut second = terminal_with(&["nothing to find"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_query("error");
        bar.attach(&mut first);
        assert_eq!(bar.match_count(), 2);

        bar.attach(&mut second);
        assert_eq!(bar.match_count(), 0, "the new terminal's matches are counted");
        assert!(bar.matches().is_empty());
        assert_eq!(bar.attached_row_text(0), Some("nothing to find"));
    }

    /// Attach scans the real buffer, reports `(total, 0)`, and leaves the terminal untouched.
    #[test]
    fn attaching_reports_the_match_set_and_leaves_the_terminal_alone() {
        let mut terminal =
            terminal_with(&["\u{1b}[31merror\u{1b}[0m at line", "no error here", "error again"]);
        let before = terminal.lines().to_vec();
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        let emitted = reports(&mut bar);
        bar.set_query("error");
        bar.attach(&mut terminal);

        assert_eq!(bar.match_count(), 3);
        assert_eq!(bar.matches(), &[(0, 0), (1, 3), (2, 0)]);
        assert_eq!(bar.current_match(), None, "attaching reports, it does not select");
        assert_eq!(
            emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![(3, 0)]
        );
        assert_eq!(terminal.lines(), before.as_slice(), "a scan must not rewrite the buffer");
        assert_eq!(bar.attached_row_text(0), Some("error at line"));

        bar.open();
        assert!(bar.is_open());
        bar.close();
        assert!(!bar.is_open());
        assert_eq!(terminal.lines(), before.as_slice(), "visibility must not rewrite the buffer");
    }

    /// Forward and backward navigation walk the matches and wrap at the ends.
    #[test]
    fn navigation_walks_forward_and_back_with_wrapping() {
        let mut terminal = terminal_with(&["a a", "a"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_query("a");
        bar.attach(&mut terminal);

        assert_eq!(bar.find_next_in(&mut terminal), Some((0, 0)));
        assert_eq!(bar.current_match(), Some(0));
        assert_eq!(bar.find_next_in(&mut terminal), Some((0, 2)));
        assert_eq!(bar.find_next_in(&mut terminal), Some((1, 0)));
        assert_eq!(bar.find_next_in(&mut terminal), Some((0, 0)), "next wraps");
        assert_eq!(bar.find_previous_in(&mut terminal), Some((1, 0)), "previous wraps");
    }

    /// With wrapping off, navigation stops at the ends instead of cycling.
    #[test]
    fn wrap_search_off_stops_at_the_ends() {
        let mut terminal = terminal_with(&["a a", "a"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_query("a");
        bar.set_wrap_search(false);
        bar.attach(&mut terminal);

        assert_eq!(bar.find_next_in(&mut terminal), Some((0, 0)));
        assert_eq!(bar.find_next_in(&mut terminal), Some((0, 2)));
        assert_eq!(bar.find_next_in(&mut terminal), Some((1, 0)));
        assert_eq!(bar.find_next_in(&mut terminal), None);
        assert_eq!(bar.current_match(), Some(2), "a refused step keeps the selection");

        assert_eq!(bar.find_previous_in(&mut terminal), Some((0, 2)));
        assert_eq!(bar.find_previous_in(&mut terminal), Some((0, 0)));
        assert_eq!(bar.find_previous_in(&mut terminal), None);
    }

    /// A cached scan is dropped when the terminal or the query moved, so navigation never walks
    /// a stale match set.
    #[test]
    fn navigation_rescans_when_the_terminal_or_query_moves() {
        let mut terminal = terminal_with(&["a"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_query("a");
        bar.attach(&mut terminal);
        assert_eq!(bar.match_count(), 1);

        terminal.append_output("a");
        assert_eq!(bar.find_next_in(&mut terminal), Some((0, 0)));
        assert_eq!(bar.match_count(), 2, "the new row joins the set");
        assert_eq!(bar.find_next_in(&mut terminal), Some((1, 0)));

        bar.set_query("b");
        assert_eq!(bar.find_previous_in(&mut terminal), None, "the new query rescans");
        assert_eq!(bar.match_count(), 0);
    }

    /// A refused step still reports a count the rescan changed.
    #[test]
    fn a_refused_step_still_reports_the_rescanned_count() {
        let mut terminal = terminal_with(&["a", "a"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_query("a");
        bar.set_wrap_search(false);
        bar.attach(&mut terminal);
        assert_eq!(bar.find_next_in(&mut terminal), Some((0, 0)));
        assert_eq!(bar.find_next_in(&mut terminal), Some((1, 0)));

        let emitted = reports(&mut bar);
        // The trim leaves one match, so the cursor clamps to it and cannot advance any further.
        terminal.set_scrollback_lines(1);
        assert_eq!(bar.find_next_in(&mut terminal), None, "the last match cannot advance");
        assert_eq!(bar.current_match(), Some(0));
        assert_eq!(
            emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![(1, 0)],
            "the new total is reported even though the step was refused"
        );
    }

    /// A host-supplied count is clamped into the total, and a zero total clears the cursor.
    #[test]
    fn set_match_count_clamps_the_current_index() {
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_match_count(5, 9);
        assert_eq!(bar.match_count(), 5);
        assert_eq!(bar.current_match(), Some(4));
        bar.set_match_count(2, 0);
        assert_eq!(bar.current_match(), Some(0));
        bar.set_match_count(0, 3);
        assert_eq!(bar.match_count(), 0);
        assert_eq!(bar.current_match(), None);
    }

    /// Navigation scans the terminal, so it replaces a host-supplied count instead of walking a
    /// match set that belongs to a different search engine.
    #[test]
    fn navigation_replaces_a_host_supplied_count() {
        let mut terminal = terminal_with(&["a"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_query("a");
        bar.attach(&mut terminal);

        bar.set_match_count(99, 5);
        assert_eq!(bar.match_count(), 99);

        assert_eq!(bar.find_next_in(&mut terminal), Some((0, 0)));
        assert_eq!(bar.match_count(), 1, "the terminal's own scan is the honest total");
    }

    /// An empty query has no matches, and navigation reports that honestly.
    #[test]
    fn an_empty_query_reports_no_matches() {
        let mut terminal = terminal_with(&["something"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        let emitted = reports(&mut bar);
        bar.attach(&mut terminal);

        assert_eq!(bar.match_count(), 0);
        assert_eq!(bar.find_next_in(&mut terminal), None);
        assert_eq!(bar.find_previous_in(&mut terminal), None);
        assert_eq!(
            emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![(0, 0)],
            "attach reports once; a fruitless step reports nothing new"
        );
    }

    /// The strip's two regions stay inside its rectangle even when the rectangle is tiny.
    #[test]
    fn query_and_counter_rects_stay_inside_a_small_bar() {
        let bar = TerminalFindBar::new(Rect::new(10, 20, 10, 6));
        let query = bar.query_rect();
        let counter = bar.counter_rect();
        assert!(query.x >= 10 && query.right() <= 20, "the query box stays inside");
        assert!(counter.x >= 10 && counter.right() <= 20, "the counter stays inside");
        assert_eq!(query.y, 24);
        assert_eq!(counter.y, 24);
        assert!(query.right() <= counter.x, "the two regions do not overlap");

        let zero = TerminalFindBar::new(Rect::new(0, 0, 0, 0));
        assert_eq!(zero.query_rect().width, 0);
        assert_eq!(zero.counter_rect().width, 0);
    }

    /// No regex engine is compiled in; the flag is stored but matching stays literal.
    #[test]
    fn use_regex_is_reported_unsupported_and_matches_literally() {
        assert!(!TerminalFindBar::regex_supported());
        let mut terminal = terminal_with(&["abc a.c"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_use_regex(true);
        assert!(bar.use_regex());
        bar.set_query("a.c");
        bar.attach(&mut terminal);

        assert_eq!(bar.match_count(), 1, "the dot is literal, not a wildcard");
        assert_eq!(bar.matches(), &[(0, 4)]);
    }

    /// Detaching clears the snapshot and reports the empty set once.
    #[test]
    fn detaching_clears_the_snapshot() {
        let mut terminal = terminal_with(&["error"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        let emitted = reports(&mut bar);
        bar.set_query("error");
        bar.attach(&mut terminal);
        assert!(bar.is_attached());

        bar.detach();
        assert!(!bar.is_attached());
        assert!(bar.matches().is_empty());
        assert_eq!(bar.attached_row_text(0), None);
        assert_eq!(bar.query(), "error", "the query survives a detach");
        assert_eq!(
            emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![(1, 0), (0, 0)]
        );
    }

    /// Enter steps forward through the cached matches and Shift+Enter steps back.
    #[test]
    fn enter_steps_through_cached_matches_and_shift_enter_goes_back() {
        let mut terminal = terminal_with(&["a a", "a"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_query("a");
        bar.attach(&mut terminal);
        bar.open();
        let emitted = reports(&mut bar);

        bar.handle_event(&Event::key_press(ENTER, 0));
        assert_eq!(bar.current_match(), Some(0));
        bar.handle_event(&Event::key_press(ENTER, 0));
        assert_eq!(bar.current_match(), Some(1));
        bar.handle_event(&Event::key_press(ENTER, 0));
        assert_eq!(bar.current_match(), Some(2));
        bar.handle_event(&Event::key_press(ENTER, 0));
        assert_eq!(bar.current_match(), Some(0), "Enter wraps at the end");

        let shift = rust_widgets::shortcut::Modifiers::SHIFT.bits() as u32;
        bar.handle_event(&Event::key_press(ENTER, shift));
        assert_eq!(bar.current_match(), Some(2), "Shift+Enter wraps backwards");
        assert_eq!(
            emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![(3, 0), (3, 1), (3, 2), (3, 0), (3, 2)],
            "each step reports the new cursor"
        );
    }

    /// With wrapping off, Enter and Shift+Enter stop at the ends of the match set.
    #[test]
    fn enter_navigation_stops_at_the_ends_without_wrapping() {
        let mut terminal = terminal_with(&["a", "a"]);
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.set_query("a");
        bar.set_wrap_search(false);
        bar.attach(&mut terminal);
        bar.open();
        let emitted = reports(&mut bar);

        bar.handle_event(&Event::key_press(ENTER, 0));
        assert_eq!(bar.current_match(), Some(0));
        bar.handle_event(&Event::key_press(ENTER, 0));
        assert_eq!(bar.current_match(), Some(1));
        bar.handle_event(&Event::key_press(ENTER, 0));
        assert_eq!(bar.current_match(), Some(1), "the last match cannot advance");

        let shift = rust_widgets::shortcut::Modifiers::SHIFT.bits() as u32;
        bar.handle_event(&Event::key_press(ENTER, shift));
        assert_eq!(bar.current_match(), Some(0));
        bar.handle_event(&Event::key_press(ENTER, shift));
        assert_eq!(bar.current_match(), Some(0), "the first match cannot retreat");
        assert_eq!(
            emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![(2, 0), (2, 1), (2, 0)],
            "a refused step emits nothing"
        );
    }

    /// Escape closes an open bar, and text input edits the query in place.
    #[test]
    fn keyboard_input_edits_the_query_and_escape_closes() {
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        bar.open();
        bar.handle_event(&Event::text_input("err"));
        assert_eq!(bar.query(), "err");
        bar.handle_event(&Event::key_press(BACKSPACE, 0));
        assert_eq!(bar.query(), "er");
        bar.handle_event(&Event::key_press(ESCAPE, 0));
        assert!(!bar.is_open());
    }

    /// A host-supplied match count is reported like every other scan result.
    #[test]
    fn a_host_supplied_count_is_reported() {
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 320, 30));
        let emitted = reports(&mut bar);

        bar.set_match_count(4, 1);

        assert_eq!(bar.get("match_count"), Ok(CapabilityValue::UInt(4)));
        assert_eq!(
            emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![(4, 1)],
            "the counter a host mirrors is kept in step"
        );
    }

    /// A closed bar paints nothing, so it must not swallow a press over its rectangle.
    #[test]
    fn a_closed_bar_does_not_accept_a_press_and_an_open_one_does() {
        use rust_widgets::widget::Widget as _;
        let mut bar = TerminalFindBar::new(Rect::new(10, 20, 320, 30));
        let point = rust_widgets::core::Point::new(40, 32);
        assert!(!bar.contains_point(point), "closed bars are not hit targets");
        bar.open();
        assert!(bar.contains_point(point), "the open bar accepts presses");
        assert!(bar.base().is_visible());
        bar.close();
        assert!(!bar.contains_point(point));
        assert!(!bar.base().is_visible());
    }

    /// Changing the query clears the published count and reports the reset.
    ///
    /// `invalidate_matches` reset the state without emitting, so a host mirroring
    /// `on_matches_changed` kept showing the old total while `get("match_count")` read zero.
    #[test]
    fn a_query_change_reports_the_reset_counts() {
        let mut bar = TerminalFindBar::new(Rect::new(0, 0, 500, 30));
        bar.set_match_count(3, 1);
        let emitted = reports(&mut bar);

        bar.set_query("other");

        assert_eq!(bar.get("match_count"), Ok(CapabilityValue::UInt(0)));
        assert_eq!(
            emitted.lock().ok().map(|guard| guard.clone()).unwrap_or_default(),
            vec![(0, 0)],
            "the reset is an edge a host can mirror"
        );
    }
}
