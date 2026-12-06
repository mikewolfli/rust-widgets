// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! One module per screen, plus the scaffolding they share.
//!
//! Each screen module exposes a single `build(&mut ScreenCtx)` that creates its controls and
//! wires their callbacks. Nothing here knows which screen is visible — that is [`shared::activate`].

pub mod dashboard;
pub mod gallery;
pub mod settings;
pub mod shared;
pub mod theme;

pub use shared::{
    activate, announce, new_state, palette_name, with_nav, with_state, DemoState, Nav, ScreenCtx,
    ScreenId, SharedNav, SharedState,
};
