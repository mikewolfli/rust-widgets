// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Shared scaffolding for the Atlas Console screens.
//!
//! # Why the screens share one context
//!
//! Navigation is implemented by hiding the widgets of the screens that are not active. That
//! only stays correct if **every** widget a screen creates is registered with the context — a
//! screen that forgot one would leave that control floating over the next screen. So the screen
//! modules never call `WindowHandle::new_*` directly: they call the helpers here, which create
//! the control and record its id in the same step.
//!
//! The `gated` list is the one exception: a widget whose visibility is *itself* a piece of UI
//! state (the gallery's "secret panel") must survive a navigation round trip still hidden. It is
//! therefore not part of the unconditional show/hide sweep; [`activate`] decides it from
//! [`Nav::gated_open`].

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard};

use rust_widgets::app::{
    ButtonHandle, CheckBoxHandle, ComboBoxHandle, FrameHandle, LabelHandle, LineEditHandle,
    ListBoxHandle, ProgressBarHandle, RadioButtonHandle, SliderHandle, SpinBoxHandle,
    StatusBarHandle, WidgetHandle, WindowHandle,
};
use rust_widgets::core::ObjectId;

/// The four screens the left rail switches between.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScreenId {
    /// Live metrics, a service-health bar and a recent-orders list.
    Dashboard,
    /// A grouped form whose values are read back by Save.
    Settings,
    /// Controls that act on each other: counter, colour picker, progress and selection.
    Gallery,
    /// Light/dark appearance switching plus a live restyling preview.
    Theme,
}

impl ScreenId {
    /// Every screen, in rail order.
    pub const ALL: [ScreenId; 4] =
        [ScreenId::Dashboard, ScreenId::Settings, ScreenId::Gallery, ScreenId::Theme];

    /// The label on the rail button and in the window header.
    pub fn title(self) -> &'static str {
        match self {
            ScreenId::Dashboard => "Dashboard",
            ScreenId::Settings => "Settings",
            ScreenId::Gallery => "Gallery",
            ScreenId::Theme => "Theme",
        }
    }

    /// One sentence shown in the status bar when the screen is selected.
    pub fn tagline(self) -> &'static str {
        match self {
            ScreenId::Dashboard => "live metrics, service health and recent orders",
            ScreenId::Settings => "a form that reads its own values back on Save",
            ScreenId::Gallery => "controls that act on each other",
            ScreenId::Theme => "light and dark appearance applied in place",
        }
    }
}

/// Mutable state owned by the window and shared with every callback.
///
/// It is deliberately plain data: a click handler can change a counter, update a label and set
/// the status bar without asking the window for anything.
#[derive(Debug, Default)]
pub struct DemoState {
    /// How many times the rail has switched screens.
    pub nav_hops: u32,
    /// How many times the dashboard recomputed its metrics.
    pub refreshes: u32,
    /// How many times the dashboard ran a sync.
    pub syncs: u32,
    /// How many times the settings form was saved.
    pub saves: u32,
    /// How many times the settings form was reset.
    pub resets: u32,
    /// How many times the appearance was switched.
    pub theme_switches: u32,
    /// The gallery's click counter.
    pub gallery_clicks: i64,
    /// The gallery progress bar's last value.
    pub gallery_progress: u32,
    /// Human-readable description of the most recent action.
    pub last_action: String,
}

/// A window-wide handle to [`DemoState`].
pub type SharedState = Arc<Mutex<DemoState>>;

/// Creates the empty state shared by the window.
pub fn new_state() -> SharedState {
    Arc::new(Mutex::new(DemoState::default()))
}

/// Runs `f` with the state locked, recovering a poisoned lock instead of panicking.
///
/// A callback panic must not take the next click down with it: this demo has no invariant that a
/// half-mutated counter could break, so the guard is recovered and the UI keeps working.
pub fn with_state<R>(shared: &SharedState, f: impl FnOnce(&mut DemoState) -> R) -> R {
    let mut guard: MutexGuard<'_, DemoState> =
        shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut guard)
}

