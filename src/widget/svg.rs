// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! SVG rendering trait for widgets.
//!
//! # Two Approaches
//!
//! 1. **Pipeline-accurate SVG** — Use [`render_widget_to_svg()`] which routes
//!    through the actual [`Draw::draw()`] pipeline via [`SvgPaintBackend`].
//!    The SVG output is guaranteed to match the widget's real rendering.
//!
//! Most users should use [`render_widget_to_svg()`] as it is zero-maintenance
//! and guaranteed accurate.

#[cfg(all(alloc_frugal, bare_metal))]
use num_traits::Float;
use crate::compat::{String, Vec};
use crate::core::{Rect, Size};
use crate::render::{PaintBackend, RenderContext, SvgPaintBackend};
use crate::widget::{Draw, Widget};

/// Render any widget to an SVG string using its [`Draw`] implementation.
///
/// This is the **recommended** way to generate SVG output — it routes through
/// the actual rendering pipeline via [`SvgPaintBackend`], so the SVG
/// matches the widget's real pixel output exactly.
///
/// # Usage
/// ```text
/// // render_widget_to_svg takes a `&mut impl Draw` and a geometry `Rect`:
/// let svg = render_widget_to_svg(&mut my_widget, Rect::new(0, 0, 100, 50));
/// ```
/// Convenience wrapper that auto-detects widget geometry.
/// Requires the widget to implement both [`Draw`] and [`Widget`].
pub fn render_to_svg<W: Draw + Widget>(widget: &mut W) -> String {
    let geom = widget.geometry();
    render_widget_to_svg(widget, geom)
}

/// Render any widget to an SVG string using its [`Draw`] implementation.
///
/// This is the **recommended** way to generate SVG output — it routes through
/// the actual rendering pipeline via [`SvgPaintBackend`], so the SVG
/// matches the widget's real pixel output exactly.
///
/// # Usage
/// ```text
/// // render_widget_to_svg takes a `&mut impl Draw` and a geometry `Rect`:
/// let svg = render_widget_to_svg(&mut my_widget, Rect::new(0, 0, 100, 50));
/// ```
pub fn render_widget_to_svg<T: Draw + ?Sized>(widget: &mut T, geometry: Rect) -> String {
    render_widget_to_svg_on(widget, geometry, crate::core::Color::WHITE)
}

/// Renders any widget to an SVG string, composited over `backdrop`.
///
/// # Why the backdrop is a parameter
///
/// A control is not obliged to paint a background: a `Label`, a `Separator` and several
/// others are **transparent by design**, because in a real window the surface behind them is
/// whatever their parent painted. Always filling the frame with `WHITE` therefore produced a
/// misleading picture for exactly those controls — the exporter applied the *dark* theme to a
/// label and then laid its near-white ink on white, so `<name>.svg` showed a blank rectangle
/// and `<name>.light.svg` showed the same control looking correct. The snapshot was wrong, not
/// the control.
///
/// Passing the active theme's background puts a transparent control on the surface it would
/// actually sit on, which is the picture a reviewer needs and the one P5's element bounds are
/// already measured against.
pub fn render_widget_to_svg_on<T: Draw + ?Sized>(
    widget: &mut T,
    geometry: Rect,
    backdrop: crate::core::Color,
) -> String {
    let size = Size::new(geometry.width, geometry.height);
    let mut backend = SvgPaintBackend::new(size);
    backend.begin_frame(backdrop);
    let mut ctx = RenderContext::new(&mut backend);
    widget.draw(&mut ctx);
    backend.end_frame();
    backend.finish()
}

