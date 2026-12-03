// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Action/shortcut/command framework.
//!
//! # Activation channel: one registry, host signals, no poll queue
//!
//! A host that presents a registered command — a menu row, a toolbar item, a menu-bar entry, a
//! button, a keyboard chord — does not own it. The host reports the id the user chose on its own
//! signal (`Menu::action_triggered`, `ToolBar::action_triggered`,
//! `MenuBar::entry_action_triggered`, `Button::clicked` via `Button::trigger_linked_action`,
//! `ActionRouter::dispatch_key`), and the application forwards that id to
//! [`ActionManager::trigger_action`]. The registry then publishes the outcome on
//! [`ActionManager::action_triggered`] and [`ActionManager::action_toggled`], synchronously.
//!
//! There is no queue to poll and no timer to drain: every transition above is pushed, so a host
//! that polls the registry is duplicating a channel that already delivered. The one hop the
//! application owns is `trigger_action`; that is what keeps a menu, a toolbar, a button and an
//! accelerator from each keeping a private copy of the same command.
//!
//! # Reachability
//!
//! **State:** Production callers: `src/widget/capability/properties/menu.rs:14` (the `action` capability's property contract).

mod app;
mod definition;
mod manager;
mod types;

#[cfg(test)]
mod tests;

pub use app::ActionRouter;
pub use definition::{ActionDefinition, ActionLiveState};
pub use manager::{ActionManager, ShortcutDisagreement};
pub(crate) use types::{canonicalize_shortcut_type, normalize_shortcut};
pub use types::{Action, ActionBinding, ActionHostKind};
