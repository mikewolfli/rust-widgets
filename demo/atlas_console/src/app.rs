// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Window construction, navigation wiring and the live entry points.
//!
//! # One construction, several programs
//!
//! [`build_window`] is shared by the default binary and by `src/bin/{dashboard,settings,gallery,theme}`.
//! The rail buttons are created here rather than inside a screen because they stay visible while
//! the screens come and go; a screen module only owns the widgets that belong to it.

use std::sync::{Arc, Mutex};

use rust_widgets::app::{App, AppConfig, LabelHandle, StatusBarHandle, WidgetHandle, WindowHandle};

use crate::screens::{
    activate, new_state, palette_name, with_nav, with_state, Nav, ScreenCtx, ScreenId, SharedNav,
    SharedState,
};

/// The demo's fixed client width. The layout is absolute, like the control demo's.
pub const WINDOW_WIDTH: u32 = 1180;
/// The demo's fixed client height.
pub const WINDOW_HEIGHT: u32 = 760;

/// A built window plus the handles that outlive construction.
pub struct BuiltWindow {
    /// The top-level window.
    pub win: WindowHandle,
    /// The navigation state shared with every rail button.
    pub nav: SharedNav,
    /// The counters shared with every screen callback.
    pub shared: SharedState,
    /// The status bar every screen writes to.
    pub status: StatusBarHandle,
    /// The header line that names the active screen.
    pub title: LabelHandle,
    /// The header chip that names the active palette.
    pub appearance: LabelHandle,
}

/// Builds the demo's whole window: palette, chrome, rail, all four screens and their callbacks.
///
/// The palette is registered **before** the first control exists: a control resolves its colours
/// at construction, and selecting a palette afterwards is what [`crate::screens::theme`] is for.
pub fn build_window(app: &mut App, dark: bool) -> BuiltWindow {
    preview_common::apply_appearance_mode(dark);

    let win = app.new_window("Atlas Console - rust_widgets", 100, 100, WINDOW_WIDTH, WINDOW_HEIGHT);

    // ── Window chrome (always visible) ─────────────────────────────────────
    let _ = win.new_label("Atlas Console", 24, 14, 320, 30);
    let _ = win.new_label("A four-screen workbench built from one widget tree", 24, 42, 560, 18);
    let title = win.new_label(ScreenId::Dashboard.title(), 24, 74, 700, 26);
    let appearance = win.new_label(&format!("Appearance: {}", palette_name()), 900, 20, 250, 20);
    let status =
        win.new_status_bar("Ready - choose a screen on the left", 0, 720, WINDOW_WIDTH, 40);

    let _ = win.new_group_box("Screens", 16, 84, 190, 560);
    let session_label = win.new_label("Nav hops: 0", 28, 604, 166, 20);
    let _ = win.new_label("Each screen keeps its own state when you leave it.", 28, 624, 166, 48);

    let shared = new_state();
    let nav: SharedNav = Arc::new(Mutex::new(Nav::new()));

    // ── The rail: one button per screen, never hidden ──────────────────────
    for (index, id) in ScreenId::ALL.iter().enumerate() {
        let y = 116 + (index as i32) * 46;
        let button = win.new_button(id.title(), 28, y, 166, 36);
        let button_id = button.raw_id();
        with_nav(&nav, |state| state.register_button(*id, button_id));

        let nav_c = Arc::clone(&nav);
        let shared_c = Arc::clone(&shared);
        let status_c = status.clone();
        let title_c = title.clone();
        let appearance_c = appearance.clone();
        let session_c = session_label.clone();
        let screen = *id;
        button.on_click(move || {
            activate(&nav_c, screen);
            title_c.set_text(screen.title());
            let hops = with_state(&shared_c, |state| {
                state.nav_hops += 1;
                state.nav_hops
            });
            session_c.set_text(&format!("Nav hops: {hops}"));
            appearance_c.set_text(&format!("Appearance: {}", palette_name()));
            status_c.set_text(&format!("  {} - {}", screen.title(), screen.tagline()));
        });
    }

    // ── Every screen is built once; navigation only toggles visibility ─────
    let mut ctx = ScreenCtx::new(
        win.clone(),
        status.clone(),
        Arc::clone(&shared),
        Arc::clone(&nav),
        appearance.clone(),
    );
    let builders: [(ScreenId, fn(&mut ScreenCtx)); 4] = [
        (ScreenId::Dashboard, crate::screens::dashboard::build),
        (ScreenId::Settings, crate::screens::settings::build),
        (ScreenId::Gallery, crate::screens::gallery::build),
        (ScreenId::Theme, crate::screens::theme::build),
    ];
    for (id, build) in builders {
        ctx.begin_screen();
        build(&mut ctx);
        let (widgets, gated) = ctx.take_screen();
        with_nav(&nav, |state| state.register_screen(id, widgets, gated));
    }

    // Park on the dashboard: every other screen is hidden from the first frame.
    activate(&nav, ScreenId::Dashboard);

    BuiltWindow { win, nav, shared, status, title, appearance }
}

