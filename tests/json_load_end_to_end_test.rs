// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S4-03: a JSON document end to end — tree, layout, and both render channels.
//!
//! # Why both channels
//!
//! "The document loaded" is not the claim this item makes. The claim is that a document becomes
//! **pixels** and **vector output** that both show what the document declared:
//!
//! * the pixel channel goes through `render_frame_tree`, which is the tree walker the Linux/GUI
//!   backends use — it proves the loaded controls are mounted, visible and drawable in a frame;
//! * the SVG channel goes through `render_widget_to_svg`, which is the exporter the snapshot gates
//!   use — it proves the loaded control carries the document's own text rather than a default.
//!
//! Neither channel alone is enough: a mounted-but-unpainted control passes a tree walk, and a
//! painted control can still be the wrong widget.
//!
//! # Why the error paths are part of the item
//!
//! S8-04's standard is that an error names **the input that failed** and **the expected form**.
//! The four refusals below are the loader's user-facing surface: malformed JSON, an unknown
//! control, a layout declared where no widget can host it, and a tree past the depth bound. Each
//! assertion checks both halves, so a message that only says "failed" cannot pass.
//!
//! Document ids are unique per test: a document id is claimed for the life of the thread's widget
//! runtime, so two loads in one test that reuse an id would silently drop the second node.

#![cfg(all(feature = "desktop", not(alloc_frugal)))]

use rust_widgets::core::{Color, Rect, Size};
use rust_widgets::json::{JsonLoader, MAX_DEPTH};
use rust_widgets::widget::runtime::{geometry_of, render_frame_tree, with_widget_mut};
use rust_widgets::widget::svg::render_widget_to_svg;

/// The document every rendering assertion uses: two labels in a vertical box, each with its own
/// text, so a wrong control or a dropped child is visible in the output.
const DOCUMENT: &str = r#"{
  "window": {
    "id": "e2e-root",
    "title": "End to end",
    "width": 240,
    "height": 120,
    "layout": {
      "type": "vbox",
      "spacing": 8,
      "children": [
        { "label": { "id": "e2e-first", "text": "Alpha" } },
        { "label": { "id": "e2e-second", "text": "Beta" } }
      ]
    }
  }
}"#;

/// The RGBA pixel at `(x, y)` of a `width`-wide frame.
fn pixel(frame: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let index = ((y * width + x) * 4) as usize;
    [frame[index], frame[index + 1], frame[index + 2], frame[index + 3]]
}

/// The distinct colours inside `rect` (one frame pixel per sampled row/column step).
fn colours_in(frame: &[u8], width: u32, rect: Rect) -> std::collections::BTreeSet<[u8; 4]> {
    let mut seen = std::collections::BTreeSet::new();
    let right = (rect.x + rect.width as i32) as u32;
    let bottom = (rect.y + rect.height as i32) as u32;
    for y in (rect.y as u32)..bottom {
        for x in (rect.x as u32)..right {
            seen.insert(pixel(frame, width, x, y));
        }
    }
    seen
}

#[test]
fn a_loaded_document_paints_its_layout_in_the_pixel_channel() {
    let loaded = JsonLoader::load(DOCUMENT).expect("the document must load");
    let window = loaded.id("e2e-root").expect("the window");
    let first = loaded.id("e2e-first").expect("the first label");
    let second = loaded.id("e2e-second").expect("the second label");

    // The layout is applied to the live tree, not merely stored: the widgets' own geometry is the
    // arrangement the declarative layout solved.
    let first_rect = geometry_of(first).expect("the first label is mounted");
    let second_rect = geometry_of(second).expect("the second label is mounted");
    assert!(
        second_rect.y >= first_rect.y + first_rect.height as i32,
        "the vbox must stack its children in the live tree: {first_rect:?} then {second_rect:?}"
    );
    assert_eq!(first_rect.x, second_rect.x, "a vbox keeps one column");

    let size = Size::new(240, 120);
    let frame = render_frame_tree(window, size, Color::BLACK).expect("the window paints a frame");
    assert_eq!(
        frame.len(),
        (size.width * size.height * 4) as usize,
        "the pixel channel returns one RGBA value per pixel"
    );

    // Each label band carries more than its background: the text was painted where the layout put
    // it. One colour would mean an empty band — a mounted control that never drew.
    let first_colours = colours_in(&frame, size.width, first_rect);
    let second_colours = colours_in(&frame, size.width, second_rect);
    assert!(
        first_colours.len() > 1,
        "the first band must contain the label's ink, not one flat colour: {first_colours:?}"
    );
    assert!(
        second_colours.len() > 1,
        "the second band must contain the label's ink, not one flat colour: {second_colours:?}"
    );
    assert_ne!(
        first_colours, second_colours,
        "two labels with different text cannot leave identical ink"
    );
}

