// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Theme: switches the process-wide appearance and restyles the controls already on screen.
//!
//! The palette comes from the library's own macOS presets through `preview_common`, so there is
//! no private colour table here. Switching is applied with `reapply_active_theme`, which is why
//! the preview card changes too — a theme switch is not "only new widgets get the new colours".

use std::sync::Arc;

use rust_widgets::app::{ButtonHandle, LabelHandle, StatusBarHandle, WidgetHandle};

use crate::screens::shared::{palette_name, with_state, ScreenCtx, SharedState};

/// Rewrites the four labels that describe the active appearance.
fn refresh_labels(
    palette: &LabelHandle,
    appearance: &LabelHandle,
    theme: &LabelHandle,
    chip: &LabelHandle,
) {
    let name = palette_name();
    let dark = preview_common::dark_active();
    palette.set_text(&format!("Current palette: {name}"));
    appearance.set_text(&format!("Appearance: {}", if dark { "dark" } else { "light" }));
    theme.set_text(&format!("Theme: {name}"));
    chip.set_text(&format!("Appearance: {name}"));
}

/// Flips the appearance, restyles what is on screen and updates every label that names it.
fn switch_theme(
    shared: &SharedState,
    status: &StatusBarHandle,
    palette: &LabelHandle,
    appearance: &LabelHandle,
    theme: &LabelHandle,
    chip: &LabelHandle,
    switch_label: &ButtonHandle,
    count: &LabelHandle,
) {
    let dark = !preview_common::dark_active();
    preview_common::apply_appearance_mode(dark);
    refresh_labels(palette, appearance, theme, chip);
    switch_label.set_text(if preview_common::dark_active() {
        "Switch to light"
    } else {
        "Switch to dark"
    });
    let switches = with_state(shared, |state| {
        state.theme_switches += 1;
        state.theme_switches
    });
    count.set_text(&format!("Theme switches: {switches}"));
    let name = palette_name();
    with_state(shared, |state| state.last_action = format!("Appearance: {name}"));
    status.set_text(&format!("  Appearance switched to {name}"));
}

/// Builds the theme lab's widgets and callbacks into `ctx`.
pub fn build(ctx: &mut ScreenCtx) {
    ctx.label("Theme lab", 222, 96, 560, 28);
    ctx.label(
        "Light and dark are the library's own presets. Switching restyles the existing widgets, not only new ones.",
        222,
        128,
        920,
        18,
    );

    let _ = ctx.group("Appearance", 222, 152, 440, 240);
    let palette = ctx.label("", 240, 190, 400, 24);
    let appearance = ctx.label("", 240, 296, 400, 20);
    let theme = ctx.label("", 240, 322, 400, 20);
    let dark_start = preview_common::dark_active();
    let switch = ctx.button(
        if dark_start { "Switch to light" } else { "Switch to dark" },
        240,
        222,
        160,
        34,
    );
    let reapply = ctx.button("Reapply palette", 416, 222, 160, 34);
    ctx.label(
        "Registration is idempotent; Reapply refreshes the palette in place.",
        240,
        268,
        400,
        20,
    );

    let _ = ctx.group("Preview card", 678, 152, 444, 240);
    ctx.label("The quick brown fox jumps over the lazy dog.", 696, 190, 400, 24);
    ctx.button("Primary action", 696, 226, 150, 32);
    let checked = ctx.checkbox("Checked option", 862, 232, 200, 26);
    checked.set_checked(true);
    let preview_bar = ctx.progress(696, 278, 400, 16);
    preview_bar.set_value(40);
    let preview_slider = ctx.slider(696, 306, 400, 28);
    preview_slider.set_range(0, 100);
    preview_slider.set_value(55);

    let _ = ctx.group("Notes", 222, 416, 900, 180);
    let toggle = ctx.button("Toggle appearance", 240, 450, 200, 34);
    let count = ctx.label("Theme switches: 0", 240, 500, 860, 24);
    ctx.label(
        "Reapply is what makes an already-painted window follow the new palette. Without it, a switch looks inert until the next full repaint.",
        240,
        532,
        860,
        40,
    );

    refresh_labels(&palette, &appearance, &theme, &ctx.appearance_chip);
    count.set_text(&format!(
        "Theme switches: {}",
        with_state(&ctx.shared, |state| state.theme_switches)
    ));

    // ── Switch to the other appearance ──────────────────────────────────────
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let palette_c = palette.clone();
    let appearance_c = appearance.clone();
    let theme_c = theme.clone();
    let chip_c = ctx.appearance_chip.clone();
    let switch_c = switch.clone();
    let count_c = count.clone();
    switch.on_click(move || {
        switch_theme(
            &shared,
            &status,
            &palette_c,
            &appearance_c,
            &theme_c,
            &chip_c,
            &switch_c,
            &count_c,
        );
    });

    // ── Toggle appearance ───────────────────────────────────────────────────
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let palette_c = palette.clone();
    let appearance_c = appearance.clone();
    let theme_c = theme.clone();
    let chip_c = ctx.appearance_chip.clone();
    let switch_c = switch.clone();
    let count_c = count.clone();
    toggle.on_click(move || {
        switch_theme(
            &shared,
            &status,
            &palette_c,
            &appearance_c,
            &theme_c,
            &chip_c,
            &switch_c,
            &count_c,
        );
    });

    // ── Reapply the current palette ─────────────────────────────────────────
    let shared = Arc::clone(&ctx.shared);
    let status = ctx.status.clone();
    let palette_c = palette.clone();
    let appearance_c = appearance.clone();
    let theme_c = theme.clone();
    let chip_c = ctx.appearance_chip.clone();
    reapply.on_click(move || {
        let dark = preview_common::dark_active();
        preview_common::apply_appearance_mode(dark);
        refresh_labels(&palette_c, &appearance_c, &theme_c, &chip_c);
        with_state(&shared, |state| state.last_action = format!("Reapplied {}", palette_name()));
        status.set_text(&format!("  Palette reapplied: {}", palette_name()));
    });
}
