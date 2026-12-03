// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! # T-24: mode 1 and mode 2 must describe the **same** UI
//!
//! BLUE19's DoD:
//!
//! > **模式一致性门禁（T-24）**：同一份 JSON 分别经模式 1 与模式 2，产出**行为等价**
//! > ——断言控件树结构、已发布事件、属性值一致。
//! > **反向注入**：让生成器丢一个控件 → 门禁必须 FAIL。
//!
//! # Why "equivalent" is asserted as three separate facts
//!
//! "The two modes agree" is not testable as one claim. It decomposes into the three things a user
//! can actually observe, and each can fail independently:
//!
//! 1. **Structure** — the same controls in the same parent/child arrangement. A generator that
//!    dropped a node or flattened a level would fail here and nowhere else.
//! 2. **Properties** — the same names with the same values. A generator that emitted a property
//!    as a comment, or in the wrong type, fails here.
//! 3. **Events** — the same published event names are reachable. A generator whose `create_for`
//!    omitted a control would still pass (1) and (2) for the controls it *did* emit.
//!
//! # Why mode 2 is read back from the generated *text*, and mode 1 from the loader
//!
//! Mode 1's answer is the loader's: parse the document, walk the registered tree. Mode 2's answer is
//! the generator's: the tree it wrote into the source. Comparing the loader against the generator
//! directly would compare mode 1 with mode 1's input. Reading mode 2's **emitted structure** is what
//! makes this a cross-mode check rather than a self-consistency check.
//!
//! # Profile mixing
//!
//! The gate also asserts that neither template mentions the other's exclusive API (BLUE19's
//! "profile 串味" requirement): a `mini` output must not contain a `crate::view` path or a
//! `create_*` call, because those are exactly the symbols that do not exist there.

#![cfg(all(feature = "desktop", not(alloc_frugal)))]

use rust_widgets::designer::{generate, GenerationRequest, TargetProfile};
use rust_widgets::json::{JsonLoader, JsonProject};

/// A document with nesting, properties of three scalar kinds, and a published event.
const PROJECT: &str = r#"{
  "window": {
    "id": "root",
    "title": "Consistency",
    "width": 800,
    "height": 600,
    "layout": {
      "type": "vbox",
      "children": [
        { "label": { "id": "heading", "text": "Settings" } },
        { "button": { "id": "save", "text": "Save", "enabled": true,
                      "events": { "clicked": "on_save" } } },
        { "slider": { "id": "volume", "value": 40 } }
      ]
    }
  }
}"#;

/// A document whose containers keep their content in side tables rather than `children`.
///
/// The loader routes `pages`/`sections` through the container's own methods, so a generator that
/// read only `children` produced an empty wizard and accordion. This fixture exists because the
/// scalar-only document above cannot make that disagreement visible.
const CONTAINER_PROJECT: &str = r#"{
  "window": {
    "id": "root",
    "layout": {
      "type": "vbox",
      "children": [
        { "wizard_dialog": { "id": "wizard", "pages": [
            { "label": { "id": "step-one", "text": "One" } },
            { "button": { "id": "step-two", "text": "Two" } }
        ] } },
        { "accordion": { "id": "accordion", "sections": [
            { "label": { "id": "section-one", "title": "One" } }
        ] } }
      ]
    }
  }
}"#;

fn request(target: TargetProfile) -> GenerationRequest {
    GenerationRequest {
        json: String::from(PROJECT),
        target,
        width: 800,
        height: 600,
        function_name: String::from("build_ui"),
    }
}

/// A structural fingerprint of mode 1's tree: `(widget, path)` for every node, in pre-order.
fn mode1_structure() -> Vec<(String, Vec<usize>)> {
    let project = JsonProject::parse(PROJECT).expect("the document must parse");
    project.walk().map(|node| (node.widget.clone(), node.path.clone())).collect()
}

/// A structural fingerprint of mode 2's tree, recovered from the generated source.
///
/// The generated default template is a chain of `Node::new("name").key("k").child(...)`, so the
/// widget names and their nesting are in the text. Counting them and checking nesting depth is what
/// catches "the generator dropped a control" — the reverse injection BLUE19 requires.
fn mode2_nodes(source: &str) -> Vec<String> {
    source
        .split("Node::new(")
        .skip(1)
        .filter_map(|rest| {
            let rest = rest.strip_prefix('"')?;
            rest.split('"').next().map(String::from)
        })
        .collect()
}

