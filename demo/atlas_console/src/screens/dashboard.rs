// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Dashboard: KPIs, service health, activity counters and a real orders list.
//!
//! Every control here is live. "Refresh metrics" recomputes the four KPI cards from a
//! deterministic round number, "Sync now" advances the activity counters, and selecting an order
//! in the list updates the detail panel — the same callbacks a production screen would use.

use std::sync::Arc;

use rust_widgets::app::WidgetHandle;

use crate::screens::shared::{announce, with_state, ScreenCtx};

/// A small deterministic generator, so a screenshot or a test can reason about the values.
fn wave(round: u32, salt: u32) -> u32 {
    let seed = round.wrapping_mul(1_664_525).wrapping_add(salt.wrapping_mul(1_013_904_223));
    (seed >> 9) % 100
}

/// The four KPI values for a round.
fn metrics(round: u32) -> [String; 4] {
    let revenue = 1.05 + f64::from(wave(round, 1)) / 100.0;
    let orders = 17_000 + wave(round, 2) * 120;
    let customers = 7_400 + wave(round, 3) * 11;
    let churn = 1.0 + f64::from(wave(round, 4)) / 50.0;
    [format!("${revenue:.2}M"), format!("{orders}"), format!("{customers}"), format!("{churn:.1}%")]
}

/// The four KPI deltas for a round, in the same order as [`metrics`].
fn deltas(round: u32) -> [String; 4] {
    let mut out = [String::new(), String::new(), String::new(), String::new()];
    for (index, slot) in out.iter_mut().enumerate() {
        let value = wave(round, 10 + index as u32);
        let sign = if value.is_multiple_of(5) { "-" } else { "+" };
        *slot = format!("{sign}{:.1}%", f64::from(value) / 10.0);
    }
    out
}

/// The service-health percentage for a round, kept in a believable range.
fn health(round: u32) -> u32 {
    62 + wave(round, 20) % 38
}

