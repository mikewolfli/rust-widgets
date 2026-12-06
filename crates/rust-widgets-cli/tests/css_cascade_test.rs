// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The static CSS cascade's behavioural contract (BLUE31 §2.4 P1, BLUE32 appendix A).
//!
//! These are end-to-end tests: they build a bundle, run `rwui`, and read what the tool wrote. The
//! supported subset they pin is the one `src/css.rs` documents: static selectors (kind, `#id`,
//! `.class`, universal and their compounds/combinators) against the document tree, and declarations
//! whose name is a published writable `Float`/`String` property on the matched control
//! (`font-size` → `font_size` on a roller is the representative case). Everything outside that
//! subset must still be reported as `RWCLI-006`, never silently dropped.

use std::path::PathBuf;
use std::process::{Command, Output};

fn rwui(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rwui")).args(args).output().expect("rwui must run")
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("rwui-css-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("scratch dir");
        Self(path)
    }

    fn write(&self, name: &str, contents: &str) {
        std::fs::write(self.0.join(name), contents).expect("write");
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).expect("read")
    }

    fn dir(&self) -> &str {
        self.0.to_str().expect("utf8 scratch path")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A window with one roller, the control whose `font_size` carrier this contract uses.
const ROLLER: &str = r#"{
  "window": {
    "id": "root",
    "width": 320,
    "height": 240,
    "layout": {
      "type": "vbox",
      "children": [
        { "roller": { "id": "wheel", "class": "primary", "options": ["a", "b"] } }
      ]
    }
  }
}"#;

const GENERATED: &str = "src/generated/ui_default.rs";

fn generated(scratch: &Scratch) -> String {
    scratch.read(GENERATED)
}

/// A rule that matches reaches the generated Rust, and does not produce a gap.
#[test]
fn a_matching_rule_reaches_the_generated_default_target() {
    let scratch = Scratch::new("apply");
    scratch.write("ui.json", ROLLER);
    scratch.write("theme.css", "roller { font-size: 18px; }");

    let generated_run = rwui(&["json2rust", scratch.dir()]);
    assert_eq!(code(&generated_run), 0, "{}", stderr(&generated_run));
    let source = generated(&scratch);
    assert!(
        source.contains("prop(\"font_size\", CapabilityValue::Float(18)"),
        "the declaration must reach the generated tree:\n{source}"
    );

    let checked = rwui(&["check", scratch.dir(), "--strict"]);
    assert_eq!(code(&checked), 0, "--strict must accept an applied rule: {}", stderr(&checked));
    assert!(
        !stderr(&checked).contains("RWCLI-006"),
        "an applied rule must not be reported as a gap: {}",
        stderr(&checked)
    );
}

/// The document's explicit key wins over the stylesheet's value for the same field.
#[test]
fn the_document_explicit_key_wins_over_the_stylesheet() {
    let scratch = Scratch::new("document-wins");
    scratch.write(
        "ui.json",
        r#"{"window":{"id":"root","width":320,"height":240,"layout":{"type":"vbox","children":[
            {"roller":{"id":"wheel","options":["a","b"],"font_size":12.0}}
        ]}}}"#,
    );
    scratch.write("theme.css", "roller { font-size: 18px; }");

    let run = rwui(&["json2rust", scratch.dir()]);
    assert_eq!(code(&run), 0, "{}", stderr(&run));
    let source = generated(&scratch);
    assert!(source.contains("prop(\"font_size\", CapabilityValue::Float(12)"), "{source}");
    assert!(
        !source.contains("Float(18)"),
        "the stylesheet must not override the document:\n{source}"
    );
}

/// `#id`, `.class` and the universal selector all match the document's own identity.
#[test]
fn id_class_and_universal_selectors_match_document_nodes() {
    let scratch = Scratch::new("selectors");
    scratch.write(
        "ui.json",
        r#"{"window":{"id":"root","width":320,"height":240,"layout":{"type":"vbox","children":[
            {"roller":{"id":"first","options":["a"]}},
            {"roller":{"id":"second","class":"primary","options":["b"]}}
        ]}}}"#,
    );
    scratch.write("theme.css", "#first { font-size: 11px; }\n.primary { font-size: 22px; }\n");

    let run = rwui(&["json2rust", scratch.dir()]);
    assert_eq!(code(&run), 0, "{}", stderr(&run));
    let source = generated(&scratch);
    assert!(source.contains("Float(11)"), "the id selector must apply:\n{source}");
    assert!(source.contains("Float(22)"), "the class selector must apply:\n{source}");
}

/// An unknown property names its selector and its field, and `--strict` promotes the gap.
#[test]
fn a_field_without_a_carrier_is_reported_with_its_selector_and_name() {
    let scratch = Scratch::new("unsupported");
    scratch.write("ui.json", ROLLER);
    scratch.write("theme.css", "roller { font-kerning-weird: 1; }");

    let relaxed = rwui(&["check", scratch.dir()]);
    assert_eq!(code(&relaxed), 0, "{}", stderr(&relaxed));
    let text = stderr(&relaxed);
    assert!(text.contains("RWCLI-006"), "{text}");
    assert!(text.contains("roller"), "the selector must be named: {text}");
    assert!(text.contains("font-kerning-weird"), "the field must be named: {text}");

    let strict = rwui(&["check", scratch.dir(), "--strict"]);
    assert_eq!(code(&strict), 1, "{}", stderr(&strict));
}

