#[cfg(not(target_arch = "wasm32"))]
use criterion::{criterion_group, criterion_main, Criterion};
#[cfg(not(feature = "mini"))]
#[cfg(not(target_arch = "wasm32"))]
use std::hint::black_box;

#[cfg(not(target_arch = "wasm32"))]
use rust_widgets::core::*;
#[cfg(not(target_arch = "wasm32"))]
use rust_widgets::render::*;

#[cfg(not(target_arch = "wasm32"))]
fn bench_fill_pixels(c: &mut Criterion) {
    let mut pixels = vec![0u8; 1920 * 1080 * 4];
    let color = Color::rgba(128, 64, 32, 255);
    c.bench_function("fill_pixels 1080p", |b| b.iter(|| fill_pixels(&mut pixels, color)));
}

#[cfg(not(target_arch = "wasm32"))]
fn bench_blend_pixel(c: &mut Criterion) {
    let mut pixels = vec![0u8; 1920 * 1080 * 4];
    let color = Color::rgba(128, 64, 32, 128);
    c.bench_function("blend_pixel 1080p", |b| {
        b.iter(|| blend_pixel(&mut pixels, 1920, 100, 100, color, 0.5))
    });
}

/// Measures a full self-drawn frame.
///
/// This is one of the two paths `docs/plans/TODO.md` names as performance-critical
/// and that previously had no baseline. `render_frame` is what every visible control
/// goes through on each repaint, and the R-3 frame-buffer reuse (BLUE15 §10.4) exists
/// to keep its per-frame allocation flat — measuring it is what makes a regression in
/// that property observable rather than a matter of opinion.
///
/// 400x300 rather than 1080p: the cost under test is per-widget setup plus the
/// frame-buffer exercise, not raw pixel throughput (`fill_pixels` covers that), and
/// the smaller surface keeps the benchmark usable in a routine run.
///
/// Registration happens inside the loop because `render_frame` only accepts a
/// registered id; that setup is a small, fixed part of each iteration and is the same
/// order of work a real mount does.
///
/// Gated on the same condition as `widget::runtime` itself: the alloc-frugal profile
/// compiles the runtime out, so a build that enables every feature *and* `mini` (the
/// `--all-features` shape) has no path here to measure.
#[cfg(not(feature = "mini"))]
#[cfg(not(target_arch = "wasm32"))]
fn bench_render_frame(c: &mut Criterion) {
    use rust_widgets::widget::{runtime, Button, Widget};

    let geometry = Rect::new(0, 0, 400, 300);
    let clear = Color::rgba(0, 0, 0, 0);

    c.bench_function("render_frame 400x300", |b| {
        b.iter(|| {
            let widget: Box<dyn Widget> = Box::new(Button::new("ok".into(), geometry));
            let Some(id) = runtime::register(widget) else {
                panic!("the runtime must accept a widget");
            };
            let frame =
                runtime::render_frame(id, Size::new(geometry.width, geometry.height), clear);
            debug_assert!(frame.is_some(), "a Button must paint a frame");
            runtime::unregister(id);
        })
    });
}

/// Measures pointer hit-testing through a small widget tree.
///
/// The other path named in the TODO. The tree is built outside the timed loop so the
/// measurement is the traversal, not the construction. Gated like `bench_render_frame`.
#[cfg(not(feature = "mini"))]
#[cfg(not(target_arch = "wasm32"))]
fn bench_dispatch_pointer_event(c: &mut Criterion) {
    use rust_widgets::core::Point;
    use rust_widgets::event::Event;
    use rust_widgets::widget::base_widgets::label::Label;
    use rust_widgets::widget::container_widgets::groupbox::GroupBox;
    use rust_widgets::widget::runtime;
    // `add_child` lives on the `Widget` trait, so the trait must be in scope for the
    // method to resolve.
    use rust_widgets::widget::Widget;

    // Built the way `runtime`'s own tests do: children are registered, added to the
    // container by id, and the container is registered last.
    let mut parent = GroupBox::new(Rect::new(0, 0, 400, 300));
    let mut child_ids = Vec::new();
    for index in 0..8 {
        // Overlapping children stepping by 10px, so the probe point below falls
        // inside several of them and the walk cannot early-out at the root.
        let offsets: i32 = index * 10;
        let child = Label::new(format!("c{index}"), Rect::new(offsets, offsets, 60, 40));
        let Some(id) = runtime::register(Box::new(child)) else {
            panic!("the runtime must accept a child widget");
        };
        parent.add_child(id);
        child_ids.push(id);
    }
    let Some(root_id) = runtime::register(Box::new(parent)) else {
        panic!("the runtime must accept the root widget");
    };

    // Inside the last child and several earlier ones, so the traversal is exercised.
    let probe_point = Point::new(75, 45);
    let probe = Event::MouseMove { pos: probe_point };

    c.bench_function("dispatch_pointer_event 9-widget tree", |b| {
        b.iter(|| {
            let delivered = runtime::dispatch_pointer_event(root_id, &probe, probe_point);
            debug_assert!(delivered, "the probe point must reach a widget");
        })
    });

    for id in child_ids {
        runtime::unregister(id);
    }
    runtime::unregister(root_id);
}

