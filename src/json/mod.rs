// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Declarative JSON window engine — **PC/Desktop path**.
//!
//! This module provides runtime construction of widget trees from JSON
//! layout declarations. It is the **PC/desktop path** in the dual-path
//! declarative UI strategy:
//!
//! - **PC path (this module)**: JSON runtime loading via `serde_json`,
//!   dynamic UI, and design tool integration.
//! - **Embedded path (future)**: Procedural macros at compile time,
//!   zero runtime overhead for MCU/RTOS targets.
//!
//! # Reloading a layout
//!
//! This module parses **one** document and instantiates it **once**. It has no
//! previous tree to compare against, so it cannot preserve a control's identity
//! across an edit — loading the same JSON twice creates two independent trees.
//!
//! The declarative retained-tree engine is [`crate::view`]: [`ViewEngine::mount`]
//! attaches a tree and [`ViewEngine::update`] diffs a rebuild against the previous
//! one, leaving untouched controls' focus, scroll offsets and internal state alive —
//! what a designer's edit-reload loop needs. The forward that routes **this**
//! module's documents through that engine (G-406) is `JsonViewSession`: it converts
//! a parsed document to a `view::Node` tree and mounts/updates it through
//! `ViewEngine::mount_tree_shared` / `update_tree_shared`, so a reload keeps every
//! control the edit did not touch and reports the ids it removed. `JsonLoader::load`
//! remains the full-mount path that applies every loader-owned key (geometry, spacing,
//! colours, construction-time switches); the session is the incremental preview path.
//!
//! (`crate::view` is compiled for `desktop`/`tablet`/`mobile`; this module and that
//! one share the same platform gate.)
//!
//! [`JsonLoader::load`]: crate::json::JsonLoader::load
//! [`ViewEngine::mount`]: crate::view::ViewEngine::mount
//! [`ViewEngine::update`]: crate::view::ViewEngine::update
//!
//! # Architecture
//!
//! ```text
//!        ┌──────────────────────┐
//!        │  JSON source / string │
//!        └──────────┬───────────┘
//!                   ▼
//!        ┌──────────────────────┐
//!        │  1. Parsing          │  serde_json::Value → DeclarativeNode
//!        └──────────┬───────────┘
//!                   ▼
//!        ┌──────────────────────┐
//!        │  2. Layout layer     │  Parse "layout" objects → LayoutKind
//!        └──────────┬───────────┘        → create Layout trait object
//!                   ▼
//!        ┌──────────────────────┐
//!        │  3. Instantiation    │  DeclarativeNode → Box<dyn Widget>
//!        └──────────┬───────────┘
//!                   ▼
//!        ┌──────────────────────┐
//!        │  4. Binding layer    │  "on_click" → EventHandlerMap
//!        └──────────────────────┘
//! ```
//!
//! # JSON Layout Format
//!
//! ```json
//! {
//!   "window": {
//!     "id": "main",
//!     "title": "Hello",
//!     "width": 400,
//!     "height": 300,
//!     "layout": {
//!       "type": "vbox",
//!       "children": [
//!         { "label": { "id": "greeting", "text": "Hello, World!" } },
//!         { "button": { "id": "btn_ok", "text": "OK" } }
//!       ]
//!     }
//!   }
//! }
//! ```
//!
//! # Reachability
//!
//! **State:** Reserved: a complete declarative loader (162 registered kind names,
//! 10 layouts, property access routed through each control's contract, and CSS
//! integration) whose consumers are this repository's own tests and benchmark.
//! Retained deliberately rather than deleted, because removing it is an
//! irreversible narrowing of scope and this module is the only consumer of three
//! pieces of infrastructure at once: the property contract (`properties.rs`), the
//! layout kinds (`layout.rs`) and the name-to-handle binding (`element.rs`). Its
//! maintenance surface is already near zero: it no longer hand-writes per-control
//! setters or keeps its own kind table — unknown names go to the widget factory.
//!
//! Not duplicated by CSS. `src/style` defines *appearance* (colour, borders,
//! fonts); this module defines *structure* (which controls exist, how they nest).
//! `grep -c "children\|layout" src/style/css.rs` is `0`. The dependency runs one
//! way — this module calls `CssParser` through `Widget::apply_css` — so CSS
//! survives its removal rather than being replaced by it.
//!
//! Removal condition: no JSON-layout consumer appears by the time the declarative
//! path is re-evaluated, and `src/layout/inspector.rs` (the other caller of the
//! structures this module builds) is retired too.

/// Maximum nested depth for the JSON tree readers (prevents stack overflow).
///
/// One constant serves both the runtime loader and the project reader: the two used to declare
/// their own `64`, so a document accepted by one could be refused by the other after either copy
/// was tuned. See JSON-010.
pub const MAX_DEPTH: u32 = 64;

/// The substring `serde_json` uses for its container-nesting failure.
const RECURSION_SENTINEL: &str = "recursion limit exceeded";

