// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The reverse direction: generated Rust → project document (`rwui rust2json`, B32 F-30).
//!
//! `json2rust` emits source from one of exactly two templates, and both are machine-written from a
//! fixed grammar:
//!
//! * **Default** — one expression,
//!   `Node::new("w").key("k").prop("n", <value>)… .child(<node>)…`, whose every `.prop` value is one
//!   of a closed set of `CapabilityValue::…` spellings;
//! * **Stripped** — a sequence of `let <binding> = <Control>::new([String::from("t"),] Rect::new(..))`
//!   statements, optional `set_*` calls, and `try_add_child` calls.
//!
//! # The chosen approach, and why not the others
//!
//! | | Approach | Verdict |
//! |---|---|---|
//! | (a) | parse with `syn`, then walk the AST | **Rejected.** `syn` is a Rust *surface* parser: the reverse would still need a bespoke walk of `Node` chains, `CapabilityValue` constructors and setter calls to recover *meaning*, so it does not remove the hand-written mapping — it only adds a large dependency to a CLI that deliberately avoids `clap`, and its errors ("unexpected token") are worse than a purpose-built parser's ("expected `.key(..)` here"). |
//! | (b) | a focused recursive-descent parser over the emitted subset | **Chosen.** The subset is small, closed and machine-generated; a few hundred lines with **no new dependency** parse it exactly, and a failure can name the expected token and its line. A naive split on `.child(` would misparse a document whose text contains that very sequence — a real property value — which is why this is a tokenizer/parser and not string surgery. |
//! | (c) | a machine-readable sidecar the generator writes | **Rejected on scope.** It would require editing `src/designer` (not reachable from this crate) or `forward.rs`, and it would change the file contract `json2rust` already ships. |
//!
//! The maintenance risk of (b) — the generator changing an emitted spelling — is covered by
//! `tests/rust2json_test.rs`, which forwards a document through the **real** generator and then
//! reverses it, so any drift fails loudly instead of silently producing the wrong document.
//!
//! # The boundary: what a generated file cannot carry back
//!
//! A generated file is a *product*, not a lossless archive. `rust2json` reconstructs the document
//! that the file still describes and nothing more; it states what it cannot recover rather than
//! inventing it:
//!
//! * **`id`** — the generator keys nodes by path (`root`, `n_0`, …), never by the document's id, so
//!   ids are simply not in the file to recover (see `ProjectNode::key` in the library).
//! * **window size and `layout` (Default target)** — the Default template writes neither; it lets
//!   the runtime lay the tree out. The Stripped template *does* write the solved rectangles, so its
//!   reverse restores the root's `width`/`height` from the root `Rect` (which is the document's
//!   declared size when it had one, and the generator's 1280×800 fallback otherwise).
//! * **properties the target does not carry** — anything routed through the loader, resolved into a
//!   style, or refused is absent from the file and therefore not reconstructed. The file's own
//!   header lists those; this module does not guess them.
//! * **Stripped specifics** — a stripped file wires **no** events (the template refuses them), so its
//!   reverse has no `events`/`on_*` keys. It collapses `min`→`minimum` and `max`→`maximum` into one
//!   setter, so the reverse writes the longer spelling; and it carries one constructor text per
//!   control with no key, so the reverse writes that text as `title` for a `window` and `text` for
//!   every other control.
//!
//! Within that boundary the reverse is exact: a document that uses only the carried subset forwards
//! and reverses to a semantically identical document (see the acceptance test).

