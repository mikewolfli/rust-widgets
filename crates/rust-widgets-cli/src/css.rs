// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The static CSS cascade `rwui` applies before generation (BLUE31 §2.4 P1, §2.5).
//!
//! # What this module does, and what it deliberately does not
//!
//! A bundle may carry stylesheets (`theme.css`, `rwui.json.stylesheets`, `--css`). The generator
//! reads a project document and emits a `Node` tree of `.prop(name, value)` assignments, so a
//! stylesheet can only reach the generated Rust through a property the control **publishes**. This
//! module resolves every stylesheet rule against the parsed document, and writes the winning value
//! into the resolved document under the property the rule names. Everything else is reported as an
//! `RWCLI-006` gap; nothing is dropped without a diagnostic.
//!
//! ## Selectors (static subset)
//!
//! * `*` (universal), a widget kind/factory name (`Button`, `roller`, …), `.class` (the document's
//!   `"class"` value as written) and `#id` (the document's `"id"`).
//! * Compounds (`Button.primary`, `Button#ok`).
//! * `A B` (descendant) and `A > B` (child), using the document tree as the ancestor chain.
//!
//! A selector this parser cannot express, a selector naming a kind the CSS layer does not support,
//! and any dynamic pseudo-class (`:hover`, `:active`, `:focus`, `:disabled`, …) is **not** applied:
//! its rule is reported as a gap. A static selector that matches no node in the document is also a
//! gap, because its declarations genuinely did not reach the generated Rust.
//!
//! ## Declarations (supported subset)
//!
//! A declaration applies when the matched control publishes a **writable `Float` or `String`**
//! property whose name is the CSS property with `-` replaced by `_`:
//!
//! | CSS declaration | Generated property | Value accepted |
//! |---|---|---|
//! | `font-size: 18px` | `font_size` (`Float`) | a positive pixel length |
//! | `opacity: 0.5` | `opacity` (`Float`) | a number in `0..=1` |
//! | `font-family: "Inter"` | `font_family` (`String`) | one family, quotes stripped |
//!
//! The rule is name-driven rather than a hand-written table, so a control that publishes a new
//! `Float`/`String` property is covered without changing this module. A CSS declaration whose name
//! is not a property the parser knows, whose name has no published property on the matched control,
//! or whose property is a typed kind the emitted `.prop(..)` spelling cannot carry (a `Color`, for
//! example) is reported, not dropped. Spacing/colour/font shorthands the loader owns (`padding`,
//! `margin`, `background`, `border-*`, …) have no generated-tree carrier and are therefore gaps too.
//!
//! The default template emits the resolved value as a `.prop(..)` assignment. The stripped template
//! only carries the fixed setters it already generates (`visible`, `enabled`, `checked`, `value`,
//! …), so a `Float`/`String` carrier that has no such setter appears in the default artifact only;
//! the stripped target's own report is unchanged by this stage and is not counted as a CSS gap.
//!
//! ## Cascade order
//!
//! Rules are applied in ascending specificity, stable by source order, and declarations in source
//! order; a later match therefore overwrites an earlier one. The **document's explicit key always
//! wins**: a property the node already declares is never overwritten. `!important` is not parsed
//! here (BLUE31 §2.5 lists it as a later stage) and a declaration carrying it is reported.
//!
//! When nothing is applied the original document text is returned unchanged, so a bundle without
//! stylesheets — and one whose stylesheet only comments — generates byte-identical output.

use crate::diagnostics::{Diagnostic, Severity, IO_FAILED, STYLE_GAP};
use rust_widgets::json::JsonProject;
use rust_widgets::style::{CssParser, CssSelector, ElementRef, ParsedCssRule};
use rust_widgets::widget::capability::{validate_property_value, PropertySchema};
use rust_widgets::widget::{CapabilityValue, PropertyValueKind, WidgetFactory};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;

/// The resolved document plus the gaps the cascade could not apply.
pub struct ResolvedStyles {
    /// The document to generate from. Byte-identical to the input when nothing was applied.
    pub json: String,
    /// One diagnostic per unsupported selector/declaration or unreadable sheet.
    pub diagnostics: Vec<Diagnostic>,
}