/// Parses a document, turning the JSON reader's own failure into an actionable message.
///
/// # Why one helper for every reader (B32-S4-03)
///
/// `serde_json` enforces its own container-nesting limit, and it fires **before** either reader's
/// [`MAX_DEPTH`] widget guard can: a `group_box` chain of 66 levels is roughly 200 JSON containers,
/// so the author met `recursion limit exceeded at line 1 column 1905` — a message that names
/// neither the bound the document passed nor anything to do next, and that the runtime loader and
/// the generator would each have phrased separately. Every reader (the loader, the project reader,
/// the actions reader) parses through here, so the diagnosis cannot differ between them.
///
/// The recursion case states the failure (nesting deeper than the reader accepts) and the remedy
/// (flatten); a syntax error keeps the reader's own text, which already names the position.
pub(crate) fn parse_json_value(json: &str, label: &str) -> Result<serde_json::Value, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error: serde_json::Error| {
            // `serde_json::Category` has no variant for this failure (it is reported as a syntax
            // error), so the reader's own wording is the only signal. The E2E test
            // `a_document_past_the_depth_bound_names_the_bound_and_the_remedy` is the self-check: a
            // serde upgrade that rewords the message fails there, pointing at this match.
            if error.to_string().contains(RECURSION_SENTINEL) {
                return format!(
                    "{label} JSON ({} bytes) nests objects/arrays deeper than the JSON reader accepts; the structure must be flattened before it can be read",
                    json.len()
                );
            }
            format!(
                "{label} JSON ({} bytes) could not be parsed: {error}; check that the document is well-formed JSON",
                json.len()
            )
        })?;
    Ok(value)
}

mod element;
mod event_route;
mod events;
mod layout;
mod layout_schema;
mod loader;
pub mod project;
mod properties;
mod schema_factory;
/// The loader's incremental (retained-tree) path — see `JsonViewSession`.
#[cfg(declarative_view)]
mod view_session;

pub use element::BoundJsonLayout;
pub use event_route::{
    bind_all_published_events, bind_marker_event, bind_published_event, context_for,
    context_for_with_payload, is_marker_key, json_event_binding, marker_for_key, marker_key_for,
    marker_key_names, markers_without_published_counterpart, published_event_name,
    release_widget_bindings, retained_binding_count, DynamicBinding, JsonEventBinding,
    JsonTriggerMarker, EVENTS_KEY, MARKER_KEYS, UNRESOLVED_PUBLISHED_NAME,
};
pub use events::{
    clear_global_handlers, cross_thread_skips, invoke_global_handler, register_global_handler,
    reset_cross_thread_skips, EventHandlerContext, EventHandlerMap,
};
pub use layout::{
    add_spacer_to_layout, add_widget_to_layout, apply_constraints_to_layout, apply_layout,
    create_layout_from_kind, forget_layout, insets_from_value, parse_layout_kind,
    place_widget_in_absolute_layout, place_widget_in_layout, place_widget_in_region_layout,
    preview_layout, store_layout, ChildLayoutAttrs, ChildOverflow, ChildPlacement, ConstraintSpec,
    DeclarativeLayoutKind, LayoutConstraintSpec,
};
pub use layout_schema::{
    child_attrs_honoured_by, schema_for_type as layout_schema_for_type,
    supported_types as supported_layout_types, validate_child_attrs, validate_layout_object,
    LayoutDiagnostic, LayoutIssue, LayoutKindSchema, LayoutParam, ParamKind, CHILD_ATTR_SCHEMA,
};
/// Wires one declared event binding to a live control — the single-call entry a **generated**
/// program uses (rule #98).
///
/// # Why a free function rather than a method on `JsonLoader`
///
/// `JsonLoader` is a unit struct whose only public operation parses a document. A generated program
/// deliberately links no parser, so it must reach the *wiring* without reaching the *loader*; a free
/// function says that in its signature. It forwards to the one binding body, so the generated path
/// and the JSON path cannot disagree about which callback a name needs.
pub use loader::bind_event_binding;
pub use loader::{is_loader_owned_key, load_layout_from_str, JsonLoader};
pub use project::{
    actions_from_json, actions_to_json, load_actions_from_file, save_actions_to_file, JsonProject,
    ProjectNode, MAX_DEPTH as PROJECT_MAX_DEPTH,
};
pub use properties::is_widget_property;
/// The record writer, the inverse of the loader's record reader.
///
/// Public because the round trip has to be usable by whoever reads a control's rows: a designer that
/// displays a control's `items` and saves the document back must be able to write the value it read
/// (§19.10's "content read and write"). Both directions are decided in one module so they cannot
/// disagree about a row's document shape.
pub use properties::records_to_json;
/// The crate's single JSON→`CapabilityValue` reading, for the generator's schema pre-check.
///
/// Re-exported rather than duplicated: the loader's write and the generator's pre-check must agree
/// about what a document's value *is* before they can agree about whether it is acceptable.
#[cfg(feature = "designer")]
pub(crate) use properties::to_capability_value;
/// The row-schema-aware conversion, shared with the incremental view session.
///
/// The session exists on every profile that has `crate::view` (not only the designer host), so
/// the gate on this re-export is the union of the two consumers. One conversion means the
/// interpreted preview and the generator judge a document's value identically.
#[cfg(any(feature = "designer", declarative_view))]
pub(crate) use properties::to_capability_value_with_record_schema;
#[cfg(declarative_view)]
pub use view_session::{
    create_control_from_factory, json_to_view_tree, JsonViewDrop, JsonViewLayout,
    JsonViewLayoutChild, JsonViewRunReport, JsonViewSession, JsonViewTree, JsonViewportApply,
};

pub(crate) use schema_factory::schema_factory;