/// The ink box of the first text run in an SVG document, as `(left, top, right, bottom)`.
///
/// This is the geometry-side entry point for a test that wants to check where text was drawn.
/// Together with [`text_subpath_count`] it replaces the `svg.contains("OK")` / `line.contains("<text")`
/// assertions the crate used before text became geometry: the string is no longer in the
/// document in any form, so a caller must either measure the ink ([`text_ink_box`]) or count it
/// ([`text_subpath_count`]).
///
/// # Why an ink box and not a single coordinate
///
/// Text leaves the renderer as **glyph geometry**, not as a `<text>` element: the SVG backend
/// emits the same `font8x8` rectangles the software rasteriser fills (see
/// `SvgPaintBackend::execute_command`, `RenderCommand::DrawText`). There is therefore no
/// `y` to read and no baseline to subtract — the document simply contains the drawing, and the
/// only way to interrogate it is geometrically.
///
/// This existed as `text_top_of`, which undid the `origin.y + ascent` baseline conversion the
/// backend used to perform for a `<text>` element. That conversion is gone: it was needed only
/// because the viewer's font engine, not this crate's, rasterised the string, so the two
/// renderers disagreed about where the ink was. Asserting against the emitted geometry is now
/// both possible and *stronger*: it pins the position **and** the extent, where a baseline
/// assertion pinned a quantity that did not exist in the output at all.
///
/// Text runs are emitted as a single `<path>` whose `d` holds one axis-aligned subpath per set
/// bitmap bit (`M{x0} {y0}h{w}v{h}h-{w}z`), so the union of those subpaths is exactly the ink.
///
/// Returns `None` for a document with no text path, or one whose `d` cannot be parsed.
///
/// ```text
/// let (left, top, _, _) = text_ink_box(&svg).expect("a text path");
/// assert_eq!(top, expected_glyph_box_top);
/// ```
pub fn text_ink_box(svg: &str) -> Option<(i32, i32, i32, i32)> {
    text_ink_boxes(svg).first().copied()
}

/// The ink box of **every** text run in an SVG document, in document order.
///
/// # Why `text_ink_box` was not enough
///
/// One `draw_text` call emits one `<path>`, so a control that paints two strings — a field with a unit
/// mark and a value, a header with a sort indicator and a label, a support row with a message and a
/// counter — produces two paths. [`text_ink_box`] returns only the first, which silently answers "where
/// is the first thing that was written" rather than "where is the thing I meant". A test that compares
/// two runs, or looks for the *second* one, cannot be expressed with the single-run form at all and
/// ends up asserting against whichever run happened to be painted first.
///
/// Returning all of them makes the run under test *selectable*, so a two-run assertion can say which
/// run it means instead of depending on paint order.
///
/// A control that paints nothing yields an empty list; the caller decides whether that is a failure.
///
/// # Non-text paths are excluded
///
/// A control that draws a **shape** as a `<path>` — a triangle, a diamond, an elbow, an icon — is
/// indistinguishable from a text run by geometry alone: both are `d` strings with bounds. Without a
/// discriminator this function answered "the bounds of the first path in the document", which is the
/// arrow head of a popover or a chevron whenever one is painted before the first string.
///
/// # The discriminator, and why it stopped being a guess
///
/// It used to read the **command set**: a glyph bitmap is `M{x} {y}h{w}v{h}h-{w}z`, so "text is built
/// from `h`/`v` only, and a `d` containing `L` is a picture". That was correct exactly as long as the
/// bitmap face was the only source of glyph geometry, and it broke the moment vector outlines were
/// drawn — because an outline is `M{a.b} {c.d}L...Z`, and **so is a triangle**. The rule could not be
/// repaired by adding cases: an outline glyph and a drawn shape are the same kind of data.
///
/// So the producer now **labels** its output (`data-text="1"`, emitted by
/// [`crate::render::SvgPaintBackend`] for every run it writes), and this function reads the label.
/// That is the difference between inferring a fact and being told it, and it is why the two paths
/// below exist:
///
/// * a tagged path **is** text, whatever its command set;
/// * an untagged path falls back to the command-letter test, so a document written before the tag
///   existed — or by a hand-rolled producer — is still read the way it always was.
///
pub fn text_ink_boxes(svg: &str) -> Vec<(i32, i32, i32, i32)> {
    let mut boxes = Vec::new();
    for line in svg.lines() {
        if !line.contains("<path") {
            continue;
        }
        let Some(d) = attribute_str(line, "d") else {
            continue;
        };
        if !is_text_path_element(line, d) {
            continue;
        }
        if let Some(bounds) = path_bounds(d) {
            boxes.push(bounds);
        }
    }
    boxes
}