/// Resolves `sheets` against `document` and returns the document generation should use.
///
/// `project` is the already-parsed form of `document`; it supplies the node kinds, ids, classes and
/// ancestor chains the selectors match against. An unreadable sheet is reported (`RWCLI-012`) and
/// skipped so the remaining sheets still apply.
pub fn resolve(
    document: &str,
    project: &JsonProject,
    sheets: &[PathBuf],
    strict: bool,
) -> ResolvedStyles {
    let mut diagnostics = Vec::new();
    if sheets.is_empty() {
        return ResolvedStyles { json: String::from(document), diagnostics };
    }

    let factory = WidgetFactory::shared();
    let mut rules = Vec::new();
    for sheet in sheets {
        let file = sheet.display().to_string();
        let text = match std::fs::read_to_string(sheet) {
            Ok(text) => text,
            Err(error) => {
                diagnostics.push(
                    Diagnostic::file(
                        IO_FAILED,
                        Severity::Error,
                        &file,
                        format!("could not read the stylesheet: {error}"),
                    )
                    .with_hint(String::from(
                        "check that the path exists and is readable; the other sheets still apply",
                    )),
                );
                continue;
            }
        };
        let severity = if strict { Severity::Error } else { Severity::Warning };
        // `@media`/`@import`/… have no static meaning here. They are blanked out (preserving byte
        // offsets and line breaks) so the rest of the sheet still applies, and each one is reported
        // below rather than making the whole stylesheet unparseable.
        let (stripped, at_rules) = strip_at_rules(&text);
        for (offset, name) in at_rules {
            let (line, column) = position(&text, offset);
            diagnostics.push(
                Diagnostic::at(
                    STYLE_GAP,
                    severity,
                    &file,
                    line,
                    column,
                    format!(
                        "`{name}` is an at-rule; `@media`, `@import` and the other \
                         conditional/import constructs are not supported by the static cascade, so \
                         the rule was not applied"
                    ),
                )
                .with_hint(String::from(
                    "write the declarations unconditionally, or split them into their own sheet",
                )),
            );
        }
        match CssParser::parse_prepared_rules(&stripped) {
            Ok(parsed) => {
                rules.extend(parsed.into_iter().map(|rule| SheetRule {
                    file: file.clone(),
                    text: text.clone(),
                    rule,
                }));
            }
            Err(error) => diagnostics.push(
                Diagnostic::file(
                    STYLE_GAP,
                    Severity::Error,
                    &file,
                    format!("the stylesheet could not be parsed: {error}"),
                )
                .with_hint(String::from(
                    "a bundle's `theme.css` must contain `selector { declarations }` rules",
                )),
            ),
        }
    }

    if rules.is_empty() {
        return ResolvedStyles { json: String::from(document), diagnostics };
    }

    // Static specificity order, stable by source order: the CSS cascade's own rule for rules of
    // equal weight, and the reason a later `.primary` rule wins over an earlier `Button` rule.
    rules.sort_by_key(|rule| rule.rule.specificity);

    let mut winners: HashMap<(Vec<usize>, String), Value> = HashMap::new();

    for sheet_rule in &rules {
        let selector_text = sheet_rule.rule.selector_text.as_str();
        let span = sheet_rule.rule.declaration_spans.first().copied().unwrap_or((0, 0));
        let (line, column) = position(&sheet_rule.text, span.0);
        let severity = if strict { Severity::Error } else { Severity::Warning };

        let Some(selector) = sheet_rule.rule.selector.as_ref() else {
            diagnostics.push(
                Diagnostic::at(
                    STYLE_GAP,
                    severity,
                    &sheet_rule.file,
                    line,
                    column,
                    format!(
                        "`{selector_text}` is not a selector this parser accepts; its {} \
                         declaration(s) were not applied",
                        sheet_rule.rule.declarations.len()
                    ),
                )
                .with_hint(String::from("use a widget kind, `.class`, `#id`, `*`, or a compound/descendant/child of those")),
            );
            continue;
        };
        if selector_text.starts_with('@') {
            diagnostics.push(
                Diagnostic::at(
                    STYLE_GAP,
                    severity,
                    &sheet_rule.file,
                    line,
                    column,
                    format!(
                        "`{selector_text}` is an at-rule; `@media`, `@import` and the other \
                         conditional/import constructs are not supported by the static cascade, so \
                         the rule was not applied"
                    ),
                )
                .with_hint(String::from(
                    "write the declarations unconditionally, or split them into their own sheet",
                )),
            );
            continue;
        }
        if selector.to_selector().is_none() {
            diagnostics.push(
                Diagnostic::at(
                    STYLE_GAP,
                    severity,
                    &sheet_rule.file,
                    line,
                    column,
                    format!(
                        "`{selector_text}` names no widget kind the CSS layer supports; its {} \
                         declaration(s) were not applied",
                        sheet_rule.rule.declarations.len()
                    ),
                )
                .with_hint(String::from(
                    "spell the kind as the widget factory does (for example `Button`, `roller`)",
                )),
            );
            continue;
        }
        if has_dynamic_state(selector) {
            diagnostics.push(
                Diagnostic::at(
                    STYLE_GAP,
                    severity,
                    &sheet_rule.file,
                    line,
                    column,
                    format!(
                        "`{selector_text}` selects with a dynamic pseudo-class, which cannot be \
                         resolved at generation time; its {} declaration(s) were not applied",
                        sheet_rule.rule.declarations.len()
                    ),
                )
                .with_hint(String::from(
                    "a generation has no interaction state; declare only the normal (unstated) state",
                )),
            );
            continue;
        }
        if sheet_rule.rule.declarations.is_empty() {
            continue;
        }

        let matched = matching_paths(project, selector);
        if matched.is_empty() {
            diagnostics.push(
                Diagnostic::at(
                    STYLE_GAP,
                    severity,
                    &sheet_rule.file,
                    line,
                    column,
                    format!(
                        "`{selector_text}` matches no node in the document; its {} declaration(s) \
                         were not applied",
                        sheet_rule.rule.declarations.len()
                    ),
                )
                .with_hint(String::from(
                    "check the selector's kind/id/class against the document, or remove the rule",
                )),
            );
            continue;
        }

        for (decl_index, declaration) in sheet_rule.rule.declarations.iter().enumerate() {
            let property = declaration.property.to_ascii_lowercase();
            let normalized = property.replace('-', "_");
            let (decl_line, decl_column) = declaration_position(sheet_rule, decl_index, span);
            if !CssParser::is_known_property(&property) {
                diagnostics.push(
                    Diagnostic::at(
                        STYLE_GAP,
                        severity,
                        &sheet_rule.file,
                        decl_line,
                        decl_column,
                        format!(
                            "`{}` in `{selector_text}` is not applied: `{property}` is not a CSS \
                             property this parser knows, so no style carrier can carry it",
                            declaration_text(declaration)
                        ),
                    )
                    .with_hint(String::from(
                        "remove the declaration, or use a supported CSS property",
                    )),
                );
                continue;
            }
            if contains_important(&declaration.value) {
                diagnostics.push(Diagnostic::at(
                    STYLE_GAP,
                    severity,
                    &sheet_rule.file,
                    decl_line,
                    decl_column,
                    format!(
                        "`{}` in `{selector_text}` is not applied: `!important` is not part of \
                             the static cascade yet",
                        declaration_text(declaration)
                    ),
                ));
                continue;
            }

            for path in &matched {
                let Some(node) = project.node(path) else { continue };
                let Some(capability) = factory.capability(&node.widget) else { continue };
                let node_path = super::format_gap_path(&project.root_widget, path);
                let carrier = match carrier(capability, &normalized) {
                    Carrier::Property(schema) => schema,
                    Carrier::TypedKind(kind) => {
                        diagnostics.push(
                            Diagnostic::at(
                                STYLE_GAP,
                                severity,
                                &sheet_rule.file,
                                decl_line,
                                decl_column,
                                format!(
                                    "`{}` in `{selector_text}` is not applied to {node_path}: the \
                                     control publishes `{normalized}` as `{kind}`, and the generated \
                                     property writer cannot spell that kind",
                                    declaration_text(declaration)
                                ),
                            )
                            .with_node(node_path.clone()),
                        );
                        continue;
                    }
                    Carrier::Missing => {
                        diagnostics.push(
                            Diagnostic::at(
                                STYLE_GAP,
                                severity,
                                &sheet_rule.file,
                                decl_line,
                                decl_column,
                                format!(
                                    "`{}` in `{selector_text}` is not applied to {node_path}: the \
                                     control publishes no writable `Float`/`String` property \
                                     `{normalized}`",
                                    declaration_text(declaration)
                                ),
                            )
                            .with_node(node_path.clone()),
                        );
                        continue;
                    }
                };
                // The document is the user's design intent and the stylesheet is the theme layer;
                // an explicit key therefore always wins (BLUE31 §2.4 step 5, appendix A.2.2).
                if node.property(&normalized).is_some() {
                    continue;
                }
                let value = match declared_value(&normalized, &declaration.value, carrier) {
                    Ok(value) => value,
                    Err(reason) => {
                        diagnostics.push(
                            Diagnostic::at(
                                STYLE_GAP,
                                severity,
                                &sheet_rule.file,
                                decl_line,
                                decl_column,
                                format!(
                                    "`{}` in `{selector_text}` is not applied to {node_path}: {reason}",
                                    declaration_text(declaration)
                                ),
                            )
                            .with_node(node_path.clone()),
                        );
                        continue;
                    }
                };
                if validate_property_value(&normalized, carrier, &value).is_err() {
                    diagnostics.push(
                        Diagnostic::at(
                            STYLE_GAP,
                            severity,
                            &sheet_rule.file,
                            decl_line,
                            decl_column,
                            format!(
                                "`{}` in `{selector_text}` is not applied to {node_path}: the \
                                 control's schema refuses the value",
                                declaration_text(declaration)
                            ),
                        )
                        .with_node(node_path.clone()),
                    );
                    continue;
                }
                winners.insert((path.clone(), normalized.clone()), json_value(value));
            }
        }
    }

    if winners.is_empty() {
        // Nothing reached the tree: keep the caller's exact bytes, so a CSS bundle with no matching
        // rule generates exactly what the same document generates without a stylesheet.
        return ResolvedStyles { json: String::from(document), diagnostics };
    }

    let mut root: Value = match serde_json::from_str(document) {
        Ok(root) => root,
        Err(_) => return ResolvedStyles { json: String::from(document), diagnostics },
    };
    let mut written = 0usize;
    let mut failed = 0usize;
    let mut keys: Vec<_> = winners.keys().cloned().collect();
    // Deterministic order: the document's own order is gone once we walk the map, and a generated
    // file must be a function of its input.
    keys.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let total = keys.len();
    for key in keys {
        if let Some(value) = winners.remove(&key) {
            if insert_property(&mut root, &key.0, &key.1, value) {
                written += 1;
            } else {
                failed += 1;
            }
        }
    }
    if failed > 0 {
        // Reaching here means the parsed tree and this module's path model disagree. That is an
        // internal inconsistency, but it still must not look like success: the values that could
        // not be written are named by count rather than dropped in silence.
        diagnostics.push(Diagnostic::file(
            STYLE_GAP,
            if strict { Severity::Error } else { Severity::Warning },
            "<document>",
            format!(
                "{failed} of {total} resolved declaration(s) could not be written into the \
                 document, so they did not reach the generated Rust"
            ),
        ));
    }
    let json = if written == 0 {
        String::from(document)
    } else {
        match serde_json::to_string(&root) {
            Ok(text) => text,
            Err(error) => {
                diagnostics.push(Diagnostic::file(
                    STYLE_GAP,
                    if strict { Severity::Error } else { Severity::Warning },
                    "<document>",
                    format!(
                        "the resolved document could not be serialised ({error}), so no resolved \
                         declaration reached the generated Rust"
                    ),
                ));
                String::from(document)
            }
        }
    };
    ResolvedStyles { json, diagnostics }
}