/// A dynamic pseudo-class has no generation-time answer and is reported, not guessed.
#[test]
fn a_dynamic_pseudo_class_is_reported() {
    let scratch = Scratch::new("pseudo");
    scratch.write("ui.json", ROLLER);
    scratch.write("theme.css", "roller:hover { font-size: 18px; }");

    let run = rwui(&["check", scratch.dir()]);
    assert_eq!(code(&run), 0, "{}", stderr(&run));
    assert!(stderr(&run).contains("RWCLI-006"), "{}", stderr(&run));
    assert!(stderr(&run).contains(":hover"), "{}", stderr(&run));

    let generated_run = rwui(&["json2rust", scratch.dir()]);
    assert_eq!(code(&generated_run), 0, "{}", stderr(&generated_run));
    assert!(!generated(&scratch).contains("Float(18)"), "a dynamic rule must not be applied");
}

/// An at-rule (`@media`, `@import`) is outside the static cascade and is reported.
#[test]
fn an_at_rule_is_reported() {
    let scratch = Scratch::new("at-rule");
    scratch.write("ui.json", ROLLER);
    scratch.write("theme.css", "@media screen { roller { font-size: 18px; } }");

    let run = rwui(&["check", scratch.dir()]);
    assert_eq!(code(&run), 0, "{}", stderr(&run));
    assert!(stderr(&run).contains("RWCLI-006"), "{}", stderr(&run));
    assert!(stderr(&run).contains("@media"), "the at-rule must be named: {}", stderr(&run));

    let strict = rwui(&["check", scratch.dir(), "--strict"]);
    assert_eq!(code(&strict), 1, "{}", stderr(&strict));
}

/// A selector that matches no node is a gap, so a typo cannot silently do nothing.
#[test]
fn a_selector_that_matches_no_node_is_a_gap() {
    let scratch = Scratch::new("no-match");
    scratch.write("ui.json", ROLLER);
    scratch.write("theme.css", "label { font-size: 18px; }");

    let run = rwui(&["check", scratch.dir(), "--strict"]);
    assert_eq!(code(&run), 1, "{}", stderr(&run));
    assert!(stderr(&run).contains("RWCLI-006"), "{}", stderr(&run));
    assert!(stderr(&run).contains("label"), "{}", stderr(&run));
}

/// A stylesheet with no declarations leaves the generated bytes untouched.
#[test]
fn an_empty_cascade_keeps_the_generated_bytes() {
    let scratch = Scratch::new("empty");
    scratch.write("ui.json", ROLLER);

    let first = rwui(&["json2rust", scratch.dir()]);
    assert_eq!(code(&first), 0, "{}", stderr(&first));
    let baseline = generated(&scratch);

    scratch.write("theme.css", "/* theme comes later */\n");
    let second = rwui(&["json2rust", scratch.dir()]);
    assert_eq!(code(&second), 0, "{}", stderr(&second));
    assert_eq!(generated(&scratch), baseline, "an empty cascade must not change the artifact");
    assert!(!stderr(&second).contains("RWCLI-006"), "{}", stderr(&second));
}

/// A `--css` stylesheet (not the conventional `theme.css`) is applied too.
#[test]
fn a_command_line_stylesheet_is_applied() {
    let scratch = Scratch::new("flag-css");
    scratch.write("ui.json", ROLLER);
    scratch.write("extra.css", "roller { font-size: 20px; }");
    let css = scratch.0.join("extra.css");
    let css = css.to_str().expect("utf8 css path");

    let run = rwui(&["json2rust", scratch.dir(), "--css", css]);
    assert_eq!(code(&run), 0, "{}", stderr(&run));
    assert!(
        generated(&scratch).contains("Float(20)"),
        "a `--css` sheet must apply: {}",
        generated(&scratch)
    );
    assert!(!stderr(&run).contains("RWCLI-006"), "{}", stderr(&run));
}

/// The `String` and `Float` carriers in the module's table actually reach the generated tree.
#[test]
fn float_and_string_carriers_emit_their_declared_kind() {
    let scratch = Scratch::new("carrier-kinds");
    scratch.write(
        "ui.json",
        r#"{"window":{"id":"root","width":320,"height":240,"layout":{"type":"vbox","children":[
            {"font_preview":{"id":"preview"}},
            {"drag_ghost_layer":{"id":"ghost"}}
        ]}}}"#,
    );
    scratch.write("theme.css", "#preview { font-family: \"Inter\"; }\n#ghost { opacity: 0.5; }");

    let run = rwui(&["json2rust", scratch.dir()]);
    assert_eq!(code(&run), 0, "{}", stderr(&run));
    let source = generated(&scratch);
    assert!(
        source.contains("prop(\"font_family\", CapabilityValue::String(String::from(\"Inter\")"),
        "a `String` carrier must keep its declared kind:\n{source}"
    );
    assert!(
        source.contains("prop(\"opacity\", CapabilityValue::Float(0.5)"),
        "a `Float` carrier must keep its declared kind:\n{source}"
    );
}

/// The same bundle produces the same NDJSON sequence on every run (BLUE32 appendix A.2.5).
#[test]
fn the_diagnostic_sequence_is_stable_across_runs() {
    let scratch = Scratch::new("stable");
    scratch.write("ui.json", ROLLER);
    scratch.write("theme.css", "label { font-size: 18px; }\nroller { font-kerning-weird: 1; }\n");

    let first = rwui(&["check", scratch.dir(), "--json"]);
    let second = rwui(&["check", scratch.dir(), "--json"]);
    assert_eq!(code(&first), code(&second));
    assert_eq!(stdout(&first), stdout(&second), "the diagnostic sequence must be deterministic");
    assert!(!stdout(&first).is_empty(), "the unsupported rules must be reported");
}
