// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Gallery: controls that visibly act on one another.
//!
//! This screen is the "does it feel alive?" check. A counter increments, a colour picker rewrites
//! a preview line, three buttons move one progress bar, the list and the radio group drive a
//! detail label, and one checked box reveals a gated panel that survives a navigation round trip.

use std::sync::Arc;

use rust_widgets::app::WidgetHandle;

use crate::screens::shared::{announce, with_nav, with_state, ScreenCtx, ScreenId};

/// Builds the gallery's widgets and callbacks into `ctx`.
pub fn build(ctx: &mut ScreenCtx) {
    ctx.label("Interactive component gallery", 222, 96, 620, 28);
    ctx.label(
        "Each control below writes to another control. Nothing is a static picture of a widget.",
        222,
        128,
        920,
        18,
    );

    // ── Counter ─────────────────────────────────────────────────────────────
    let _ = ctx.group("Counter", 222, 152, 440, 180);
    let counter = ctx.label("Clicks: 0", 240, 190, 400, 24);
    let increment = ctx.button("Increment", 240, 222, 120, 34);
    let reset = ctx.button("Reset counter", 376, 222, 140, 34);
    ctx.label("This value survives switching screens.", 240, 270, 400, 20);

    // ── Colour picker ───────────────────────────────────────────────────────
    let _ = ctx.group("Colour picker", 678, 152, 444, 180);
    ctx.label("Choose a colour:", 696, 190, 240, 22);
    let colour = ctx.combo(696, 216, 200, 30);
    for item in ["Red", "Green", "Blue", "Amber"] {
        colour.add_item(item);
    }
    colour.set_current_index(0);
    let preview = ctx.label("Preview: Red", 696, 260, 410, 30);

    // ── Progress ────────────────────────────────────────────────────────────
    let _ = ctx.group("Progress", 222, 352, 440, 180);
    let bar = ctx.progress(240, 390, 400, 18);
    bar.set_value(40);
    let percent = ctx.label("40%", 240, 416, 400, 20);
    let minus = ctx.button("-10", 240, 444, 100, 34);
    let plus = ctx.button("+10", 352, 444, 100, 34);
    let full = ctx.button("Full", 464, 444, 100, 34);

    // ── Selection ───────────────────────────────────────────────────────────
    let _ = ctx.group("Selection", 678, 352, 444, 180);
    let list = ctx.list_box(696, 384, 200, 130);
    for item in ["Alpha", "Bravo", "Charlie", "Delta"] {
        list.add_item(item);
    }
    list.set_current_index(0);
    let selected = ctx.label("Selected: Alpha", 910, 384, 190, 80);

    // ── Text and toggles ────────────────────────────────────────────────────
    let _ = ctx.group("Text and toggles", 222, 552, 900, 140);
    let secret_toggle = ctx.checkbox("Show secret panel", 240, 584, 240, 26);
    let secret = ctx.gated_label(
        "Revealed: this label is hidden by navigation until the box above is checked.",
        240,
        620,
        880,
        24,
    );
    let option_a = ctx.radio("Option A", 500, 584, 120, 26);
    let option_b = ctx.radio("Option B", 620, 584, 120, 26);
    let choice = ctx.label("Choice: Option A", 760, 584, 340, 26);
    option_a.set_group("gallery");
    option_b.set_group("gallery");

    // ── Counter callbacks ───────────────────────────────────────────────────
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let counter_c = counter.clone();
    increment.on_click(move || {
        let count = with_state(&shared, |state| {
            state.gallery_clicks += 1;
            state.gallery_clicks
        });
        counter_c.set_text(&format!("Clicks: {count}"));
        announce(&shared, &status, format!("Gallery counter: {count}"));
    });

    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let counter_c = counter.clone();
    reset.on_click(move || {
        with_state(&shared, |state| state.gallery_clicks = 0);
        counter_c.set_text("Clicks: 0");
        announce(&shared, &status, "Gallery counter reset");
    });

    // ── Colour picker ───────────────────────────────────────────────────────
    let colour_read = colour.clone();
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    colour.on_value_changed(move |_| {
        let index = colour_read.current_index().unwrap_or(0);
        let name = colour_read.item_text(index).unwrap_or_else(|| "Red".to_string());
        preview.set_text(&format!("Preview: {name}"));
        announce(&shared, &status, format!("Colour selected: {name}"));
    });

    // ── Progress callbacks ──────────────────────────────────────────────────
    let bar_read = bar.clone();
    let percent_c = percent.clone();
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    minus.on_click(move || {
        let value = bar_read.value().saturating_sub(10);
        bar_read.set_value(value);
        percent_c.set_text(&format!("{value}%"));
        with_state(&shared, |state| state.gallery_progress = value);
        announce(&shared, &status, format!("Progress: {value}%"));
    });

    let bar_read = bar.clone();
    let percent_c = percent.clone();
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    plus.on_click(move || {
        let value = bar_read.value().saturating_add(10).min(100);
        bar_read.set_value(value);
        percent_c.set_text(&format!("{value}%"));
        with_state(&shared, |state| state.gallery_progress = value);
        announce(&shared, &status, format!("Progress: {value}%"));
    });

    let bar_read = bar.clone();
    let percent_c = percent.clone();
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    full.on_click(move || {
        bar_read.set_value(100);
        percent_c.set_text("100%");
        with_state(&shared, |state| state.gallery_progress = 100);
        announce(&shared, &status, "Progress: 100%");
    });

    // ── Selection ───────────────────────────────────────────────────────────
    let list_read = list.clone();
    let selected_c = selected.clone();
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    list.on_value_changed(move |_| {
        let index = list_read.current_index().unwrap_or(0);
        let text = list_read.item_text(index).unwrap_or_else(|| "nothing".to_string());
        selected_c.set_text(&format!("Selected: {text}"));
        announce(&shared, &status, format!("List selection: {text}"));
    });

    // ── Gated secret panel ──────────────────────────────────────────────────
    let nav = Arc::clone(&ctx.nav);
    let secret_id = secret.raw_id();
    let secret_c = secret.clone();
    let toggle_read = secret_toggle.clone();
    secret_toggle.on_value_changed(move |_| {
        let show = toggle_read.is_checked();
        let active = with_nav(&nav, |nav| {
            if show {
                nav.gated_open.insert(secret_id);
            } else {
                nav.gated_open.remove(&secret_id);
            }
            nav.active
        });
        secret_c.set_visible(active == ScreenId::Gallery && show);
    });

    // ── Radio group ─────────────────────────────────────────────────────────
    let choice_c = choice.clone();
    let option_a_read = option_a.clone();
    option_a.on_value_changed(move |_| {
        if option_a_read.is_selected() {
            choice_c.set_text("Choice: Option A");
        }
    });
    let choice_c = choice.clone();
    let option_b_read = option_b.clone();
    option_b.on_value_changed(move |_| {
        if option_b_read.is_selected() {
            choice_c.set_text("Choice: Option B");
        }
    });
}
