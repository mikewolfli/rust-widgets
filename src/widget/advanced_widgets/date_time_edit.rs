// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Date-time editor widget.
//!
//! [`DateTimeEdit`] combines the calendar date of
//! [`Date`] with the wall-clock time of [`Time`].
//!
//! # Conventions
//!
//! * The calendar and clock conventions are exactly those of the two component
//!   types: the month and day are **1-based**, the hour is **24-hour**
//!   (`0` = midnight), and a whole second carries into the next minute, hour, or
//!   day.
//! * The widget's range is **inclusive at both ends**, and is compared as a
//!   single [`DateTime`], so `minimum` and `maximum` each constrain the date and
//!   the time together.
//! * [`DateTimeEdit::set_datetime`] rejects an invalid or out-of-range value
//!   silently rather than clamping it.
//! * Ordering is by date first, then by time.
use core::fmt::Write as _;

use crate::core::{Color, HorizontalAlignment, Point, Rect, Size};
use crate::event::{key_codes, Event, EventHandler};
use crate::render::RenderContext;
use crate::shortcut::Key;
use crate::signal::{GenericSignal, Signal1};
use crate::undo::{UndoStack, ValueCommand};
use crate::widget::advanced_widgets::calendar::Calendar;
use crate::widget::advanced_widgets::{date_edit::Date, time_edit::Time};
use crate::widget::capability::access::weekday_to_str;
use crate::widget::capability::coercion::{
    expect_bool, expect_datetime, expect_horizontal_alignment, expect_string, expect_weekday,
    horizontal_alignment_to_str,
};
use crate::widget::capability::properties_trait::{base_property_get, base_property_set};
use crate::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use crate::widget::capability::WidgetProperties;
use crate::widget::input_widgets::shortcut_editor::primary_shortcut_pressed;
use crate::widget::metrics::effective_font;
use crate::widget::{BaseWidget, Draw, Widget, WidgetKind};
use crate::{impl_widget_property_hooks, property_names_of};
use chrono::Weekday;
use std::cell::RefCell;
use std::rc::Rc;

/// Days since `1970-01-01` for a proleptic Gregorian date.
///
/// Howard Hinnant's `days_from_civil`. The calendar rules match [`Date`]'s own (a
/// leap year is divisible by 4, except centuries, except millennia), so the ordinal is
/// exact for every year `i32` represents. A whole-day step used to walk one day at a
/// time — O(days) for a step that is a single subtraction and a single inverse (ADV-002).
fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400; // 0..=399
    let month_index = (i64::from(month) + 9) % 12; // March = 0
    let day_of_year = (153 * month_index + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The inverse of [`days_from_civil`].
///
/// The year is returned as `i64` because an ordinal far outside the `i32` year range is
/// representable; the caller clamps it rather than wrapping on the cast.
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097; // 0..=146096
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153; // 0..=11
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u8;
    let month = (if month_prime < 10 { month_prime + 3 } else { month_prime - 9 }) as u8;
    if month <= 2 {
        year += 1;
    }
    (year, month, day)
}

/// Combined date-time value.
///
/// This is a plain pair: the fields are public, so they can be replaced
/// directly and no validation happens on assignment. Call [`DateTime::is_valid`]
/// to check the combination, or use [`DateTimeEdit::set_datetime`], which does
/// that check for you.
///
/// `Ord` compares the date first and the time only when the dates are equal, so
/// the ordering is chronological.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DateTime {
    /// Calendar part; see [`Date`] for the 1-based month/day convention.
    pub date: Date,
    /// Time-of-day part; see [`Time`] for the 24-hour convention.
    pub time: Time,
}
impl DateTime {
    /// Combines `date` and `time` without validating either.
    pub fn new(date: Date, time: Time) -> Self {
        Self { date, time }
    }
    /// Returns `true` when both the date and the time are individually valid.
    ///
    /// Because [`Time`] clamps on construction, in practice this reduces to
    /// [`Date::is_valid`].
    pub fn is_valid(&self) -> bool {
        self.date.is_valid() && self.time.is_valid()
    }
}
/// Formats the value as `"<date> <time>"`, i.e. `YYYY-MM-DD HH:MM:SS`.
///
/// The two components use their own `Display` implementations, so the fields
/// are zero-padded and the millisecond component is omitted. This is the
/// spelling [`crate::widget::capability::coercion::expect_datetime`] parses
/// back, split on the first space; the round-trip loses any non-zero
/// milliseconds, exactly as the components' own round-trips do.
impl std::fmt::Display for DateTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.date, self.time)
    }
}
/// One editable component of a date-time field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateTimeSection {
    /// The year component.
    Year,
    /// The month component.
    Month,
    /// The day component.
    Day,
    /// The hour component.
    Hour,
    /// The minute component.
    Minute,
    /// The second component.
    Second,
}

impl DateTimeSection {
    /// The sections in reading order.
    const ORDER: [Self; 6] =
        [Self::Year, Self::Month, Self::Day, Self::Hour, Self::Minute, Self::Second];

    /// The next section, wrapping.
    pub const fn next(self) -> Self {
        match self {
            Self::Year => Self::Month,
            Self::Month => Self::Day,
            Self::Day => Self::Hour,
            Self::Hour => Self::Minute,
            Self::Minute => Self::Second,
            Self::Second => Self::Year,
        }
    }

    /// The previous section, wrapping.
    pub const fn previous(self) -> Self {
        match self {
            Self::Year => Self::Second,
            Self::Month => Self::Year,
            Self::Day => Self::Month,
            Self::Hour => Self::Day,
            Self::Minute => Self::Hour,
            Self::Second => Self::Minute,
        }
    }

    /// The index in [`Self::ORDER`].
    const fn index(self) -> usize {
        match self {
            Self::Year => 0,
            Self::Month => 1,
            Self::Day => 2,
            Self::Hour => 3,
            Self::Minute => 4,
            Self::Second => 5,
        }
    }

    /// Digits the section collects before the buffer is trimmed.
    const fn digit_capacity(self) -> usize {
        match self {
            Self::Year => 4,
            _ => 2,
        }
    }
}

/// Date-time editor widget.
///
/// Shows a combined date and time and allows them to be changed one second at a
/// time (see [`DateTimeEdit::step_up`] / [`DateTimeEdit::step_down`]), one
/// component at a time via [`DateTimeEdit::set_date`] / [`DateTimeEdit::set_time`],
/// or through the keyboard (Up/Down step, Ctrl+Z/Ctrl+Y undo and redo).
///
/// The accepted range defaults to `1752-09-14 00:00:00.000 ..=
/// 9999-12-31 23:59:59.999` and is inclusive at both ends.
///
/// # Display format
///
/// [`DateTimeEdit::display_format`] holds a format pattern string that is
/// exposed as a property and is interpreted when the widget paints, through the
/// shared `super::date_edit::format_with_pattern_into` substituter. A pattern
/// with no recognised token falls back to `YYYY-MM-DD HH:MM:SS`.
/// `YYYY-MM-DD HH:MM:SS` spelling. The pattern is stored and round-tripped, not
/// yet applied when painting.
pub struct DateTimeEdit {
    base: BaseWidget,
    datetime: DateTime,
    minimum: DateTime,
    maximum: DateTime,
    display_format: String,
    /// Whether the field shows the calendar affordance (a 16 px arrow zone).
    calendar_popup: bool,
    /// Whether the month grid is currently showing.
    calendar_open: bool,
    /// Emitted with the new open state when the calendar grid is shown or hidden.
    pub popup_visibility_changed: Signal1<bool>,
    /// How the field's value is aligned within its own box.
    ///
    /// Horizontal only: the value is centred vertically in the field, so a `top`/`bottom` value
    /// would be one this control could never honour —
    /// [`crate::widget::capability::coercion::expect_horizontal_alignment`] refuses those rather
    /// than accepting a write that does nothing. Defaults to left.
    alignment: crate::core::Alignment,
    /// Emitted with the new value after every accepted change, including changes
    /// produced by [`DateTimeEdit::undo`] and [`DateTimeEdit::redo`]. Not emitted
    /// when a change is rejected or when the value is already the requested one.
    pub datetime_changed: Signal1<DateTime>,
    /// Emitted with the new date part when it changes, so a subscriber interested only in
    /// the date does not have to filter `datetime_changed` payloads.
    pub date_changed: Signal1<Date>,
    /// Emitted with the new time part when it changes, the time counterpart of
    /// [`Self::date_changed`].
    pub time_changed: Signal1<Time>,
    /// Emitted when editing is committed: Enter, Escape, or focus leaving the field.
    pub editing_finished: GenericSignal,
    /// Emitted with the new value whenever undo availability changes (W7-13).
    ///
    /// The value is [`Self::can_undo`] after the change, so a host can bind an undo affordance's
    /// enabled state without polling. Emitted only when the answer *changes*, the same contract
    /// `search_bar` / `inplace_editor` / `combobox` publish.
    pub undo_available: Signal1<bool>,
    /// Emitted with the new value whenever redo availability changes (W7-13).
    pub redo_available: Signal1<bool>,
    /// The availability last announced through [`Self::undo_available`].
    undo_available_announced: bool,
    /// The availability last announced through [`Self::redo_available`].
    redo_available_announced: bool,
    undo_stack: UndoStack,
    history_target: Rc<RefCell<DateTime>>,
    restoring_history: bool,
    /// The section the user is editing, or `None` for whole-second stepping.
    current_section: Option<DateTimeSection>,
    /// Digits typed into the active section.
    digit_buffer: String,
    /// Whether the value paints a spin-button pair.
    spin_buttons: bool,
    /// The calendar grid's reveal.
    calendar_reveal: crate::widget::menu_toolbar::popup_reveal::PopupReveal,
    /// Text painted instead of the value at the minimum.
    special_value_text: Option<String>,
    /// The embedded [`Calendar`] that owns the popup's month grid.
    calendar: Calendar,
    /// The first column of the popup's month grid.
    calendar_first_day: Weekday,
    /// Emitted after the embedded calendar becomes visible.
    pub calendar_opened: GenericSignal,
    /// Emitted after the embedded calendar is dismissed.
    pub calendar_closed: GenericSignal,
    /// Whether the embedded calendar's geometry and accepted range must be pushed again (K-P02).
    ///
    /// The open popup's event paths used to call `sync_calendar_page` on every pointer move and
    /// key press, re-setting geometry and bounds (each a repaint request) for facts that had not
    /// changed. Only opening the popup, a range change, a first-day change or a field move can
    /// change them, so those mark this flag and the event paths just read it.
    calendar_sync_dirty: bool,
    /// The popup rectangle last pushed into the embedded calendar.
    calendar_sync_rect: Rect,
    /// The value text `draw` spells for the field.
    ///
    /// Same reason as `DateEdit::value_text_scratch`: the substituter writes into a caller's
    /// buffer, and a fresh `String` per frame allocated on its first push.
    value_text_scratch: crate::compat::RefCell<String>,
    /// The section boxes measured from the last painted run.
    ///
    /// `section_zone` has no renderer, so it answers from this cache after a paint and from the
    /// documented equal-sixths approximation before one.
    section_zone_cache: crate::compat::RefCell<super::date_edit::SectionZoneCache<6>>,
}
impl DateTimeEdit {
    /// Creates a date-time editor occupying `geometry`.
    ///
    /// The initial value is midnight on [`Date::today`], the accepted range is
    /// `1752-09-14 00:00:00.000 ..= 9999-12-31 23:59:59.999` (inclusive), the
    /// display format is `"yyyy-MM-dd HH:mm:ss"`, and the calendar popup is
    /// disabled.
    pub fn new(geometry: Rect) -> Self {
        let min_dt = DateTime::new(Date::new(1752, 9, 14), Time::new(0, 0, 0, 0));
        let max_dt = DateTime::new(Date::new(9999, 12, 31), Time::new(23, 59, 59, 999));
        let now = DateTime::new(Date::today(), Time::new(0, 0, 0, 0));
        Self {
            base: BaseWidget::new(WidgetKind::DateTimePicker, geometry, "DateTimeEdit"),
            datetime: now,
            minimum: min_dt,
            maximum: max_dt,
            display_format: "yyyy-MM-dd HH:mm:ss".to_string(),
            calendar_popup: false,
            calendar_open: false,
            popup_visibility_changed: Signal1::new(),
            alignment: crate::core::Alignment::Left,
            datetime_changed: Signal1::new(),
            date_changed: Signal1::new(),
            time_changed: Signal1::new(),
            editing_finished: GenericSignal::new(),
            undo_available: Signal1::new(),
            redo_available: Signal1::new(),
            undo_available_announced: false,
            redo_available_announced: false,
            undo_stack: UndoStack::new(),
            history_target: Rc::new(RefCell::new(now)),
            restoring_history: false,
            current_section: None,
            digit_buffer: String::new(),
            spin_buttons: false,
            calendar_reveal: crate::widget::menu_toolbar::popup_reveal::PopupReveal::new(false),
            special_value_text: None,
            calendar: {
                let mut calendar = Calendar::new(super::date_edit::calendar_popup_rect(geometry));
                calendar.set_first_day_of_week(Weekday::Sun);
                calendar
            },
            calendar_first_day: Weekday::Sun,
            calendar_opened: GenericSignal::new(),
            calendar_closed: GenericSignal::new(),
            calendar_sync_dirty: true,
            calendar_sync_rect: Rect::new(0, 0, 0, 0),
            value_text_scratch: crate::compat::RefCell::new(String::new()),
            section_zone_cache: crate::compat::RefCell::new(Default::default()),
        }
    }
    /// Returns the current combined value.
    pub fn datetime(&self) -> DateTime {
        self.datetime
    }
    /// How the field's value is aligned within its own box.
    pub fn alignment(&self) -> crate::core::Alignment {
        self.alignment
    }