/// Blanks every top-level at-rule out of `text`, preserving byte offsets and line breaks.
///
/// Returns the stripped text plus the offset and name of each construct that was removed. A
/// `@media`/`@supports` block is skipped as a whole (balanced braces, respecting comments and
/// strings); a statement at-rule such as `@import url(..);` is skipped to its `;`. Blanking rather
/// than removing keeps every remaining declaration's byte span and line number identical, so the
/// diagnostics still point at the sheet the author wrote.
fn strip_at_rules(text: &str) -> (String, Vec<(usize, String)>) {
    let mut bytes = text.as_bytes().to_vec();
    let mut stripped = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index += 2;
                while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/')
                {
                    index += 1;
                }
                index = (index + 2).min(bytes.len());
            }
            quote @ (b'"' | b'\'') => {
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == b'\\' {
                        index += 2;
                    } else if bytes[index] == quote {
                        index += 1;
                        break;
                    } else {
                        index += 1;
                    }
                }
            }
            b'@' => {
                let start = index;
                index += 1;
                while index < bytes.len()
                    && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'-')
                {
                    index += 1;
                }
                let name = String::from(&text[start..index]);
                // The prelude between the at-rule name and its body may contain spaces, strings
                // and even nested parentheses (`@media (min-width: 40em)`), so find the first
                // top-level `{` or `;` rather than assuming the name is immediately followed by
                // the body.
                let mut probe = index;
                let mut opens_block = false;
                while probe < bytes.len() {
                    match bytes[probe] {
                        b';' => break,
                        b'{' => {
                            opens_block = true;
                            break;
                        }
                        b'/' if bytes.get(probe + 1) == Some(&b'*') => {
                            probe += 2;
                            while probe + 1 < bytes.len()
                                && !(bytes[probe] == b'*' && bytes[probe + 1] == b'/')
                            {
                                probe += 1;
                            }
                            probe = (probe + 2).min(bytes.len());
                        }
                        quote @ (b'"' | b'\'') => {
                            probe += 1;
                            while probe < bytes.len() {
                                if bytes[probe] == b'\\' {
                                    probe += 2;
                                } else if bytes[probe] == quote {
                                    probe += 1;
                                    break;
                                } else {
                                    probe += 1;
                                }
                            }
                        }
                        _ => probe += 1,
                    }
                }
                if opens_block {
                    index = skip_balanced_block(&bytes, probe);
                } else {
                    index = probe;
                    if index < bytes.len() {
                        index += 1;
                    }
                }
                for byte in &mut bytes[start..index] {
                    if *byte != b'\n' {
                        *byte = b' ';
                    }
                }
                stripped.push((start, name));
            }
            _ => index += 1,
        }
    }
    (String::from_utf8(bytes).unwrap_or_else(|_| String::from(text)), stripped)
}