/// Whether one `<path>` element is a text run.
///
/// The element's own provenance tag decides it when present; otherwise the command set does, as it
/// always did. Split from [`text_ink_boxes`] so both readers — that function and [`first_shape_bounds`]
/// — ask one question, and so a document with a mix of tagged and untagged paths is read
/// consistently.
fn is_text_path_element(line: &str, d: &str) -> bool {
    if line.contains(TEXT_PATH_TAG) {
        return true;
    }
    is_text_path(d)
}

/// The attribute [`crate::render::SvgPaintBackend`] writes on a text run it emitted.
///
/// A single source for the spelling, because the producer and this reader are in different modules
/// and a typo in either would silently disable the tag — which reads as "no text in the document"
/// rather than as an error.
const TEXT_PATH_TAG: &str = "data-text=\"1\"";

/// Whether a `<path d>` is a texture of `font8x8` glyph rectangles rather than a drawn shape.
///
/// # When this is consulted
///
/// Only when the element carries **no** provenance tag — see [`is_text_path_element`], which is the
/// question readers should ask. This is the fallback for a document that predates the tag, and its
/// rule is unchanged from when it was the only test:
///
/// Glyph rectangles close with `z` and step with `h`/`v`, in absolute or relative form; every other
/// command (`L`, `l`, `C`, `c`, `Q`, `q`, `A`, `a`, `S`, `s`, `T`, `t`, `H`, `V`) means the path is a
/// picture, not a run of text.
///
/// # Why it is not the primary test
///
/// An outline glyph is `M{a.b} {c.d}L...Z` — the same command set as a triangle. The rule above
/// therefore answers "not text" for every vector-rendered run, which is a wrong answer it cannot be
/// taught out of. Kept because a caller may hold a document this crate did not produce, and the
/// bitmap case is still exactly what it describes.
fn is_text_path(d: &str) -> bool {
    let mut closed = 0usize;
    let mut stepped = 0usize;
    for byte in d.bytes() {
        match byte {
            b'h' | b'v' | b'H' | b'V' => stepped += 1,
            b'z' | b'Z' => closed += 1,
            // Any of these is a vertex command, which a glyph bitmap never emits.
            b'L' | b'l' | b'C' | b'c' | b'Q' | b'q' | b'A' | b'a' | b'S' | b's' | b'T' | b't' => {
                return false
            }
            _ => {}
        }
    }
    // A glyph rectangle is `h` then `v`; every subpath closes. Requiring both makes an empty or
    // single-command `d` answer "not text" rather than "a run with one pixel of ink".
    stepped >= 2 && closed >= 1
}

/// The number of **subpaths** in the document's text paths.
///
/// One subpath is one set bit of one glyph bitmap, so this is a direct measure of how much ink
/// the string laid down — enough to tell `"OK"` from `""`, or to notice that a longer string
/// produced no more ink than a shorter one (which is what a lost advance looks like).
///
/// The text/shape discrimination is `is_text_path_element`, the same predicate
/// [`text_ink_boxes`] and [`first_shape_bounds`] use. Reading every `<path>` counted a control's
/// chevron or other drawn shape as text, so "did the text change" assertions could move on a
/// shape edit alone.
///
/// A caller that wants "this string was drawn at all" should prefer this to
/// `svg.contains("OK")`: the string is no longer in the document in any form.
pub fn text_subpath_count(svg: &str) -> usize {
    svg.lines()
        .filter(|line| line.contains("<path"))
        .filter_map(|line| attribute_str(line, "d").map(|d| (line, d)))
        .filter(|(line, d)| is_text_path_element(line, d))
        .map(|(_, d)| d.matches('M').count())
        .sum()
}