/// Measures a **window tree** frame, which is the path a real window repaint uses.
///
/// # Why this is not `render_frame`
///
/// `render_frame` paints one control into its own box. Every desktop window paints its
/// child list through `render_frame_tree`, so that is where the per-node registry work
/// and the final frame copy actually happen. The traversal now reads visibility and the
/// child list in the same registry loan as the draw (three loans per node became one)
/// and moves the finished buffer out instead of copying it; this benchmark makes both
/// properties measurable rather than a claim in a commit message.
///
/// Two sizes: a small dialog-like tree and a tree large enough that per-node overhead
/// dominates the pixels.
#[cfg(not(feature = "mini"))]
#[cfg(not(target_arch = "wasm32"))]
fn bench_render_frame_tree(c: &mut Criterion) {
    use rust_widgets::widget::base_widgets::button::Button;
    use rust_widgets::widget::container_widgets::groupbox::GroupBox;
    use rust_widgets::widget::runtime;
    use rust_widgets::widget::Widget;

    let surface = Size::new(1280, 800);
    let clear = Color::WHITE;

    for (count, label) in [(9_usize, "9-widget tree"), (100, "100-widget tree")] {
        let mut root = GroupBox::new(Rect::new(0, 0, surface.width, surface.height));
        let mut children = Vec::new();
        for index in 0..count {
            let column = (index % 10) as i32;
            let row = (index / 10) as i32;
            let geometry = Rect::new(column * 120, row * 40, 110, 30);
            let Some(id) = runtime::register(Box::new(Button::new(format!("b{index}"), geometry)))
            else {
                panic!("the runtime must accept a child widget");
            };
            root.add_child(id);
            children.push(id);
        }
        let Some(root_id) = runtime::register(Box::new(root)) else {
            panic!("the runtime must accept the root widget");
        };

        c.bench_function(&format!("render_frame_tree 1280x800 {label}"), |b| {
            b.iter(|| {
                let frame = runtime::render_frame_tree(root_id, surface, clear);
                debug_assert!(frame.is_some(), "a window tree must paint a frame");
                black_box(frame);
            })
        });

        for id in children {
            runtime::unregister(id);
        }
        runtime::unregister(root_id);
    }
}