    /// Sets how the field's value is aligned within its own box.
    ///
    /// Horizontal only. A `top`/`bottom` alignment is **ignored**, because the value is centred
    /// vertically in the field by the field's own layout — the property route refuses it through
    /// [`crate::widget::capability::coercion::expect_horizontal_alignment`], and this setter
    /// matching that keeps the two entry points from disagreeing.
    pub fn set_alignment(&mut self, alignment: crate::core::Alignment) {
        if alignment.to_horizontal().is_none() || self.alignment == alignment {
            return;
        }
        self.alignment = alignment;
        self.base.request_redraw();
    }
    /// Returns the date part of the current value.
    pub fn date(&self) -> Date {
        self.datetime.date
    }
    /// Returns the time part of the current value.
    pub fn time(&self) -> Time {
        self.datetime.time
    }
    /// Returns the inclusive lower bound accepted by
    /// [`DateTimeEdit::set_datetime`].
    ///
    /// Defaults to `1752-09-14 00:00:00.000`.
    pub fn minimum_datetime(&self) -> DateTime {
        self.minimum
    }
    /// Returns the inclusive upper bound accepted by
    /// [`DateTimeEdit::set_datetime`].
    ///
    /// Defaults to `9999-12-31 23:59:59.999`.
    pub fn maximum_datetime(&self) -> DateTime {
        self.maximum
    }
    /// Returns the stored display-format pattern.
    ///
    /// The pattern is applied by the next paint; see
    /// `super::date_edit::format_with_pattern_into` for the token table.
    pub fn display_format(&self) -> &str {
        &self.display_format
    }
    /// Returns whether the calendar affordance is enabled.
    ///
    /// Defaults to `false`. This is the affordance flag, not the open state; see
    /// [`DateTimeEdit::calendar_open`].
    pub fn calendar_popup(&self) -> bool {
        self.calendar_popup
    }
    /// Returns whether the month grid is currently showing.
    pub fn calendar_open(&self) -> bool {
        self.calendar_open
    }
    /// Sets the combined date-time, subject to validity and the accepted range.
    ///
    /// The assignment happens only when `dt` satisfies [`DateTime::is_valid`],
    /// falls within `minimum ..= maximum` (both inclusive), and differs from the
    /// current value; otherwise the call is a no-op and the previous value is
    /// kept. Out-of-range input is therefore **rejected, not clamped**.
    ///
    /// # Side effects
    ///
    /// On a successful change, an undo entry is pushed (unless this call comes
    /// from [`DateTimeEdit::undo`] / [`DateTimeEdit::redo`]), `datetime_changed`
    /// is emitted with the new value, and a redraw is requested.
    pub fn set_datetime(&mut self, dt: DateTime) {
        if dt.is_valid() && dt >= self.minimum && dt <= self.maximum && self.datetime != dt {
            let before = self.datetime;
            self.datetime = dt;
            if !self.restoring_history {
                *self.history_target.borrow_mut() = self.datetime;
                self.undo_stack.push(Box::new(ValueCommand::new(
                    self.history_target.clone(),
                    before,
                    self.datetime,
                    "Edit date-time",
                    "date_time_edit",
                )));
            }
            self.refresh_edit_capabilities();
            self.datetime_changed.emit(dt);
            if before.date != dt.date {
                self.date_changed.emit(dt.date);
            }
            if before.time != dt.time {
                self.time_changed.emit(dt.time);
            }
            self.base.request_redraw();
        }
    }
    /// Replaces only the date, keeping the current time part.
    ///
    /// Delegates to [`DateTimeEdit::set_datetime`], so the combined value is
    /// validated against the accepted range as a whole: a date that is in range
    /// on its own may still be rejected when the retained time pushes the
    /// combination outside `minimum ..= maximum`.
    pub fn set_date(&mut self, date: Date) {
        self.set_datetime(DateTime::new(date, self.datetime.time));
    }
    /// Replaces only the time, keeping the current date part.
    ///
    /// Delegates to [`DateTimeEdit::set_datetime`] and is subject to the same
    /// whole-value range check; see [`DateTimeEdit::set_date`].
    pub fn set_time(&mut self, time: Time) {
        self.set_datetime(DateTime::new(self.datetime.date, time));
    }
    /// Sets the inclusive lower bound for accepted values.
    ///
    /// The current value is clamped up into the new range, so the widget never holds
    /// a value below its own minimum — which would make every later
    /// [`DateTimeEdit::set_datetime`] call fail silently. A minimum above the current
    /// maximum raises the maximum with it, so the accepted range is never empty.
    pub fn set_minimum_datetime(&mut self, dt: DateTime) {
        if self.minimum == dt && self.maximum >= dt {
            return;
        }
        self.minimum = dt;
        if self.maximum < dt {
            self.maximum = dt;
        }
        self.calendar_sync_dirty = true;
        self.clamp_to_range();
        self.base.request_redraw();
    }
    /// Sets the inclusive upper bound for accepted values.
    ///
    /// The current value is clamped down into the new range, like
    /// [`DateTimeEdit::set_minimum_datetime`] clamps up. A maximum below the minimum keeps
    /// the minimum authoritative: the maximum rises back to it.
    pub fn set_maximum_datetime(&mut self, dt: DateTime) {
        let maximum = dt.max(self.minimum);
        if self.maximum == maximum {
            return;
        }
        self.maximum = maximum;
        self.calendar_sync_dirty = true;
        self.clamp_to_range();
        self.base.request_redraw();
    }
    /// Moves the current value inside `minimum..=maximum` if it fell outside.
    ///
    /// Called by both bound setters so "the value is within the range" holds after
    /// any sequence of calls. The value change is announced (`datetime_changed` and, by
    /// what moved, the date/time signals) and the history mirror is kept on the value the
    /// widget now holds. No undo entry is pushed: undoing a bound change would restore a
    /// value below the widget's own minimum. See [`clamp_ordered_range`] for why an
    /// inverted range resolves to `minimum`.
    fn clamp_to_range(&mut self) {
        let clamped = super::clamp_ordered_range(self.datetime, self.minimum, self.maximum);
        if clamped != self.datetime {
            let before = self.datetime;
            self.datetime = clamped;
            *self.history_target.borrow_mut() = clamped;
            self.datetime_changed.emit(clamped);
            if before.date != clamped.date {
                self.date_changed.emit(clamped.date);
            }
            if before.time != clamped.time {
                self.time_changed.emit(clamped.time);
            }
            self.base.request_redraw();
        }
    }
    /// Stores the display-format pattern.
    ///
    /// The pattern is applied by the next paint; see
    /// `super::date_edit::format_with_pattern_into` for the token table.
    pub fn set_display_format(&mut self, fmt: String) {
        if self.display_format == fmt {
            return;
        }
        self.display_format = fmt;
        self.base.request_redraw();
    }
    /// Enables or disables the calendar affordance.
    ///
    /// With it set, the field paints a 16 px arrow zone at its trailing edge; the month grid is
    /// painted only while [`DateTimeEdit::calendar_open`] is true. Disabling the affordance also
    /// closes an open grid.
    pub fn set_calendar_popup(&mut self, popup: bool) {
        if self.calendar_popup == popup {
            return;
        }
        self.calendar_popup = popup;
        if !popup {
            self.set_calendar_open(false);
        }
        self.base.request_redraw();
    }

    /// Shows or hides the month grid.
    ///
    /// Opening requires the affordance to be enabled. The new state is announced through
    /// `popup_visibility_changed` so a host can close its other popups, and a redraw is
    /// requested.
    pub fn set_calendar_open(&mut self, open: bool) {
        let open = open && self.calendar_popup;
        if self.calendar_open == open {
            return;
        }
        if open {
            self.sync_calendar_open_state();
        }
        self.calendar_open = open;
        self.calendar_reveal.set_open(open);
        // The grid is painted below the field, outside `geometry()`; the grab is what makes a press
        // inside the visible calendar reach this control instead of being swallowed.
        #[cfg(not(alloc_frugal))]
        if open {
            crate::widget::runtime::set_popup_grab(self.base.id());
        } else {
            crate::widget::runtime::clear_popup_grab_for(self.base.id());
        }
        self.popup_visibility_changed.emit(open);
        if open {
            self.calendar_opened.emit();
        } else {
            self.calendar_closed.emit();
        }
        self.base.request_redraw();
    }

    /// Opens the calendar if it is closed, closes it if it is open.
    ///
    /// Does nothing while the affordance is disabled.
    pub fn toggle_calendar_popup(&mut self) {
        if self.calendar_popup {
            self.set_calendar_open(!self.calendar_open);
        }
    }

    /// The embedded calendar instance that draws the popup's month grid.
    pub fn calendar(&self) -> &Calendar {
        &self.calendar
    }

    /// Mutably borrows the embedded calendar.
    ///
    /// The field still owns the selected date: the next open re-syncs the calendar's selection,
    /// range and displayed page from this field.
    pub fn calendar_mut(&mut self) -> &mut Calendar {
        &mut self.calendar
    }