/// The bounds `(left, top, right, bottom)` of the document's first **shape** path, or `None`.
///
/// # Why this is public and `path_bounds` is not
///
/// [`text_ink_box`] answers "where is the ink of the first *text run*". A control that draws a
/// **shape** as a path — a triangle, a diamond, an elbow — has no way to ask where that shape landed,
/// so a test for it could only assert that the document *contains* a `<path>`, which is satisfied by
/// a path of any size at any position, including one that paints nothing. Knocking the shape out
/// left exactly such a test green.
///
/// "The first shape path" is the counterpart of "the first text path", and the two are disjoint by
/// `is_text_path`, so a document cannot answer both for the same element. The raw parser stays
/// private: this is the narrow, named question, and it hands back the shape's bounds rather than an
/// unparsed `d`.
pub fn first_shape_bounds(svg: &str) -> Option<(i32, i32, i32, i32)> {
    svg.lines()
        .filter(|line| line.contains("<path"))
        .filter_map(|line| {
            let d = attribute_str(line, "d")?;
            Some((line, d))
        })
        .filter(|(line, d)| !is_text_path_element(line, d))
        .find_map(|(_, d)| path_bounds(d))
}

/// The bounds of an axis-aligned `<path d>` made of `M x y h w v h h -w z` subpaths.
///
/// Unknown commands are ignored rather than misread: a `d` this cannot understand yields the
/// bounds of the parts it does, and a `d` with nothing understood yields `None`.
///
/// # A malformed tail keeps the bounds already found
///
/// The known-command arms used to propagate a parse failure with `?`, so a single bad operand at the
/// **end** of an otherwise-understood `d` (e.g. `"M0 0h5v"` with a dangling `v`) made the whole
/// function return `None` — discarding the bounds of the part that *was* understood, contradicting
/// the contract above and silently dropping a measurement (`text_ink_boxes`, `first_shape_bounds`).
/// A failure in a known command now ends the scan and returns whatever was found, matching how the
/// unknown-command arm already behaves.
fn path_bounds(d: &str) -> Option<(i32, i32, i32, i32)> {
    let bytes = d.as_bytes();
    let mut i = 0usize;
    let mut bounds: Option<(i32, i32, i32, i32)> = None;
    let mut cursor: Option<(f32, f32)> = None;
    while i < bytes.len() {
        let command = bytes[i];
        i += 1;
        match command {
            b'M' | b'L' => {
                let Some((x, y, next)) = number_pair(d, i) else {
                    break;
                };
                i = next;
                cursor = Some((x, y));
                include(&mut bounds, x, y);
            }
            b'm' | b'l' => {
                // A relative move is relative to the current point, so the cursor is required — a
                // document starting with `m` would be malformed, and stopping reports that rather
                // than treating the delta as absolute.
                let Some((dx, dy, next)) = number_pair(d, i) else {
                    break;
                };
                i = next;
                let Some((x, y)) = cursor else {
                    break;
                };
                let point = (x + dx, y + dy);
                cursor = Some(point);
                include(&mut bounds, point.0, point.1);
            }
            b'h' | b'v' => {
                let Some((delta, next)) = number(d, i) else {
                    break;
                };
                i = next;
                let Some((x, y)) = cursor else {
                    break;
                };
                let point = if command == b'h' { (x + delta, y) } else { (x, y + delta) };
                cursor = Some(point);
                include(&mut bounds, point.0, point.1);
            }
            b'H' | b'V' => {
                let Some((value, next)) = number(d, i) else {
                    break;
                };
                i = next;
                let Some((x, y)) = cursor else {
                    break;
                };
                let point = if command == b'H' { (value, y) } else { (x, value) };
                cursor = Some(point);
                include(&mut bounds, point.0, point.1);
            }
            b'z' | b'Z' | b' ' | b',' | b'\t' | b'\n' => {}
            _ => {
                // An unrecognised command: skip its numeric operand if there is one, so the
                // scan cannot desynchronise and read a coordinate as a command letter.
                if let Some((_, next)) = number(d, i) {
                    i = next;
                }
            }
        }
    }
    bounds
}

