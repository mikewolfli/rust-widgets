// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Settings: a grouped form whose values are read back on Save and restored on Reset.
//!
//! The form is deliberately not decorative. Every field publishes `value_changed`, so the live
//! summary under the groups updates while the user types, drags or picks; Save reads the same
//! handles again and reports what it found.

use std::sync::Arc;

use rust_widgets::app::{
    CheckBoxHandle, ComboBoxHandle, LabelHandle, LineEditHandle, SliderHandle, SpinBoxHandle,
    WidgetHandle,
};

use crate::screens::shared::{announce, with_state, ScreenCtx};

/// Renders a boolean as the token the summary line shows.
fn on_off(value: bool) -> &'static str {
    if value {
        "on"
    } else {
        "off"
    }
}

/// The eight handles the settings form reads and writes.
///
/// Grouping them keeps the read-back helpers to one argument and gives the Save/Reset closures
/// one value to clone instead of eight.
#[derive(Clone)]
struct Form {
    name: LineEditHandle,
    email: LineEditHandle,
    seats: SpinBoxHandle,
    region: ComboBoxHandle,
    notify: CheckBoxHandle,
    interval: SliderHandle,
    cache: SliderHandle,
    beta: CheckBoxHandle,
}

impl Form {
    /// Reads the form and returns its two summary lines.
    fn summary(&self) -> (String, String) {
        let region_text = self
            .region
            .current_index()
            .and_then(|index| self.region.item_text(index))
            .unwrap_or_else(|| "-".to_string());
        (
            format!(
                "Display name: {}   Email: {}   Seats: {}   Region: {}",
                self.name.text(),
                self.email.text(),
                self.seats.value(),
                region_text
            ),
            format!(
                "Refresh: every {} s   Cache: {}%   Billing mail: {}   Beta: {}",
                self.interval.value(),
                self.cache.value(),
                on_off(self.notify.is_checked()),
                on_off(self.beta.is_checked())
            ),
        )
    }

    /// Writes both summary lines from the current values.
    fn refresh_summary(&self, summary_a: &LabelHandle, summary_b: &LabelHandle) {
        let (line_a, line_b) = self.summary();
        summary_a.set_text(&line_a);
        summary_b.set_text(&line_b);
    }

    /// Restores the defaults the demo started with.
    fn reset(&self) {
        self.name.set_text("Atlas Operations");
        self.email.set_text("ops@atlas.example");
        self.seats.set_value(48);
        let _ = self.region.set_current_index(0);
        self.notify.set_checked(true);
        self.interval.set_value(64);
        self.cache.set_value(38);
        self.beta.set_checked(false);
    }
}

/// Builds the settings form and its callbacks into `ctx`.
pub fn build(ctx: &mut ScreenCtx) {
    ctx.label("Workspace settings", 222, 96, 560, 28);
    ctx.label(
        "Changes apply to every member of this workspace. The summary updates while you edit.",
        222,
        128,
        920,
        18,
    );

    let _ = ctx.group("Account", 222, 152, 440, 300);
    ctx.label("Display name", 240, 190, 130, 22);
    let name = ctx.line_edit("Atlas Operations", 374, 186, 270, 30);
    ctx.label("Email", 240, 234, 130, 22);
    let email = ctx.line_edit("ops@atlas.example", 374, 230, 270, 30);
    ctx.label("Seat count", 240, 278, 130, 22);
    let seats = ctx.spin(374, 274, 120, 30);
    seats.set_range(1, 500);
    seats.set_value(48);
    ctx.label("Region", 240, 322, 130, 22);
    let region = ctx.combo(374, 318, 270, 30);
    for item in ["Global", "Europe", "North America", "Asia Pacific"] {
        region.add_item(item);
    }
    region.set_current_index(0);
    let notify = ctx.checkbox("Email me about billing changes", 240, 360, 400, 26);
    notify.set_checked(true);

    let _ = ctx.group("Preferences", 678, 152, 444, 300);
    ctx.label("Refresh interval (seconds)", 696, 190, 240, 22);
    let interval = ctx.slider(696, 216, 410, 28);
    interval.set_range(5, 300);
    interval.set_step(5);
    interval.set_value(64);
    let interval_note = ctx.label("Every 64 s", 696, 248, 410, 20);
    ctx.label("Cache budget (percent)", 696, 284, 240, 22);
    let cache = ctx.slider(696, 310, 410, 28);
    cache.set_range(1, 100);
    cache.set_value(38);
    let cache_note = ctx.label("38% of 512 MB", 696, 342, 410, 20);
    let beta = ctx.checkbox("Beta features", 696, 380, 200, 26);

    let _ = ctx.group("Live summary", 222, 468, 900, 224);
    let summary_a = ctx.label("", 240, 500, 860, 22);
    let summary_b = ctx.label("", 240, 530, 860, 22);
    let save = ctx.button("Save changes", 240, 576, 150, 36);
    let reset = ctx.button("Reset defaults", 404, 576, 150, 36);
    let note = ctx.label("No changes saved yet.", 240, 628, 860, 24);

    let form = Form { name, email, seats, region, notify, interval, cache, beta };
    form.refresh_summary(&summary_a, &summary_b);

    // Field events only redraw the summary. They deliberately do not touch the shared state or
    // the status bar: doing that on every keystroke would turn typing into a log flood.
    macro_rules! wire_field {
        ($field:ident) => {{
            let form_c = form.clone();
            let summary_a_c = summary_a.clone();
            let summary_b_c = summary_b.clone();
            form.$field.on_value_changed(move |_value: &str| {
                form_c.refresh_summary(&summary_a_c, &summary_b_c);
            });
        }};
    }
    wire_field!(name);
    wire_field!(email);
    wire_field!(seats);
    wire_field!(region);
    wire_field!(notify);
    wire_field!(interval);
    wire_field!(cache);
    wire_field!(beta);

    // Slider notes are separate from the summary so the two values stay readable at a glance.
    let interval_read = form.interval.clone();
    let interval_note_c = interval_note.clone();
    interval_note.on_value_changed(move |_value: &str| {
        interval_note_c.set_text(&format!("Every {} s", interval_read.value()));
    });
    let cache_read = form.cache.clone();
    let cache_note_c = cache_note.clone();
    cache_note.on_value_changed(move |_value: &str| {
        cache_note_c.set_text(&format!("{}% of 512 MB", cache_read.value()));
    });

    // ── Save ────────────────────────────────────────────────────────────────
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let form_c = form.clone();
    let summary_a_c = summary_a.clone();
    let summary_b_c = summary_b.clone();
    let note_c = note.clone();
    save.on_click(move || {
        form_c.refresh_summary(&summary_a_c, &summary_b_c);
        let saves = with_state(&shared, |state| {
            state.saves += 1;
            state.saves
        });
        note_c
            .set_text(&format!("Saved change #{saves} - values were read back from the controls."));
        announce(&shared, &status, format!("Settings saved (#{saves})"));
    });

    // ── Reset ───────────────────────────────────────────────────────────────
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let form_c = form.clone();
    let summary_a_c = summary_a.clone();
    let summary_b_c = summary_b.clone();
    let note_c = note.clone();
    reset.on_click(move || {
        form_c.reset();
        form_c.refresh_summary(&summary_a_c, &summary_b_c);
        let resets = with_state(&shared, |state| {
            state.resets += 1;
            state.resets
        });
        note_c.set_text(&format!("Defaults restored (#{resets})."));
        announce(&shared, &status, "Settings reset to defaults");
    });
}