/// One screen's registered widgets.
pub struct ScreenEntry {
    /// Which screen these widgets belong to.
    pub id: ScreenId,
    /// Widgets shown exactly when this screen is active.
    pub widgets: Vec<ObjectId>,
    /// Widgets whose visibility is owned by a toggle inside the screen.
    pub gated: Vec<ObjectId>,
}

/// Navigation state: which screen is active, and which widgets belong to each screen.
pub struct Nav {
    /// The screen the user is looking at.
    pub active: ScreenId,
    /// Every screen's widget lists.
    pub screens: Vec<ScreenEntry>,
    /// The rail button for each screen, so the active one can be disabled.
    pub buttons: Vec<(ScreenId, ObjectId)>,
    /// Gated widgets the user has explicitly revealed.
    pub gated_open: HashSet<ObjectId>,
}

impl Nav {
    /// An empty navigation state parked on the dashboard.
    pub fn new() -> Self {
        Self {
            active: ScreenId::Dashboard,
            screens: Vec::new(),
            buttons: Vec::new(),
            gated_open: HashSet::new(),
        }
    }

    /// Registers one screen's widget lists.
    pub fn register_screen(&mut self, id: ScreenId, widgets: Vec<ObjectId>, gated: Vec<ObjectId>) {
        self.screens.push(ScreenEntry { id, widgets, gated });
    }

    /// Registers the rail button that selects `id`.
    pub fn register_button(&mut self, id: ScreenId, button: ObjectId) {
        self.buttons.push((id, button));
    }
}

impl Default for Nav {
    fn default() -> Self {
        Self::new()
    }
}

/// A window-wide handle to [`Nav`].
pub type SharedNav = Arc<Mutex<Nav>>;

/// Runs `f` with the navigation state locked, recovering a poisoned lock.
pub fn with_nav<R>(nav: &SharedNav, f: impl FnOnce(&mut Nav) -> R) -> R {
    let mut guard: MutexGuard<'_, Nav> =
        nav.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut guard)
}

/// The name of the active appearance palette.
///
/// Asked of the theme manager through [`preview_common::dark_active`] rather than mirrored in a
/// local flag: the appearance is process-wide, and a private copy would label the header the
/// wrong way after any other caller switched it.
pub fn palette_name() -> &'static str {
    if preview_common::dark_active() {
        preview_common::MACOS_DARK
    } else {
        preview_common::MACOS_LIGHT
    }
}

/// Shows `screen` and hides every other screen, then marks its rail button as the active one.
///
/// This is the whole navigation mechanism: no page is destroyed, so every control keeps its
/// value, caret and selection across a round trip.
pub fn activate(nav: &SharedNav, screen: ScreenId) {
    with_nav(nav, |nav| {
        nav.active = screen;
        for entry in &nav.screens {
            let visible = entry.id == screen;
            for &widget in &entry.widgets {
                rust_widgets::set_widget_visible(widget, visible);
            }
            for &widget in &entry.gated {
                let shown = visible && nav.gated_open.contains(&widget);
                rust_widgets::set_widget_visible(widget, shown);
            }
        }
        for &(id, button) in &nav.buttons {
            rust_widgets::set_widget_enabled(button, id != screen);
        }
    });
}

/// Writes `message` to the status bar and records it as the last action.
pub fn announce(shared: &SharedState, status: &StatusBarHandle, message: impl Into<String>) {
    let message = message.into();
    with_state(shared, |state| state.last_action = message.clone());
    status.set_text(&format!("  {message}"));
}

/// Everything a screen builder needs, plus the widget lists it fills in.
pub struct ScreenCtx {
    /// The window the controls are created in.
    pub win: WindowHandle,
    /// The window-wide status bar.
    pub status: StatusBarHandle,
    /// The window-wide mutable state.
    pub shared: SharedState,
    /// The window-wide navigation state.
    pub nav: SharedNav,
    /// The header chip that names the active palette.
    pub appearance_chip: LabelHandle,
    widgets: Vec<ObjectId>,
    gated: Vec<ObjectId>,
}