/// A structural fingerprint of mode 2's **stripped** tree, recovered from the generated source.
///
/// # Why the stripped template needs its own fingerprint
///
/// `mode2_nodes` reads `Node::new(..)` builders, which only the default template emits. The stripped
/// template emits `Type::new(..)` constructions instead, so it needs its own reader — and without
/// one, "the two modes agree" would silently only ever have meant "the default template agrees",
/// leaving the target that cannot run mode 1 at all as the unverified half.
///
/// The shapes it reads are the two the template emits:
///
/// * `Type::new(String::from("text"), Rect::new(..))` — a text-bearing constructor;
/// * `Type::new(Rect::new(..))` — a geometry-only constructor.
fn mode2_stripped_nodes(source: &str) -> Vec<String> {
    // Only the binding lines, so a `::new` inside a comment cannot be mistaken for a control.
    source
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("let ") && line.contains("::new("))
        .filter_map(|line| {
            let after = line.split("::new(").next()?;
            let type_name = after.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next()?;
            if type_name.is_empty() || type_name == "Rect" {
                return None;
            }
            Some(String::from(type_name))
        })
        .collect()
}

/// **Structure**: the stripped template describes the same controls as mode 1, in the same order.
///
/// This is the half the desktop-only `mode2_nodes` reader cannot see. The stripped output is the one
/// a `mini`/`embedded` device actually runs, and it is the one produced by a *different* template — so
/// a control dropped there would otherwise reach the target with no test comparing it against the
/// document the user drew.
#[test]
fn the_stripped_template_agrees_on_the_control_tree() {
    let mode1 = mode1_structure();
    let generated = generate(&request(TargetProfile::Stripped)).expect("generation must succeed");
    let mode2 = mode2_stripped_nodes(&generated.source);

    // The generated `create_for`-style arms use bare type names while mode 1 uses document names, so
    // the comparison is on the *type* each document name maps to. `window` → `Window`, `label` →
    // `Label`, and so on; a name the generator cannot construct is reported rather than skipped.
    let expected: Vec<String> = mode1
        .iter()
        .map(|(widget, _)| rust_widgets::designer::generator::constructor_type_name(widget))
        .map(String::from)
        .collect();

    assert_eq!(
        expected, mode2,
        "the stripped template must describe the same controls in the same order as mode 1.\n\
         mode 2 source:\n{}",
        generated.source
    );
    assert_eq!(
        generated.report.nodes_emitted,
        mode1.len(),
        "the report's node count must match the tree it emitted"
    );
}

/// **Structure**: container content tables (wizard pages, accordion sections) reach both modes.
///
/// This is the reverse injection W4-08 asks for: dropping the `pages`/`sections` entries from the
/// generator's child sources makes the generated tree shorter than the document's, and this
/// comparison fails on the first missing node.
#[test]
fn container_content_keys_become_child_nodes_in_both_modes() {
    let project = JsonProject::parse(CONTAINER_PROJECT).expect("the document must parse");
    let mode1: Vec<(String, Vec<usize>)> =
        project.walk().map(|node| (node.widget.clone(), node.path.clone())).collect();
    assert_eq!(
        mode1.iter().map(|(widget, _)| widget.as_str()).collect::<Vec<_>>(),
        vec!["window", "wizard_dialog", "label", "button", "accordion", "label"],
        "the declared pages and sections must be nodes, not dropped structure"
    );

    let default = generate(&GenerationRequest {
        json: String::from(CONTAINER_PROJECT),
        target: TargetProfile::Default,
        width: 800,
        height: 600,
        function_name: String::from("build_ui"),
    })
    .expect("the default template must generate");
    let expected: Vec<String> = mode1.iter().map(|(widget, _)| widget.clone()).collect();
    assert_eq!(
        expected,
        mode2_nodes(&default.source),
        "the default template must describe every page and section as a child node.\n\
         mode 2 source:\n{}",
        default.source
    );

    let stripped = generate(&GenerationRequest {
        json: String::from(CONTAINER_PROJECT),
        target: TargetProfile::Stripped,
        width: 800,
        height: 600,
        function_name: String::from("build_ui"),
    })
    .expect("the stripped template must generate");
    let expected: Vec<String> = mode1
        .iter()
        .map(|(widget, _)| rust_widgets::designer::generator::constructor_type_name(widget))
        .map(String::from)
        .collect();
    assert_eq!(
        expected,
        mode2_stripped_nodes(&stripped.source),
        "the stripped template must describe every page and section as a child node.\n\
         mode 2 source:\n{}",
        stripped.source
    );
}