use crate::diagnostics::{Diagnostic, Severity, DOCUMENT_CONTRACT, IO_FAILED};
use rust_widgets::designer::GENERATED_MARKER;
use rust_widgets::json::EVENTS_KEY;
use serde_json::{Map, Number, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The prefix the generator puts on a wire carried as a `Node` prop.
///
/// Read from the generator rather than spelled again, so a rename cannot leave this module
/// recognising a prefix the generator no longer writes (rule #101).
const WIRE_PREFIX: &str = rust_widgets::designer::generator::WIRE_PROP_PREFIX;

/// The statement whose right-hand side is the whole Default tree expression.
const TREE_STATEMENT: &str = "let tree = ";

/// The exact `RecordList::from_items` prefix the Default emitter writes (see `record_list_expr`).
const RECORD_LIST_PREFIX: &str = "rust_widgets::widget::capability::RecordList::from_items(\
                                    &rust_widgets::widget::capability::EMPTY_RECORD_SCHEMA, vec![";

/// The hint shown with every conversion failure.
const HINT: &str =
    "rust2json reverses `rwui json2rust` output; regenerate the Rust from the document, or write \
     the document by hand and forward it again";

/// Runs the `rust2json` command: read, convert, then print or write.
pub fn run(input: &Path, output: Option<&Path>) -> Vec<Diagnostic> {
    let file = input.display().to_string();
    let source = match std::fs::read_to_string(input) {
        Ok(source) => source,
        Err(error) => {
            return vec![Diagnostic::file(
                IO_FAILED,
                Severity::Error,
                &file,
                format!("could not read {file}: {error}"),
            )]
        }
    };

    let document = match convert(&source) {
        Ok(document) => document,
        Err(failure) => {
            return vec![Diagnostic::at(
                DOCUMENT_CONTRACT,
                Severity::Error,
                &file,
                failure.line,
                failure.column,
                failure.message,
            )
            .with_hint(String::from(HINT))]
        }
    };

    let pretty = match serde_json::to_string_pretty(&document) {
        Ok(pretty) => format!("{pretty}\n"),
        Err(error) => {
            return vec![Diagnostic::file(
                IO_FAILED,
                Severity::Error,
                &file,
                format!("the reconstructed document could not be serialised: {error}"),
            )]
        }
    };

    match output {
        Some(path) => match std::fs::write(path, pretty) {
            Ok(()) => Vec::new(),
            Err(error) => vec![Diagnostic::file(
                IO_FAILED,
                Severity::Error,
                &path.display().to_string(),
                format!("could not write {}: {error}", path.display()),
            )],
        },
        None => {
            print!("{pretty}");
            Vec::new()
        }
    }
}

/// Converts one generated Rust source into a project-document value.
///
/// The result is the `{ "<root widget>": { .. } }` object `json2rust` accepts, holding exactly the
/// information the generated file still carries (see the module boundary note).
pub fn convert(source: &str) -> Result<Value, Failure> {
    // `generate` emits a distinct header when nothing could be produced; that file has no tree to
    // reverse, and saying so is clearer than "not a generated file".
    if source.contains("nothing was emitted") {
        return Err(Failure::file(String::from(
            "the generated file contains no tree (`nothing was emitted; see the generation \
             report`); there is nothing to reverse — fix the document's reported gaps and forward \
             it again",
        )));
    }
    if !source.contains(GENERATED_MARKER) {
        return Err(Failure::file(format!(
            "not a `rwui json2rust` output: the `{GENERATED_MARKER}` header is missing"
        )));
    }
    if source.contains(TREE_STATEMENT) && source.contains("Node::new(") {
        return convert_default(source);
    }
    if source.contains("let mut root = ") {
        return convert_stripped(source);
    }
    Err(Failure::file(String::from(
        "could not find generated code; expected `let tree = Node::new(\"..\")…` (default target) \
         or `let mut root = <Control>::new(..)` (stripped target) inside the generated function",
    )))
}

// ─────────────────────────────────────────────────────────────────────────────
// failures
// ─────────────────────────────────────────────────────────────────────────────

/// A conversion failure, located when the parser knows where it stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// One-based line, or `0` when the failure is about the file as a whole.
    pub line: u32,
    /// One-based column, or `0` when not column-addressed.
    pub column: u32,
    /// What was expected and what was found.
    pub message: String,
}

impl Failure {
    /// A file-level failure with no line or column.
    fn file(message: String) -> Self {
        Self { line: 0, column: 0, message }
    }
}

/// The one-based line and column of a byte offset.
fn line_col(source: &str, offset: usize) -> (u32, u32) {
    let clamped = offset.min(source.len());
    let prefix = source.get(..clamped).unwrap_or(source);
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() as u32 + 1;
    let column = match prefix.rfind('\n') {
        Some(index) => (clamped - index) as u32,
        None => clamped as u32 + 1,
    };
    (line, column)
}

// ─────────────────────────────────────────────────────────────────────────────
// Default target: a `Node::new(..)` expression tree
// ─────────────────────────────────────────────────────────────────────────────

/// One node recovered from a `Node::new(..)` chain.
#[derive(Debug, Default)]
struct ParsedNode {
    widget: String,
    properties: Vec<(String, Value)>,
    events: Vec<(String, String)>,
    markers: Vec<(String, String)>,
    children: Vec<ParsedNode>,
}

impl ParsedNode {
    /// The node body as the document stores it.
    fn into_value(self) -> Value {
        let mut map = Map::new();
        for (name, value) in self.properties {
            map.insert(name, value);
        }
        if !self.events.is_empty() {
            let mut events = Map::new();
            for (event, handler) in self.events {
                events.insert(event, Value::String(handler));
            }
            map.insert(String::from(EVENTS_KEY), Value::Object(events));
        }
        for (key, handler) in self.markers {
            map.insert(key, Value::String(handler));
        }
        if !self.children.is_empty() {
            let children = self
                .children
                .into_iter()
                .map(|child| {
                    let widget = child.widget.clone();
                    let body = child.into_value();
                    let mut wrapper = Map::new();
                    wrapper.insert(widget, body);
                    Value::Object(wrapper)
                })
                .collect();
            map.insert(String::from("children"), Value::Array(children));
        }
        Value::Object(map)
    }
}

