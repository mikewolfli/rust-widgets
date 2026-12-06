// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Atlas Console — four real, operable interfaces built from one widget tree.
//!
//! # One construction, several entry points
//!
//! `src/bin/{dashboard,settings,gallery,theme}.rs` are five-line entry stubs; each opens a real
//! platform window parked on one screen. The default binary opens the same window on the
//! dashboard and lets the left rail switch screens. All of them share [`app::build_window`], so
//! no two entry points can describe different layouts.

pub mod app;
pub mod screens;