/// Skips a `{ … }` block whose opening brace is at `open`, respecting comments and strings.
fn skip_balanced_block(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    let mut index = open;
    while index < bytes.len() {
        match bytes[index] {
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index += 2;
                while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/')
                {
                    index += 1;
                }
                index = (index + 2).min(bytes.len());
            }
            quote @ (b'"' | b'\'') => {
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == b'\\' {
                        index += 2;
                    } else if bytes[index] == quote {
                        index += 1;
                        break;
                    } else {
                        index += 1;
                    }
                }
            }
            b'{' => {
                depth += 1;
                index += 1;
            }
            b'}' => {
                depth -= 1;
                index += 1;
                if depth == 0 {
                    return index;
                }
            }
            _ => index += 1,
        }
    }
    index
}

/// One parsed rule together with the sheet it came from and that sheet's text (for positions).
struct SheetRule {
    file: String,
    text: String,
    rule: ParsedCssRule,
}

/// The property a CSS declaration can reach on one control.
enum Carrier<'a> {
    /// A writable `Float`/`String` property with the declaration's normalized name.
    Property(&'a PropertySchema),
    /// The control publishes the name, but its declared kind cannot travel through `.prop(..)`.
    TypedKind(&'static str),
    /// The control publishes no such writable property.
    Missing,
}

fn carrier<'a>(
    capability: &'a rust_widgets::widget::WidgetCapability,
    normalized: &str,
) -> Carrier<'a> {
    let Some(schema) = capability.properties.iter().find(|schema| schema.name == normalized) else {
        return Carrier::Missing;
    };
    if !schema.writable {
        return Carrier::Missing;
    }
    match schema.value_kind {
        PropertyValueKind::Float | PropertyValueKind::String => Carrier::Property(schema),
        kind => Carrier::TypedKind(value_kind_name(kind)),
    }
}

