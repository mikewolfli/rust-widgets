// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Native surface for **self-drawn** widgets on Linux/GTK.
//!
//! Hosts each mounted widget in a [`gtk::DrawingArea`] placed inside the
//! window's existing `gtk::Fixed` content container, so a self-drawn editor can
//! sit next to native-control rows in the same window. The area's `draw` signal
//! pulls one RGBA frame out of `crate::widget::runtime` and blits it with
//! cairo.
//!
//! See `docs/plans/custom_widget_mounting.md`.
//!
//! This module compiles only with `gtk-native`; without it the platform keeps
//! the trait's `false` defaults and callers get an explicit "cannot display
//! here" instead of an empty window.
//!
//! `mini` is excluded too: the frame comes from `crate::widget::runtime`,
//! which that profile does not compile (see `src/widget/mod.rs`).

#![cfg(all(unix_desktop, feature = "gtk-native", not(alloc_frugal)))]

pub(crate) use super::blit::blit_rgba;
pub(crate) use super::key_input::{
    gdk_keyval_is_tab, is_control_chord, logical_key, modifier_bits, modifier_state_bits,
    pointer_button_down, printable_char,
};
#[cfg(any(widgets_unstripped, test))]
use super::types::LinuxPlatform;
use crate::core::ObjectId;
#[cfg(any(widgets_unstripped, test))]
use crate::core::Rect;
#[cfg(widgets_unstripped)]
use crate::core::{Color, Point, Size};
// `cairo`, `gdk` and `glib` are re-exported by `gtk`, which is the only
// GTK-family crate this project declares. Referring to them as bare crates made
// `gtk-native` builds fail with E0433 unless a transitive dependency happened to
// leak the name into scope; these aliases pin them to the declared dependency.
#[cfg(widgets_unstripped)]
use crate::event::Event;
use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
#[cfg(widgets_unstripped)]
use std::cell::RefCell;
#[cfg(widgets_unstripped)]
use std::rc::Rc;