/// Starts the default demo on the dashboard screen.
pub fn run() {
    run_screen(ScreenId::Dashboard);
}

/// Opens a real window on `screen` and runs the platform event loop.
///
/// Every button, slider and list on the screen is live; the left rail switches to the other
/// screens without losing state. `--dark` starts in the dark palette.
///
/// `--self-test-ms <milliseconds>` asks the event loop to stop after that delay. It exists so a
/// quick local check can prove the window opened and the loop ticked without leaving a process
/// running forever; the normal demo never passes it.
pub fn run_screen(screen: ScreenId) {
    let mut app = App::with_config(
        AppConfig::default().with_app_name("Atlas Console").with_organization("rust_widgets"),
    );
    app.init();

    let dark = std::env::args().any(|argument| argument == "--dark");
    let built = build_window(&mut app, dark);

    if let Some(millis) = self_test_millis() {
        report_screen_wiring(&built);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(millis));
            let _ = rust_widgets::quit();
        });
    }

    activate(&built.nav, screen);
    built.title.set_text(screen.title());
    built.status.set_text(&format!("  {} - {}", screen.title(), screen.tagline()));

    println!();
    println!("Atlas Console - {} - a real rust_widgets window", screen.title());
    println!("  backend: {}", rust_widgets::backend_name());
    println!("  screens: Dashboard / Settings / Gallery / Theme (left rail switches them)");
    println!("  starting screen: {}", screen.title());

    built.win.show();

    app.run();
}

/// Prints, for each possible active screen, how many of every screen's widgets are visible.
///
/// This is the self-test's proof that navigation writes the same visibility a rail click does:
/// with `Dashboard` active, only the dashboard's widgets report visible, and vice versa. It runs
/// the real [`activate`] helper, not a test-only copy.
fn report_screen_wiring(built: &BuiltWindow) {
    for active in ScreenId::ALL {
        activate(&built.nav, active);
        let counts = with_nav(&built.nav, |nav| {
            nav.screens
                .iter()
                .map(|entry| {
                    let visible = entry
                        .widgets
                        .iter()
                        .chain(entry.gated.iter())
                        .filter(|&&widget| rust_widgets::is_widget_visible(widget))
                        .count();
                    (entry.id, visible, entry.widgets.len() + entry.gated.len())
                })
                .collect::<Vec<_>>()
        });
        for (screen, visible, total) in counts {
            println!(
                "[self-test] active={} -> {} visible={visible}/{total}",
                active.title(),
                screen.title()
            );
        }
    }
    activate(&built.nav, ScreenId::Dashboard);
}

/// Reads `--self-test-ms <milliseconds>` from the process arguments.
fn self_test_millis() -> Option<u64> {
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        if argument == "--self-test-ms" {
            return arguments.next().and_then(|value| value.parse().ok());
        }
    }
    None
}