fn value_kind_name(kind: PropertyValueKind) -> &'static str {
    match kind {
        PropertyValueKind::Bool => "Bool",
        PropertyValueKind::Int => "Int",
        PropertyValueKind::UInt => "UInt",
        PropertyValueKind::Float => "Float",
        PropertyValueKind::Number => "Number",
        PropertyValueKind::String => "String",
        PropertyValueKind::Enum => "Enum",
        PropertyValueKind::Color => "Color",
        PropertyValueKind::Rect => "Rect",
        PropertyValueKind::IconSpec => "IconSpec",
        PropertyValueKind::Records => "Records",
        PropertyValueKind::StringList => "StringList",
        PropertyValueKind::NumberList => "NumberList",
        PropertyValueKind::ColorList => "ColorList",
    }
}

/// Converts a CSS value into the `CapabilityValue` the carrier declares, or explains why not.
fn declared_value(
    normalized: &str,
    raw: &str,
    carrier: &PropertySchema,
) -> Result<CapabilityValue, String> {
    match carrier.value_kind {
        PropertyValueKind::Float => {
            let value = parse_length(raw)?;
            if normalized == "opacity" && !(0.0..=1.0).contains(&value) {
                return Err(format!("`opacity` must be within 0..=1, got {value}"));
            }
            if normalized == "font_size" && value <= 0.0 {
                return Err(format!("`font-size` must be positive, got {value}"));
            }
            Ok(CapabilityValue::Float(value))
        }
        PropertyValueKind::String => {
            let text = string_value(normalized, raw)?;
            Ok(CapabilityValue::String(text))
        }
        _ => Err(String::from("the carrier is not a `Float` or `String` property")),
    }
}