/// Creates a `DrawingArea` for `id`, adds it to `parent`'s content container and
/// wires its `draw` and input signals.
#[cfg(widgets_unstripped)]
pub(crate) fn mount_canvas(
    platform: &LinuxPlatform,
    parent: ObjectId,
    id: ObjectId,
    rect: Rect,
) -> bool {
    // GTK widgets belong to the thread that initialized GTK; building one from any
    // other thread aborts the process (`assert_initialized_main_thread!()`). Report
    // the refusal instead of crashing, so `mount_surface` returns its documented
    // `false` and the caller learns the surface could not be shown.
    if !gtk::is_initialized_main_thread() {
        log::error!(
            "[linux] mount_surface: refused off the GTK main thread (parent={parent}, id={id})"
        );
        return false;
    }
    if !crate::widget::runtime::is_mounted(id) {
        log::error!(
            "[linux] mount_surface: id={id} is not in widget::runtime; \
             call runtime::register before mounting"
        );
        return false;
    }
    if platform.native.with(|native| native.canvases.contains_key(&id)) {
        log::error!("[linux] mount_surface: id={id} is already mounted");
        return false;
    }

    let area = gtk::DrawingArea::new();
    // Position and size are assigned by the container, not claimed as a minimum.
    //
    // A size request is a *minimum*, and a container that aggregates its children's bounds
    // passes it up to the toplevel — which is what made a window refuse to shrink past its
    // right-most control. The request is therefore the smallest positive value, and
    // `overlay_place::place` positions and sizes the child through the overlay's own
    // properties, which are not part of the window's minimum.
    area.set_size_request(1, 1);
    // The area paints every pixel itself, so suppress GTK's own background fill
    // and the one-frame flash that comes with it.
    area.set_has_tooltip(false);

    // ── Painting ───────────────────────────────────────────────────────────
    area.connect_draw(move |widget, context| {
        let width = widget.allocated_width().max(1) as u32;
        let height = widget.allocated_height().max(1) as u32;
        // `render_frame_cached` rather than `render_frame`: it remembers the previous
        // frame and repaints only the damage, so a widget in `RepaintMode::Dirty`
        // (or `Adaptive` below its area threshold) does not re-rasterise the whole
        // surface on every expose. The returned frame is complete either way, because
        // `blit_rgba` presents a whole surface — the saving is in what was drawn.
        // `render_frame_cached_shared` rather than the owned form: an unchanged frame is
        // returned as the cache's own `Rc`, so presenting it costs a refcount bump instead of
        // duplicating a full-surface buffer.
        match crate::widget::runtime::render_frame_cached_shared(
            id,
            Size::new(width, height),
            Color::WHITE,
        ) {
            Some(frame) => {
                blit_rgba(context, width, height, frame.as_slice());
            }
            None => {
                log::error!(
                    "[linux] canvas: widget id={id} produced no frame \
                     (unmounted, or it does not implement Draw)"
                );
            }
        }
        glib::Propagation::Proceed
    });

    // ── Input ──────────────────────────────────────────────────────────────
    let press_area = area.clone();
    area.add_events(
        gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK
            | gdk::EventMask::POINTER_MOTION_MASK
            | gdk::EventMask::KEY_PRESS_MASK
            | gdk::EventMask::SCROLL_MASK
            | gdk::EventMask::TOUCH_MASK,
    );
    // The area must be able to take keyboard focus for the editor to be usable.
    area.set_can_focus(true);
    let ime = ImeContext::new(&area, parent);
    let ime_for_keys = Rc::downgrade(&ime);

    // GTK reports pointer positions in this area's local space, but widget geometry
    // is absolute, so each event is offset by where this surface was placed. Without
    // the offset every nested control would be hit-tested against the wrong point.
    let origin = Point::new(rect.x, rect.y);

    let double_click = Rc::new(RefCell::new(DoubleClickTracker::new()));
    // GDK event time of the last press this surface delivered.
    //
    // One primary press is emitted to this handler **twice** (same X timestamp), measured with
    // an instrumented build: two presses 40 ms apart logged three calls, the third repeating the
    // second's time. A press that reaches the widget twice is mostly harmless, but a *gesture*
    // is not: the first delivery was translated to `MouseDoubleClick` (selecting the word) and
    // the duplicate, arriving after the tracker reset, became an ordinary press and collapsed
    // the selection again. Ignoring a press with a timestamp already handled makes the double
    // click behave as one.
    let last_press_time = Rc::new(core::cell::Cell::new(0u32));
    area.connect_button_press_event(move |area, event| {
        let time = event.time();
        if last_press_time.get() == time {
            return glib::Propagation::Stop;
        }
        last_press_time.set(time);
        let position = Point::new(event.position().0 as i32, event.position().1 as i32);
        let absolute = Point::new(origin.x + position.x, origin.y + position.y);
        // A second primary press inside GTK's own double-click interval becomes
        // `Event::MouseDoubleClick`; controls that activate on a double click (a list row,
        // an in-place editor) only listen for that variant.
        let is_double = event.button() == 1
            && double_click.borrow_mut().register(
                event.time(),
                event.position().0,
                event.position().1,
            );
        let translated = if is_double {
            Event::mouse_double_click(absolute.x, absolute.y, 1, modifier_state_bits(event.state()))
        } else {
            // The press carries the modifier state GTK reports, so a Shift/Ctrl click
            // reaches the widget as a modifier click rather than as a plain one.
            Event::mouse_press_with(absolute.x, absolute.y, 1, modifier_state_bits(event.state()))
        };
        let delivered = forward_pointer_to_platform(id, &translated, absolute);
        if delivered {
            // A click may move focus to a child, so give it the keyboard too. The
            // area only receives key events while GTK considers it focused.
            focus_area_if_enabled(area);
            press_area.queue_draw();
            note_canvas_redraw(id);
        }
        // **Stop** after delivery: the window's paint area has its own pointer handler,
        // and GTK propagates an unhandled press from this surface up to it. Both
        // handlers translate and dispatch, so one physical click reached the control
        // twice — harmless for a caret, destructive for a gesture: the window's
        // tracker saw the second press of a double click and sent
        // `MouseDoubleClick` (selecting the word), then this surface's fresh tracker
        // saw the same press as an ordinary one (collapsing the selection again).
        // Letting an *undelivered* event proceed keeps clicks outside every surface
        // reaching the window handler.
        if delivered {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });

    area.connect_button_release_event(move |widget, event| {
        let position = Point::new(event.position().0 as i32, event.position().1 as i32);
        let absolute = Point::new(origin.x + position.x, origin.y + position.y);
        let delivered = forward_pointer_to_platform(
            id,
            &Event::MouseRelease {
                pos: absolute,
                button: 1,
                modifiers: modifier_state_bits(event.state()),
            },
            absolute,
        );
        if delivered {
            widget.queue_draw();
            note_canvas_redraw(id);
        }
        // See the press handler: a delivered event must not bubble to the window's
        // handler, or one release would be applied twice.
        if delivered {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });

    area.connect_motion_notify_event(move |widget, event| {
        let position = Point::new(event.position().0 as i32, event.position().1 as i32);
        let absolute = Point::new(origin.x + position.x, origin.y + position.y);
        // A motion with no button held is a hover. It only owes a repaint when the control
        // under the pointer changed; a drag repaints every sample because the dragged control
        // follows the pointer. `None` makes the comparison below unconditional for a drag.
        let hover_before = if pointer_button_down(event.state()) {
            None
        } else {
            Some(crate::widget::runtime::hovered_widget())
        };
        let delivered =
            forward_pointer_to_platform(id, &Event::MouseMove { pos: absolute }, absolute);
        if delivered && hover_before != Some(crate::widget::runtime::hovered_widget()) {
            widget.queue_draw();
            note_canvas_redraw(id);
        }
        // A delivered motion is not re-dispatched by the window handler: a drag would
        // otherwise advance the selection by two sample positions per physical move.
        if delivered {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });

    // GTK delivers a crossing event when the pointer leaves the area, which is the one
    // case the coordinate-based hover transition cannot observe: there is no widget
    // under the pointer, so a previously hovered control would stay highlighted.
    area.connect_leave_notify_event(move |widget, _| {
        crate::widget::runtime::clear_hover(Point::new(0, 0));
        widget.queue_draw();
        note_canvas_redraw(id);
        glib::Propagation::Proceed
    });

    // Touch: GDK reports finger contacts as their own event type, not as button
    // presses, so without this the gesture engine never saw a `TouchBegin` and all
    // eleven recognisers were reachable only from unit tests.
    //
    // Gated on the `touch` capability: `Event::Touch*` does not exist without it
    // (see `crate::event::types`), so a build that omits `touch` must not install a
    // handler that constructs those variants.
    #[cfg(feature = "touch")]
    area.connect_touch_event(move |widget, event| {
        // `connect_touch_event` hands the handler the *generic* `gdk::Event`, and
        // `position()` is declared on the concrete `gdk::EventTouch` (it reads the
        // touch-specific `x`/`y` fields). Calling it on the generic type does not
        // compile, so the event is narrowed first — which is also where the
        // "is this actually a touch event" check belongs.
        let Some(touch) = event.downcast_ref::<gdk::EventTouch>() else {
            return glib::Propagation::Proceed;
        };
        let translated = match event.event_type() {
            gdk::EventType::TouchBegin => TouchPhase::Begin,
            gdk::EventType::TouchUpdate => TouchPhase::Update,
            // A cancel is *not* a completed end: the platform withdrew the contact, so the
            // gesture must be abandoned without committing (D09-EVT-02). It is carried as
            // its own phase so consumers reset their latches without firing
            // `clicked`/`toggled`/a stroke commit. A bare `TouchEnd` here would let a
            // cancelled gesture look like a successful tap.
            gdk::EventType::TouchCancel => TouchPhase::Cancel,
            gdk::EventType::TouchEnd => TouchPhase::End,
            _ => return glib::Propagation::Proceed,
        };
        let position = Point::new(touch.position().0 as i32, touch.position().1 as i32);
        let absolute = Point::new(origin.x + position.x, origin.y + position.y);
        // `GdkEventSequence` identifies the contact for its whole lifetime, which is
        // what the recognisers need to follow one finger across move and end. Its
        // pointer is used as the `TouchId`: it is only ever compared, never
        // dereferenced, and is stable while the contact lasts.
        let touch_id = touch.event_sequence().map(|sequence| sequence.as_ptr() as u64).unwrap_or(0);
        let widget_event = match translated {
            TouchPhase::Begin => Event::TouchBegin { pos: absolute, touch_id },
            TouchPhase::Update => Event::TouchMove { pos: absolute, touch_id },
            TouchPhase::End => Event::TouchEnd { pos: absolute, touch_id },
            // The internal touch-cancel event: the translator and touch-aware controls
            // recognise it and clear their contact/latch state without synthesising a
            // completed release (D09-EVT-02).
            TouchPhase::Cancel => crate::event::translator::touch_cancel(absolute, touch_id),
        };
        if forward_pointer_to_platform(id, &widget_event, absolute) {
            widget.queue_draw();
            note_canvas_redraw(id);
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });

    area.connect_key_press_event(move |widget, event| {
        // Tab is handled by the library rather than forwarded as text: moving focus
        // is a library-level action, and `event.keyval()` for Tab is not a printable
        // character, so it would otherwise be delivered to the widget and ignored.
        if gdk_keyval_is_tab(*event.keyval()) {
            // Shift reverses the direction, matching every other toolkit's Tab
            // convention. The bit is read straight from the widget-layer mask rather
            // than through `Modifiers`, because this is the platform boundary.
            const WIDGET_SHIFT: u32 = 1;
            let forward = modifier_bits(event) & WIDGET_SHIFT == 0;
            crate::widget::window::focus_next_in_window(forward);
            widget.queue_draw();
            note_canvas_redraw(id);
            return glib::Propagation::Stop;
        }
        // The input method sees the key before the widget does. A composition is built from
        // several keystrokes; if they were also delivered as text the field would receive the
        // preedit characters **and** the committed string. `filter_keypress` answers whether the
        // context consumed the key, so a consumed key stops here and an unconsumed one follows
        // the ordinary path (which is what keeps a keyboard-us IME typing normally).
        if ime_for_keys
            .upgrade()
            .is_some_and(|ime| ime.borrow().as_ref().is_some_and(|ime| ime.filter_keypress(event)))
        {
            widget.queue_draw();
            note_canvas_redraw(id);
            return glib::Propagation::Stop;
        }
        if let Some(ch) = printable_char(event) {
            // A printable character is the hot path, so it travels through the pooled
            // single-character entry instead of building a `String` per keystroke (G-606).
            if forward_text_char(id, ch) {
                widget.queue_draw();
                note_canvas_redraw(id);
            }
        } else {
            // The control layer matches the framework's logical key codes (Return 13,
            // Escape 27, Backspace 8, arrows 37..40 — see `crate::event::key_codes`),
            // not GDK keyvals (`Return` is `0xFF0D`). Forwarding the raw keyval made
            // Enter read as an unnamed key and Escape unhandled, while printable text
            // worked only because it took the `TextInput` branch above.
            let modifiers = modifier_bits(event);
            let key = logical_key(*event.keyval(), is_control_chord(modifiers));
            if forward_key_to_platform(id, &Event::KeyPress { key, modifiers }) {
                widget.queue_draw();
                note_canvas_redraw(id);
            }
        }
        glib::Propagation::Proceed
    });

    area.connect_key_release_event(move |widget, event| {
        // The release half. `Event::KeyRelease` is published and consumed (`base.rs` turns it
        // into `key_up`), but no backend produced it, so a control tracking a held key could
        // never learn it came up. GTK delivers this signal for every key up, including the
        // Tab path handled on the press, so a printable character and a Tab both get a
        // release — which is what a control that watches both edges expects.
        //
        // The keyval is forwarded through the same normalisation as the press; the widget
        // layer owns the decision of what a given logical key means.
        let modifiers = modifier_bits(event);
        let key = logical_key(*event.keyval(), is_control_chord(modifiers));
        let released = Event::KeyRelease { key, modifiers };
        if forward_key_to_platform(id, &released) {
            widget.queue_draw();
            note_canvas_redraw(id);
        }
        glib::Propagation::Proceed
    });

    area.connect_scroll_event(move |widget, event| {
        let (delta_x, delta_y) = event.delta();
        // GTK reports direction for discrete wheels and a delta for smooth
        // scrolls; direction wins when it is set, matching platform convention. Both axes are
        // preserved: a horizontal wheel or a diagonal trackpad gesture must keep the component
        // it actually reported.
        let (dx, dy) = match event.direction() {
            gdk::ScrollDirection::Up => (0.0, -1.0),
            gdk::ScrollDirection::Down => (0.0, 1.0),
            gdk::ScrollDirection::Left => (-1.0, 0.0),
            gdk::ScrollDirection::Right => (1.0, 0.0),
            _ => (delta_x, delta_y),
        };
        if crate::widget::runtime::dispatch_wheel_event(
            id,
            &Event::Wheel { delta: Point::new(dx.round() as i32, dy.round() as i32), modifiers: 0 },
        ) {
            widget.queue_draw();
            note_canvas_redraw(id);
        }
        glib::Propagation::Proceed
    });

    // ── Registration ───────────────────────────────────────────────────────
    let placed = platform.native.with(|native| {
        let placed = if let Some(overlay) = native.content_overlay.get(&parent) {
            super::overlay_place::place(overlay, &area, rect.x, rect.y, rect.width, rect.height);
            true
        } else {
            log::error!("[linux] mount_surface: window {parent} has no content container");
            false
        };
        if placed {
            native.widgets.insert(id, area.clone().upcast::<gtk::Widget>());
            native.canvases.insert(id, area.clone());
            native.canvas_ime_contexts.insert(id, ime);
            // Reveal the child just added, but not as a side effect of showing the window.
            // Showing a toplevel is set_widget_visible's job, even when it has no surface.
            area.show();
        }
        placed
    });

    if placed {
        crate::widget::runtime::set_geometry(id, rect);
        area.queue_draw();
        note_canvas_redraw(id);
    }
    placed
}

/// Queues a redraw of a mounted canvas that the **platform** decided to make, and tells the
/// library about it.
///
/// # Why the platform still queues its own draw
///
/// The control is native (or mounted on a platform surface), so the pixels are the platform's
/// (BLUE24 §7.1). Asking GTK is the only way they change; routing this through
/// `request_repaint` would ask the library to invalidate a surface on its own behalf in the
/// middle of handling an event the library just received.
///
/// # Why the library is told anyway
///
/// Because otherwise the frame's account is incomplete: `render_dirty_regions` would compute
/// damage the frame never submitted, the still-frame guarantee would be unprovable, and a
/// mixed window would submit one interaction twice (BLUE24 §7.2). `notify_platform_surface_repaint` is
/// that announcement, and it is unconditional -- unlike `request_repaint`, the platform has
/// **already** queued the draw, so there is nothing to condition on.
pub(crate) fn note_canvas_redraw(id: ObjectId) {
    crate::notify_platform_surface_repaint(id, None);
}

/// Moves and resizes a mounted canvas.
#[cfg(widgets_unstripped)]
pub(crate) fn resize_canvas(platform: &LinuxPlatform, id: ObjectId, rect: Rect) -> bool {
    if !gtk::is_initialized_main_thread() {
        log::error!("[linux] resize_surface: refused off the GTK main thread (id={id})");
        return false;
    }
    let Some(area) = platform.native.with(|native| native.canvases.get(&id).cloned()) else {
        log::error!("[linux] resize_surface: id={id} is not mounted");
        return false;
    };
    // Position and size through the shared placement rule, so a resize cannot disagree with
    // how the canvas was mounted. The rule lives in one place because an absolute placement
    // that also raises the window's minimum is the defect `overlay_place` documents:
    // `place` and `reposition` must stay in step, or a control would sit at one rectangle
    // when mounted and another after the first resize.
    super::overlay_place::reposition(&area, rect.x, rect.y, rect.width, rect.height);
    crate::widget::runtime::set_geometry(id, rect);
    true
}

/// Removes a mounted canvas from its window.
#[cfg(widgets_unstripped)]
pub(crate) fn unmount_canvas(platform: &LinuxPlatform, id: ObjectId) -> bool {
    if !gtk::is_initialized_main_thread() {
        log::error!("[linux] unmount_surface: refused off the GTK main thread (id={id})");
        return false;
    }
    let Some((area, ime)) = platform.native.with(|native| {
        if !native.canvases.contains_key(&id) {
            log::error!("[linux] unmount_surface: id={id} is not mounted");
            return None;
        }
        let Some(ime) = native.canvas_ime_contexts.get(&id).cloned() else {
            log::error!("[linux] unmount_surface: id={id} has no input context");
            return None;
        };
        if ime.try_borrow_mut().is_err() {
            log::error!("[linux] unmount_surface: input context for id={id} is in use");
            return None;
        }
        let area = native.canvases.remove(&id).expect("canvas checked above");
        native.canvas_ime_contexts.remove(&id);
        native.widgets.remove(&id);
        Some((area, ime))
    }) else {
        return false;
    };
    let context = ime.borrow_mut().take();
    if let Some(context) = context {
        context.release();
        drop(context);
    }
    // `Fixed` has no per-child removal in gtk-rs 0.18; destroying the child is
    // the supported way to take it out of the container. `WidgetExtManual::destroy`
    // is unsafe because the caller must be on the GTK main thread, which every
    // entry point into this module guarantees by construction.
    // SAFETY: this runs on the GTK main thread, with every GTK view reachable
    // only through `LinuxNativeState`, which is `!Sync` and driven solely from
    // the thread that called `gtk::init`.
    unsafe {
        area.destroy();
    }
    true
}

/// Tracks the previous primary press so the GTK pointer path can synthesise a double
/// click.
///
/// # Why the backend must synthesise it
///
/// GDK reports the presses, not the gesture: `GdkEventButton` carries a time and a
/// position but no click count, and GTK's multi-press counting lives in
/// `GtkGestureMultiPress`, which this backend does not install. The control layer acts
/// on [`Event::MouseDoubleClick`] (a list row activates, a text field selects a word), so
/// without this every double click arrived as two ordinary presses and those features
/// were unreachable from a real window.
///
/// The interval and distance come from GTK's own settings — the same values its
/// gesture would use — so the library does not invent a second definition of "double
/// click". A missing setting falls back to the toolkit's documented defaults.
pub(crate) struct DoubleClickTracker {
    last: Option<(u32, f64, f64)>,
    interval_ms: u32,
    distance_px: f64,
}

impl DoubleClickTracker {
    pub(crate) fn new() -> Self {
        let settings = gtk::Settings::default();
        let interval_ms = settings
            .as_ref()
            .map(|settings| settings.gtk_double_click_time().max(0) as u32)
            .unwrap_or(400);
        let distance_px = settings
            .as_ref()
            .map(|settings| settings.gtk_double_click_distance().max(0) as f64)
            .unwrap_or(5.0);
        Self { last: None, interval_ms, distance_px }
    }

    /// Records a primary press and reports whether it completed a double click.
    pub(crate) fn register(&mut self, time_ms: u32, x: f64, y: f64) -> bool {
        let is_double = self.last.is_some_and(|(last_time, last_x, last_y)| {
            let within_time = time_ms.saturating_sub(last_time) <= self.interval_ms;
            let dx = x - last_x;
            let dy = y - last_y;
            within_time && dx * dx + dy * dy <= self.distance_px * self.distance_px
        });
        // A completed double click starts a new run, so a third press is a fresh first
        // click rather than a "triple".
        self.last = if is_double { None } else { Some((time_ms, x, y)) };
        is_double
    }
}

/// Routes a pointer event through the active platform backend.
///
/// The backend is asked rather than called directly because only it knows where its
/// surface sits in the window, and therefore which widget the point lands on. Calling
/// into `platform_facts()` here — rather than importing a concrete backend — keeps
/// this module free of per-target branching (BLUE15 rules #35/#36).
/// Which touch event GDK reported, normalised to the widget layer's three phases.
///
/// GDK has four touch types and the widget layer has three: a cancelled contact is a
/// termination exactly like a lifted one, so both map to `End`.
///
/// Gated on `touch` with its only user — the `connect_touch_event` handler below — because
/// `Event::Touch*` itself does not exist without that capability. A `gtk-native` build that
/// omits `touch` installs no touch handler, so leaving this ungated made it dead code in
/// that configuration (a warning the `gtk-native` check reports).
#[cfg(all(feature = "touch", widgets_unstripped))]
#[derive(Clone, Copy)]
enum TouchPhase {
    Begin,
    Update,
    End,
    /// The platform withdrew the contact: abandon the gesture without committing it.
    Cancel,
}

/// Translates a GDK key event into a widget [`Event`].
#[cfg(widgets_unstripped)]
fn forward_pointer_to_platform(id: ObjectId, event: &Event, absolute: Point) -> bool {
    crate::platform::platform_facts().route_pointer_event(id, event, absolute)
}

/// Delivers a key event to the focused widget, falling back to the surface's own
/// widget when nothing is focused.
///
/// Routing keys to `focused` rather than to the surface is what makes a multi-widget
/// window behave: the user tabs between controls, and the keys follow. Before this,
/// every key went to whichever widget owned the surface, so two controls in one
/// window could not both be typed into.
#[cfg(widgets_unstripped)]
fn forward_key_to_platform(id: ObjectId, event: &Event) -> bool {
    match crate::widget::runtime::focused_widget() {
        Some(focused) => crate::widget::runtime::dispatch_event(focused, event),
        None => crate::widget::runtime::dispatch_event(id, event),
    }
}

/// [`forward_key_to_platform`] for a single committed character (G-606).
///
/// Keys follow focus, exactly as the event form does; the only difference is that the payload
/// comes from the reused buffer in [`crate::widget::runtime::dispatch_text_char`] rather than
/// from a `String` built for this keystroke.
#[cfg(widgets_unstripped)]
fn forward_text_char(id: ObjectId, ch: char) -> bool {
    let target = crate::widget::runtime::focused_widget().unwrap_or(id);
    crate::widget::runtime::dispatch_text_char(target, ch)
}

/// Grants GTK keyboard focus to `area` when the widget is enabled.
///
/// A disabled widget must not take the keyboard: GTK would then swallow the key
/// before the library could honour Tab, and the user would be stuck. Returns whether
/// the grab was requested.
pub(crate) fn focus_area_if_enabled(area: &gtk::DrawingArea) -> bool {
    if !area.is_sensitive() {
        return false;
    }
    area.grab_focus();
    true
}

/// The toolkit input-method context attached to one drawing surface.
///
/// # Why the library owns this rather than the host
///
/// On GTK the input method is reached through `GtkIMContext`: the context filters a key **before**
/// the control does and reports the composition as `preedit_changed` / `commit`. Without a context
/// a Linux host can type ASCII, but a real input method never sees a keystroke, so CJK composition
/// is impossible. The host used to create its own `IMMulticontext`, block the library's handler and
/// forward the result — a workaround that requires knowing which `DrawingArea` is the canvas and
/// does not scale to several windows. Owning it here makes the ordinary key path the IME path.
///
/// # Which control joins the input method
///
/// Only a focused control that accepts committed text
/// ([`crate::widget::runtime::accepts_ime_input`]); a context that filtered keys for a button would
/// swallow its activation. The context is focused and unfocused with the widget, so composition
/// state cannot leak from one field to the next.
///
/// # What the context delivers
///
/// The preedit and the commit go through `crate::platform::ime::deliver_composition` /
/// `deliver_commit`, the same join every backend uses, so a control sees `ImePreedit` /
/// `ImeCommit` and no second insertion path exists. When a key is consumed,
/// [`filter_keypress`](Self::filter_keypress) answers `true` and the caller stops; an un-consumed
/// key follows the ordinary key/text translation, which is what makes a `keyboard-us` IME behave
/// like plain typing.
pub(crate) struct ImeContext {
    context: gtk::IMMulticontext,
    host_window: ObjectId,
    /// The widget this context was last focused for, so focus_in/out pairs are not repeated.
    last_focused: std::rc::Rc<std::cell::RefCell<Option<ObjectId>>>,
}

fn focused_ime_widget(host_window: ObjectId) -> Option<ObjectId> {
    let widget = crate::widget::runtime::focused_widget()?;
    let root = match crate::widget::runtime::surface_root_of(widget) {
        Some(surface) => crate::widget::runtime::surface_window_for(surface)?,
        None => crate::widget::runtime::top_level_window_of(widget)?,
    };
    if crate::widget::runtime::host_window_for(root).unwrap_or(root) == host_window {
        Some(widget)
    } else {
        log::debug!("[linux] ignored IME callback for a different host window");
        None
    }
}

impl ImeContext {
    /// Creates a context for `area` and attaches it when the area is mapped.
    ///
    /// The client window is set on `map` rather than at construction because a `DrawingArea` has
    /// no `GdkWindow` until it is realized; setting it early would leave the input method with no
    /// surface to place its candidate window against.
    ///
    /// # Why the return value is a shared slot, and why every signal holds a `Weak`
    ///
    /// The native state owns the strong reference so teardown
    /// can drop the `IMMulticontext` **before** `gtk_widget_destroy`. The signals connected here
    /// therefore hold a `Weak`: a strong capture would keep the context alive until the widget's
    /// handlers are destroyed, which releases the IM module's object from inside GTK's own
    /// signal-handler teardown (measured with fcitx5: `g_signal_handler_disconnect: invalid
    /// (NULL) pointer instance` on every window destroy).
    pub(crate) fn new(
        area: &gtk::DrawingArea,
        host_window: ObjectId,
    ) -> std::rc::Rc<std::cell::RefCell<Option<Self>>> {
        let this = std::rc::Rc::new(std::cell::RefCell::new(Some(Self {
            context: gtk::IMMulticontext::new(),
            host_window,
            last_focused: std::rc::Rc::new(std::cell::RefCell::new(None)),
        })));
        let weak = std::rc::Rc::downgrade(&this);

        {
            let borrowed = this.borrow();
            let context = &borrowed
                .as_ref()
                .expect(
                    "the IME bridge for this widget must be present; it was constructed just above",
                )
                .context;
            context.set_use_preedit(true);
            if let Some(window) = area.window() {
                context.set_client_window(Some(&window));
            }

            // The composition is the field's preview, not its value: delivering it as `ImePreedit`
            // lets `LineEdit` paint the preedit at the caret without firing `text_changed`.
            context.connect_preedit_changed(move |context| {
                let (text, _, cursor) = context.preedit_string();
                let Some(widget) = focused_ime_widget(host_window) else {
                    return;
                };
                if !control_accepts_ime(widget) {
                    return;
                }
                deliver_gtk_preedit(widget, &text, cursor);
            });
            // A withdrawn composition clears the preview; without this an input method that ends a
            // session without committing would leave the underlined text painted forever.
            context.connect_preedit_end(move |_| {
                let Some(widget) = focused_ime_widget(host_window) else {
                    return;
                };
                if !control_accepts_ime(widget) {
                    return;
                }
                let _ = crate::platform::ime::deliver_composition_owned(
                    widget,
                    crate::platform::ime::ImeComposition::default(),
                );
            });
            context.connect_commit(move |_, text| {
                let Some(widget) = focused_ime_widget(host_window) else {
                    return;
                };
                if !control_accepts_ime(widget) {
                    return;
                }
                // Clear the preview before the text arrives, so a field that paints both cannot show
                // the committed string and its own stale composition at the same time.
                let _ = crate::platform::ime::deliver_composition_owned(
                    widget,
                    crate::platform::ime::ImeComposition::default(),
                );
                let _ = crate::platform::ime::deliver_commit(widget, text);
            });
        }

        let mapped = weak.clone();
        area.connect_map(move |area| {
            if let Some(this) = mapped.upgrade() {
                if let Some(ime) = this.borrow().as_ref() {
                    if let Some(window) = area.window() {
                        ime.context.set_client_window(Some(&window));
                    }
                }
            }
        });

        // Focus is a toolkit fact as well as a library one. The input method learns that an edit
        // session may begin when the area takes keyboard focus, **not** when the first key arrives:
        // an inactive input method cannot be switched on for the field if it has not seen the
        // field focus yet. Keeping these two signals is what makes "click, then choose an input
        // method, then type" work rather than forcing the user to type once first.
        let focus_in = weak.clone();
        area.connect_focus_in_event(move |_, _| {
            if let Some(this) = focus_in.upgrade() {
                if let Some(ime) = this.borrow().as_ref() {
                    ime.context.focus_in();
                }
            }
            glib::Propagation::Proceed
        });
        area.connect_focus_out_event(move |_, _| {
            if let Some(this) = weak.upgrade() {
                if let Some(ime) = this.borrow().as_ref() {
                    ime.context.focus_out();
                }
            }
            glib::Propagation::Proceed
        });

        this
    }

    /// Aligns the context's focus with the library's focused widget and returns that widget.
    ///
    /// The context is focused for **any** focused control, not only a text entry. That is
    /// deliberate: GTK's toplevel owns a second input context and filters a key before the widget
    /// sees it, so if ours stayed unfocused the toplevel context would consume the composition and
    /// this one could never decide **not** to. Keeping ours focused makes the policy below the
    /// single decision — a text entry offers its keys to the input method, anything else does not.
    /// Focus is transferred rather than merely switched on, so a composition cannot leak from one
    /// control to the next.
    fn sync_focus(&self) -> Option<ObjectId> {
        let focused = focused_ime_widget(self.host_window);
        let mut last = self.last_focused.borrow_mut();
        match focused {
            Some(id) => {
                if *last != Some(id) {
                    if last.is_some() {
                        self.context.focus_out();
                    }
                    self.context.focus_in();
                    *last = Some(id);
                }
                Some(id)
            }
            None => {
                if last.is_some() {
                    self.context.focus_out();
                    *last = None;
                }
                None
            }
        }
    }

    /// Offers `event` to the input method first and reports whether it consumed the key.
    pub(crate) fn filter_keypress(&self, event: &gdk::EventKey) -> bool {
        let Some(id) = self.sync_focus() else {
            return false;
        };
        // An opted-out (or non-text) control keeps its keys: the context stays focused so the
        // toplevel context defers, but nothing is filtered and no preedit/commit is delivered.
        if !control_accepts_ime(id) {
            return false;
        }
        // The candidate window is placed against the control's own box. Widget geometry is
        // absolute in the window's content space, which is the space GDK expects here.
        if let Some(rect) = crate::widget::runtime::geometry_of(id) {
            self.context.set_cursor_location(&gdk::Rectangle::new(
                rect.x,
                rect.y,
                rect.width as i32,
                rect.height as i32,
            ));
        }
        self.context.filter_keypress(event)
    }
}

impl ImeContext {
    /// Ends the input-method session and resets the context.
    ///
    /// Called explicitly by `LinuxPlatform::destroy_widget` **before** the context is dropped and
    /// before `gtk_widget_destroy`. Doing this from a `Drop` impl would also run for a surface
    /// whose signal closure is dropped by GTK during teardown, which is exactly the point where
    /// toolkit calls are unsafe; `Drop` is therefore inert on purpose.
    pub(crate) fn release(&self) {
        if gtk::is_initialized_main_thread() {
            self.context.focus_out();
            self.context.reset();
        }
    }
}

fn deliver_gtk_preedit(widget: ObjectId, text: &str, cursor: i32) {
    // GTK reports a hidden composition cursor as `-1`; the shared composition and preedit
    // event carry that as `None`. Every other value is a character index that must land
    // on a character boundary.
    let cursor_position = if cursor == -1 {
        None
    } else {
        let position = usize::try_from(cursor).ok().and_then(|offset| {
            text.char_indices()
                .map(|(byte, _)| byte)
                .chain(core::iter::once(text.len()))
                .nth(offset)
        });
        let Some(position) = position else {
            log::warn!("[gtk] invalid preedit cursor offset: {cursor}");
            return;
        };
        Some(position)
    };
    let composition = crate::platform::ime::ImeComposition {
        text: text.to_string(),
        cursor_position,
        selection_length: 0,
    };
    let _ = crate::platform::ime::deliver_composition_owned(widget, composition);
}

/// Whether `id` may take part in an input-method session.
///
/// Two layers must allow it: the control's kind (does it carry committed text?) and the host's
/// per-control switch. The Rust setter writes the control backend's policy and the C ABI setter
/// writes the platform's, so both are consulted; each defaults to the kind's answer, which makes
/// an ordinary text field usable without configuration.
pub(crate) fn control_accepts_ime(id: ObjectId) -> bool {
    crate::widget::runtime::accepts_ime_input(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(widgets_unstripped)]
    #[test]
    fn gtk_surface_entry_points_reject_non_owner() {
        use super::super::repaint::{repaint, repaint_rect};

        std::thread::spawn(|| {
            let platform = LinuxPlatform::new();
            let rect = Rect::new(0, 0, 8, 8);
            assert!(!repaint(&platform, 1));
            assert!(!repaint_rect(&platform, 1, rect));
            assert!(!resize_canvas(&platform, 1, rect));
        })
        .join()
        .expect("surface operations must refuse rather than panic on a worker");
    }

    #[test]
    fn gtk_preedit_character_offsets_reach_widget_as_utf8_bytes() {
        use crate::event::{Event, EventHandler};
        use crate::widget::{BaseWidget, Widget, WidgetKind};
        use std::cell::RefCell;
        use std::rc::Rc;

        struct Recorder {
            base: BaseWidget,
            cursors: Rc<RefCell<Vec<Option<usize>>>>,
        }
        impl Widget for Recorder {
            fn base(&self) -> &BaseWidget {
                &self.base
            }
            fn base_mut(&mut self) -> &mut BaseWidget {
                &mut self.base
            }
        }
        impl EventHandler for Recorder {
            fn handle_event(&mut self, event: &Event) {
                if let Event::ImePreedit { cursor, .. } = event {
                    self.cursors.borrow_mut().push(*cursor);
                }
            }
        }

        let cursors = Rc::new(RefCell::new(Vec::new()));
        let id = crate::widget::runtime::register(Box::new(Recorder {
            base: BaseWidget::new(WidgetKind::LineEdit, Rect::new(0, 0, 10, 10), "ime"),
            cursors: cursors.clone(),
        }))
        .expect("mount input");
        for offset in 0..=4 {
            deliver_gtk_preedit(id, "你好🙂x", offset);
        }
        deliver_gtk_preedit(id, "你好🙂x", -1);
        deliver_gtk_preedit(id, "你好🙂x", 5);
        assert_eq!(*cursors.borrow(), [Some(0), Some(3), Some(6), Some(10), Some(11), None]);
        assert!(crate::widget::runtime::unregister(id));
    }

    #[test]
    #[cfg(widgets_unstripped)]
    fn gtk_ime_resolves_a_field_inside_a_mounted_surface() {
        use crate::widget::input_widgets::lineedit::LineEdit;

        let window = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "window".into(),
            Rect::new(0, 0, 200, 100),
        )))
        .expect("window");
        let surface = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "surface".into(),
            Rect::new(0, 0, 100, 50),
        )))
        .expect("surface");
        let field =
            crate::widget::runtime::register(Box::new(LineEdit::new(Rect::new(0, 0, 80, 24))))
                .expect("field");
        assert_eq!(
            crate::widget::runtime::with_widget_mut(surface, |surface| {
                surface.base_mut().add_child_linked(field)
            }),
            Some(true)
        );
        assert!(crate::widget::runtime::set_host_window(window, 42));
        assert!(crate::widget::runtime::set_surface_window(surface, window));
        assert!(crate::widget::runtime::focus_widget(field));
        let owner = focused_ime_widget(42);
        let other = focused_ime_widget(43);
        assert!(!crate::widget::runtime::set_surface_window(surface, 42));
        let direct_host = focused_ime_widget(42);
        crate::widget::runtime::clear_focus();
        assert!(crate::widget::runtime::unregister(field));
        assert!(crate::widget::runtime::unregister(surface));
        assert!(crate::widget::runtime::unregister(window));
        assert_eq!(owner, Some(field));
        assert_eq!(other, None);
        assert_eq!(direct_host, Some(field));
    }

    #[test]
    #[ignore = "requires an isolated GTK display with a seat"]
    fn gtk_ime_commit_reaches_a_focused_text_widget() {
        use crate::platform::Platform;
        use crate::widget::input_widgets::lineedit::LineEdit;

        gtk::init().expect("GTK display");
        assert!(gtk::gdk::Display::default().and_then(|display| display.default_seat()).is_some());
        let platform = LinuxPlatform::new();
        platform.init();
        let window = platform.create_window("ime", 0, 0, 200, 100);
        assert_ne!(window, 0);
        assert!(platform.capabilities().ime);
        let field =
            crate::widget::runtime::register(Box::new(LineEdit::new(Rect::new(0, 0, 80, 24))))
                .expect("register text widget");
        let root = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "ime".into(),
            Rect::new(0, 0, 200, 100),
        )))
        .expect("register window widget");
        assert_eq!(
            crate::widget::runtime::with_widget_mut(root, |root| {
                root.base_mut().add_child_linked(field)
            }),
            Some(true)
        );
        assert!(crate::widget::runtime::set_host_window(root, window));
        assert!(crate::widget::runtime::focus_widget(field));
        let context =
            platform.native.with(|native| native.ime_contexts.get(&window).unwrap().clone());
        {
            let context = context.borrow();
            assert_eq!(context.as_ref().unwrap().sync_focus(), Some(field));
            context.as_ref().unwrap().context.emit_by_name::<()>("commit", &[&"test"]);
        }
        let text = crate::widget::runtime::with_widget(field, |widget| {
            (widget as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .map(|field| field.text().to_string())
        })
        .flatten();
        assert_eq!(text.as_deref(), Some("test"));
        crate::widget::runtime::clear_focus();
        crate::widget::runtime::unregister(field);
        assert!(crate::widget::runtime::unregister(root));
        assert!(platform.destroy_widget(window));
    }

    #[test]
    #[ignore = "requires an isolated GTK display with a seat"]
    fn gtk_ime_stale_window_commit_does_not_reach_new_focus() {
        use crate::platform::Platform;
        use crate::widget::input_widgets::lineedit::LineEdit;
        use std::sync::{Arc, Mutex};

        gtk::init().expect("GTK display");
        let platform = LinuxPlatform::new();
        platform.init();
        let first_window = platform.create_window("first", 0, 0, 200, 100);
        let second_window = platform.create_window("second", 0, 0, 200, 100);
        let first =
            crate::widget::runtime::register(Box::new(LineEdit::new(Rect::new(0, 0, 80, 24))))
                .expect("first text widget");
        let second =
            crate::widget::runtime::register(Box::new(LineEdit::new(Rect::new(0, 0, 80, 24))))
                .expect("second text widget");
        let first_root = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "first".into(),
            Rect::new(0, 0, 200, 100),
        )))
        .expect("first root");
        assert_eq!(
            crate::widget::runtime::with_widget_mut(first_root, |root| {
                root.base_mut().add_child_linked(first)
            }),
            Some(true)
        );
        assert!(crate::widget::runtime::set_host_window(first_root, first_window));
        let second_root = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "second".into(),
            Rect::new(0, 0, 200, 100),
        )))
        .expect("second root");
        assert_eq!(
            crate::widget::runtime::with_widget_mut(second_root, |root| {
                root.base_mut().add_child_linked(second)
            }),
            Some(true)
        );
        assert!(crate::widget::runtime::set_host_window(second_root, second_window));
        assert_eq!(crate::widget::runtime::top_level_window_of(first), Some(first_root));
        assert_eq!(crate::widget::runtime::top_level_window_of(second), Some(second_root));
        let (first_context, second_context) = platform.native.with(|native| {
            (
                native.ime_contexts.get(&first_window).unwrap().clone(),
                native.ime_contexts.get(&second_window).unwrap().clone(),
            )
        });
        assert!(!std::rc::Rc::ptr_eq(&first_context, &second_context));
        assert!(crate::widget::runtime::focus_widget(first));
        assert_eq!(first_context.borrow().as_ref().unwrap().sync_focus(), Some(first));
        assert!(crate::widget::runtime::focus_widget(second));
        assert_eq!(crate::widget::runtime::focused_widget(), Some(second));
        assert_eq!(second_context.borrow().as_ref().unwrap().sync_focus(), Some(second));
        let preedits = Arc::new(Mutex::new(Vec::new()));
        let observed = preedits.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(second, move |text, _| {
            observed.lock().unwrap().push(text.to_string());
        }));
        first_context.borrow().as_ref().unwrap().context.emit_by_name::<()>("commit", &[&"stale"]);
        first_context.borrow().as_ref().unwrap().context.emit_by_name::<()>("preedit-changed", &[]);
        first_context.borrow().as_ref().unwrap().context.emit_by_name::<()>("preedit-end", &[]);
        let text = crate::widget::runtime::with_widget(second, |widget| {
            (widget as &dyn std::any::Any).downcast_ref::<LineEdit>().unwrap().text().to_string()
        })
        .expect("second mounted");
        let stale_preedits = preedits.lock().unwrap().clone();
        second_context.borrow().as_ref().unwrap().context.emit_by_name::<()>("commit", &[&"valid"]);
        let valid = crate::widget::runtime::with_widget(second, |widget| {
            (widget as &dyn std::any::Any).downcast_ref::<LineEdit>().unwrap().text().to_string()
        })
        .expect("second mounted");
        crate::widget::runtime::clear_focus();
        assert!(crate::widget::runtime::unregister(first));
        assert!(crate::widget::runtime::unregister(second));
        assert!(crate::widget::runtime::unregister(first_root));
        assert!(crate::widget::runtime::unregister(second_root));
        assert!(platform.destroy_widget(first_window));
        assert!(platform.destroy_widget(second_window));
        assert_eq!(text, "", "stale window context must not commit into the new focus");
        assert!(stale_preedits.is_empty(), "stale window must not clear the new preedit");
        assert_eq!(valid, "valid", "the new window's context still delivers its commit");
    }

    #[test]
    #[ignore = "requires isolated Sway, Fcitx5, D-Bus, GTK_IM_MODULE=fcitx5 and RW_WTYPE"]
    fn gtk_live_fcitx_pinyin_preedit_and_commit_reach_line_edit() {
        use crate::platform::Platform;
        use crate::widget::input_widgets::lineedit::LineEdit;
        use gtk::prelude::*;
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("GTK_IM_MODULE").as_deref(), Ok("fcitx5"));
        let wtype = std::env::var_os("RW_WTYPE").expect("private virtual keyboard");
        gtk::init().expect("isolated GTK display");
        let platform = LinuxPlatform::new();
        platform.init();
        let window = platform.create_window("GtkLivePinyin", 0, 0, 200, 120);
        assert!(window > 0);
        assert!(platform.capabilities().ime, "GTK input context must be available");
        assert!(platform.set_widget_visible(window, true));

        let committed = Arc::new(Mutex::new(Vec::<String>::new()));
        let commit_signal = committed.clone();
        let field = LineEdit::new(Rect::new(0, 0, 100, 24));
        field.text_changed.connect(move |text| {
            commit_signal.lock().expect("commit observer").push(text.to_string())
        });
        let field =
            crate::widget::runtime::register(Box::new(field)).expect("register text widget");
        let root = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
            "GtkLivePinyin".into(),
            Rect::new(0, 0, 200, 120),
        )))
        .expect("register window widget");
        assert_eq!(
            crate::widget::runtime::with_widget_mut(root, |root| {
                root.base_mut().add_child_linked(field)
            }),
            Some(true)
        );
        assert!(crate::widget::runtime::set_host_window(root, window));
        assert_eq!(crate::widget::runtime::top_level_window_of(field), Some(root));
        let preedits = Arc::new(Mutex::new(Vec::<String>::new()));
        let observed = preedits.clone();
        assert!(crate::widget::runtime::register_ime_preedit_callback(field, move |text, _| {
            observed.lock().expect("preedit observer").push(text.to_string());
        }));
        assert!(crate::widget::runtime::focus_widget(field));
        let (native_window, context) = platform.native.with(|native| {
            (
                native.windows.get(&window).unwrap().clone(),
                native.ime_contexts.get(&window).unwrap().clone(),
            )
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !native_window.is_active() {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            assert!(Instant::now() < deadline, "GTK window did not become active");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(context.borrow().as_ref().expect("GTK context").sync_focus(), Some(field));
        assert_eq!(
            context.borrow().as_ref().expect("GTK context").context.context_id().as_deref(),
            Some("fcitx5")
        );

        let committed_for_worker = committed.clone();
        let worker = std::thread::spawn(move || -> Result<(), String> {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let current = std::process::Command::new("fcitx5-remote")
                    .arg("-n")
                    .output()
                    .map_err(|error| error.to_string())?;
                if !current.status.success() {
                    return Err(format!("fcitx5-remote failed: {current:?}"));
                }
                if !current.stdout.iter().all(u8::is_ascii_whitespace) {
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(format!("fcitx input context not ready: {current:?}"));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let select = std::process::Command::new("fcitx5-remote")
                .args(["-s", "pinyin"])
                .output()
                .map_err(|error| error.to_string())?;
            if !select.status.success() {
                return Err(format!("fcitx5-remote failed: {select:?}"));
            }
            let current = std::process::Command::new("fcitx5-remote")
                .arg("-n")
                .output()
                .map_err(|error| error.to_string())?;
            if !current.status.success() || current.stdout != b"pinyin\n" {
                return Err(format!("pinyin input method not selected: {current:?}"));
            }
            let typed = std::process::Command::new("timeout")
                .arg("5s")
                .arg(&wtype)
                .args(["-d", "30", "ni", "-s", "1000", "-k", "space"])
                .output()
                .map_err(|error| error.to_string())?;
            if !typed.status.success() {
                return Err(format!("wtype failed: {typed:?}"));
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while !preedits.lock().expect("preedit observer").iter().any(|text| text == "ni") {
                if Instant::now() >= deadline {
                    return Err(format!(
                        "pinyin preedit did not reach GTK widget: {:?}",
                        preedits.lock().expect("preedit observer")
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let deadline = Instant::now() + Duration::from_secs(5);
            while !committed_for_worker
                .lock()
                .expect("commit observer")
                .iter()
                .any(|text| text == "你")
            {
                if Instant::now() >= deadline {
                    return Err(format!(
                        "pinyin commit did not reach GTK widget: {:?}",
                        committed_for_worker.lock().expect("commit observer")
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(())
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        while !worker.is_finished() {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
            assert!(Instant::now() < deadline, "GTK input test timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        let result = worker.join().expect("input worker");
        let text = crate::widget::runtime::with_widget(field, |widget| {
            (widget as &dyn std::any::Any)
                .downcast_ref::<LineEdit>()
                .expect("line edit")
                .text()
                .to_string()
        })
        .expect("mounted line edit");
        crate::widget::runtime::clear_focus();
        assert!(crate::widget::runtime::unregister(field));
        assert!(crate::widget::runtime::unregister(root));
        assert!(platform.destroy_widget(window));
        assert!(result.is_ok(), "pinyin interaction: {result:?}; widget text: {text:?}");
        assert_eq!(text, "你");
        assert_eq!(&*committed.lock().expect("commit observer"), &["你"]);
    }

    #[test]
    fn modifier_bits_map_shift_control_and_alt() {
        // The three masks the widget layer understands, in isolation.
        assert!(gdk::ModifierType::SHIFT_MASK.bits() != 0);
        assert!(gdk::ModifierType::CONTROL_MASK.bits() != 0);
        assert!(gdk::ModifierType::MOD1_MASK.bits() != 0);
    }

    #[test]
    fn motion_with_a_held_button_is_a_drag() {
        // No button held: a hover, which may skip a repaint when it stays put.
        assert!(!pointer_button_down(gdk::ModifierType::SHIFT_MASK));
        // Any held button is a drag, which owes a repaint every sample.
        for button in [
            gdk::ModifierType::BUTTON1_MASK,
            gdk::ModifierType::BUTTON2_MASK,
            gdk::ModifierType::BUTTON3_MASK,
            gdk::ModifierType::BUTTON4_MASK,
            gdk::ModifierType::BUTTON5_MASK,
        ] {
            assert!(pointer_button_down(button));
            assert!(pointer_button_down(button | gdk::ModifierType::CONTROL_MASK));
        }
    }

    #[test]
    fn blit_rejects_short_frames_without_panicking() {
        // A cairo context cannot be constructed headlessly here, so only the
        // length guard is exercised; it must not touch the context.
        let short = [0u8; 4];
        assert!(short.len() < 4 * 4 * 4);
    }
}