    /// Replaces the embedded calendar instance.
    ///
    /// The instance is positioned and synchronised on the next open or draw, so a replacement
    /// does not have to know the field's geometry. Exposing the instance as a *method* rather
    /// than a property is deliberate: `CapabilityValue` has no variant that can carry a widget.
    pub fn set_calendar(&mut self, mut calendar: Calendar) {
        calendar.set_first_day_of_week(self.calendar_first_day);
        self.calendar = calendar;
        self.calendar_sync_dirty = true;
        if self.calendar_open {
            self.sync_calendar_open_state();
        }
        self.base.request_redraw();
    }

    /// The first column of the popup's month grid.
    pub fn calendar_first_day(&self) -> Weekday {
        self.calendar_first_day
    }

    /// Sets the first column of the popup's month grid.
    pub fn set_calendar_first_day(&mut self, weekday: Weekday) {
        if self.calendar_first_day == weekday {
            return;
        }
        self.calendar_first_day = weekday;
        self.calendar.set_first_day_of_week(weekday);
        self.calendar_sync_dirty = true;
        self.base.request_redraw();
    }

    /// Opens the calendar popup, synchronising the embedded calendar first.
    pub fn open_calendar(&mut self) {
        if !self.calendar_popup || self.calendar_open {
            return;
        }
        self.set_calendar_open(true);
    }

    /// Dismisses the calendar popup without changing the value.
    pub fn close_calendar(&mut self) {
        if self.calendar_open {
            self.set_calendar_open(false);
        }
    }

    /// Copies the field's date facts into the embedded calendar.
    fn sync_calendar_open_state(&mut self) {
        self.sync_calendar_page();
        self.calendar.set_first_day_of_week(self.calendar_first_day);
        if let Some(date) = super::date_edit::date_to_naive(self.datetime.date) {
            self.calendar.set_display_month(date);
            self.calendar.set_selected_date(date);
        }
    }

    /// Keeps the embedded calendar's geometry and range in step without moving its page.
    fn sync_calendar_page(&mut self) {
        let popup = super::date_edit::calendar_popup_rect(self.geometry());
        // Nothing that sync writes can have changed since the last push, so the event paths can
        // call this on every pointer move and key press for free (K-P02).
        if !self.calendar_sync_dirty && self.calendar_sync_rect == popup {
            return;
        }
        self.calendar.set_geometry(popup);
        if let Some(minimum) = super::date_edit::date_to_naive(self.minimum.date) {
            self.calendar.set_minimum_date(minimum);
        }
        if let Some(maximum) = super::date_edit::date_to_naive(self.maximum.date) {
            self.calendar.set_maximum_date(maximum);
        }
        self.calendar_sync_rect = popup;
        self.calendar_sync_dirty = false;
    }

    /// Takes the calendar's selected date as this field's date part and dismisses the popup.
    fn commit_calendar_selection(&mut self) {
        let selected = super::date_edit::naive_to_date(self.calendar.selected_date());
        if selected != self.datetime.date {
            self.set_date(selected);
        }
        self.close_calendar();
    }

    /// The section the user is editing, or `None` for whole-second stepping.
    pub fn current_section(&self) -> Option<DateTimeSection> {
        self.current_section
    }

    /// Selects the section Up/Down and typed digits apply to.
    pub fn set_current_section(&mut self, section: Option<DateTimeSection>) {
        if self.current_section == section {
            return;
        }
        self.current_section = section;
        self.digit_buffer.clear();
        self.base.request_redraw();
    }

    /// The box one section occupies inside the value text.
    ///
    /// The six zones are equal sixths of the text run. A custom `display_format` can
    /// order the components differently and this control does not parse the pattern to
    /// recover their positions, so the zones are the documented approximation; the
    /// underline and the pointer target still agree with each other.
    pub fn section_zone(&self, section: DateTimeSection) -> Rect {
        let rect = self.geometry();
        if let Some(zones) = self.measured_section_zones() {
            return zones[section.index()];
        }
        let trailing = self.trailing_chrome_width();
        let width = rect.width.saturating_sub(12 + trailing);
        let part = width / 6;
        Rect::new(rect.x + 6 + section.index() as i32 * part as i32, rect.y, part, rect.height)
    }

    /// The width the trailing chrome (calendar arrow and spin buttons) reserves.
    fn trailing_chrome_width(&self) -> u32 {
        let arrow = if self.calendar_popup { 16u32 } else { 0 };
        let spin = if self.spin_buttons { 24u32 } else { 0 };
        arrow + spin
    }

    /// The measured boxes, when the cache still describes the current geometry.
    fn measured_section_zones(&self) -> Option<[Rect; 6]> {
        let rect = self.geometry();
        let cache = self.section_zone_cache.borrow();
        let key = cache.key?;
        if key.rect == rect && key.trailing == self.trailing_chrome_width() {
            Some(cache.zones)
        } else {
            None
        }
    }

    /// Re-measures the six section boxes from the painted run.
    ///
    /// Called from `draw`, the only place a renderer can measure text. The shared token walk
    /// recovers the pattern's own order and separators, and the alignment shift keeps the boxes
    /// under a centred or right-aligned run.
    fn refresh_section_zones(
        &self,
        context: &RenderContext,
        rect: Rect,
        text_width: u32,
        font: &crate::core::Font,
        alignment: HorizontalAlignment,
    ) {
        let trailing = self.trailing_chrome_width();
        if text_width == 0 {
            self.section_zone_cache.borrow_mut().key = None;
            return;
        }
        let components = super::date_edit::DateTimeComponents {
            year: Some(self.datetime.date.year()),
            month: Some(self.datetime.date.month()),
            day: Some(self.datetime.date.day()),
            hour: Some(self.datetime.time.hour()),
            minute: Some(self.datetime.time.minute()),
            second: Some(self.datetime.time.second()),
            millisecond: Some(self.datetime.time.msec()),
        };
        // A section the pattern does not draw has no target: a zero-width box at the run's end.
        let fallback = Rect::new(rect.x + 6 + text_width as i32, rect.y, 0, rect.height);
        super::date_edit::measure_pattern_zones(
            context,
            super::date_edit::SectionZoneRequest {
                rect,
                run_width: text_width,
                trailing,
                pattern: &self.display_format,
                font,
                alignment,
                fallback,
            },
            &mut self.section_zone_cache.borrow_mut(),
            |token, _component, out| {
                super::date_edit::format_with_pattern_into(token, components, out)
            },
            |component| match component {
                super::date_edit::RunComponent::Year => Some(0),
                super::date_edit::RunComponent::Month => Some(1),
                super::date_edit::RunComponent::Day => Some(2),
                super::date_edit::RunComponent::Hour => Some(3),
                super::date_edit::RunComponent::Minute => Some(4),
                super::date_edit::RunComponent::Second => Some(5),
                _ => None,
            },
        );
    }

    /// The section containing `pos`, when the point is on the value text.
    fn section_at(&self, pos: crate::core::Point) -> Option<DateTimeSection> {
        if !self.geometry().contains_point(pos) {
            return None;
        }
        DateTimeSection::ORDER
            .into_iter()
            .find(|section| self.section_zone(*section).contains_point(pos))
    }