/// Parses a CSS numeric value, accepting a bare number or a `px` length.
fn parse_length(raw: &str) -> Result<f64, String> {
    let text = raw.trim();
    let number = if text.len() >= 2 && text[text.len() - 2..].eq_ignore_ascii_case("px") {
        text[..text.len() - 2].trim()
    } else if text.chars().all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | '-' | '+')) {
        text
    } else {
        return Err(format!(
            "`{raw}` is not a pixel length this stage understands (use a number or `Npx`)"
        ));
    };
    let value: f64 =
        number.parse().map_err(|_| format!("`{raw}` is not a number this stage understands"))?;
    if !value.is_finite() {
        return Err(format!("`{raw}` is not a finite number"));
    }
    Ok(value)
}

/// Reads a CSS string value. `font-family` takes one family; a comma list is not one carrier.
fn string_value(normalized: &str, raw: &str) -> Result<String, String> {
    let text = unquote(raw.trim());
    if text.is_empty() {
        return Err(String::from("the value is empty"));
    }
    if normalized == "font_family" && text.contains(',') {
        return Err(String::from(
            "a font-family list has no single `font_family` carrier; declare one family",
        ));
    }
    Ok(text)
}

fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return String::from(&text[1..text.len() - 1]);
        }
    }
    String::from(text)
}

/// Turns the accepted `CapabilityValue` into the JSON the generator reads back.
///
/// Only `Float` and `String` reach here (see [`carrier`]), so the generator's own JSON→value
/// conversion reproduces the same variant. A colour or record would need a literal the generated
/// `.prop(..)` spelling does not produce, which is why those carriers are reported instead.
fn json_value(value: CapabilityValue) -> Value {
    match value {
        CapabilityValue::Float(number) => Value::from(number),
        CapabilityValue::String(text) => Value::String(text),
        _ => Value::Null,
    }
}

fn contains_important(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(index) = rest.find('!') {
        let after = rest[index + 1..].trim_start();
        if after.starts_with("important") {
            return true;
        }
        rest = &rest[index + 1..];
    }
    false
}