fn convert_default(source: &str) -> Result<Value, Failure> {
    let Some(start) = source.find(TREE_STATEMENT) else {
        return Err(Failure::file(format!(
            "expected `{TREE_STATEMENT}Node::new(\"..\")…` in the generated function"
        )));
    };
    let mut cursor = Cursor::new(source, start + TREE_STATEMENT.len());
    let root = cursor.parse_node()?;
    cursor.expect(";", "`;` closing the `let tree = …` statement")?;

    let mut document = Map::new();
    document.insert(root.widget.clone(), root.into_value());
    Ok(Value::Object(document))
}

/// A byte cursor over a source text, with helpers that skip insignificant whitespace.
struct Cursor<'a> {
    source: &'a str,
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(source: &'a str, pos: usize) -> Self {
        Self { source, pos }
    }

    fn rest(&self) -> &'a str {
        self.source.get(self.pos..).unwrap_or("")
    }

    fn failure(&self, message: impl Into<String>) -> Failure {
        let (line, column) = line_col(self.source, self.pos);
        Failure { line, column, message: message.into() }
    }

    fn skip_ws(&mut self) {
        while let Some(ch) = self.rest().chars().next() {
            if ch.is_whitespace() {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
    }

    fn eat(&mut self, literal: &str) -> bool {
        self.skip_ws();
        if self.rest().starts_with(literal) {
            self.pos += literal.len();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, literal: &str, expected: &str) -> Result<(), Failure> {
        if self.eat(literal) {
            Ok(())
        } else {
            Err(self.failure(format!("expected {expected}; found `{}`", self.snippet())))
        }
    }

    fn snippet(&self) -> String {
        self.rest().chars().take(30).collect()
    }

    fn parse_node(&mut self) -> Result<ParsedNode, Failure> {
        self.expect("Node::new(", "`Node::new(\"<widget>\")`")?;
        let widget = self.parse_string()?;
        self.expect(")", "`)` after the widget name")?;
        self.expect(".key(", "`.key(\"<key>\")` after the widget name")?;
        let _key = self.parse_string()?;
        self.expect(")", "`)` after the node key")?;

        let mut node = ParsedNode { widget, ..ParsedNode::default() };
        loop {
            self.skip_ws();
            if self.eat(".prop(") {
                let name = self.parse_string()?;
                self.expect(",", "`,` between a property name and its value")?;
                let value = self.parse_value()?;
                self.expect(")", "`)` after a property value")?;
                if let Some(suffix) = name.strip_prefix(WIRE_PREFIX) {
                    let handler = match value {
                        Value::String(handler) => handler,
                        _ => {
                            return Err(self.failure(format!(
                                "wire prop `{name}` must carry a string handler"
                            )))
                        }
                    };
                    if let Some(event) = suffix.strip_prefix(&format!("{EVENTS_KEY}.")) {
                        node.events.push((String::from(event), handler));
                    } else {
                        node.markers.push((String::from(suffix), handler));
                    }
                } else {
                    node.properties.push((name, value));
                }
            } else if self.eat(".child(") {
                let child = self.parse_node()?;
                self.expect(")", "`)` after a child node")?;
                node.children.push(child);
            } else {
                break;
            }
        }
        Ok(node)
    }

    fn parse_value(&mut self) -> Result<Value, Failure> {
        self.expect("CapabilityValue::", "a `CapabilityValue::…` expression")?;

        if self.eat("Bool(") {
            let flag = self.parse_bool()?;
            self.expect(")", "`)` after `CapabilityValue::Bool(..)`")?;
            Ok(Value::Bool(flag))
        } else if self.eat("Int(") {
            let text = self.parse_number_text()?;
            let number: i64 = text.parse().map_err(|_| {
                self.failure(format!("`{text}` is not an integer that fits an i64"))
            })?;
            self.expect(")", "`)` after `CapabilityValue::Int(..)`")?;
            Ok(Value::Number(Number::from(number)))
        } else if self.eat("UInt(") {
            let text = self.parse_number_text()?;
            let number: u64 = text
                .parse()
                .map_err(|_| self.failure(format!("`{text}` is not an integer that fits a u64")))?;
            self.expect(")", "`)` after `CapabilityValue::UInt(..)`")?;
            Ok(Value::Number(Number::from(number)))
        } else if self.eat("Float(") {
            let text = self.parse_number_text()?;
            let number: f64 = text
                .parse()
                .map_err(|_| self.failure(format!("`{text}` is not a finite float")))?;
            let number = Number::from_f64(number).ok_or_else(|| {
                self.failure(format!("`{text}` has no JSON number form (NaN or infinite)"))
            })?;
            self.expect(")", "`)` after `CapabilityValue::Float(..)`")?;
            Ok(Value::Number(number))
        } else if self.eat("Null") {
            Ok(Value::Null)
        } else if self.eat("String(") {
            let text = self.parse_string_argument()?;
            self.expect(")", "`)` after `CapabilityValue::String(..)`")?;
            Ok(Value::String(text))
        } else if self.eat("Tuple(") {
            self.parse_tuple()
        } else if self.eat("Color(") {
            self.parse_color()
        } else if self.eat("Records(") {
            self.parse_records()
        } else if self.eat("IconSpec(") {
            self.parse_icon_spec()
        } else {
            Err(self
                .failure(format!("unknown `CapabilityValue` variant; found `{}`", self.snippet())))
        }
    }

    fn parse_tuple(&mut self) -> Result<Value, Failure> {
        self.expect("vec![", "`vec![..]` after `CapabilityValue::Tuple(`")?;
        let mut items = Vec::new();
        self.skip_ws();
        if !self.eat("]") {
            loop {
                items.push(self.parse_value()?);
                self.skip_ws();
                if self.eat(",") {
                    continue;
                }
                self.expect("]", "`]` closing the tuple")?;
                break;
            }
        }
        self.expect(")", "`)` closing `CapabilityValue::Tuple(..)`")?;
        Ok(Value::Array(items))
    }

    fn parse_color(&mut self) -> Result<Value, Failure> {
        self.expect("rust_widgets::core::Color::rgba(", "`Color::rgba(r, g, b, a)`")?;
        let mut channels = [0u8; 4];
        for (index, channel) in channels.iter_mut().enumerate() {
            if index > 0 {
                self.expect(",", "`,` between colour channels")?;
            }
            let text = self.parse_number_text()?;
            *channel = text
                .parse()
                .map_err(|_| self.failure(format!("colour channel `{text}` is not a `u8`")))?;
        }
        self.expect(")", "`)` closing `Color::rgba(..)`")?;
        self.expect(")", "`)` closing `CapabilityValue::Color(..)`")?;
        let [r, g, b, a] = channels;
        Ok(Value::String(format!("#{r:02x}{g:02x}{b:02x}{a:02x}")))
    }

    fn parse_records(&mut self) -> Result<Value, Failure> {
        self.expect(RECORD_LIST_PREFIX, "a `RecordList::from_items(..)` expression")?;
        let mut rows = Vec::new();
        self.skip_ws();
        if !self.eat("]") {
            loop {
                self.expect(
                    "rust_widgets::widget::capability::RecordValue::new()",
                    "`RecordValue::new()`",
                )?;
                let mut row = Map::new();
                loop {
                    self.skip_ws();
                    if !self.eat(".with(") {
                        break;
                    }
                    let field = self.parse_string()?;
                    self.expect(",", "`,` between a record field and its value")?;
                    let value = self.parse_value()?;
                    self.expect(")", "`)` after a record field value")?;
                    row.insert(field, value);
                }
                rows.push(Value::Object(row));
                self.skip_ws();
                if self.eat(",") {
                    continue;
                }
                self.expect("]", "`]` closing the record list")?;
                break;
            }
        }
        self.expect(")", "`)` closing `RecordList::from_items(..)`")?;
        self.expect(")", "`)` closing `CapabilityValue::Records(..)`")?;
        Ok(Value::Array(rows))
    }

    fn parse_icon_spec(&mut self) -> Result<Value, Failure> {
        self.expect(
            "rust_widgets::widget::icon_source::IconSpec::Builtin(",
            "a built-in `IconSpec::Builtin(..)`",
        )?;
        self.expect("rust_widgets::widget::IconName::from_name(", "`IconName::from_name(\"..\")`")?;
        let name = self.parse_string()?;
        self.expect(")", "`)` after the icon token")?;
        self.expect(".expect(\"validated icon token\")", "`.expect(\"validated icon token\")`")?;
        self.expect(")", "`)` closing `IconSpec::Builtin(..)`")?;
        self.expect(")", "`)` closing `CapabilityValue::IconSpec(..)`")?;
        let mut object = Map::new();
        object.insert(String::from("kind"), Value::String(String::from("builtin")));
        object.insert(String::from("name"), Value::String(name));
        Ok(Value::Object(object))
    }

    /// A `CapabilityValue::String(..)` payload: either `String::from("..")` (a property) or
    /// `"..".to_string()` (a wire handler, which the emitter spells that way).
    fn parse_string_argument(&mut self) -> Result<String, Failure> {
        if self.eat("String::from(") {
            let text = self.parse_string()?;
            self.expect(")", "`)` closing `String::from(..)`")?;
            Ok(text)
        } else {
            let text = self.parse_string()?;
            self.expect(".to_string()", "`.to_string()` after a string literal")?;
            Ok(text)
        }
    }

    fn parse_bool(&mut self) -> Result<bool, Failure> {
        if self.eat("true") {
            Ok(true)
        } else if self.eat("false") {
            Ok(false)
        } else {
            Err(self.failure(format!("expected `true` or `false`; found `{}`", self.snippet())))
        }
    }

    /// A numeric literal, kept as text so the caller can parse it as the variant it saw.
    ///
    /// The variant decides the type, not the spelling: `CapabilityValue::Float(2)` is a float even
    /// though it has no decimal point (`2.0` prints as `2`), so the prefix, not the digits, is what
    /// makes it a float.
    fn parse_number_text(&mut self) -> Result<String, Failure> {
        self.skip_ws();
        let start = self.pos;
        if self.rest().starts_with('-') {
            self.pos += 1;
        }
        let mut digits = false;
        scan_digits(self, &mut digits);
        if self.rest().starts_with('.') {
            self.pos += 1;
            scan_digits(self, &mut digits);
        }
        if matches!(self.rest().chars().next(), Some('e' | 'E')) {
            self.pos += 1;
            if matches!(self.rest().chars().next(), Some('+' | '-')) {
                self.pos += 1;
            }
            scan_digits(self, &mut digits);
        }
        if !digits {
            return Err(self.failure(format!("expected a number; found `{}`", self.snippet())));
        }
        Ok(self.source.get(start..self.pos).unwrap_or_default().to_string())
    }

    /// A Rust string literal, with the escapes `designer::generator::quote` writes.
    fn parse_string(&mut self) -> Result<String, Failure> {
        self.skip_ws();
        if !self.eat("\"") {
            return Err(
                self.failure(format!("expected a string literal; found `{}`", self.snippet()))
            );
        }
        let mut out = String::new();
        loop {
            let Some(ch) = self.rest().chars().next() else {
                return Err(self.failure("unterminated string literal"));
            };
            match ch {
                '"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                '\\' => {
                    self.pos += 1;
                    let Some(escape) = self.rest().chars().next() else {
                        return Err(self.failure("unterminated escape sequence"));
                    };
                    match escape {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        '0' => out.push('\0'),
                        '\'' => out.push('\''),
                        'u' => {
                            self.pos += 1;
                            if !self.eat("{") {
                                return Err(self.failure("expected `{` after `\\u`"));
                            }
                            let hex_start = self.pos;
                            while let Some(ch) = self.rest().chars().next() {
                                if ch == '}' {
                                    break;
                                }
                                self.pos += ch.len_utf8();
                            }
                            let hex = self.source.get(hex_start..self.pos).unwrap_or_default();
                            if !self.eat("}") {
                                return Err(self.failure("expected `}` closing `\\u{..}`"));
                            }
                            let code = u32::from_str_radix(hex, 16).map_err(|_| {
                                self.failure(format!("`\\u{{{hex}}}` is not a hex code point"))
                            })?;
                            let Some(decoded) = char::from_u32(code) else {
                                return Err(self.failure(format!(
                                    "`\\u{{{hex}}}` is not a valid Unicode scalar value"
                                )));
                            };
                            out.push(decoded);
                            continue;
                        }
                        other => {
                            return Err(
                                self.failure(format!("unsupported escape sequence `\\{other}`"))
                            )
                        }
                    }
                    self.pos += escape.len_utf8();
                }
                _ => {
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }
}

/// Advances over ASCII digits, recording whether any were seen.
fn scan_digits(cursor: &mut Cursor<'_>, seen: &mut bool) {
    while let Some(ch) = cursor.rest().chars().next() {
        if ch.is_ascii_digit() {
            *seen = true;
            cursor.pos += 1;
        } else {
            break;
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Stripped target: imperative construction statements
// ─────────────────────────────────────────────────────────────────────────────

/// A logical-pixel rectangle: `(x, y, width, height)`.
type Rect = (i32, i32, u32, u32);

/// One control recovered from a stripped-template statement.
struct RawNode {
    widget: String,
    text: Option<String>,
    rect: Rect,
    properties: Vec<(String, Value)>,
}

fn convert_stripped(source: &str) -> Result<Value, Failure> {
    let mut nodes: Vec<(String, RawNode)> = Vec::new();
    let mut node_index: HashMap<String, usize> = HashMap::new();
    let mut edges: Vec<(String, String)> = Vec::new();
    let mut offset = 0usize;

    for line in source.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }

        if let Some((binding, rhs)) = constructor_statement(trimmed) {
            let constructor = parse_constructor(rhs).map_err(|message| Failure {
                line: line_col(source, line_start).0,
                column: 0,
                message,
            })?;
            let index = nodes.len();
            node_index.entry(binding.clone()).or_insert(index);
            nodes.push((
                binding,
                RawNode {
                    widget: constructor.widget,
                    text: constructor.text,
                    rect: constructor.rect,
                    properties: Vec::new(),
                },
            ));
            continue;
        }

        if let Some((parent, child)) = child_edge(trimmed) {
            edges.push((parent, child));
            continue;
        }

        if let Some((binding, name, value)) = setter_statement(trimmed) {
            if let Some(&index) = node_index.get(&binding) {
                nodes[index].1.properties.push((name, value));
            }
        }
    }

    let Some(&root_index) = node_index.get("root") else {
        return Err(Failure::file(String::from(
            "expected a `let mut root = <Control>::new(..)` statement: the stripped template \
             constructs the root first",
        )));
    };
    let root_widget = nodes[root_index].1.widget.clone();

    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    for (parent, child) in edges {
        children.entry(parent).or_default().push(child);
    }

    let mut visited: HashSet<&str> = HashSet::new();
    let root = node_value("root", true, &nodes, &node_index, &children, &mut visited)?;
    let mut document = Map::new();
    document.insert(root_widget, root);
    Ok(Value::Object(document))
}

fn node_value<'a>(
    binding: &'a str,
    is_root: bool,
    nodes: &[(String, RawNode)],
    node_index: &HashMap<String, usize>,
    children: &'a HashMap<String, Vec<String>>,
    visited: &mut HashSet<&'a str>,
) -> Result<Value, Failure> {
    if !visited.insert(binding) {
        return Err(Failure::file(format!(
            "`try_add_child` references `{binding}`, which no `let {binding} = …` statement defines"
        )));
    }
    let Some(&index) = node_index.get(binding) else {
        return Err(Failure::file(format!(
            "`try_add_child` references `{binding}`, which no `let {binding} = …` statement defines"
        )));
    };
    let node = &nodes[index].1;

    let mut map = Map::new();
    if let Some(text) = &node.text {
        // The stripped constructor carries one text argument with no key; write it under the key
        // the control's document spelling conventionally uses (see the module boundary note).
        let key = if node.widget == "window" { "title" } else { "text" };
        map.insert(String::from(key), Value::String(text.clone()));
    }
    for (name, value) in &node.properties {
        map.insert(name.clone(), value.clone());
    }
    if is_root {
        map.insert(String::from("width"), Value::Number(Number::from(node.rect.2)));
        map.insert(String::from("height"), Value::Number(Number::from(node.rect.3)));
    }
    if let Some(kids) = children.get(binding) {
        let mut array = Vec::with_capacity(kids.len());
        for kid in kids {
            let Some(&kid_index) = node_index.get(kid.as_str()) else {
                return Err(Failure::file(format!(
                    "`try_add_child` references `{kid}`, which no `let {kid} = …` statement defines"
                )));
            };
            let widget = nodes[kid_index].1.widget.clone();
            let body = node_value(kid, false, nodes, node_index, children, visited)?;
            let mut wrapper = Map::new();
            wrapper.insert(widget, body);
            array.push(Value::Object(wrapper));
        }
        map.insert(String::from("children"), Value::Array(array));
    }
    visited.remove(binding);
    Ok(Value::Object(map))
}

/// Splits `let [mut] <binding> = <rhs>;` out of a constructor line, or `None` for any other line.
///
/// The block form (`let n_1 = {`) has no `::new(`, and the inner `let mut n_1 = …new(..);` matches,
/// so the block needs no special handling here.
fn constructor_statement(line: &str) -> Option<(String, &str)> {
    let rest = line.strip_prefix("let mut ").or_else(|| line.strip_prefix("let "))?;
    if !rest.contains("::new(") {
        return None;
    }
    let (binding, rhs) = rest.split_once(" = ")?;
    let binding = binding.trim();
    if binding.is_empty() {
        return None;
    }
    let rhs = rhs.trim().strip_suffix(';').unwrap_or(rhs.trim());
    Some((String::from(binding), rhs))
}

/// The `(parent, child)` pair of a `try_add_child` line.
fn child_edge(line: &str) -> Option<(String, String)> {
    const CALL: &str = ".base_mut().try_add_child(";
    let index = line.find(CALL)?;
    let parent = line.get(..index)?.trim();
    let rest = line.get(index + CALL.len()..)?;
    let child = rest.strip_suffix(".base().id());").or_else(|| rest.split('.').next())?;
    let child = child.trim();
    if parent.is_empty() || child.is_empty() {
        return None;
    }
    Some((String::from(parent), String::from(child)))
}

/// The `(binding, property, value)` of a `set_*` line, or `None`.
fn setter_statement(line: &str) -> Option<(String, String, Value)> {
    const MARKER: &str = ".set_";
    let index = line.find(MARKER)?;
    let binding = line.get(..index)?.trim();
    if binding.is_empty() || !binding.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
        return None;
    }
    let rest = line.get(index + MARKER.len()..)?;
    let open = rest.find('(')?;
    let setter = rest.get(..open)?;
    let argument = rest.get(open + 1..)?.strip_suffix(");")?;
    let (name, value) = match (setter, argument.trim()) {
        ("visible", "true") => ("visible", Value::Bool(true)),
        ("visible", "false") => ("visible", Value::Bool(false)),
        ("enabled", "true") => ("enabled", Value::Bool(true)),
        ("enabled", "false") => ("enabled", Value::Bool(false)),
        ("checked", "true") => ("checked", Value::Bool(true)),
        ("checked", "false") => ("checked", Value::Bool(false)),
        ("value", number) => ("value", integer(number)?),
        // `min`/`minimum` share `set_minimum`, and `max`/`maximum` share `set_maximum`, so the
        // longer spelling is the one the reverse can honestly write.
        ("minimum", number) => ("minimum", integer(number)?),
        ("maximum", number) => ("maximum", integer(number)?),
        _ => return None,
    };
    Some((String::from(binding), String::from(name), value))
}

fn integer(text: &str) -> Option<Value> {
    text.parse::<i64>().ok().map(|number| Value::Number(Number::from(number)))
}

/// A control constructor as the stripped template writes it.
struct Constructor {
    widget: String,
    text: Option<String>,
    rect: Rect,
}

/// Parses `<Path>::new([String::from("text"),] Rect::new(x, y, w, h))`.
fn parse_constructor(rhs: &str) -> Result<Constructor, String> {
    let mut cursor = Cursor::new(rhs, 0);
    let rest = cursor.rest();
    let new_index =
        rest.find("::new(").ok_or_else(|| format!("expected `<Control>::new(..)` in `{rhs}`"))?;
    let path = rest.get(..new_index).unwrap_or_default();
    let type_name = path.rsplit("::").next().unwrap_or(path);
    if type_name.is_empty() {
        return Err(format!("expected a control type before `::new(` in `{rhs}`"));
    }
    cursor.pos += new_index + "::new(".len();
    let widget = pascal_to_snake(type_name);

    let text = if cursor.eat("String::from(") {
        let text = cursor.parse_string().map_err(|failure| failure.message)?;
        cursor.expect(")", "`)` closing `String::from(..)`").map_err(no_position)?;
        cursor.expect(",", "`,` before the rectangle").map_err(no_position)?;
        Some(text)
    } else {
        None
    };

    let rect = parse_rect(&mut cursor).map_err(no_position)?;
    cursor.expect(")", "`)` closing the constructor").map_err(no_position)?;
    Ok(Constructor { widget, text, rect })
}

fn no_position(failure: Failure) -> String {
    failure.message
}

fn parse_rect(cursor: &mut Cursor<'_>) -> Result<Rect, Failure> {
    cursor.expect("Rect::new(", "`Rect::new(x, y, w, h)`")?;
    let x = parse_i32(cursor)?;
    cursor.expect(",", "`,` between rectangle fields")?;
    let y = parse_i32(cursor)?;
    cursor.expect(",", "`,` between rectangle fields")?;
    let width = parse_u32(cursor)?;
    cursor.expect(",", "`,` between rectangle fields")?;
    let height = parse_u32(cursor)?;
    cursor.expect(")", "`)` closing `Rect::new(..)`")?;
    Ok((x, y, width, height))
}

fn parse_i32(cursor: &mut Cursor<'_>) -> Result<i32, Failure> {
    let text = cursor.parse_number_text()?;
    text.parse().map_err(|_| cursor.failure(format!("`{text}` is not an `i32`")))
}

fn parse_u32(cursor: &mut Cursor<'_>) -> Result<u32, Failure> {
    let text = cursor.parse_number_text()?;
    text.parse().map_err(|_| cursor.failure(format!("`{text}` is not a `u32`")))
}

/// `CheckBox` → `check_box`, `Window` → `window`: the canonical spelling the document uses.
fn pascal_to_snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (index, ch) in chars.iter().enumerate() {
        if ch.is_uppercase() {
            if index > 0 {
                let previous = chars[index - 1];
                let next_is_lower = chars.get(index + 1).is_some_and(|next| next.is_lowercase());
                if previous.is_lowercase()
                    || previous.is_ascii_digit()
                    || (previous.is_uppercase() && next_is_lower)
                {
                    out.push('_');
                }
            }
            out.extend(ch.to_lowercase());
        } else {
            out.push(*ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert_ok(source: &str) -> Value {
        convert(source).expect("the source must convert")
    }

    #[test]
    fn scalar_default_properties_round_trip_through_their_capability_spellings() {
        let source = format!(
            "{GENERATED_MARKER}\n\
             pub fn build_ui() {{\n\
             \x20   let tree = Node::new(\"window\").key(\"root\")\
             .prop(\"title\", CapabilityValue::String(String::from(\"a\\nb\\\"c\")))\
             .prop(\"count\", CapabilityValue::Int(-3))\
             .prop(\"big\", CapabilityValue::UInt(18446744073709551615))\
             .prop(\"ratio\", CapabilityValue::Float(2))\
             .prop(\"flag\", CapabilityValue::Bool(true))\
             .prop(\"nothing\", CapabilityValue::Null);\n\
             }}\n"
        );
        let document = convert_ok(&source);
        let window = &document["window"];
        assert_eq!(window["title"], Value::String(String::from("a\nb\"c")));
        assert_eq!(window["count"], serde_json::json!(-3));
        assert_eq!(window["big"], serde_json::json!(18446744073709551615u64));
        assert_eq!(window["ratio"], serde_json::json!(2.0));
        assert_eq!(window["flag"], serde_json::json!(true));
        assert_eq!(window["nothing"], Value::Null);
    }

    #[test]
    fn wires_and_children_are_reconstructed() {
        let source = format!(
            "{GENERATED_MARKER}\n\
             let tree = Node::new(\"window\").key(\"root\")\
             .prop(\"__wire_events.clicked\", CapabilityValue::String(\"on_go\".to_string()))\
             .prop(\"__wire_on_close\", CapabilityValue::String(\"on_x\".to_string()))\
             .child(Node::new(\"label\").key(\"n_0\").prop(\"text\", CapabilityValue::String(String::from(\"Hi\"))));\n"
        );
        let document = convert_ok(&source);
        let window = &document["window"];
        assert_eq!(window["events"], serde_json::json!({"clicked": "on_go"}));
        assert_eq!(window["on_close"], Value::String(String::from("on_x")));
        assert_eq!(window["children"][0]["label"]["text"], Value::String(String::from("Hi")));
    }

    #[test]
    fn tuple_and_record_lists_are_reconstructed() {
        let source = format!(
            "{GENERATED_MARKER}\n\
             let tree = Node::new(\"window\").key(\"root\")\
             .prop(\"items\", CapabilityValue::Tuple(vec![CapabilityValue::String(String::from(\"a\")), CapabilityValue::UInt(2)]))\
             .prop(\"rows\", CapabilityValue::Records(rust_widgets::widget::capability::RecordList::from_items(&rust_widgets::widget::capability::EMPTY_RECORD_SCHEMA, vec![rust_widgets::widget::capability::RecordValue::new().with(\"id\", CapabilityValue::String(String::from(\"r1\")))])));\n"
        );
        let document = convert_ok(&source);
        let window = &document["window"];
        assert_eq!(window["items"], serde_json::json!(["a", 2]));
        assert_eq!(window["rows"], serde_json::json!([{"id": "r1"}]));
    }

    #[test]
    fn stripped_construction_is_reconstructed_with_the_root_size() {
        let source = format!(
            "{GENERATED_MARKER}\n\
             pub fn build_ui() {{\n\
             \x20   let mut root = rust_widgets::widget::Window::new(String::from(\"T\"), Rect::new(0, 0, 640, 480));\n\
             \x20   let n_0 = {{\n\
             \x20       let mut n_0 = rust_widgets::widget::CheckBox::new(String::from(\"C\"), Rect::new(0, 0, 640, 480));\n\
             \x20       n_0.set_checked(true);\n\
             \x20       n_0\n\
             \x20   }};\n\
             \x20   root.base_mut().try_add_child(n_0.base().id());\n\
             }}\n"
        );
        let document = convert_ok(&source);
        assert_eq!(document["window"]["title"], Value::String(String::from("T")));
        assert_eq!(document["window"]["width"], serde_json::json!(640));
        assert_eq!(document["window"]["height"], serde_json::json!(480));
        assert_eq!(
            document["window"]["children"][0]["check_box"]["text"],
            Value::String(String::from("C"))
        );
        assert_eq!(
            document["window"]["children"][0]["check_box"]["checked"],
            serde_json::json!(true)
        );
    }

    #[test]
    fn a_file_without_the_generated_header_is_refused_by_name() {
        let failure = convert("fn main() {}").unwrap_err();
        assert!(failure.message.contains("json2rust"), "{}", failure.message);
        assert!(failure.message.contains("header is missing"), "{}", failure.message);
    }

    #[test]
    fn an_empty_generation_is_reported_as_having_no_tree() {
        let failure = convert("// generated for `mini` — nothing was emitted; see the report.\n")
            .unwrap_err();
        assert!(failure.message.contains("nothing to reverse"), "{}", failure.message);
    }

    #[test]
    fn a_broken_tree_reports_what_was_expected() {
        let source = format!("{GENERATED_MARKER}\nlet tree = Node::new(\"window\").prop(\"x\");\n");
        let failure = convert(&source).unwrap_err();
        assert!(failure.message.contains("`.key("), "{}", failure.message);
        assert_eq!(failure.line, 2, "the location names the statement: {failure:?}");
    }

    #[test]
    fn a_cyclic_stripped_tree_is_reported_instead_of_overflowing_the_stack() {
        let source = format!(
            "{GENERATED_MARKER}\n\
             pub fn build_ui() {{\n\
             \x20   let mut root = rust_widgets::widget::Window::new(String::from(\"T\"), Rect::new(0, 0, 640, 480));\n\
             \x20   let n_0 = rust_widgets::widget::CheckBox::new(String::from(\"C\"), Rect::new(0, 0, 640, 480));\n\
             \x20   root.base_mut().try_add_child(n_0.base().id());\n\
             \x20   n_0.base_mut().try_add_child(root.base().id());\n\
             }}\n"
        );
        let failure = convert(&source).unwrap_err();
        assert!(
            failure.message.contains("references `root`"),
            "the back edge is named: {}",
            failure.message
        );
    }

    #[test]
    fn pascal_case_control_types_become_the_document_spelling() {
        assert_eq!(pascal_to_snake("Window"), "window");
        assert_eq!(pascal_to_snake("CheckBox"), "check_box");
        assert_eq!(pascal_to_snake("RadioButton"), "radio_button");
        assert_eq!(pascal_to_snake("StackedWidget"), "stacked_widget");
        assert_eq!(pascal_to_snake("Arc"), "arc");
    }
}