#[test]
fn a_loaded_control_paints_the_document_text_in_the_svg_channel() {
    let loaded = JsonLoader::load(DOCUMENT).expect("the document must load");
    let mut rendered = Vec::new();
    for id_name in ["e2e-first", "e2e-second"] {
        let id = loaded.id(id_name).expect("the label is mounted");
        let rect = geometry_of(id).expect("the label has a box");
        let svg = with_widget_mut(id, |widget| {
            widget.as_draw_mut().map(|drawable| render_widget_to_svg(drawable, rect))
        })
        .flatten()
        .unwrap_or_else(|| panic!("{id_name} is not a live drawable widget"));
        assert!(svg.trim_start().starts_with("<svg"), "{id_name}: not an SVG document: {svg}");
        assert!(
            svg.contains("<path") || svg.contains("<rect"),
            "{id_name}: the document must contain geometry, not an empty canvas"
        );
        rendered.push(svg);
    }
    assert_ne!(
        rendered[0], rendered[1],
        "the SVG channel must carry each label's own text, so two labels render differently"
    );
}

#[test]
fn a_malformed_document_names_its_size_and_the_parse_reason() {
    // Truncated on purpose: the reader knows the byte count and serde reports the position.
    let document = "{\"window\": {\"id\": \"w\"";
    let error = JsonLoader::load(document).expect_err("a truncated document must be refused");
    assert!(error.contains("could not be parsed"), "the refusal must say what failed: {error}");
    assert!(
        error.contains(&format!("{} bytes", document.len())),
        "the refusal must name the input it read: {error}"
    );
    assert!(
        error.to_lowercase().contains("eof") || error.to_lowercase().contains("line"),
        "the refusal must carry the parser's own reason, which is what tells the author where: \
         {error}"
    );
}

#[test]
fn an_unknown_control_nested_in_a_valid_document_names_the_type() {
    let document = r#"{
      "window": {
        "id": "unknown-child-root",
        "width": 200, "height": 100,
        "children": [ { "no_such_control_xyz": { "id": "mystery" } } ]
      }
    }"#;
    let error = JsonLoader::load(document).expect_err("an unknown child type must be refused");
    assert!(
        error.contains("no_such_control_xyz"),
        "the refusal must name the type the document wrote: {error}"
    );
    assert!(
        error.contains("widget factory"),
        "the refusal must say where a valid name can come from: {error}"
    );
}

#[test]
fn a_layout_declared_where_no_widget_can_host_it_names_the_requirement() {
    let document = r#"{"layout": {"type": "vbox"}}"#;
    let error = JsonLoader::load(document).expect_err("a root layout must be refused");
    assert!(error.contains("layout"), "the refusal must name the node: {error}");
    assert!(
        error.contains("must be a child of a widget"),
        "the refusal must state the shape a layout needs: {error}"
    );
}

#[test]
fn a_document_past_the_depth_bound_names_the_bound_and_the_remedy() {
    // One `group_box` per level, each holding the next.
    //
    // The JSON reader's own container limit fires first at this depth, which is the point: the
    // refusal has to translate *that* failure into an actionable one — naming the document, the
    // nesting and the remedy. Before the shared parse helper it said only `recursion limit
    // exceeded at line 1 column 1905`, and the loader's documented `MAX_DEPTH` guard was
    // unreachable through this entry point.
    let mut document = String::from("{\"label\": {\"id\": \"deep-leaf\", \"text\": \"leaf\"}}");
    for level in 0..(MAX_DEPTH + 2) {
        document =
            format!("{{\"group_box\": {{\"id\": \"deep-{level}\", \"children\": [{document}]}}}}");
    }
    let error = JsonLoader::load(&document).expect_err("a tree past the bound must be refused");
    assert!(
        error.contains("deeper than the JSON reader accepts"),
        "the refusal must name the failure: {error}"
    );
    assert!(
        error.contains(&format!("{} bytes", document.len())),
        "the refusal must name the input it read: {error}"
    );
    assert!(error.contains("flatten"), "the refusal must say what the author can do next: {error}");
}