fn declaration_text(declaration: &rust_widgets::style::CssDeclaration) -> String {
    format!("{}: {}", declaration.property, declaration.value)
}

fn declaration_position(
    sheet_rule: &SheetRule,
    index: usize,
    fallback: (usize, usize),
) -> (u32, u32) {
    let span = sheet_rule.rule.declaration_spans.get(index).copied().unwrap_or(fallback);
    position(&sheet_rule.text, span.0)
}

fn position(text: &str, byte: usize) -> (u32, u32) {
    let mut byte = byte.min(text.len());
    while byte > 0 && !text.is_char_boundary(byte) {
        byte -= 1;
    }
    let prefix = &text[..byte];
    let line = prefix.matches('\n').count() as u32 + 1;
    let column = prefix
        .rfind('\n')
        .map_or(prefix.chars().count(), |index| prefix[index + 1..].chars().count())
        as u32
        + 1;
    (line, column)
}

/// Whether a selector carries a pseudo-state anywhere in its chain.
fn has_dynamic_state(selector: &CssSelector) -> bool {
    match selector {
        CssSelector::State(_) => true,
        CssSelector::And(selectors) => selectors.iter().any(has_dynamic_state),
        CssSelector::Descendant(ancestor, subject) | CssSelector::Child(ancestor, subject) => {
            has_dynamic_state(ancestor) || has_dynamic_state(subject)
        }
        CssSelector::Universal
        | CssSelector::Kind(_)
        | CssSelector::Class(_)
        | CssSelector::Id(_) => false,
    }
}

/// The paths of every document node the selector matches, in pre-order.
fn matching_paths(project: &JsonProject, selector: &CssSelector) -> Vec<Vec<usize>> {
    let factory = WidgetFactory::shared();
    let mut matched = Vec::new();
    for node in project.walk() {
        let Some(capability) = factory.capability(&node.widget) else { continue };
        let kind = capability.kind.css_name();
        let class = node.property("class").and_then(Value::as_str);
        let id = node.id.as_deref();
        let ancestors = ancestor_refs(project, &node.path);
        if selector.matches_in(kind, class, id, None, &ancestors) {
            matched.push(node.path.clone());
        }
    }
    matched
}

fn ancestor_refs<'a>(project: &'a JsonProject, path: &[usize]) -> Vec<ElementRef<'a>> {
    let factory = WidgetFactory::shared();
    let mut ancestors = Vec::with_capacity(path.len().saturating_sub(1));
    for depth in 1..path.len() {
        let Some(ancestor) = project.node(&path[..depth]) else { continue };
        let Some(capability) = factory.capability(&ancestor.widget) else { continue };
        ancestors.push(ElementRef {
            kind: capability.kind,
            class: ancestor.property("class").and_then(Value::as_str),
            id: ancestor.id.as_deref(),
            state: None,
        });
    }
    ancestors
}

/// Writes `name` into the node body at `path`, following the parser's child rules.
fn insert_property(root: &mut Value, path: &[usize], name: &str, value: Value) -> bool {
    let Some(body) = root.as_object_mut() else { return false };
    let mut entries = body.iter_mut();
    let Some((_, root_body)) = entries.next() else { return false };
    if entries.next().is_some() {
        return false;
    }
    let mut current = root_body;
    for index in path {
        let Some(map) = current.as_object_mut() else { return false };
        let Some(next) = nth_child_body_mut(map, *index) else { return false };
        current = next;
    }
    let Some(map) = current.as_object_mut() else { return false };
    if map.contains_key(name) {
        return false;
    }
    map.insert(String::from(name), value);
    true
}