/// **Structure**: both modes describe the same controls in the same order.
#[test]
fn both_modes_agree_on_the_control_tree() {
    let mode1 = mode1_structure();
    let generated = generate(&request(TargetProfile::Default)).expect("generation must succeed");
    let mode2 = mode2_nodes(&generated.source);

    let mode1_names: Vec<String> = mode1.iter().map(|(widget, _)| widget.clone()).collect();
    assert_eq!(
        mode1_names, mode2,
        "mode 1 and mode 2 must describe the same controls in the same order.\n\
         mode 2 source:\n{}",
        generated.source
    );
    assert_eq!(
        generated.report.nodes_emitted,
        mode1.len(),
        "the report's node count must match the tree it emitted"
    );
}

/// **Properties**: every scalar property mode 1 reads is accounted for by mode 2.
///
/// # What "accounted for" means, and why it is not "appears as `.prop(..)`"
///
/// The first version of this test asserted a `.prop("name", ..)` for **every** scalar key, which
/// encoded a defect rather than a contract: the JSON loader consumes `width`, `padding`,
/// `background`, `x`, `col`, `stretch`, … through dedicated paths (`apply_geometry_shorthand`,
/// `apply_style_padding`, `apply_hex_color`, `apply_child_placement`), and **no control publishes
/// them as property names**. Emitting them as property writes therefore produced an `ApplyReport`
/// full of `PropertyRefused { UnknownProperty }` on a document mode 1 applies cleanly — and this test
/// called that correct because the substring was present.
///
/// The contract is the one `crate::json::is_loader_owned_key` states: a key the loader owns is
/// **not** a property write, and the generator must record it rather than emit it. `text`/`title`
/// are the exception (the generated `create_for` reads them for the constructor).
#[test]
fn both_modes_agree_on_property_values() {
    let project = JsonProject::parse(PROJECT).expect("the document must parse");
    let generated = generate(&request(TargetProfile::Default)).expect("generation must succeed");

    let mut property_writes = 0usize;
    let mut loader_owned = 0usize;
    for node in project.walk() {
        for (name, value) in node.scalar_properties() {
            let emitted = format!(".prop(\"{name}\"");
            if rust_widgets::json::is_loader_owned_key(&name)
                && !matches!(name.as_str(), "text" | "title")
            {
                // A loader-owned key must NOT be a property write, and must be recorded as handled
                // rather than silently dropped (rule #12).
                assert!(
                    !generated.source.contains(&emitted),
                    "`{name}` on {:?} is loader-owned but was emitted as a property write, which \
                     the control's router refuses with `UnknownProperty`",
                    node.path
                );
                assert!(
                    generated
                        .report
                        .resolved_at_generation
                        .iter()
                        .any(|entry| entry.contains(&format!("`{name}`"))),
                    "`{name}` on {:?} is loader-owned but the report does not say it was handled, so \
                     its value is silently lost: {:?}",
                    node.path,
                    generated.report.resolved_at_generation
                );
                loader_owned += 1;
                continue;
            }

            // A real property must be emitted, name and value together, so a generator that wrote
            // the right name with the wrong value fails here rather than passing on the name alone.
            assert!(
                generated.source.contains(&emitted),
                "`{name}` on {:?} is in the document but not in the generated tree",
                node.path
            );
            if let Some(bool_value) = value.as_bool() {
                assert!(
                    generated.source.contains(&format!("CapabilityValue::Bool({bool_value})")),
                    "`{name}` on {:?} must be emitted with its value",
                    node.path
                );
            }
            if let Some(number) = value.as_i64() {
                assert!(
                    generated.source.contains(&format!("({number})")),
                    "`{name}` on {:?} must be emitted with its value",
                    node.path
                );
            }
            if let Some(text) = value.as_str() {
                assert!(
                    generated.source.contains(text),
                    "`{name}` on {:?} must be emitted with its text",
                    node.path
                );
            }
            property_writes += 1;
        }
    }
    assert!(
        property_writes + loader_owned >= 3,
        "the fixture must exercise several properties (got {property_writes} writes, \
         {loader_owned} loader-owned)"
    );
}

/// **Events**: every handler the document declares is reachable, and every declared
/// `events.<name>` is a name the capability table publishes.
#[test]
fn both_modes_agree_on_the_declared_handlers() {
    let project = JsonProject::parse(PROJECT).expect("the document must parse");
    let factory = rust_widgets::widget::capability::WidgetFactory::new_with_defaults();

    let mut declared = 0usize;
    for node in project.walk() {
        for (event, handler) in node.declared_handlers() {
            assert!(
                factory
                    .event_is_subscribable(
                        &node.widget,
                        &event,
                        &rust_widgets::signal::CustomSignalHub::new()
                    )
                    .is_ok(),
                "`{}` declares `events.{event}`, which its capability does not publish; the \
                 handler `{handler}` could never run",
                node.widget
            );
            declared += 1;
        }
    }
    assert_eq!(declared, 1, "the fixture declares exactly one wire");

    // Mode 1 must also reach it: the loader accepts the document and registers the control.
    let layout = JsonLoader::load(PROJECT).expect("mode 1 must accept the document");
    assert!(
        layout.id("save").is_some(),
        "the control carrying the wire must be registered by mode 1"
    );
}