impl ScreenCtx {
    /// Creates a context whose widget lists are empty.
    pub fn new(
        win: WindowHandle,
        status: StatusBarHandle,
        shared: SharedState,
        nav: SharedNav,
        appearance_chip: LabelHandle,
    ) -> Self {
        Self { win, status, shared, nav, appearance_chip, widgets: Vec::new(), gated: Vec::new() }
    }

    /// Clears the lists before the next screen is built.
    pub fn begin_screen(&mut self) {
        self.widgets.clear();
        self.gated.clear();
    }

    /// Takes the widget ids recorded since [`ScreenCtx::begin_screen`].
    pub fn take_screen(&mut self) -> (Vec<ObjectId>, Vec<ObjectId>) {
        (std::mem::take(&mut self.widgets), std::mem::take(&mut self.gated))
    }

    fn track<T: WidgetHandle>(&mut self, widget: T) -> T {
        self.widgets.push(widget.raw_id());
        widget
    }

    /// A push button, shown when this screen is active.
    pub fn button(&mut self, text: &str, x: i32, y: i32, w: u32, h: u32) -> ButtonHandle {
        let handle = self.win.new_button(text, x, y, w, h);
        self.track(handle)
    }

    /// A static label, shown when this screen is active.
    pub fn label(&mut self, text: &str, x: i32, y: i32, w: u32, h: u32) -> LabelHandle {
        let handle = self.win.new_label(text, x, y, w, h);
        self.track(handle)
    }

    /// A label whose visibility is owned by an in-screen toggle rather than by navigation.
    pub fn gated_label(&mut self, text: &str, x: i32, y: i32, w: u32, h: u32) -> LabelHandle {
        let handle = self.win.new_label(text, x, y, w, h);
        self.gated.push(handle.raw_id());
        handle
    }

    /// A check box, shown when this screen is active.
    pub fn checkbox(&mut self, text: &str, x: i32, y: i32, w: u32, h: u32) -> CheckBoxHandle {
        let handle = self.win.new_checkbox(text, x, y, w, h);
        self.track(handle)
    }

    /// A radio button, shown when this screen is active.
    pub fn radio(&mut self, text: &str, x: i32, y: i32, w: u32, h: u32) -> RadioButtonHandle {
        let handle = self.win.new_radio_button(text, x, y, w, h);
        self.track(handle)
    }

    /// A single-line editor, shown when this screen is active.
    pub fn line_edit(&mut self, text: &str, x: i32, y: i32, w: u32, h: u32) -> LineEditHandle {
        let handle = self.win.new_line_edit(text, x, y, w, h);
        self.track(handle)
    }

    /// A drop-down list, shown when this screen is active.
    pub fn combo(&mut self, x: i32, y: i32, w: u32, h: u32) -> ComboBoxHandle {
        let handle = self.win.new_combo_box(x, y, w, h);
        self.track(handle)
    }

    /// A single-selection list, shown when this screen is active.
    pub fn list_box(&mut self, x: i32, y: i32, w: u32, h: u32) -> ListBoxHandle {
        let handle = self.win.new_list_box(x, y, w, h);
        self.track(handle)
    }

    /// A horizontal slider, shown when this screen is active.
    pub fn slider(&mut self, x: i32, y: i32, w: u32, h: u32) -> SliderHandle {
        let handle = self.win.new_slider(x, y, w, h);
        self.track(handle)
    }

    /// A determinate progress bar, shown when this screen is active.
    pub fn progress(&mut self, x: i32, y: i32, w: u32, h: u32) -> ProgressBarHandle {
        let handle = self.win.new_progress_bar(x, y, w, h);
        self.track(handle)
    }

    /// A numeric field, shown when this screen is active.
    pub fn spin(&mut self, x: i32, y: i32, w: u32, h: u32) -> SpinBoxHandle {
        let handle = self.win.new_spin_box(x, y, w, h);
        self.track(handle)
    }

    /// A titled group box, shown when this screen is active.
    pub fn group(&mut self, title: &str, x: i32, y: i32, w: u32, h: u32) -> FrameHandle {
        let handle = self.win.new_group_box(title, x, y, w, h);
        self.track(handle)
    }
}