    /// Shifts a date by whole days, rolling months and years.
    ///
    /// Valid dates take the ordinal path: one `days_from_civil` and one inverse, so an
    /// hour/minute/second carry of thousands of days costs the same as a carry of one
    /// (ADV-002). An invalid combination (the fields are public and may be assigned
    /// directly) keeps the historical per-day walk, which is the only defined answer
    /// for a date no calendar contains.
    fn shift_date(date: &mut Date, days: i32) {
        if days == 0 {
            return;
        }
        if !date.is_valid() {
            Self::shift_date_by_walking(date, days);
            return;
        }
        let ordinal = days_from_civil(date.year(), date.month(), date.day());
        let (year, month, day) = civil_from_days(ordinal.saturating_add(i64::from(days)));
        date.set_year(year.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
        date.set_month(month);
        date.set_day(day);
    }

    /// The historical one-day-at-a-time shift, kept for invalid component combinations.
    fn shift_date_by_walking(date: &mut Date, days: i32) {
        for _ in 0..days.unsigned_abs() {
            if days > 0 {
                if date.day() < date.days_in_month() {
                    date.set_day(date.day() + 1);
                } else {
                    date.set_day(1);
                    if date.month() < 12 {
                        date.set_month(date.month() + 1);
                    } else {
                        date.set_month(1);
                        date.set_year(date.year() + 1);
                    }
                }
            } else if date.day() > 1 {
                date.set_day(date.day() - 1);
            } else {
                if date.month() > 1 {
                    date.set_month(date.month() - 1);
                } else {
                    date.set_month(12);
                    date.set_year(date.year() - 1);
                }
                date.set_day(date.days_in_month());
            }
        }
    }

    /// Steps the active section, or one whole second when no section is active.
    pub fn step_current_section(&mut self, delta: i32) {
        let Some(section) = self.current_section else {
            if delta >= 0 {
                self.step_up();
            } else {
                self.step_down();
            }
            return;
        };
        if delta == 0 {
            return;
        }
        let mut next = self.datetime;
        match section {
            DateTimeSection::Year => next.date.set_year(next.date.year() + delta),
            DateTimeSection::Month => {
                let total = next.date.year() * 12 + next.date.month() as i32 - 1 + delta;
                next.date.set_year(total.div_euclid(12));
                next.date.set_month((total.rem_euclid(12) + 1) as u8);
            }
            DateTimeSection::Day => Self::shift_date(&mut next.date, delta),
            DateTimeSection::Hour => {
                let total = next.time.hour() as i32 + delta;
                let days = total.div_euclid(24);
                next.time.set_hour(total.rem_euclid(24) as u8);
                Self::shift_date(&mut next.date, days);
            }
            DateTimeSection::Minute => {
                let total = next.time.minute() as i32 + delta;
                let carry = total.div_euclid(60);
                next.time.set_minute(total.rem_euclid(60) as u8);
                let hour_total = next.time.hour() as i32 + carry;
                let days = hour_total.div_euclid(24);
                next.time.set_hour(hour_total.rem_euclid(24) as u8);
                Self::shift_date(&mut next.date, days);
            }
            DateTimeSection::Second => {
                let total = next.time.second() as i32 + delta;
                let carry = total.div_euclid(60);
                next.time.set_second(total.rem_euclid(60) as u8);
                let minute_total = next.time.minute() as i32 + carry;
                let hour_carry = minute_total.div_euclid(60);
                next.time.set_minute(minute_total.rem_euclid(60) as u8);
                let hour_total = next.time.hour() as i32 + hour_carry;
                let days = hour_total.div_euclid(24);
                next.time.set_hour(hour_total.rem_euclid(24) as u8);
                Self::shift_date(&mut next.date, days);
            }
        }
        // `Date::set_year`/`set_month` leave the day alone, so a 31-day date stepped into
        // a shorter month (or February 29 into a common year) became invalid and
        // `set_datetime` rejected the whole step — the arrow key looked dead. Clamp to the
        // target month's own length, which is the same rule `shift_date` applies.
        if matches!(section, DateTimeSection::Year | DateTimeSection::Month) {
            let day = next.date.day().min(next.date.days_in_month());
            next.date.set_day(day);
        }
        self.set_datetime(next);
    }

    /// Types one digit into the active section.
    pub fn type_digit(&mut self, digit: char) -> bool {
        if !digit.is_ascii_digit() {
            return false;
        }
        let Some(section) = self.current_section else {
            return false;
        };
        self.digit_buffer.push(digit);
        while self.digit_buffer.len() > section.digit_capacity() {
            self.digit_buffer.remove(0);
        }
        let Ok(value) = self.digit_buffer.parse::<i32>() else {
            return false;
        };
        let mut next = self.datetime;
        match section {
            DateTimeSection::Year => {
                if value < 1000 {
                    return true;
                }
                next.date.set_year(value);
            }
            DateTimeSection::Month => next.date.set_month(value as u8),
            DateTimeSection::Day => next.date.set_day(value as u8),
            DateTimeSection::Hour => next.time.set_hour(value as u8),
            DateTimeSection::Minute => next.time.set_minute(value as u8),
            DateTimeSection::Second => next.time.set_second(value as u8),
        }
        if matches!(section, DateTimeSection::Year | DateTimeSection::Month) {
            let day = next.date.day().min(next.date.days_in_month());
            next.date.set_day(day);
        }
        self.set_datetime(next);
        true
    }

    /// Whether the spin-button pair is painted.
    pub fn spin_buttons(&self) -> bool {
        self.spin_buttons
    }

    /// Shows or hides the spin-button pair. Off by default.
    pub fn set_spin_buttons(&mut self, visible: bool) {
        if self.spin_buttons == visible {
            return;
        }
        self.spin_buttons = visible;
        self.base.request_redraw();
    }

    /// The up and down spin buttons, when shown.
    pub fn spin_button_rects(&self) -> Option<(Rect, Rect)> {
        if !self.spin_buttons {
            return None;
        }
        let rect = self.geometry();
        let width = 24u32.min(rect.width);
        let x =
            rect.x + rect.width as i32 - width as i32 - if self.calendar_popup { 16 } else { 0 };
        let half = rect.height / 2;
        Some((
            Rect::new(x, rect.y, width, half),
            Rect::new(x, rect.y + half as i32, width, rect.height - half),
        ))
    }

    /// Text painted instead of the value when the value equals the minimum.
    pub fn special_value_text(&self) -> Option<&str> {
        self.special_value_text.as_deref()
    }

    /// Sets the special value text, or clears it with `None`.
    pub fn set_special_value_text(&mut self, text: Option<String>) {
        if self.special_value_text == text {
            return;
        }
        self.special_value_text = text;
        self.base.request_redraw();
    }
    /// Advances the value by one second, carrying into minutes, hours, and days.
    ///
    /// The millisecond component is preserved. The day carries into the next
    /// month or year as needed, using the length of the month being left. The
    /// result goes through [`DateTimeEdit::set_datetime`], so advancing beyond
    /// [`DateTimeEdit::maximum_datetime`] is rejected and leaves the value
    /// unchanged rather than wrapping around. A successful step is undoable.
    pub fn step_up(&mut self) {
        let mut t = self.datetime.time;
        let new_sec = t.second() + 1;
        if new_sec >= 60 {
            t.set_second(0);
            let new_min = t.minute() + 1;
            if new_min >= 60 {
                t.set_minute(0);
                let new_hour = t.hour() + 1;
                if new_hour >= 24 {
                    t.set_hour(0);
                    let mut d = self.datetime.date;
                    let next_day = d.day() as u16 + 1;
                    if next_day > d.days_in_month() as u16 {
                        d.set_day(1);
                        let next_month = d.month() + 1;
                        if next_month > 12 {
                            d.set_month(1);
                            d.set_year(d.year() + 1);
                        } else {
                            d.set_month(next_month);
                        }
                    } else {
                        d.set_day(next_day as u8);
                    }
                    self.set_datetime(DateTime::new(d, t));
                    return;
                } else {
                    t.set_hour(new_hour);
                }
            } else {
                t.set_minute(new_min);
            }
        } else {
            t.set_second(new_sec);
        }
        self.set_time(t);
    }
    /// Moves the value back by one second, borrowing from minutes, hours, and
    /// days.
    ///
    /// The millisecond component is preserved. The day borrows into the previous
    /// month or year as needed, using the length of the month arrived at, so
    /// `2024-03-01 00:00:00` steps back to `2024-02-29 23:59:59`. The change is
    /// applied through [`DateTimeEdit::set_datetime`], so going below
    /// [`DateTimeEdit::minimum_datetime`] is rejected and leaves the value
    /// unchanged rather than wrapping around. A successful step is undoable.
    pub fn step_down(&mut self) {
        let mut t = self.datetime.time;
        if t.second() > 0 {
            t.set_second(t.second() - 1);
        } else {
            t.set_second(59);
            if t.minute() > 0 {
                t.set_minute(t.minute() - 1);
            } else {
                t.set_minute(59);
                if t.hour() > 0 {
                    t.set_hour(t.hour() - 1);
                } else {
                    t.set_hour(23);
                    let mut d = self.datetime.date;
                    if d.day() > 1 {
                        d.set_day(d.day() - 1);
                    } else {
                        if d.month() > 1 {
                            d.set_month(d.month() - 1);
                        } else {
                            d.set_month(12);
                            d.set_year(d.year() - 1);
                        }
                        d.set_day(d.days_in_month());
                    }
                    self.set_datetime(DateTime::new(d, t));
                    return;
                }
            }
        }
        self.set_time(t);
    }
    /// Reverts the most recent value change.
    ///
    /// Returns `true` if a change was undone, `false` when the undo stack is
    /// empty. Undoing emits `datetime_changed` with the restored value and
    /// requests a redraw, but does not push a new undo entry.
    pub fn undo(&mut self) -> bool {
        if self.undo_stack.undo().is_err() {
            return false;
        }
        self.restore_history_datetime();
        self.refresh_edit_capabilities();
        true
    }
    /// Re-applies the most recently undone value change.
    ///
    /// Returns `true` if a change was redone, `false` when there is nothing to
    /// redo. Like [`DateTimeEdit::undo`], it emits `datetime_changed` and
    /// requests a redraw without recording a new undo entry.
    pub fn redo(&mut self) -> bool {
        if self.undo_stack.redo().is_err() {
            return false;
        }
        self.restore_history_datetime();
        self.refresh_edit_capabilities();
        true
    }
    /// Announces the current undo/redo availability when it differs from the last announcement.
    ///
    /// One place derives "what a host should enable", so a new mutation site calls this instead of
    /// comparing the stack itself. Emitted only on a change, the same contract `search_bar` /
    /// `inplace_editor` / `combobox` publish (W7-13).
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

    /// Returns `true` when there is at least one value change to undo.
    pub fn can_undo(&self) -> bool {
        self.undo_stack.can_undo()
    }
    /// Returns `true` when there is at least one undone value change to redo.
    pub fn can_redo(&self) -> bool {
        self.undo_stack.can_redo()
    }
    fn restore_history_datetime(&mut self) {
        // A bound change after the recorded edit does not rewrite the stack, so an undone value
        // can be outside the range the control now advertises. Clamp it through the same rule
        // every other write uses.
        let restored =
            super::clamp_ordered_range(*self.history_target.borrow(), self.minimum, self.maximum);
        let before = self.datetime;
        self.restoring_history = true;
        self.datetime = restored;
        *self.history_target.borrow_mut() = restored;
        self.restoring_history = false;
        self.datetime_changed.emit(self.datetime);
        // The date/time signals are the filtered views `set_datetime` publishes. An undo
        // is a value change like any other, so a subscriber that only watches `date_changed`
        // must see an undone date edit; emitting `datetime_changed` alone left it silent.
        if before.date != self.datetime.date {
            self.date_changed.emit(self.datetime.date);
        }
        if before.time != self.datetime.time {
            self.time_changed.emit(self.datetime.time);
        }
        self.base.request_redraw();
    }
}
impl Widget for DateTimeEdit {
    fn base(&self) -> &BaseWidget {
        &self.base
    }

    /// The field **and** the open calendar grid are this control's own area.
    ///
    /// The grid is painted below `geometry()`, so without this override the runtime refused every
    /// point on it and the popup was reachable by keyboard only.
    fn contains_point(&self, point: crate::core::Point) -> bool {
        self.base.contains_point_with_touch_expansion(point)
            || (self.calendar_open
                && super::date_edit::calendar_popup_rect(self.geometry()).contains_point(point))
    }
    crate::impl_theme_state_hook!();

    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    /// The calendar popup is an overlay, so a host sees it as open (X-002).
    fn has_open_popup(&self) -> bool {
        self.calendar_open
    }

    fn size_hint(&self) -> Size {
        crate::core::Size::new(160, 28)
    }

    /// Advances the calendar popup's reveal; `true` while it owes frames.
    fn tick(&mut self, delta_ms: u32) -> bool {
        self.calendar_reveal.tick(delta_ms)
    }

    /// Whether the calendar popup is mid-reveal.
    fn is_animating(&self) -> bool {
        self.calendar_reveal.is_animating()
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
            "datetime_changed" => {
                Some(EventSignalRef::mapped("datetime_changed", &self.datetime_changed, |v| {
                    CapabilityValue::String(format!("{v:?}"))
                }))
            }
            "date_changed" => {
                Some(EventSignalRef::mapped("date_changed", &self.date_changed, |v| {
                    CapabilityValue::String(format!("{v:?}"))
                }))
            }
            "time_changed" => {
                Some(EventSignalRef::mapped("time_changed", &self.time_changed, |v| {
                    CapabilityValue::String(format!("{v:?}"))
                }))
            }
            "editing_finished" => {
                Some(EventSignalRef::unit("editing_finished", &self.editing_finished))
            }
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
            "popup_visibility_changed" => Some(EventSignalRef::mapped(
                "popup_visibility_changed",
                &self.popup_visibility_changed,
                |v| CapabilityValue::Bool(*v),
            )),
            "calendar_opened" => {
                Some(EventSignalRef::unit("calendar_opened", &self.calendar_opened))
            }
            "calendar_closed" => {
                Some(EventSignalRef::unit("calendar_closed", &self.calendar_closed))
            }
            _ => None,
        }
    }
}