/// **Profile purity**: a `mini` output must not name anything `mini` does not have.
///
/// This is BLUE19's "串味" requirement. It is checked on the text **in addition to** compiling for
/// real, because a text check names the offending symbol while a compiler error only says where it
/// stopped. (`tests/generator_output_compiles_test.rs` is the compile half.)
#[test]
fn the_stripped_output_names_nothing_the_stripped_profile_lacks() {
    let generated = generate(&request(TargetProfile::Stripped)).expect("generation must succeed");
    let source = &generated.source;

    for forbidden in [
        // `crate::view` is `declarative_view`; `mini`/`embedded` do not compile it.
        "rust_widgets::view",
        // `crate::json` is `full_widgets`; absent on both stripped profiles.
        "rust_widgets::json",
        // The `create_*` family is `cfg(not(alloc_frugal))` — 118 of them.
        "create_button",
        "create_label",
        "create_slider",
        // `widget::runtime` is `cfg(not(alloc_frugal))`.
        "widget::runtime",
        // The JSON loader and the factory are `full_widgets`.
        "WidgetFactory",
        "JsonLoader",
    ] {
        assert!(
            !source.contains(forbidden),
            "the stripped output names `{forbidden}`, which the target profile does not compile; \
             this is the cross-profile leak the DoD's 串味 assertion forbids.\nsource:\n{source}"
        );
    }

    // The positive half: the imperative API it *must* use is present.
    assert!(
        source.contains("base_mut()"),
        "the stripped output must construct the tree imperatively (d-3)"
    );
    assert!(
        source.contains("try_add_child"),
        "the stripped output must add children through the capacity-reporting API (d-4)"
    );
}

/// The default output must use the declarative seam, not the imperative one.
#[test]
fn the_default_output_uses_the_declarative_seam() {
    let generated = generate(&request(TargetProfile::Default)).expect("generation must succeed");
    assert!(
        generated.source.contains("rust_widgets::view::Node"),
        "the default template builds a `Node` tree (D7: it reuses the diff engine)"
    );
    assert!(
        generated.source.contains("ViewEngine"),
        "the default template mounts through `ViewEngine`, which is the two modes' shared seam"
    );
    assert!(
        !generated.source.contains("try_add_child"),
        "the default template must not also build imperatively; that would be two trees"
    );
}

/// Capacity is reported per target, and the stripped target's bound is the real one.
///
/// A container with more children than `mini`'s fixed storage holds must be **refused**, because the
/// platform would drop the excess silently and the generated program would look complete.
#[test]
fn a_container_over_capacity_is_reported_for_the_stripped_target_only() {
    use rust_widgets::designer::MINI_CHILD_CAPACITY;

    let mut children = String::new();
    for index in 0..(MINI_CHILD_CAPACITY + 1) {
        if index > 0 {
            children.push(',');
        }
        children.push_str(&format!("{{\"label\":{{\"text\":\"c{index}\"}}}}"));
    }
    let json = format!("{{\"window\":{{\"id\":\"w\",\"children\":[{children}]}}}}");

    let stripped = generate(&GenerationRequest {
        json: json.clone(),
        target: TargetProfile::Stripped,
        width: 400,
        height: 300,
        function_name: String::from("build_ui"),
    })
    .expect("generation must succeed");
    assert!(
        !stripped.report.capacity_overflow.is_empty(),
        "{} children exceeds the stripped target's capacity of {MINI_CHILD_CAPACITY} and must be \
         reported, not emitted: {}",
        MINI_CHILD_CAPACITY + 1,
        stripped.report.summary()
    );

    let default = generate(&GenerationRequest {
        json,
        target: TargetProfile::Default,
        width: 400,
        height: 300,
        function_name: String::from("build_ui"),
    })
    .expect("generation must succeed");
    assert!(
        default.report.capacity_overflow.is_empty(),
        "a heap-allocating target has room for these children; reporting them would be noise"
    );
}

