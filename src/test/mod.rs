// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Test infrastructure and utilities.
//!
//! # Division of labour with `widget::runtime::dispatch_*` (B32-S5-01)
//!
//! Two harnesses exist on purpose; this module is the **control-level** one:
//!
//! * `src/test/` (`WidgetTester`, `LayoutTester`, the matchers in [`matchers`]) mounts a **single
//!   control** and asserts its own state/geometry. It is the right tool for a unit test that asks
//!   "does this control react to `Event::MousePress`?" — no window, no hit-testing, no focus tree.
//! * [`crate::widget::runtime::dispatch_pointer_event`] / `dispatch_event` / `dispatch_text_char`
//!   run the **window-level full chain**: hit test, capture/bubble, focus, gesture synthesis and the
//!   host-facing triggers. A test that asks "does a click at this point reach this control?" must
//!   use these, because the answer depends on the tree, not on the control.
//!
//! The rule for new tests: **window or tree involved → `dispatch_*`; one control in isolation →
//! this module.** `tests/control_click_reaches_widget_test.rs` and the S5 matrices are the former;
//! the per-control `#[cfg(test)]` modules are the latter. XC-07 (the `rust-widgets-testkit`
//! extraction) is closed by this note plus the wiring: there is no measured duplication that would
//! justify a third indirection layer (principle #51), so nothing here is being migrated.
//!
//! # Reachability
//!
//! **State:** Reserved: shared test scaffolding exported so integration tests in separate crates can use it. Not part of the library's runtime surface.
//!
//! **Removal condition:** when every in-repo test that uses it has migrated to an external
//! `rust-widgets-testkit` crate, or when the cookbook's harness chapter is retired (XC-07). Until
//! then it stays ungated by design: a feature gate would make the documented test surface
//! disappear from the default build the cookbook compiles against.
/// The in-process test harness: widget mounting, event injection, and
/// teardown assertions.
pub mod harness;
/// Assertion helpers for widget state and geometry.
pub mod matchers;
/// Golden-image / snapshot capture and comparison.
pub mod snapshot;
/// Shared data types used by the harness and matchers.
pub mod test_types;
/// Tree-level assertions for a whole declarative or mounted tree (RW-57).
///
/// Gated on the declarative layer: a `mini`/`embedded` build has no `view` tree to assert on, and
/// the module's subject is exactly that tree.
#[cfg(declarative_view)]
pub mod tree_assert;

pub use harness::*;
pub use matchers::*;
pub use snapshot::*;
pub use test_types::*;
#[cfg(declarative_view)]
pub use tree_assert::*;