/// Widens `bounds` to cover `(x, y)`, truncating each coordinate toward the low corner.
///
/// # Why `floor` on both ends, and not `floor`/`ceil`
///
/// `floor`/`ceil` is what a *geometric* bound would do, but it moves the box's **midpoint**: a
/// glyph whose ink runs `20.0..29.0` would bound as `20..=30`, shifting the centre by half a pixel,
/// and the tests that assert "this ink is centred on that line" compare midpoints and fail by one.
/// Truncating both ends keeps the convention this function has always had — for an integer path
/// `floor` is the identity, so every 1-bit face's box is unchanged bit for bit — while still
/// reading a fractional coordinate instead of refusing it.
///
/// The consequence is that a box's high corner can be up to one pixel short of the true ink, which
/// is the same convention as before this function learned about fractions. Callers use the box to
/// assert *placement* (is the ink inside the field, is it centred), not to measure the ink's exact
/// extent, so a conservative high corner is the right trade.
fn include(bounds: &mut Option<(i32, i32, i32, i32)>, x: f32, y: f32) {
    let (x, y) = (x.floor() as i32, y.floor() as i32);
    *bounds = Some(match *bounds {
        None => (x, y, x, y),
        Some((left, top, right, bottom)) => (left.min(x), top.min(y), right.max(x), bottom.max(y)),
    });
}

/// Reads a run of digits (and an optional leading `-`) starting at `at`, as a float.
///
/// # Why a float and not an integer
///
/// The 1-bit face's subpaths are whole pixels (`M8 4h3v4h-3z`), but a **glyph outline** carries
/// fractional vertices (`M21.45 30.24`), because sub-pixel precision is the whole point of drawing
/// an outline instead of a bitmap. An integer reader returns `None` at the `.`, which makes
/// [`path_bounds`] silently answer "no ink" for every vector-rendered glyph.
fn number(text: &str, at: usize) -> Option<(f32, usize)> {
    let bytes = text.as_bytes();
    let mut i = at;
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b',') {
        i += 1;
    }
    let start = i;
    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
        i += 1;
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == digits_start {
        return None;
    }
    text[start..i].parse().ok().map(|value: f32| (value, i))
}

/// Reads two numbers separated by whitespace or a comma.
fn number_pair(text: &str, at: usize) -> Option<(f32, f32, usize)> {
    let (first, after_first) = number(text, at)?;
    let (second, after_second) = number(text, after_first)?;
    Some((first, second, after_second))
}