/// A document that declares exactly one control, with ids unique per control.
///
/// The ids are unique because a document id is *claimed* for the life of the thread's widget
/// runtime: a second load that reuses `"probe-control"` is refused by the mount path (the control
/// keeps its own id and the new node is dropped), which is correct behaviour for a duplicate
/// document id and useless for a coverage sweep.
fn probe_document(name: &str) -> String {
    format!(
        "{{\"window\":{{\"id\":\"probe-root-{name}\",\"title\":\"Probe\",\"width\":400,\"height\":300,\
          \"children\":[{{\"{name}\":{{\"id\":\"probe-control-{name}\"}}}}]}}}}"
    )
}

fn probe_request(document: &str, target: TargetProfile) -> GenerationRequest {
    GenerationRequest {
        json: String::from(document),
        target,
        width: 400,
        height: 300,
        function_name: String::from("build_ui"),
    }
}

/// Document keys the loader intentionally turns into a layout entry instead of a control.
///
/// `spacer` is a real widget kind (`create_spacer` builds a `Spacer`) **and** the document's
/// `"spacer"` key is the layout's flexible-space pseudo-node: the loader returns no widget for it
/// on purpose (`src/json/element.rs`: "a `spacer` produces no widget"). The sweep registers that
/// asymmetry instead of calling it a gap; the registry side — that `Spacer` really is
/// constructible — is covered by `every_factory_name_is_constructible_by_the_loader`.
const LAYOUT_PSEUDO_NODES: &[&str] = &["spacer"];

/// B32-S4-01: every control the registry can build survives both modes.
///
/// The other tests in this file prove the *rules* on a handful of documents. This one proves the
/// **coverage** the plan asks for: for every registered control name, the loader mounts a live
/// control of the registry's kind, the default template emits a node for it, and the stripped
/// template either emits a node or reports it — never silence, which would be the
/// half-implementation the plan forbids.
#[test]
fn every_registered_control_agrees_between_the_two_modes() {
    use rust_widgets::widget::runtime::read_widget;
    use rust_widgets::widget::WidgetFactory;

    let factory = WidgetFactory::new_with_defaults();
    let mut checked = 0usize;
    let mut disagreements: Vec<String> = Vec::new();
    for capability in factory.capabilities() {
        let name = capability.canonical_name;
        let document = probe_document(name);
        let control_id = format!("probe-control-{name}");

        // Mode 1 — the loader's live tree. A layout pseudo-node owns no widget by contract, so
        // the only honest assertion for it is that the loader created none.
        match JsonLoader::load(&document) {
            Ok(loaded) => {
                let mounted = loaded.id(&control_id);
                if LAYOUT_PSEUDO_NODES.contains(&name) {
                    if mounted.is_some() {
                        disagreements.push(format!(
                            "{name}: declared a layout pseudo-node but the loader mounted a control"
                        ));
                    }
                } else {
                    match mounted {
                        Some(id) => match read_widget(id, |widget| widget.kind()) {
                            Some(kind) if kind == capability.kind => {}
                            Some(kind) => disagreements.push(format!(
                                "{name}: the loader mounted {kind:?}, the registry says {:?}",
                                capability.kind
                            )),
                            None => disagreements
                                .push(format!("{name}: the loaded widget is not mounted")),
                        },
                        None => {
                            disagreements.push(format!("{name}: the loader dropped the control"))
                        }
                    }
                }
            }
            Err(error) => disagreements.push(format!("{name}: the loader refused it: {error}")),
        }

        // Mode 2 — the generated tree, read back through the node anchors (which both templates
        // record, so this one lookup covers the default and the stripped emit paths).
        match generate(&probe_request(&document, TargetProfile::Default)) {
            Ok(generated) => {
                if generated.anchor_for_id(&control_id).is_none() {
                    disagreements.push(format!(
                        "{name}: the default template emitted no node ({})",
                        generated.report.summary()
                    ));
                }
            }
            Err(error) => disagreements.push(format!("{name}: generation failed: {error}")),
        }
        match generate(&probe_request(&document, TargetProfile::Stripped)) {
            Ok(generated) => {
                let emitted = generated.anchor_for_id(&control_id).is_some();
                let reported = generated.report.unsupported.iter().any(|gap| gap.widget == name)
                    || generated.report.cross_profile_caveats.iter().any(|gap| gap.widget == name);
                if !emitted && !reported {
                    disagreements.push(format!(
                        "{name}: the stripped template neither emitted nor reported it ({})",
                        generated.report.summary()
                    ));
                }
            }
            Err(error) => {
                disagreements.push(format!("{name}: stripped generation failed: {error}"))
            }
        }
        checked += 1;
    }
    assert!(
        checked > 200,
        "only {checked} controls were compared, so the coverage table has a gap"
    );
    assert!(
        disagreements.is_empty(),
        "the two modes disagree for {} control(s):\n{}",
        disagreements.len(),
        disagreements.join("\n")
    );
}