/// Measures the **incremental** frame path: one damaged rectangle on an otherwise still window.
///
/// This is the frame an animating control on a `RepaintMode::Dirty` surface actually costs. It is
/// the path `enable_damage_tracking_if_useful` chooses adaptively, and until now it had no baseline
/// of its own — the full-frame benchmarks could only show that damage *tracking* exists, not that
/// repainting one control's box is cheaper than repainting the window.
///
/// One small rectangle is damaged per iteration. A clean frame is deliberately not measured: with
/// no damage `render_frame_cached` returns the cached allocation, which is correct but would
/// benchmark an `Rc` clone rather than a frame.
#[cfg(not(feature = "mini"))]
#[cfg(not(target_arch = "wasm32"))]
fn bench_render_frame_dirty(c: &mut Criterion) {
    use rust_widgets::widget::base_widgets::button::Button;
    use rust_widgets::widget::container_widgets::groupbox::GroupBox;
    use rust_widgets::widget::runtime::{self, RepaintMode};
    use rust_widgets::widget::Widget;

    let surface = Size::new(1280, 800);
    let clear = Color::WHITE;

    let mut root = GroupBox::new(Rect::new(0, 0, surface.width, surface.height));
    let mut children = Vec::new();
    for index in 0..100_usize {
        let column = (index % 10) as i32;
        let row = (index / 10) as i32;
        let geometry = Rect::new(column * 120, row * 40, 110, 30);
        let Some(id) = runtime::register(Box::new(Button::new(format!("b{index}"), geometry)))
        else {
            panic!("the runtime must accept a child widget");
        };
        root.add_child(id);
        children.push(id);
    }
    let Some(root_id) = runtime::register(Box::new(root)) else {
        panic!("the runtime must accept the root widget");
    };

    // Warm the cached frame and seed the damage tracker, then measure one control's box.
    let damage = Rect::new(120, 40, 110, 30);
    assert!(runtime::set_repaint_mode(root_id, RepaintMode::Dirty));
    runtime::request_repaint_rect(root_id, damage);
    let warm = runtime::render_frame_cached_shared(root_id, surface, clear);
    debug_assert!(warm.is_some(), "the tree must paint a frame");

    c.bench_function("render_frame_cached 1280x800 one damaged control", |b| {
        b.iter(|| {
            runtime::request_repaint_rect(root_id, damage);
            let frame = runtime::render_frame_cached_shared(root_id, surface, clear);
            debug_assert!(frame.is_some(), "a damaged frame must still produce pixels");
            black_box(frame);
        })
    });

    for id in children {
        runtime::unregister(id);
    }
    runtime::unregister(root_id);
}

/// Measures the **worst case of a resize**: a 1280x800 window tree with the whole surface
/// damaged, so neither the tree-frame cache nor a per-widget layer can serve the paint (DM4-5).
///
/// The existing 1280x800 bench damages one 110x30 control, which measures the incremental path;
/// the only full-frame bench was 400x300. An interactive resize produces the third shape — every
/// tick a new size, so every cached layer is invalid and the whole tree is rasterised — and that is
/// what this measures. The fixture is the same 100-widget tree so the two numbers are comparable.
#[cfg(not(feature = "mini"))]
#[cfg(not(target_arch = "wasm32"))]
fn bench_render_frame_full(c: &mut Criterion) {
    use rust_widgets::widget::base_widgets::button::Button;
    use rust_widgets::widget::container_widgets::groupbox::GroupBox;
    use rust_widgets::widget::runtime::{self, RepaintMode};
    use rust_widgets::widget::Widget;

    let surface = Size::new(1280, 800);
    let clear = Color::WHITE;
    let whole = Rect::new(0, 0, surface.width, surface.height);

    let mut root = GroupBox::new(whole);
    let mut children = Vec::new();
    for index in 0..100_usize {
        let column = (index % 10) as i32;
        let row = (index / 10) as i32;
        let geometry = Rect::new(column * 120, row * 40, 110, 30);
        let Some(id) = runtime::register(Box::new(Button::new(format!("b{index}"), geometry)))
        else {
            panic!("the runtime must accept a child widget");
        };
        root.add_child(id);
        children.push(id);
    }
    let Some(root_id) = runtime::register(Box::new(root)) else {
        panic!("the runtime must accept the root widget");
    };

    assert!(runtime::set_repaint_mode(root_id, RepaintMode::Dirty));
    runtime::request_repaint_rect(root_id, whole);
    let warm = runtime::render_frame_cached_shared(root_id, surface, clear);
    debug_assert!(warm.is_some(), "the tree must paint a frame");

    c.bench_function("render_frame_1280x800_full", |b| {
        b.iter(|| {
            // Damage the whole client area, which is what a new client size does: every cached
            // layer's bounds are stale, so the frame is rasterised in full.
            runtime::request_repaint_rect(root_id, whole);
            let frame = runtime::render_frame_cached_shared(root_id, surface, clear);
            debug_assert!(frame.is_some(), "a fully damaged frame must still produce pixels");
            black_box(frame);
        })
    });

    for id in children {
        runtime::unregister(id);
    }
    runtime::unregister(root_id);
}