/// The body of the `index`-th child, counting the same sources `JsonProject` counts.
///
/// The order is load-bearing: `children`, then `layout.children`, then the container content tables
/// (`pages`, `sections`, `panes`). Each source contributes only entries that are a single
/// `{ "<widget>": { .. } }` wrapper, which is the rule `collect_preorder` uses.
fn nth_child_body_mut(body: &mut Map<String, Value>, index: usize) -> Option<&mut Value> {
    match locate_child(body, index)? {
        ChildLocator::Direct(position) => {
            entry_body_mut(body.get_mut("children")?.as_array_mut()?, position, false)
        }
        ChildLocator::Layout(position) => entry_body_mut(
            body.get_mut("layout")?.as_object_mut()?.get_mut("children")?.as_array_mut()?,
            position,
            false,
        ),
        ChildLocator::Content(key, position) => {
            entry_body_mut(body.get_mut(key)?.as_array_mut()?, position, true)
        }
    }
}

/// Where the `index`-th accepted child lives, found without mutably borrowing the body.
enum ChildLocator {
    Direct(usize),
    Layout(usize),
    Content(&'static str, usize),
}

fn locate_child(body: &Map<String, Value>, index: usize) -> Option<ChildLocator> {
    let mut remaining = index;
    if let Some(items) = body.get("children").and_then(Value::as_array) {
        if let Some(position) = nth_accepted(items, &mut remaining, false) {
            return Some(ChildLocator::Direct(position));
        }
    }
    if let Some(items) = body
        .get("layout")
        .and_then(Value::as_object)
        .and_then(|layout| layout.get("children"))
        .and_then(Value::as_array)
    {
        if let Some(position) = nth_accepted(items, &mut remaining, false) {
            return Some(ChildLocator::Layout(position));
        }
    }
    for key in ["pages", "sections", "panes"] {
        if let Some(items) = body.get(key).and_then(Value::as_array) {
            if let Some(position) = nth_accepted(items, &mut remaining, true) {
                return Some(ChildLocator::Content(key, position));
            }
        }
    }
    None
}

fn nth_accepted(items: &[Value], remaining: &mut usize, allow_index: bool) -> Option<usize> {
    for (position, item) in items.iter().enumerate() {
        let Some(object) = item.as_object() else { continue };
        if node_key(object, allow_index).is_none() {
            continue;
        }
        if *remaining == 0 {
            return Some(position);
        }
        *remaining -= 1;
    }
    None
}

fn entry_body_mut(items: &mut [Value], position: usize, allow_index: bool) -> Option<&mut Value> {
    let object = items.get_mut(position)?.as_object_mut()?;
    let key = node_key(object, allow_index)?;
    object.get_mut(&key)
}

fn node_key(object: &Map<String, Value>, allow_index: bool) -> Option<String> {
    let mut keys = object.keys().filter(|key| !(allow_index && key.as_str() == "index"));
    let key = keys.next()?.clone();
    if keys.next().is_some() {
        return None;
    }
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pixel_length_accepts_the_supported_spellings() {
        assert_eq!(parse_length("18px").unwrap(), 18.0);
        assert_eq!(parse_length("18PX").unwrap(), 18.0);
        assert_eq!(parse_length("1.5").unwrap(), 1.5);
        assert!(parse_length("1.5em").is_err());
        assert!(parse_length("calc(1px)").is_err());
    }

    #[test]
    fn important_is_recognised_in_both_spellings() {
        assert!(contains_important("18px !important"));
        assert!(contains_important("18px ! important"));
        assert!(!contains_important("18px"));
    }

    #[test]
    fn a_quoted_font_family_loses_its_quotes_but_a_list_is_refused() {
        assert_eq!(string_value("font_family", "\"Inter\"").unwrap(), "Inter");
        assert!(string_value("font_family", "\"Inter\", sans-serif").is_err());
    }

    #[test]
    fn a_position_is_one_based_and_counts_characters() {
        assert_eq!(position("a\nbc", 0), (1, 1));
        assert_eq!(position("a\nbc", 2), (2, 1));
        assert_eq!(position("a\nbc", 3), (2, 2));
    }

    #[test]
    fn an_at_rule_is_blanked_without_moving_offsets() {
        let text = "@media screen { Button { x: 1; } }\nroller { font-size: 18px; }";
        let (stripped, found) = strip_at_rules(text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, "@media");
        assert_eq!(stripped.len(), text.len(), "byte offsets must be preserved");
        assert!(stripped.contains("roller { font-size: 18px; }"));
        assert!(!stripped.contains("@media"));
    }
}
