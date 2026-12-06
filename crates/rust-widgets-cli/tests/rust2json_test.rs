// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Acceptance tests for `rwui rust2json` (B32 F-30, part 1).
//!
//! Each test forwards a document through the **real** generator (`rust_widgets::designer::generate`,
//! the same call `forward::generate_targets` makes) and then reverses the emitted Rust through the
//! CLI. Comparing the two documents is what proves the reverse tracks the generator: any change to
//! an emitted spelling fails here rather than silently producing a different document.

use rust_widgets::designer::{generate, GenerationRequest, TargetProfile};
use serde_json::Value;
use std::path::{Path, PathBuf};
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

/// A scratch directory unique to this test, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("rwui-rust2json-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("scratch dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, contents).expect("write");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Forwards `document` through the generator the CLI's `json2rust` drives.
fn forward(document: &str, target: TargetProfile, width: u32, height: u32) -> String {
    generate(&GenerationRequest {
        json: String::from(document),
        target,
        width,
        height,
        function_name: String::from("build_ui"),
    })
    .expect("the document must generate")
    .source
}

/// Recursively sorts object keys so two documents are compared by content, not key order.
fn normalise(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            let mut sorted = serde_json::Map::new();
            for (key, value) in entries {
                sorted.insert(key, normalise(value));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(normalise).collect()),
        other => other,
    }
}

fn document(text: &str) -> Value {
    normalise(serde_json::from_str(text).expect("the source document is JSON"))
}

/// Reverses `rust` by invoking the CLI, returning the document it prints.
fn reverse(scratch_name: &str, rust: &str) -> Value {
    let scratch = Scratch::new(scratch_name);
    let path = scratch.write("ui.rs", rust);
    let output = rwui(&["rust2json", path.to_str().expect("utf8")]);
    assert_eq!(code(&output), 0, "rust2json failed: {}", stderr(&output));
    normalise(serde_json::from_str(&stdout(&output)).expect("stdout must be a JSON document"))
}

const DEFAULT_DOCUMENT: &str = r#"{
  "window": {
    "title": "Hello",
    "children": [
      { "label": { "text": "Hi" } },
      {
        "frame": {
          "children": [
            { "button": { "text": "Go", "enabled": false, "events": { "clicked": "on_go" } } }
          ]
        }
      }
    ]
  }
}"#;

/// The Default template keys nodes by path, so a document without ids whose properties the target
/// carries forwards and reverses to a semantically identical document.
#[test]
fn default_output_reverses_to_the_source_document() {
    let rust = forward(DEFAULT_DOCUMENT, TargetProfile::Default, 1280, 800);
    let reversed = reverse("default", &rust);
    assert_eq!(reversed, document(DEFAULT_DOCUMENT), "the reversed document must equal the source");
}

const STRIPPED_DOCUMENT: &str = r#"{
  "window": {
    "title": "Hello",
    "width": 640,
    "height": 480,
    "children": [
      { "label": { "text": "Hi" } },
      {
        "frame": {
          "children": [
            { "button": { "text": "Go", "enabled": false } },
            { "slider": { "value": 40, "visible": true } }
          ]
        }
      }
    ]
  }
}"#;

/// The Stripped template writes constants and setter calls; within the subset it carries (window
/// size from the root `Rect`, constructor text, and the scalar setters) the reverse is exact.
#[test]
fn stripped_output_reverses_to_the_source_document() {
    let rust = forward(STRIPPED_DOCUMENT, TargetProfile::Stripped, 640, 480);
    let reversed = reverse("stripped", &rust);
    assert_eq!(
        reversed,
        document(STRIPPED_DOCUMENT),
        "the reversed document must equal the source"
    );
}

/// `-o` writes the document instead of printing it, and prints nothing to stdout.
#[test]
fn the_output_flag_writes_the_document() {
    let scratch = Scratch::new("output");
    let rust = forward(DEFAULT_DOCUMENT, TargetProfile::Default, 1280, 800);
    let input = scratch.write("ui.rs", &rust);
    let output_path = scratch.path().join("ui.json");

    let output = rwui(&[
        "rust2json",
        input.to_str().expect("utf8"),
        "-o",
        output_path.to_str().expect("utf8"),
    ]);
    assert_eq!(code(&output), 0, "stderr: {}", stderr(&output));
    assert!(stdout(&output).is_empty(), "stdout must stay empty with -o: {}", stdout(&output));

    let written = std::fs::read_to_string(&output_path).expect("the document is written");
    assert_eq!(
        normalise(serde_json::from_str(&written).expect("valid JSON")),
        document(DEFAULT_DOCUMENT)
    );
}

/// A file that is not generated output is refused, naming the file and what was expected.
#[test]
fn a_file_that_is_not_generated_is_refused_with_an_actionable_message() {
    let scratch = Scratch::new("not-generated");
    let path = scratch.write("main.rs", "fn main() { println!(\"hi\"); }\n");

    let output = rwui(&["rust2json", path.to_str().expect("utf8")]);
    assert_ne!(code(&output), 0, "an unparseable input must fail");
    let message = stderr(&output);
    assert!(message.contains("main.rs"), "the message names the file: {message}");
    assert!(
        message.contains("json2rust") && message.contains("header is missing"),
        "the message states what was expected: {message}"
    );
}

/// A generated file whose tree is broken reports the expected token and its line.
#[test]
fn a_broken_tree_reports_the_expected_token_and_line() {
    let scratch = Scratch::new("broken");
    let broken = "// Generated by the rust_widgets designer. Do not edit by hand.\n\
                  pub fn build_ui() {\n\
                  \x20   let tree = Node::new(\"window\").prop(\"title\");\n\
                  }\n";
    let path = scratch.write("ui.rs", broken);

    let output = rwui(&["rust2json", path.to_str().expect("utf8")]);
    assert_ne!(code(&output), 0);
    let message = stderr(&output);
    assert!(message.contains("ui.rs:3"), "the failure is line-addressed: {message}");
    assert!(message.contains("`.key("), "the message names the expected token: {message}");
}