/// Measures one **pointer-drag frame** of the code editor.
///
/// This is the interactive shape the issue's runtime-sampling item names: a press, a
/// motion and a repaint per drag tick, with wrapping and occurrence highlighting on a
/// 200-line source. The benchmark reports frame time, so a regression in the drag path
/// (line cloning, per-row measurement, match rescanning) is observable.
#[cfg(all(not(feature = "mini"), feature = "code-editor"))]
#[cfg(not(target_arch = "wasm32"))]
fn bench_code_editor_pointer_drag(c: &mut Criterion) {
    use rust_widgets::core::Point;
    use rust_widgets::event::Event;
    use rust_widgets::widget::runtime;
    use rust_widgets::widget::special_widgets::code_editor::{CodeEditor, CodeEditorConfig};

    let surface = Size::new(800, 600);
    let mut source = String::new();
    for line in 0..200 {
        source.push_str(&format!("let value_{line} = compute({line}, \"alpha alpha\");\n"));
    }
    let mut editor = CodeEditor::with_config(
        Rect::new(0, 0, surface.width, surface.height),
        CodeEditorConfig::new().word_wrap(true),
    )
    .expect("valid editor configuration");
    editor.set_text(source);
    editor.set_search_query("alpha");

    let Some(id) = runtime::register(Box::new(editor)) else {
        panic!("the runtime must accept the editor");
    };

    // Warm the row layouts and the frame cache before sampling.
    runtime::render_frame(id, surface, Color::WHITE);
    runtime::dispatch_pointer_event(
        id,
        &Event::MousePress { pos: Point::new(120, 120), button: 1, modifiers: 0 },
        Point::new(120, 120),
    );
    runtime::render_frame(id, surface, Color::WHITE);

    c.bench_function("code_editor_pointer_drag 800x600 200_lines", |b| {
        b.iter(|| {
            runtime::dispatch_pointer_event(
                id,
                &Event::MouseMove { pos: Point::new(480, 360) },
                Point::new(480, 360),
            );
            let frame = runtime::render_frame(id, surface, Color::WHITE);
            debug_assert!(frame.is_some(), "a drag frame must paint");
            black_box(frame);
        })
    });

    runtime::unregister(id);
}

// The two runtime benchmarks are compiled only where `widget::runtime` exists: the
// alloc-frugal profile (`mini`) compiles the widget runtime out, and a benchmark cannot
// measure a path that is not there. The editor bench additionally needs `code-editor`,
// because the control it measures is compiled only with that feature (BLUE31 §1.5).
// Grouping them separately keeps the pixel-level benchmarks running in every profile,
// including `mini`.
#[cfg(not(target_arch = "wasm32"))]
criterion_group!(pixel_benches, bench_fill_pixels, bench_blend_pixel);