/// Builds the dashboard's widgets and callbacks into `ctx`.
pub fn build(ctx: &mut ScreenCtx) {
    ctx.label("Operations overview", 222, 96, 560, 28);
    ctx.label(
        "Live metrics for the current workspace. Every control below is a real widget with a real callback.",
        222,
        128,
        920,
        18,
    );

    let initial = metrics(0);
    let initial_deltas = deltas(0);
    let mut value_labels = Vec::with_capacity(4);
    let mut delta_labels = Vec::with_capacity(4);
    for (index, (title, x)) in
        [("Revenue", 222), ("Orders", 452), ("Customers", 682), ("Churn", 912)]
            .into_iter()
            .enumerate()
    {
        let _ = ctx.group(title, x, 152, 210, 110);
        value_labels.push(ctx.label(&initial[index], x + 16, 182, 180, 30));
        delta_labels.push(ctx.label(&initial_deltas[index], x + 16, 214, 180, 18));
    }

    let refresh = ctx.button("Refresh metrics", 222, 284, 160, 34);
    let sync = ctx.button("Sync now", 394, 284, 130, 34);
    let clear = ctx.button("Clear activity", 536, 284, 140, 34);

    let _ = ctx.group("Service health", 222, 336, 430, 150);
    ctx.label("Analytics pipeline", 240, 366, 390, 20);
    let health_bar = ctx.progress(240, 392, 380, 18);
    health_bar.set_value(health(0));
    let health_note =
        ctx.label(&format!("{}% - all regions healthy", health(0)), 240, 416, 390, 20);
    ctx.label(
        "The bar is a ProgressBar; the value is written by the button above.",
        240,
        442,
        390,
        20,
    );

    let _ = ctx.group("Activity", 674, 336, 448, 150);
    let activity_last = ctx.label("Last action: (none)", 692, 366, 410, 20);
    let activity_refresh = ctx.label("Refreshes: 0", 692, 392, 410, 20);
    let activity_sync = ctx.label("Syncs: 0", 692, 418, 410, 20);
    let activity_hops = ctx.label("Nav hops: 0", 692, 444, 410, 20);

    let _ = ctx.group("Recent orders", 222, 506, 430, 186);
    let orders = ctx.list_box(240, 536, 394, 140);
    for order in [
        "INV-1040 - Aurora",
        "INV-1041 - Northwind",
        "INV-1042 - Contoso",
        "INV-1043 - Fabrikam",
        "INV-1044 - Aurora",
        "INV-1045 - Northwind",
    ] {
        orders.add_item(order);
    }
    orders.set_current_index(0);

    let _ = ctx.group("Order detail", 674, 506, 448, 186);
    let order_detail = ctx.label("Order: INV-1040 - Aurora", 692, 536, 410, 20);
    let order_status = ctx.label("Status: paid - amount $120", 692, 562, 410, 20);
    ctx.label("Select a row in the list; this panel follows the selection.", 692, 592, 410, 20);

    // ── Refresh metrics ─────────────────────────────────────────────────────
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let values = value_labels.clone();
    let deltas_out = delta_labels.clone();
    let health_bar_c = health_bar.clone();
    let health_note_c = health_note.clone();
    let activity_last_c = activity_last.clone();
    let activity_refresh_c = activity_refresh.clone();
    let activity_sync_c = activity_sync.clone();
    let activity_hops_c = activity_hops.clone();
    refresh.on_click(move || {
        let round = with_state(&shared, |state| {
            state.refreshes += 1;
            state.refreshes
        });
        let values_now = metrics(round);
        let deltas_now = deltas(round);
        for (label, text) in values.iter().zip(values_now.iter()) {
            label.set_text(text);
        }
        for (label, text) in deltas_out.iter().zip(deltas_now.iter()) {
            label.set_text(text);
        }
        let health_now = health(round);
        health_bar_c.set_value(health_now);
        health_note_c.set_text(&format!("{health_now}% - all regions healthy"));
        activity_last_c.set_text(&format!("Last action: refresh #{round}"));
        activity_refresh_c.set_text(&format!("Refreshes: {round}"));
        let counts = with_state(&shared, |state| (state.syncs, state.nav_hops));
        activity_sync_c.set_text(&format!("Syncs: {}", counts.0));
        activity_hops_c.set_text(&format!("Nav hops: {}", counts.1));
        announce(&shared, &status, format!("Metrics refreshed (round {round})"));
    });

    // ── Sync now ────────────────────────────────────────────────────────────
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let activity_last_c = activity_last.clone();
    let activity_refresh_c = activity_refresh.clone();
    let activity_sync_c = activity_sync.clone();
    let activity_hops_c = activity_hops.clone();
    sync.on_click(move || {
        let counts = with_state(&shared, |state| {
            state.syncs += 1;
            (state.refreshes, state.syncs, state.nav_hops)
        });
        activity_last_c.set_text("Last action: sync");
        activity_refresh_c.set_text(&format!("Refreshes: {}", counts.0));
        activity_sync_c.set_text(&format!("Syncs: {}", counts.1));
        activity_hops_c.set_text(&format!("Nav hops: {}", counts.2));
        announce(&shared, &status, format!("Synced 24 orders (sync #{})", counts.1));
    });

    // ── Clear activity ──────────────────────────────────────────────────────
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let activity_last_c = activity_last.clone();
    let activity_refresh_c = activity_refresh.clone();
    let activity_sync_c = activity_sync.clone();
    let activity_hops_c = activity_hops.clone();
    clear.on_click(move || {
        let hops = with_state(&shared, |state| {
            state.refreshes = 0;
            state.syncs = 0;
            state.nav_hops
        });
        activity_last_c.set_text("Last action: (none)");
        activity_refresh_c.set_text("Refreshes: 0");
        activity_sync_c.set_text("Syncs: 0");
        activity_hops_c.set_text(&format!("Nav hops: {hops}"));
        announce(&shared, &status, "Activity counters cleared");
    });

    // ── Order selection ─────────────────────────────────────────────────────
    let orders_read = orders.clone();
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    orders.on_value_changed(move |_| {
        let index = orders_read.current_index().unwrap_or(0);
        let text = orders_read.item_text(index).unwrap_or_else(|| "no order".to_string());
        order_detail.set_text(&format!("Order: {text}"));
        let (state, amount) = match index {
            0 => ("paid", 120),
            1 => ("pending", 157),
            2 => ("refunded", 194),
            3 => ("paid", 231),
            4 => ("pending", 268),
            _ => ("review", 305),
        };
        order_status.set_text(&format!("Status: {state} - amount ${amount}"));
        announce(&shared, &status, format!("Selected order {text}"));
    });
}