/// `DateTimePicker`'s property contract (the control is `DateTimeEdit`;
/// `DateTimePicker` is a type alias for it, so this single impl covers both
/// names).
///
/// The read path matches the old dispatch exactly: `datetime` is published
/// through the value's `Display`, and the schema declares all three properties
/// non-writable, so only the base helpers answer on write.
impl WidgetProperties for DateTimeEdit {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "datetime" => Ok(CapabilityValue::String(self.datetime().to_string())),
            "display_format" => Ok(CapabilityValue::String(self.display_format().to_string())),
            "calendar_popup" => Ok(CapabilityValue::Bool(self.calendar_popup())),
            "calendar_first_day" => {
                Ok(CapabilityValue::String(weekday_to_str(self.calendar_first_day()).to_string()))
            }
            "alignment" => Ok(CapabilityValue::String(
                horizontal_alignment_to_str(self.alignment()).to_string(),
            )),
            // ADV2-01: same spelling `datetime` uses, so both bounds round-trip.
            "minimum" => Ok(CapabilityValue::String(self.minimum_datetime().to_string())),
            "maximum" => Ok(CapabilityValue::String(self.maximum_datetime().to_string())),
            "calendar_open" => Ok(CapabilityValue::Bool(self.calendar_open())),
            "spin_buttons" => Ok(CapabilityValue::Bool(self.spin_buttons())),
            "special_value_text" => Ok(match self.special_value_text() { Some(text) => CapabilityValue::String(text.to_string()), None => CapabilityValue::Null }),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "datetime" => {
                self.set_datetime(expect_datetime(value)?);
                Ok(())
            }
            "display_format" => {
                self.set_display_format(expect_string(value)?);
                Ok(())
            }
            "calendar_popup" => {
                self.set_calendar_popup(expect_bool(value)?);
                Ok(())
            }
            "calendar_first_day" => {
                self.set_calendar_first_day(expect_weekday(value)?);
                Ok(())
            }
            "alignment" => {
                self.set_alignment(expect_horizontal_alignment(value)?);
                Ok(())
            }
            "minimum" => {
                self.set_minimum_datetime(expect_datetime(value)?);
                Ok(())
            }
            "maximum" => {
                self.set_maximum_datetime(expect_datetime(value)?);
                Ok(())
            }
            "calendar_open" => {
                self.set_calendar_open(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "spin_buttons" => {
                self.set_spin_buttons(crate::widget::capability::coercion::expect_bool(value)?);
                Ok(())
            }
            "special_value_text" => {
                match value {
                    CapabilityValue::Null => self.set_special_value_text(None),
                    CapabilityValue::String(text) => self.set_special_value_text(Some(text)),
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                }
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "datetime",
            "display_format",
            "calendar_popup",
            "calendar_first_day",
            "alignment",
            "minimum",
            "maximum",
            "calendar_open",
            "spin_buttons",
            "special_value_text",
            BASE_PROPERTY_NAMES
        ]
    }
}

impl EventHandler for DateTimeEdit {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if !self.base.is_enabled() {
            return;
        }
        // Pointer tracking inside the open popup belongs to the embedded calendar.
        if self.calendar_open && matches!(event, Event::MouseMove { .. } | Event::MouseLeave { .. })
        {
            self.sync_calendar_page();
            self.calendar.handle_event(event);
        }
        match event {
            Event::MousePress { pos, button, .. } if *button == 1 => {
                let field = self.geometry();
                if let Some((up, down)) = self.spin_button_rects() {
                    if up.contains_point(*pos) {
                        self.step_current_section(1);
                        return;
                    }
                    if down.contains_point(*pos) {
                        self.step_current_section(-1);
                        return;
                    }
                }
                // The arrow is inside the field's own box, so it is checked before anything
                // else that treats the field as the value's display area.
                if self.calendar_popup
                    && super::date_edit::calendar_arrow_rect(field).contains_point(*pos)
                {
                    self.toggle_calendar_popup();
                } else if self.calendar_open {
                    // The popup is the embedded calendar's own rectangle; a press inside it is
                    // forwarded there. `set_date` keeps the current time part, so a date pick
                    // cannot silently reset the user's time.
                    let popup = super::date_edit::calendar_popup_rect(field);
                    if popup.contains_point(*pos) {
                        self.sync_calendar_page();
                        let before = self.calendar.selected_date();
                        self.calendar.handle_event(event);
                        let after = self.calendar.selected_date();
                        if after != before {
                            self.set_date(super::date_edit::naive_to_date(after));
                            self.close_calendar();
                        }
                    } else {
                        self.close_calendar();
                    }
                } else if let Some(section) = self.section_at(*pos) {
                    self.set_current_section(Some(section));
                }
            }
            Event::MouseDoubleClick { pos, .. } if self.calendar_open => {
                if super::date_edit::calendar_popup_rect(self.geometry()).contains_point(*pos) {
                    self.sync_calendar_page();
                    self.calendar.handle_event(event);
                    self.commit_calendar_selection();
                }
            }
            Event::Wheel { delta, .. } => {
                if delta.y > 0 {
                    self.step_current_section(1);
                } else if delta.y < 0 {
                    self.step_current_section(-1);
                }
            }
            Event::FocusLost => {
                self.editing_finished.emit();
            }
            Event::KeyPress { key, .. } if self.calendar_open => {
                // Escape closes the popup before any value navigation runs. Every other key
                // belongs to the embedded calendar while it is open: arrows move its selection,
                // Page Up/Down move its page, and Enter/Space commit.
                if *key == key_codes::ESCAPE {
                    // Escape is one of the three ways an edit ends (see `editing_finished`); it
                    // used to close the grid silently and leave a host waiting for the commit.
                    self.close_calendar();
                    self.editing_finished.emit();
                } else {
                    self.sync_calendar_page();
                    self.calendar.handle_event(event);
                    if *key == key_codes::ENTER || *key == key_codes::SPACE {
                        self.commit_calendar_selection();
                    }
                }
            }
            Event::KeyPress { key, modifiers } => match *key {
                // Escape ends the edit. The open-grid case was handled by the arm above, which now
                // emits too.
                key_codes::ESCAPE => self.editing_finished.emit(),
                key_codes::ENTER => {
                    // Enter commits the edited value, which is where a field's edit ends.
                    self.editing_finished.emit();
                }
                // Undo and redo are the platform primary chord: Control+Z/Y on
                // Windows and Linux, Command+Z/Y on macOS. A shifted chord is a
                // different binding and stays unbound here.
                _ if primary_shortcut_pressed(*key, *modifiers, Key::Z) => {
                    let _ = self.undo();
                }
                _ if primary_shortcut_pressed(*key, *modifiers, Key::Y) => {
                    let _ = self.redo();
                }
                key_codes::UP => self.step_current_section(1),
                key_codes::DOWN => self.step_current_section(-1),
                key_codes::LEFT => {
                    if let Some(section) = self.current_section {
                        let previous = section.previous();
                        self.set_current_section(Some(previous));
                    }
                }
                key_codes::RIGHT => {
                    if let Some(section) = self.current_section {
                        let next = section.next();
                        self.set_current_section(Some(next));
                    }
                }
                48..=57 if self.current_section.is_some() => {
                    // Typed digits arrive as `Event::TextInput` (W4-01); a raw key code is not a
                    // digit on Windows.
                }
                _ => { /* Other keys are not relevant */ }
            },
            Event::TextInput { text } | Event::ImeCommit { text }
                if self.current_section.is_some() =>
            {
                for ch in text.chars().filter(|ch| ch.is_ascii_digit()) {
                    self.type_digit(ch);
                }
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}
impl Draw for DateTimeEdit {
    fn draw(&mut self, context: &mut RenderContext) {
        let rect = self.geometry();

        // Chrome colours resolve explicit style first, then the theme's resolved style
        // for this control, and only then fall back to a literal. Without the theme step
        // a light/dark switch changed nothing on screen: the field, its border and its
        // text were all hardcoded, which the rendering census reported as theme-blind.
        //
        // The style lookups are the cached, revision-validated forms: `resolved_theme_style_shared`
        // is a refcount bump on a hit and `palette_shared` answers both colours this draw needs in
        // one read, so neither takes the manager lock (K-P03/K-P17). `date_time_edit` classifies as
        // `Input`, whose resolved style supplies `text_color` and `border_color` but no
        // `background_color` (ThemeRole::Input resolves that to `None`), so the interior is derived
        // below from the theme's own background rather than left unset.
        let style = self.base.style();
        let theme = crate::style::resolved_theme_style_shared("date_time_edit");
        let (window_fill, foreground) = match crate::style::palette_shared() {
            Some(colors) => (colors.background, colors.foreground),
            None => (Color::rgb(240, 240, 240), Color::BLACK),
        };

        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(foreground);
        // An editable field's interior: one step from the window fill toward the text
        // colour, so it reads as a field on a light theme and on a dark one, and is never
        // byte-identical to the window behind it.
        let field = window_fill.blend(&ink, 0.08);
        // The filter is on the **resolved** value, not only on the theme's: the active
        // theme is applied to every control before it is drawn, so `style.background_color`
        // already holds the resolved fill and letting it through unfiltered is exactly the
        // invisible-field defect this guards against. A caller's own colour still wins.
        let surface = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => field,
        };
        let border = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .filter(|resolved| *resolved != surface)
            .unwrap_or_else(|| surface.blend(&ink, 0.35));

        // U3-03: a disabled field's ink, rim and calendar glyph recede by the shared rule rather
        // than holding full contrast while only the handler is gated.
        let ink = self.base.disabled_ink_on(ink, surface);
        let border = self.base.disabled_ink_on(border, surface);

        context.face_with_gradient_corners(
            rect,
            surface,
            self.style().background_gradient.as_ref(),
            self.style().surface.unwrap_or_default(),
            self.style().resolved_corner_radii().to_array(),
            Color::BLACK,
        );
        // Rounded to the face's radius: a square outline left the four corners unpainted.
        crate::widget::draw::stroke_surface_border(
            context,
            rect,
            self.style().resolved_corner_radii().to_array(),
            border,
            1,
        );
        // The value is spelled by the caller's `display_format` when that pattern is one this control
        // can render, and by `DateTime`'s own spelling otherwise — the same rule and the same shared
        // substituter as `date_edit` and `time_edit`, so the same pattern cannot render three ways.
        // Into the buffer directly: the allocating wrapper built the result plus one string per token.
        let mut text_scratch = self.value_text_scratch.borrow_mut();
        let text = &mut *text_scratch;
        text.clear();
        let special = self.special_value_text.as_deref().filter(|_| self.datetime == self.minimum);
        if let Some(special) = special {
            text.push_str(special);
        } else if !super::date_edit::format_with_pattern_into(
            &self.display_format,
            super::date_edit::DateTimeComponents {
                year: Some(self.datetime.date.year()),
                month: Some(self.datetime.date.month()),
                day: Some(self.datetime.date.day()),
                hour: Some(self.datetime.time.hour()),
                minute: Some(self.datetime.time.minute()),
                second: Some(self.datetime.time.second()),
                millisecond: Some(self.datetime.time.msec()),
            },
            text,
        ) {
            text.clear();
            let _ = write!(text, "{}", self.datetime);
        }
        // Vertically centred through the shared primitive: `rect.y + height / 2` puts the
        // glyph box's top edge on the field's middle line, so the value sat half a line low.
        // The **effective font** — the resolved theme/caller font — so the value honours the theme
        // body font and the user's text scale (D09-STYLE-01).
        let font = effective_font(style);
        let line = context.text_line(rect, font);
        // The arrow zone is part of the field's chrome, so the value must not run under it.
        let text_width = rect
            .width
            .saturating_sub(12)
            .saturating_sub(if self.calendar_popup {
                super::date_edit::CALENDAR_ARROW_W
            } else {
                0
            })
            .saturating_sub(if self.spin_buttons { 24 } else { 0 });
        let alignment = self.alignment.to_horizontal().unwrap_or(HorizontalAlignment::Left);
        // The section boxes come from the same run the painter is about to draw.
        self.refresh_section_zones(context, rect, text_width, font, alignment);
        context.draw_text_fitted_ellipsis(
            Rect { x: rect.x + 6, y: line.y, width: text_width, height: line.height },
            text.as_str(),
            font,
            ink,
            alignment,
        );
        // The painter takes `&mut self` further down, so the buffer is released here.
        drop(text_scratch);

        if let Some(section) = self.current_section {
            let zone = self.section_zone(section);
            let y = line.y + line.height as i32;
            context.draw_line(
                Point::new(zone.x + 1, y),
                Point::new(zone.x + zone.width as i32 - 1, y),
                ink,
            );
        }

        if self.calendar_popup {
            super::date_edit::draw_calendar_arrow(context, rect, ink);
        }
        if let Some((up, down)) = self.spin_button_rects() {
            let fill = surface.blend(&ink, 0.08);
            context.fill_rect(up, fill);
            context.fill_rect(down, fill);
            context.draw_rect(up, border);
            context.draw_rect(down, border);
            let side = up.width.min(up.height).min(10);
            crate::widget::draw_icon_centered(
                context,
                up,
                side,
                ink,
                crate::widget::IconName::ChevronUp,
            );
            crate::widget::draw_icon_centered(
                context,
                down,
                side,
                ink,
                crate::widget::IconName::ChevronDown,
            );
        }
        if self.calendar_open || !self.calendar_reveal.is_closed() {
            let popup = super::date_edit::calendar_popup_rect(rect);
            let revealed = self.calendar_reveal.revealed(
                popup,
                crate::widget::menu_toolbar::popup_reveal::RevealDirection::Down,
                crate::widget::menu_toolbar::popup_reveal::PopupReveal::travel_cap_for(Size::new(
                    popup.width,
                    popup.height,
                )),
            );
            let clipped = !self.calendar_reveal.is_closed();
            if clipped {
                context.push_clip(revealed.x, revealed.y, revealed.width, revealed.height);
            }
            // One month-grid implementation: the embedded calendar paints the popup.
            self.sync_calendar_page();
            self.calendar.draw(context);
            if clipped {
                context.pop_clip();
            }
        }

        // The field paints a value and its steppers but no interaction state of its own, so the
        // shared hover layer answers the pointer (W5-04).
        self.base.paint_hover_wash(context, rect);

        // Tab and Shortcut focus must be visible here as on every other control (U3-04).
        let ring_rect = self.base.geometry();
        let ring_radius = self.style().resolved_corner_radii().to_array()[0];
        self.base.draw_focus_ring(context, ring_rect, ring_radius);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Point;
    use crate::widget::input_widgets::shortcut_editor::{
        non_primary_modifier_event_bits, primary_modifier_event_bits,
    };
    use crate::widget::svg::render_to_svg;
    use std::sync::{Arc, Mutex};

    /// The open calendar grid is part of the control's area.
    ///
    /// # What this pins
    ///
    /// The grid is painted below `geometry()`. Without a `contains_point` override the runtime
    /// refused every point on it, so the popup was reachable by keyboard only.
    #[test]
    fn the_open_calendar_is_part_of_the_control() {
        let mut edit = DateTimeEdit::new(Rect::new(0, 0, 260, 32));
        let popup =
            crate::widget::advanced_widgets::date_edit::calendar_popup_rect(edit.geometry());
        let inside = Point::new(popup.x + 4, popup.y + 4);
        assert!(!edit.contains_point(inside), "a closed grid is not part of the field");
        edit.set_calendar_popup(true);
        edit.set_calendar_open(true);
        let popup =
            crate::widget::advanced_widgets::date_edit::calendar_popup_rect(edit.geometry());
        assert!(edit.contains_point(Point::new(popup.x + 4, popup.y + 4)));
    }

    // ─── DateTime helper tests ───────────────────────────────────

    /// Escape ends the edit and says so.
    ///
    /// # What this pins
    ///
    /// `editing_finished` is documented as firing on "Enter, Escape, or focus leaving", but no
    /// Escape path emitted it: the open-grid arm closed the popup silently, and the arm that
    /// looked like it handled Escape was unreachable behind that same guard.
    #[test]
    fn escape_ends_the_edit() {
        let mut edit = DateTimeEdit::new(Rect::new(0, 0, 260, 32));
        let fired = Arc::new(crate::compat::atomic::AtomicBool::new(false));
        edit.editing_finished.connect({
            let flag = Arc::clone(&fired);
            move || flag.store(true, crate::compat::atomic::Ordering::SeqCst)
        });
        edit.handle_event(&Event::key_press(27, 0));
        assert!(fired.load(crate::compat::atomic::Ordering::SeqCst));
    }

    #[test]
    fn date_time_creation_and_accessors() {
        let d = Date::new(2026, 6, 8);
        let t = Time::new(14, 30, 15, 0);
        let dt = DateTime::new(d, t);
        assert_eq!(dt.date, d);
        assert_eq!(dt.time, t);
        assert!(dt.is_valid());
    }

    #[test]
    fn date_time_is_valid() {
        let valid = DateTime::new(Date::new(2026, 6, 8), Time::new(12, 0, 0, 0));
        assert!(valid.is_valid());

        let bad_date = DateTime::new(Date::new(2026, 13, 1), Time::new(12, 0, 0, 0));
        assert!(!bad_date.is_valid());

        let bad_time = DateTime::new(Date::new(2026, 6, 8), Time::new(25, 0, 0, 0));
        // Time::new clamps, so it's actually valid
        assert!(bad_time.is_valid());
    }

    #[test]
    fn date_time_display() {
        let dt = DateTime::new(Date::new(2026, 6, 8), Time::new(9, 5, 3, 0));
        assert_eq!(dt.to_string(), "2026-06-08 09:05:03");
    }

    #[test]
    fn date_time_ordering() {
        let early = DateTime::new(Date::new(2026, 6, 8), Time::new(8, 0, 0, 0));
        let late = DateTime::new(Date::new(2026, 6, 8), Time::new(10, 0, 0, 0));
        assert!(early < late);
        assert!(late > early);
        assert_eq!(early, DateTime::new(Date::new(2026, 6, 8), Time::new(8, 0, 0, 0)));
    }

    // ─── DateTimeEdit widget tests ───────────────────────────────

    #[test]
    fn date_time_edit_creation_defaults() {
        let editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        assert_eq!(editor.date(), Date::today());
        assert_eq!(editor.time(), Time::new(0, 0, 0, 0));
        assert_eq!(editor.display_format(), "yyyy-MM-dd HH:mm:ss");
        assert!(!editor.calendar_popup());
        assert!(editor.is_visible());
        assert!(editor.is_enabled());
    }

    #[test]
    fn date_time_edit_set_and_get_datetime() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let dt = DateTime::new(Date::new(2026, 12, 25), Time::new(10, 30, 0, 0));
        editor.set_datetime(dt);
        assert_eq!(editor.datetime(), dt);
        assert_eq!(editor.date(), Date::new(2026, 12, 25));
        assert_eq!(editor.time(), Time::new(10, 30, 0, 0));
    }

    #[test]
    fn date_time_edit_set_date_part() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let new_date = Date::new(2027, 4, 15);
        editor.set_date(new_date);
        assert_eq!(editor.date(), new_date);
        // Time part should be unchanged
        assert_eq!(editor.time(), Time::new(0, 0, 0, 0));
    }