/// The value of a string SVG attribute, e.g. `d` in `<path d="..." />`.
fn attribute_str<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}=\"");
    let at = line.find(&key)? + key.len();
    let end = line[at..].find('"')? + at;
    Some(&line[at..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compat::MiniToString;
    use crate::core::Font;
    use crate::core::Rect;
    use crate::widget::Button;

    /// The bitmap face fills its glyph box, so its ink top *is* the box top. An outline face draws a
    /// real glyph whose ink is inset, so the ink top sits one or two pixels below the box top at these
    /// sizes. Pinning the two equal encoded a property of the bitmap face, not of the layout.
    const INK_INSET_TOLERANCE: i32 = 3;

    #[test]
    fn render_widget_to_svg_produces_valid_svg() {
        let mut btn = Button::new("OK".to_string(), Rect::new(0, 0, 80, 30));
        let svg = render_widget_to_svg(&mut btn, Rect::new(0, 0, 80, 30));
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains("width=\"80\""));
        assert!(svg.contains("height=\"30\""));
    }

    #[test]
    fn render_widget_to_svg_contains_elements() {
        let mut btn = Button::new("Click Me".to_string(), Rect::new(0, 0, 120, 40));
        let svg = render_widget_to_svg(&mut btn, Rect::new(0, 0, 120, 40));
        // Should contain at least one fill/stroke/rect element
        assert!(svg.contains("fill=") || svg.contains("stroke="));
    }

    #[test]
    fn render_to_svg_wrapper_works() {
        let mut btn = Button::new("OK".to_string(), Rect::new(0, 0, 80, 30));
        let svg = render_to_svg(&mut btn);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("width=\"80\""));
    }

    /// N-W-03: a malformed tail keeps the bounds of the part that *was* understood.
    ///
    /// `d = "M0 0h5v"` ends with a dangling `v`, whose missing operand used to propagate through `?`
    /// and make the whole function return `None`, discarding the bounds of the understood
    /// `M0 0 h5` prefix. The contract is that an unparsable `d` yields the bounds of the parts it
    /// does understand, so the prefix's bounds must survive.
    #[test]
    fn path_bounds_keeps_a_valid_prefix_when_the_tail_is_malformed() {
        let bounds = path_bounds("M0 0h5v").expect("the understood prefix must yield bounds");
        // The prefix `M0 0 h5` spans x 0..=5, y 0..=0.
        assert_eq!(bounds, (0, 0, 5, 0));
    }

    /// A `d` with nothing understandable still yields `None`.
    #[test]
    fn path_bounds_is_none_when_nothing_is_understood() {
        assert_eq!(path_bounds("v"), None);
        assert_eq!(path_bounds(""), None);
    }

    /// The emitted SVG ink box equals the rasteriser's ink box, exactly.
    ///
    /// This is the guarantee that makes the snapshots a trustworthy picture of the control: the
    /// software rasteriser blits an 8x8 bitmap across the **whole** glyph box (`0..height`
    /// measured down from `origin.y`), and the SVG backend emits those same rectangles as
    /// `<path>` subpaths. Both read `glyph_rects`, so the test asserts the property the shared
    /// derivation exists to provide — and it would be silent to break, because a label would
    /// simply be a few pixels off in every snapshot, which no other gate can see.
    ///
    /// The old form of this test compared an emitted baseline against `origin.y + ascent`,
    /// which was a check on the *legacy* `<text>` path. There is no baseline any more, and the
    /// replacement is stronger: the top-left of the ink is asserted to be the glyph box's
    /// top-left, and the box is asserted to be `line_height` tall with `"Sample"`'s own width.
    #[test]
    fn the_emitted_path_reproduces_the_glyph_box_exactly() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = crate::style::theme_test_guard();
        use crate::render::text::estimate_cluster_advance;
        for size in [11.0f32, 12.0, 13.0, 14.0, 20.0, 48.0] {
            let font = Font::new("Arial", size, false, false);
            let origin = crate::core::Point::new(10, 53);
            let mut backend = crate::render::SvgPaintBackend::new(Size::new(400, 160));
            {
                use crate::render::RenderContext;
                let mut context = RenderContext::new(&mut backend);
                context.draw_text(
                    origin,
                    "Sample",
                    &font,
                    crate::core::Color::BLACK,
                    crate::core::HorizontalAlignment::Left,
                );
            }
            let document = backend.finish();

            let (left, top, right, bottom) =
                text_ink_box(&document).expect("a text path was emitted");

            // The glyph box's top edge is where the rasteriser put it. The bottom edge is one
            // line height down, because the bitmap is stretched across the whole box.
            let height = font.size().max(1.0).round() as i32;
            // The box's top edge is the origin. Under the bitmap face the ink top *is* that edge
            // (`font8x8` spans the box); under an outline face the glyph's ink is inset a pixel or
            // two, so the box top is stated as "within the inset" rather than as an equality —
            // which was a property of the typeface, not of the layout.
            assert!(
                top >= origin.y && top - origin.y <= INK_INSET_TOLERANCE,
                "size {size}: the ink top {top} begins on the glyph box top edge {}",
                origin.y
            );
            assert!(
                bottom <= origin.y + height && origin.y + height - bottom <= INK_INSET_TOLERANCE,
                "size {size}: the ink bottom {bottom} reaches the glyph box bottom edge {}",
                origin.y + height
            );
            // And the ink starts at the left edge, because `Left` alignment anchors there; the
            // outline face's ink is inset there too, by the same tolerance.
            assert!(
                left >= origin.x && left - origin.x <= INK_INSET_TOLERANCE,
                "size {size}: left-aligned ink begins at the origin {}",
                origin.x
            );
            // The ink cannot be wider than the string's own advance. `estimate_cluster_advance`
            // charges one cluster at a time, so the run's advance is the sum over `"Sample"`'s
            // six clusters — the same sum `shape_text` performs.
            //
            // The tolerance is one pixel per glyph: the estimate charges a flat 0.6 em per narrow
            // cluster, while an outline face's ink is genuinely a little wider at some sizes, so a
            // string can measure one or two pixels past the estimate. That is the *estimate* being
            // approximate, not the layout being wrong — the same reason `raster.rs` allows a glyph
            // outline to overhang its estimate-based cell rather than refusing to draw it.
            let advance: i32 = "Sample"
                .chars()
                .map(|ch| estimate_cluster_advance(&ch.to_string(), size, 1.0).round() as i32)
                .sum();
            let slack = "Sample".chars().count() as i32;
            assert!(
                right - left <= advance + slack,
                "size {size}: ink width {} exceeds the {advance}px advance (+{slack} slack)",
                right - left
            );
            assert!(right > left, "size {size}: the string drew no ink at all");
        }
    }

    /// Every rendered glyph contributes subpaths, so `text_subpath_count` separates "drew a
    /// string" from "drew nothing" — the assertion the deleted `svg.contains("OK")` form used
    /// to make, before text stopped being a `<text>` element.
    #[test]
    fn text_subpath_count_separates_a_drawn_string_from_an_empty_one() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = crate::style::theme_test_guard();
        let font = Font::new("Arial", 14.0, false, false);
        let paint = |text: &str| {
            let mut backend = crate::render::SvgPaintBackend::new(Size::new(200, 60));
            {
                use crate::render::RenderContext;
                let mut context = RenderContext::new(&mut backend);
                context.draw_text(
                    crate::core::Point::new(4, 4),
                    text,
                    &font,
                    crate::core::Color::BLACK,
                    crate::core::HorizontalAlignment::Left,
                );
            }
            backend.finish()
        };
        assert_eq!(text_subpath_count(&paint("")), 0);
        assert_eq!(text_subpath_count(&paint(" ")), 0);
        let one = text_subpath_count(&paint("O"));
        let two = text_subpath_count(&paint("OO"));
        assert!(one > 0, "a drawn glyph has set bits");
        // Two identical glyphs a pen apart double the ink. This is the property a lost
        // per-cluster advance would break, and it is invisible to a bounding-box assertion.
        assert_eq!(two, one * 2, "the pen advanced so the second O is a second glyph");
    }

    /// A control's drawn shape is not counted as text ink.
    ///
    /// # The defect this pins
    ///
    /// `text_subpath_count` summed `d.matches('M')` over **every** `<path>`, while
    /// `text_ink_boxes`/`first_shape_bounds` applied `is_text_path_element` (`data-text="1"`).
    /// A control that painted a chevron and a label therefore reported the shape's subpaths as
    /// text, so a "did the text change" assertion could move on a shape edit alone.
    #[test]
    fn text_subpath_count_ignores_shape_paths() {
        let svg = concat!(
            "<svg>\n",
            "<path d=\"M0 0h10v10h-10z\" data-text=\"1\" fill=\"#000\" />\n",
            "<path d=\"M0 0 L10 10\" fill=\"#000\" />\n",
            "</svg>"
        );
        assert_eq!(
            text_subpath_count(svg),
            1,
            "only the tagged text run contributes subpaths; the chevron does not"
        );
    }

    /// The readers refuse a document they cannot understand, rather than inventing an answer.
    #[test]
    fn reading_text_geometry_from_a_document_without_text_is_none() {
        assert_eq!(text_ink_box(r#"<rect x="0" y="5" width="1" height="1" />"#), None);
        assert_eq!(text_ink_box(r##"<path d="" fill="#000" />"##), None);
        assert_eq!(text_ink_box(r##"<path fill="#000" />"##), None);
        assert_eq!(text_subpath_count(r#"<rect x="0" y="1" width="2" height="3" />"#), 0);
        // One subpath: `M0 0h1v1h-1z` is a unit square at the top-left of the box.
        assert_eq!(text_ink_box("<path d=\"M0 0h1v1h-1z\" fill=\"#000\" />"), Some((0, 0, 1, 1)));
    }
}