#[cfg(all(not(feature = "mini"), full_widgets, feature = "image"))]
/// Measures the draw frame of four families whose hot paths had no baseline (W7-29).
///
/// The existing runtime benches are all `Button`/`Label`. The caches the earlier rounds added
/// (soft-wrap rows, an open combo list, image resampling, numeral/clock animation) had no
/// periodic measurement, so a regression there could only be found by reading code. Each case
/// here constructs its control once, outside the timed loop, and repaints the same widget —
/// which is the frame an animation or a hover actually asks for.
#[cfg(all(not(feature = "mini"), full_widgets, feature = "image"))]
#[cfg(not(target_arch = "wasm32"))]
fn bench_draw_hot_paths(c: &mut Criterion) {
    use rust_widgets::image::{Image, ImageData};
    use rust_widgets::widget::display_widgets::clock::Clock;
    use rust_widgets::widget::input_widgets::textarea::TextArea;
    use rust_widgets::widget::runtime;
    use rust_widgets::widget::{ComboBox, ImageView, LCDNumber, Widget};

    fn bench_frame(c: &mut Criterion, name: &str, widget: Box<dyn Widget>, size: Size) {
        let clear = Color::rgba(0, 0, 0, 0);
        let Some(id) = runtime::register(widget) else {
            panic!("the runtime must accept a widget");
        };
        c.bench_function(name, |b| {
            b.iter(|| {
                let frame = runtime::render_frame(id, size, clear);
                debug_assert!(frame.is_some(), "the control must paint a frame");
                black_box(frame);
            })
        });
        runtime::unregister(id);
    }

    // A long document with soft wrap: the paragraph wrap cache is the path under test.
    let document: String = (0..120)
        .map(|line| format!("line {line}: the quick brown fox jumps over the lazy dog\n"))
        .collect();
    let mut textarea = TextArea::new(document, Rect::new(0, 0, 480, 320));
    textarea.set_soft_wrap(true);
    bench_frame(
        c,
        "draw_frame TextArea 120-line soft wrap",
        Box::new(textarea),
        Size::new(480, 320),
    );

    // An open list: the suggestion-popup window and its row cache are the path under test.
    let mut combo = ComboBox::new(Rect::new(0, 0, 240, 200));
    combo.set_items((0..40).map(|index| format!("Item {index}")).collect());
    combo.set_open(true);
    bench_frame(c, "draw_frame ComboBox 40-item open list", Box::new(combo), Size::new(240, 200));

    // A large source resampled into a small box: the resample cache is the path under test.
    let (width, height) = (320u32, 240u32);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&[(x % 256) as u8, (y % 256) as u8, 128, 255]);
        }
    }
    let image = Image::from_raw(ImageData::Rgba8(pixels), width, height);
    let mut view = ImageView::new(image, Rect::new(0, 0, 240, 120));
    view.set_aspect(rust_widgets::widget::display_widgets::image_view::ImageAspect::Fit);
    bench_frame(c, "draw_frame ImageView 320x240 Fit", Box::new(view), Size::new(240, 120));

    // The numeral/clock chrome: one animated family member, repainted as its digits change.
    let mut clock = Clock::new(Rect::new(0, 0, 200, 80));
    clock.set_time(12, 34, 56);
    bench_frame(c, "draw_frame Clock 200x80", Box::new(clock), Size::new(200, 80));

    let mut digits = LCDNumber::new(Rect::new(0, 0, 160, 64));
    digits.set_value(1234.0);
    bench_frame(c, "draw_frame LCDNumber 160x64", Box::new(digits), Size::new(160, 64));
}

/// A no-op stand-in for the profiles that do not compile the controls `bench_draw_hot_paths`
/// draws (a sized profile has no `image` control set). Keeping the name lets the shared
/// `runtime_benches` group list it without a second macro invocation per profile.
#[cfg(all(
    not(target_arch = "wasm32"),
    not(feature = "mini"),
    not(all(full_widgets, feature = "image"))
))]
fn bench_draw_hot_paths(_c: &mut Criterion) {}

#[cfg(all(not(feature = "mini"), not(target_arch = "wasm32")))]
criterion_group!(
    runtime_benches,
    bench_render_frame,
    bench_render_frame_tree,
    bench_render_frame_dirty,
    bench_render_frame_full,
    bench_dispatch_pointer_event,
    bench_draw_hot_paths
);

#[cfg(all(not(feature = "mini"), feature = "code-editor"))]
#[cfg(not(target_arch = "wasm32"))]
criterion_group!(editor_benches, bench_code_editor_pointer_drag);

#[cfg(all(not(feature = "mini"), feature = "code-editor"))]
#[cfg(not(target_arch = "wasm32"))]
criterion_main!(pixel_benches, runtime_benches, editor_benches);
#[cfg(all(not(feature = "mini"), not(feature = "code-editor")))]
#[cfg(not(target_arch = "wasm32"))]
criterion_main!(pixel_benches, runtime_benches);
#[cfg(feature = "mini")]
#[cfg(not(target_arch = "wasm32"))]
criterion_main!(pixel_benches);

/// The fallback entry point for configurations where `criterion_main!` above is
/// compiled out.
///
/// `criterion` is a host-only dev-dependency (it cannot build for wasm32) — but the
/// bench *target* exists in every configuration, and a bench target must have a
/// `main`. Gating the whole file with a crate-level `#![cfg]` removed the
/// `criterion_main!`-generated `main` along with everything else, which made
/// `cargo check --all-targets --target wasm32-unknown-unknown` fail with E0601
/// ("main function not found in crate `render_bench`"). This module body is empty on
/// purpose: a benchmark that cannot run has nothing to do.
#[cfg(target_arch = "wasm32")]
fn main() {}