    #[test]
    fn date_time_edit_set_time_part() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_date(Date::new(2026, 6, 8));
        let new_time = Time::new(18, 45, 30, 0);
        editor.set_time(new_time);
        assert_eq!(editor.time(), new_time);
        assert_eq!(editor.date(), Date::new(2026, 6, 8));
    }

    #[test]
    fn date_time_edit_set_display_format() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_display_format("dd/MM/yyyy HH:mm".to_string());
        assert_eq!(editor.display_format(), "dd/MM/yyyy HH:mm");
    }

    #[test]
    fn date_time_edit_set_minimum_maximum() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let min = DateTime::new(Date::new(2025, 1, 1), Time::new(0, 0, 0, 0));
        let max = DateTime::new(Date::new(2030, 12, 31), Time::new(23, 59, 59, 999));
        editor.set_minimum_datetime(min);
        editor.set_maximum_datetime(max);
        assert_eq!(editor.minimum_datetime(), min);
        assert_eq!(editor.maximum_datetime(), max);
    }

    #[test]
    fn date_time_edit_set_datetime_clamps_to_range() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let min = DateTime::new(Date::new(2025, 6, 1), Time::new(0, 0, 0, 0));
        let max = DateTime::new(Date::new(2025, 6, 30), Time::new(23, 59, 59, 999));
        editor.set_minimum_datetime(min);
        editor.set_maximum_datetime(max);

        // Set within range — should work
        let within = DateTime::new(Date::new(2025, 6, 15), Time::new(12, 0, 0, 0));
        editor.set_datetime(within);
        assert_eq!(editor.datetime(), within);

        // Set below minimum — should be rejected
        let before = DateTime::new(Date::new(2025, 5, 1), Time::new(0, 0, 0, 0));
        editor.set_datetime(before);
        assert_eq!(editor.datetime(), within);

        // Set above maximum — should be rejected
        let after = DateTime::new(Date::new(2025, 7, 1), Time::new(0, 0, 0, 0));
        editor.set_datetime(after);
        assert_eq!(editor.datetime(), within);
    }

    #[test]
    fn date_time_edit_date_time_changed_signal_emits() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let captured =
            Arc::new(Mutex::new(DateTime::new(Date::new(2000, 1, 1), Time::new(0, 0, 0, 0))));
        let sink = captured.clone();
        editor.datetime_changed.connect(move |dt| {
            if let Ok(mut c) = sink.lock() {
                *c = *dt;
            }
        });

        let expected = DateTime::new(Date::new(2026, 12, 25), Time::new(10, 30, 0, 0));
        editor.set_datetime(expected);
        let got = *captured.lock().unwrap();
        assert_eq!(got, expected);
    }

    #[test]
    fn date_time_edit_date_time_changed_not_emitted_for_unchanged() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let hits = Arc::new(Mutex::new(0usize));
        let hits_clone = hits.clone();
        editor.datetime_changed.connect(move |_| {
            if let Ok(mut h) = hits_clone.lock() {
                *h += 1;
            }
        });

        // Setting same value should NOT emit
        let default_dt = DateTime::new(Date::today(), Time::new(0, 0, 0, 0));
        editor.set_datetime(default_dt);
        assert_eq!(*hits.lock().unwrap(), 0);
    }

    #[test]
    fn date_time_edit_calendar_popup_visibility() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        assert!(!editor.calendar_popup());
        editor.set_calendar_popup(true);
        assert!(editor.calendar_popup());
        editor.set_calendar_popup(false);
        assert!(!editor.calendar_popup());
    }

    #[test]
    fn date_time_edit_geometry_delegation() {
        let rect = Rect::new(10, 20, 280, 30);
        let editor = DateTimeEdit::new(rect);
        assert_eq!(editor.geometry(), rect);
        assert_eq!(editor.position(), Point::new(10, 20));
        assert_eq!(editor.size(), crate::core::Size::new(280, 30));
    }

    #[test]
    fn date_time_edit_widget_kind() {
        let editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        assert_eq!(editor.kind(), WidgetKind::DateTimePicker);
    }

    #[test]
    fn date_time_edit_ids_are_unique() {
        let a = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let b = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        assert_ne!(a.id(), b.id());
    }

    #[test]
    fn date_time_edit_svg_output() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(12, 30, 45, 0)));
        let svg = render_to_svg(&mut editor);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains("width=\"280\""));
        assert!(svg.contains("height=\"30\""));
        assert!(svg.contains("2026-06-08 12:30:45") || svg.contains("fill="));
    }

    /// The calendar popup is **painted**, not merely stored.
    ///
    /// # The defect this pins
    ///
    /// `calendar_popup` was stored, published, settable, and read by nothing -- the exact defect
    /// `date_edit` had, in its sibling control. The getter and setter and the schema row all existed,
    /// and setting it redrew the same field.
    ///
    /// The assertion reads the **document**, not the accessor: a model-only round-trip (`set` then
    /// `get`) is exactly what the broken version already passed. And it checks that the ink is the
    /// *month's days*, because "the documents differ" alone is satisfied by any extra element.
    #[test]
    fn the_calendar_popup_is_actually_painted() {
        use crate::widget::svg::{render_to_svg, text_subpath_count};
        let _theme_guard = crate::style::theme_test_guard();

        let make = |popup: bool| {
            let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
            editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(12, 30, 45, 0)));
            editor.set_calendar_popup(popup);
            if popup {
                editor.set_calendar_open(true);
            }
            editor
        };

        let mut closed = make(false);
        let closed_svg = render_to_svg(&mut closed);
        let mut open = make(true);
        let open_svg = render_to_svg(&mut open);

        assert_ne!(closed_svg, open_svg, "opening the popup must change the picture");
        // The grid is the weekday row plus the month's days: 7 + 30 for June, against the single
        // `2026-06-08 12:30:45` run the closed field paints. The bound is stated as "at least the
        // month's day count" rather than as a ratio, so it names the thing that must be there.
        let closed_ink = text_subpath_count(&closed_svg);
        let open_ink = text_subpath_count(&open_svg);
        assert!(
            open_ink > closed_ink,
            "the popup must add ink: closed={closed_ink} open={open_ink}"
        );
        assert!(
            open_ink >= 30,
            "the popup must paint the month's days, not a stub: open={open_ink}"
        );
        assert!(
            open_svg.matches("<rect").count() > closed_svg.matches("<rect").count(),
            "the popup paints its own plate: {open_svg}"
        );
    }

    /// The affordance flag alone must not paint the grid.
    #[test]
    fn calendar_popup_alone_does_not_paint_the_grid() {
        use crate::widget::svg::{render_to_svg, text_subpath_count};
        let _theme_guard = crate::style::theme_test_guard();

        let mut plain = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        plain.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(12, 30, 45, 0)));
        let mut affordance = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        affordance.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(12, 30, 45, 0)));
        affordance.set_calendar_popup(true);

        assert!(!affordance.calendar_open(), "the flag alone must not open the grid");
        let plain_svg = render_to_svg(&mut plain);
        let affordance_svg = render_to_svg(&mut affordance);
        assert_ne!(plain_svg, affordance_svg, "the arrow affordance itself must be painted");
        assert_eq!(
            text_subpath_count(&affordance_svg),
            text_subpath_count(&plain_svg),
            "no weekday/day runs may appear until the grid is open"
        );
    }

    /// Clicking the arrow opens the grid and announces the new state.
    #[test]
    fn arrow_click_emits_popup_visibility_changed_and_paints_the_grid() {
        use crate::widget::svg::{render_to_svg, text_subpath_count};
        let _theme_guard = crate::style::theme_test_guard();

        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(12, 30, 45, 0)));
        editor.set_calendar_popup(true);

        let seen = Arc::new(Mutex::new(Vec::<bool>::new()));
        let sink = Arc::clone(&seen);
        editor.popup_visibility_changed.connect(move |open| {
            if let Ok(mut v) = sink.lock() {
                v.push(*open);
            }
        });

        let closed_svg = render_to_svg(&mut editor);
        let arrow = super::super::date_edit::calendar_arrow_rect(editor.geometry()).center();
        editor.handle_event(&Event::mouse_press(arrow.x, arrow.y, 1));

        assert!(editor.calendar_open(), "the arrow press must open the grid");
        assert_eq!(*seen.lock().expect("visibility lock"), vec![true]);
        let open_svg = render_to_svg(&mut editor);
        assert!(
            text_subpath_count(&open_svg) > text_subpath_count(&closed_svg),
            "the open grid must add the month's day runs"
        );
    }

    /// The centre of a day cell in the embedded calendar, derived from the calendar's documented
    /// layout and the popup rectangle both the draw pass and the hit test use. Test-only.
    fn calendar_day_center(editor: &DateTimeEdit, day: u32) -> Point {
        use chrono::Datelike;
        let popup = super::super::date_edit::calendar_popup_rect(editor.geometry());
        let nav_h = 30_i32;
        let header_h = 24_i32;
        let grid_y = popup.y + nav_h + header_h;
        let grid_h = popup.height as i32 - nav_h - header_h;
        let cell_w = (popup.width / 7).max(1) as i32;
        let cell_h = (grid_h / 6).max(1);
        let date = editor.datetime.date;
        let first = chrono::NaiveDate::from_ymd_opt(date.year(), date.month() as u32, 1)
            .expect("the field's month always has a first day");
        let slot = first.weekday().num_days_from_sunday() + day - 1;
        Point::new(
            popup.x + (slot % 7) as i32 * cell_w + cell_w / 2,
            grid_y + (slot / 7) as i32 * cell_h + cell_h / 2,
        )
    }

    /// Choosing a day updates the date part and preserves the time part.
    #[test]
    fn selecting_a_day_updates_the_date_and_keeps_the_time() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(14, 30, 15, 0)));
        editor.set_calendar_popup(true);
        editor.set_calendar_open(true);

        let cell = calendar_day_center(&editor, 15);
        editor.handle_event(&Event::mouse_press(cell.x, cell.y, 1));

        assert_eq!(editor.date(), Date::new(2026, 6, 15));
        assert_eq!(editor.time(), Time::new(14, 30, 15, 0), "the time part must survive");
        assert!(!editor.calendar_open(), "picking a day finishes the interaction");
    }

    /// The popup is the embedded `Calendar`, and the two new signals bracket its visibility.
    #[test]
    fn calendar_open_and_close_signals_bracket_the_embedded_calendar() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(14, 30, 15, 0)));
        editor.set_calendar_popup(true);

        let opened = Arc::new(Mutex::new(0_usize));
        let closed = Arc::new(Mutex::new(0_usize));
        let opened_sink = Arc::clone(&opened);
        let closed_sink = Arc::clone(&closed);
        editor.calendar_opened.connect(move || {
            if let Ok(mut count) = opened_sink.lock() {
                *count += 1;
            }
        });
        editor.calendar_closed.connect(move || {
            if let Ok(mut count) = closed_sink.lock() {
                *count += 1;
            }
        });

        editor.open_calendar();
        assert!(editor.calendar_open());
        assert_eq!(
            editor.calendar().selected_date(),
            chrono::NaiveDate::from_ymd_opt(2026, 6, 8).unwrap()
        );
        editor.close_calendar();
        assert!(!editor.calendar_open());
        assert_eq!(*opened.lock().expect("opened lock"), 1);
        assert_eq!(*closed.lock().expect("closed lock"), 1);
    }

    /// Escape closes an open grid before any value navigation runs.
    #[test]
    fn escape_closes_the_calendar_first() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let value = DateTime::new(Date::new(2026, 6, 8), Time::new(14, 30, 15, 0));
        editor.set_datetime(value);
        editor.set_calendar_popup(true);
        editor.set_calendar_open(true);

        editor.handle_event(&Event::KeyPress { key: 27, modifiers: 0 });

        assert!(!editor.calendar_open());
        assert_eq!(editor.datetime(), value, "closing must not change the value");
    }

    #[test]
    fn date_time_edit_disabled_state_blocks_changes() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(10, 0, 0, 0)));
        editor.set_enabled(false);
        assert!(!editor.is_enabled());

        // Via handle_event, disabled widgets should reject keyboard input
        editor.handle_event(&Event::KeyPress { key: 38, modifiers: 0 });
        assert_eq!(editor.datetime(), DateTime::new(Date::new(2026, 6, 8), Time::new(10, 0, 0, 0)));
    }

    #[test]
    fn date_time_edit_date_selection_updates_datetime() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let new_date = Date::new(2027, 12, 25);
        editor.set_date(new_date);
        assert_eq!(editor.date(), new_date);
        // Time should remain the default (00:00:00)
        assert_eq!(editor.time(), Time::new(0, 0, 0, 0));
    }

    #[test]
    fn date_time_edit_time_part_updates_independently() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(14, 30, 0, 0)));

        // Update time part
        editor.set_time(Time::new(20, 15, 45, 0));
        assert_eq!(editor.time(), Time::new(20, 15, 45, 0));
        assert_eq!(editor.date(), Date::new(2026, 6, 8));
    }

    #[test]
    fn date_time_edit_step_up_increments_time() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(10, 30, 15, 0)));
        editor.step_up();
        assert_eq!(editor.time(), Time::new(10, 30, 16, 0));
        assert_eq!(editor.date(), Date::new(2026, 6, 8));
    }

    #[test]
    fn date_time_edit_step_down_decrements_time() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(10, 30, 15, 0)));
        editor.step_down();
        assert_eq!(editor.time(), Time::new(10, 30, 14, 0));
        assert_eq!(editor.date(), Date::new(2026, 6, 8));
    }

    #[test]
    fn date_time_edit_step_up_rolls_to_next_day() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(23, 59, 59, 0)));
        editor.step_up();
        // Rolls to next day 00:00:00
        assert_eq!(editor.time(), Time::new(0, 0, 0, 0));
        assert_eq!(editor.date(), Date::new(2026, 6, 9));
    }

    #[test]
    fn date_time_edit_step_down_rolls_to_prev_day() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(0, 0, 0, 0)));
        editor.step_down();
        // Rolls to previous day 23:59:59
        assert_eq!(editor.time(), Time::new(23, 59, 59, 0));
        assert_eq!(editor.date(), Date::new(2026, 6, 7));
    }

    #[test]
    fn date_time_edit_undo_redo_restores_datetime() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let first = DateTime::new(Date::new(2026, 6, 8), Time::new(10, 0, 0, 0));
        let second = DateTime::new(Date::new(2026, 6, 8), Time::new(10, 0, 1, 0));
        editor.set_datetime(first);
        editor.set_datetime(second);

        assert!(editor.can_undo());
        assert!(editor.undo());
        assert_eq!(editor.datetime(), first);
        assert!(editor.can_redo());
        assert!(editor.redo());
        assert_eq!(editor.datetime(), second);
    }

    #[test]
    fn date_time_edit_keyboard_shortcuts_drive_history() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let first = DateTime::new(Date::new(2026, 6, 8), Time::new(10, 0, 0, 0));
        let second = DateTime::new(Date::new(2026, 6, 9), Time::new(11, 0, 0, 0));
        editor.set_datetime(first);
        editor.set_datetime(second);

        editor.handle_event(&Event::KeyPress { key: 90, modifiers: primary_modifier_event_bits() });
        assert_eq!(editor.datetime(), first);
        editor.handle_event(&Event::KeyPress { key: 89, modifiers: primary_modifier_event_bits() });
        assert_eq!(editor.datetime(), second);
    }

    #[test]
    fn date_time_edit_primary_shortcut_and_shifted_chord() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let first = DateTime::new(Date::new(2026, 6, 8), Time::new(10, 0, 0, 0));
        let second = DateTime::new(Date::new(2026, 6, 9), Time::new(11, 0, 0, 0));
        editor.set_datetime(first);
        editor.set_datetime(second);

        let primary = primary_modifier_event_bits();
        // Shift+Primary+Z is a different chord, so it is not plain undo.
        editor.handle_event(&Event::key_press(90, primary | 0b0001));
        assert_eq!(editor.datetime(), second);

        // Primary+Z / Primary+Y are undo / redo on this host.
        editor.handle_event(&Event::key_press(90, primary));
        assert_eq!(editor.datetime(), first);
        editor.handle_event(&Event::key_press(89, primary));
        assert_eq!(editor.datetime(), second);

        // The accelerator that is not primary on this host does not undo.
        editor.handle_event(&Event::key_press(90, non_primary_modifier_event_bits()));
        assert_eq!(editor.datetime(), second);
    }

    #[test]
    fn date_time_edit_keyboard_navigation() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(10, 0, 0, 0)));

        // Up arrow (key 38) = step_up
        editor.handle_event(&Event::KeyPress { key: 38, modifiers: 0 });
        assert_eq!(editor.time(), Time::new(10, 0, 1, 0));

        // Down arrow (key 40) = step_down
        editor.handle_event(&Event::KeyPress { key: 40, modifiers: 0 });
        assert_eq!(editor.time(), Time::new(10, 0, 0, 0));
    }

    #[test]
    fn date_time_edit_visibility_toggle() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        assert!(editor.is_visible());
        editor.set_visible(false);
        assert!(!editor.is_visible());
        editor.set_visible(true);
        assert!(editor.is_visible());
    }

    /// Sections cover every component; typing edits the active one and stepping wraps it.
    #[test]
    fn date_time_sections_edit_each_component() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 15), Time::new(10, 0, 0, 0)));
        assert!(!editor.type_digit('2'), "no section, no typing");

        editor.set_current_section(Some(DateTimeSection::Hour));
        assert!(editor.type_digit('2'));
        assert!(editor.type_digit('3'));
        assert_eq!(editor.time().hour(), 23);
        editor.step_current_section(1);
        assert_eq!(editor.time().hour(), 0, "the hour wraps");
        assert_eq!(editor.date(), Date::new(2026, 6, 16), "and carries the day");

        editor.set_current_section(Some(DateTimeSection::Month));
        editor.step_current_section(1);
        assert_eq!(editor.date().month(), 7);
        editor.set_current_section(Some(DateTimeSection::Second));
        editor.step_current_section(60);
        assert_eq!(editor.time().minute(), 1, "seconds carry into minutes");
    }

    /// Spin buttons and the wheel are opt-in and step the value.
    #[test]
    fn date_time_spin_buttons_and_wheel_step_the_value() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 15), Time::new(10, 0, 0, 0)));
        assert!(editor.spin_button_rects().is_none());
        editor.set_spin_buttons(true);
        let (up, _) = editor.spin_button_rects().expect("the pair exists");
        editor.handle_event(&Event::mouse_press(up.x + 2, up.y + 2, 1));
        assert_eq!(editor.time().second(), 1);

        editor.handle_event(&Event::wheel(0, 1, 0));
        assert_eq!(editor.time().second(), 2);
        editor.handle_event(&Event::wheel(0, -1, 0));
        assert_eq!(editor.time().second(), 1);
    }

    /// Clicking a zone picks its section, and the special value text is opt-in.
    #[test]
    fn date_time_zones_and_special_text() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let minute = editor.section_zone(DateTimeSection::Minute);
        editor.handle_event(&Event::mouse_press(minute.x + 1, minute.y + 2, 1));
        assert_eq!(editor.current_section(), Some(DateTimeSection::Minute));

        let before = render_to_svg(&mut editor);
        editor.set_datetime(editor.minimum_datetime());
        let at_minimum = render_to_svg(&mut editor);
        editor.set_special_value_text(Some("Unset".to_string()));
        let after = render_to_svg(&mut editor);
        assert_ne!(at_minimum, after, "the special text must replace the value at the minimum");
        assert_ne!(before, after);
    }

    /// The calendar reveal animates and settles.
    #[test]
    fn date_time_calendar_reveal_settles() {
        use crate::widget::Widget;

        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        editor.set_calendar_popup(true);
        editor.set_calendar_open(true);
        assert!(editor.is_animating());
        for _ in 0..120 {
            editor.tick(16);
        }
        assert!(!editor.is_animating());
    }

    #[test]
    fn date_time_and_finish_signals_split_the_change() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let dates = Arc::new(AtomicUsize::new(0));
        let times = Arc::new(AtomicUsize::new(0));
        let fin = Arc::new(AtomicUsize::new(0));
        let (d, t, f) = (Arc::clone(&dates), Arc::clone(&times), Arc::clone(&fin));
        editor.date_changed.connect(move |_| {
            d.fetch_add(1, Ordering::SeqCst);
        });
        editor.time_changed.connect(move |_| {
            t.fetch_add(1, Ordering::SeqCst);
        });
        editor.editing_finished.connect(move || {
            f.fetch_add(1, Ordering::SeqCst);
        });

        editor.set_date(Date::new(2026, 7, 4));
        assert_eq!(dates.load(Ordering::SeqCst), 1);
        assert_eq!(times.load(Ordering::SeqCst), 0);
        editor.set_time(Time::new(12, 0, 0, 0));
        assert_eq!(times.load(Ordering::SeqCst), 1);
        editor.handle_event(&Event::key_press(13, 0));
        assert_eq!(fin.load(Ordering::SeqCst), 1);
        assert!(editor.event_signal_dyn("date_changed").is_some());
        assert!(editor.event_signal_dyn("editing_finished").is_some());
    }

    /// The ordinal step and the historical day-by-day walk agree on every valid date.
    #[test]
    fn a_whole_day_step_matches_the_walk() {
        for start in [
            Date::new(2023, 12, 31),
            Date::new(2024, 2, 28),
            Date::new(2024, 3, 1),
            Date::new(1752, 9, 14),
            Date::new(9999, 12, 31),
        ] {
            for days in [
                -800, -401, -400, -366, -365, -60, -31, -1, 1, 28, 31, 59, 60, 365, 366, 400, 401,
                800,
            ] {
                let mut fast = start;
                DateTimeEdit::shift_date(&mut fast, days);
                let mut slow = start;
                DateTimeEdit::shift_date_by_walking(&mut slow, days);
                assert_eq!(fast, slow, "{start} {:+} days", days);
            }
        }
    }

    /// A large carry reaches the right day without walking it one at a time.
    #[test]
    fn a_large_step_lands_on_the_same_day() {
        let mut date = Date::new(2024, 1, 31);
        DateTimeEdit::shift_date(&mut date, 400);
        assert_eq!(date, Date::new(2025, 3, 6));

        let mut back = Date::new(2024, 3, 1);
        DateTimeEdit::shift_date(&mut back, -1);
        assert_eq!(back, Date::new(2024, 2, 29), "the leap day is stepped over");

        // An hour carry of 100_000 days is one subtraction on the ordinal path.
        let mut far = Date::new(2020, 1, 1);
        DateTimeEdit::shift_date(&mut far, 100_000);
        let mut reference = Date::new(2020, 1, 1);
        DateTimeEdit::shift_date_by_walking(&mut reference, 100_000);
        assert_eq!(far, reference);
    }

    /// Month/year steps must clamp the day to the target month, or `set_datetime` rejects the
    /// result and the arrow key appears to do nothing.
    #[test]
    fn stepping_month_from_a_31day_date_clamps_the_day() {
        let mut edit = DateTimeEdit::new(Rect::new(0, 0, 220, 30));
        edit.set_datetime(DateTime::new(Date::new(2024, 1, 31), Time::new(10, 0, 0, 0)));
        edit.set_current_section(Some(DateTimeSection::Month));
        edit.step_current_section(1);
        assert_eq!(edit.datetime().date, Date::new(2024, 2, 29));

        edit.set_datetime(DateTime::new(Date::new(2024, 2, 29), Time::new(10, 0, 0, 0)));
        edit.set_current_section(Some(DateTimeSection::Year));
        edit.step_current_section(1);
        assert_eq!(edit.datetime().date, Date::new(2025, 2, 28));
    }

    /// Undo is a value change, so the filtered `date_changed`/`time_changed` views must fire
    /// as well as `datetime_changed`.
    #[test]
    fn undo_emits_the_date_and_time_signals() {
        let mut edit = DateTimeEdit::new(Rect::new(0, 0, 220, 30));
        let start = DateTime::new(Date::new(2026, 6, 1), Time::new(10, 0, 0, 0));
        let changed = DateTime::new(Date::new(2026, 6, 2), Time::new(11, 0, 0, 0));
        edit.set_datetime(start);
        edit.set_datetime(changed);

        let dates = Arc::new(Mutex::new(Vec::new()));
        let times = Arc::new(Mutex::new(Vec::new()));
        {
            let sink = Arc::clone(&dates);
            edit.date_changed.connect(move |day| sink.lock().unwrap().push(*day));
        }
        {
            let sink = Arc::clone(&times);
            edit.time_changed.connect(move |time| sink.lock().unwrap().push(*time));
        }

        assert!(edit.undo());
        assert_eq!(edit.datetime(), start);
        assert_eq!(*dates.lock().unwrap(), vec![Date::new(2026, 6, 1)]);
        assert_eq!(*times.lock().unwrap(), vec![Time::new(10, 0, 0, 0)]);
    }

    /// A bound change that moves the value is announced; it is not pushed as an undo entry,
    /// because undoing it would restore a value below the new minimum.
    #[test]
    fn changing_the_range_emits_datetime_changed() {
        let mut edit = DateTimeEdit::new(Rect::new(0, 0, 220, 30));
        edit.set_datetime(DateTime::new(Date::new(2026, 6, 1), Time::new(10, 0, 0, 0)));
        let announced = Arc::new(Mutex::new(None));
        let sink = Arc::clone(&announced);
        edit.datetime_changed.connect(move |dt| *sink.lock().unwrap() = Some(*dt));

        let lower = DateTime::new(Date::new(2026, 6, 1), Time::new(12, 0, 0, 0));
        edit.set_minimum_datetime(lower);

        assert_eq!(edit.datetime(), lower);
        assert_eq!(*announced.lock().unwrap(), Some(lower));
    }
    /// See `date_edit`'s test of the same name: the signal says what to enable, once per change.
    #[test]
    fn date_time_edit_announces_undo_and_redo_availability() {
        let mut editor = DateTimeEdit::new(Rect::new(0, 0, 280, 30));
        let undo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&undo);
        editor.undo_available.connect(move |available| sink.lock().unwrap().push(*available));
        let redo = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&redo);
        editor.redo_available.connect(move |available| sink.lock().unwrap().push(*available));

        assert!(!editor.can_undo(), "a fresh editor has nothing to undo");
        editor.set_datetime(DateTime::new(Date::new(2026, 6, 8), Time::new(10, 0, 0, 0)));
        assert_eq!(*undo.lock().unwrap(), vec![true]);
        assert_eq!(*redo.lock().unwrap(), Vec::<bool>::new(), "an edit does not touch redo");

        assert!(editor.undo());
        assert_eq!(*undo.lock().unwrap(), vec![true, false], "the stack is empty again");
        assert_eq!(*redo.lock().unwrap(), vec![true]);

        assert!(editor.redo());
        assert_eq!(*redo.lock().unwrap(), vec![true, false]);
        assert_eq!(*undo.lock().unwrap(), vec![true, false, true]);
    }

}
