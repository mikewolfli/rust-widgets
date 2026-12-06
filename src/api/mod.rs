//! Crate-root surface: re-export groups and the procedural API they name.
//!
//! `widgets`, `platform`, `signals` and `compat` are `pub use` surfaces grouped by
//! subject. `host` and `control` hold the crate-root procedural API that used to be
//! defined in `src/lib.rs`; it moved here so the façade stays within the file-size
//! limit, and `src/lib.rs` re-exports the union so every historical
//! `rust_widgets::<name>` path keeps resolving.
//!
//! # Why this module has no inline tests (B32-S1-02)
//!
//! Every function here is a one-line forwarder: `create_*` delegates to
//! `backend_for_kind(WidgetKind::*)`, and the property helpers delegate to
//! `widget::capability::widget_access`. An inline test would stub the backend and assert the stub
//! was called — proving the forwarder, not the contract. The contract is exercised end to end from
//! the crate root by the integration suites: `control_backend_routing_test`,
//! `widget_accessor_routing_test`, `create_family_requires_a_live_parent_test`,
//! `mounted_control_follows_window_test`, `window_resize_relayout_test`, `theme_application_test`,
//! `style_reachability_test`, `kind_alias_gate_test`, plus the UAT journeys. Fourteen test targets
//! call `rust_widgets::create_*` / `set_widget_*`; that is this module's coverage, and a change
//! that breaks a forwarder fails them.
mod compat;
mod control;
mod host;
mod platform;
mod signals;
mod widgets;

pub use compat::*;
pub use control::*;
pub use host::*;
pub use platform::*;
pub use signals::*;
pub use widgets::*;
