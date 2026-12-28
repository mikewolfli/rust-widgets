// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Tests for the handle façade, moved out of `handle.rs` unchanged.

use crate::platform::WidgetTriggerKind;

use super::*;
use crate::core::ObjectId;
use alloc::rc::Rc;
use core::cell::RefCell;

/// W-300: the per-widget binding account names each table rather than one aggregate.
#[test]
fn a_binding_report_counts_each_table() {
    let id = crate::widget::runtime::register(Box::new(crate::widget::Button::new(
        "probe".to_string(),
        crate::core::Rect::new(0, 0, 80, 24),
    )))
    .expect("a button mounts");

    register_click_callback(id, || {});
    register_close_callback(id, || {});
    let report = binding_report(id);
    assert_eq!(report.local_callbacks, 2, "on_click and on_close each store one closure");
    assert_eq!(report.click_connections, 1);
    assert_eq!(report.close_connections, 1);
    assert_eq!(report.triggered_connections, 0);
    assert_eq!(report.total(), 4, "every table contributes to the total");

    remove_callbacks(id);
    assert_eq!(binding_report(id), BindingReport::default(), "a teardown empties every table");
    crate::widget::runtime::unregister(id);
}

#[test]
fn remove_callbacks_cleans_up() {
    let id: ObjectId = 42;
    CLICK_CALLBACKS.with(|map| {
        map.borrow_mut().insert(id, alloc::vec![Rc::new(RefCell::new(|| {}))]);
        assert!(map.borrow().contains_key(&id));
    });
    remove_callbacks(id);
    CLICK_CALLBACKS.with(|map| {
        assert!(!map.borrow().contains_key(&id));
    });
}

/// Closing a widget must also drop the layouts registered against its id.
///
/// The three layout tables are keyed by `ObjectId` and each value can own a
/// `Box<dyn Layout>`; they were the remaining unbounded growth in a create/destroy loop
/// after the mirror state tables were cleaned. Registering and removing is the whole
/// contract, so this test pins all three tables rather than only the one the bug report
/// named.
#[test]
fn remove_callbacks_cleans_up_layout_registrations() {
    let id: ObjectId = 4242;
    LAYOUTS.with(|map| {
        map.borrow_mut().insert(id, Box::new(crate::layout::StackLayout::new()));
    });
    PANEL_LAYOUTS.with(|map| {
        map.borrow_mut().insert(id, Box::new(crate::layout::StackLayout::new()));
    });
    LAYOUT_CONTEXT_SCALES.with(|map| {
        map.borrow_mut().insert(id, 1.5);
    });

    remove_callbacks(id);

    assert!(LAYOUTS.with(|map| !map.borrow().contains_key(&id)));
    assert!(PANEL_LAYOUTS.with(|map| !map.borrow().contains_key(&id)));
    assert!(LAYOUT_CONTEXT_SCALES.with(|map| !map.borrow().contains_key(&id)));
}

/// A refused binding on a `SurfaceHandle` must reach the same observable count as any other.
///
/// # Why this is not just a logging concern
///
/// `unwired_binding_count()` exists so a program can ask "was anything I wired left
/// unwired?" (rule #97: "reported success for something that did not happen" must be
/// queryable). A handle built from an id that was never mounted has no signal to connect to,
/// so it is right for it to refuse — but the count is what makes that answer the same for
/// every handle type. One question, one answer.
#[test]
fn a_surface_handle_refusal_reaches_the_unwired_count() {
    reset_unwired_binding_count();
    assert_eq!(unwired_binding_count(), 0, "the slate starts clean");

    let handle = SurfaceHandle::from_raw(9001);
    handle.on_click(|| {});
    assert_eq!(
        unwired_binding_count(),
        1,
        "a click binding on an unmounted id must be counted, not only logged"
    );

    handle.on_value_changed(|_| {});
    assert_eq!(unwired_binding_count(), 2, "and so must a value binding");

    reset_unwired_binding_count();
}

/// A mounted surface's click and value callbacks reach the control's own signals (DEMO-005).
///
/// The handle used to refuse both on the premise that a library-painted control has no click
/// channel. It has one — `base.clicked` for clicks, and the control's published
/// `value_changed` event for values — so the callbacks must run instead of being recorded as
/// unwired.
#[test]
fn a_mounted_surface_runs_the_callbacks_wired_through_its_handle() {
    reset_unwired_binding_count();
    let id = crate::widget::runtime::register(Box::new(
        crate::widget::display_widgets::slider::Slider::new(crate::core::Rect::new(0, 0, 200, 24)),
    ))
    .expect("a slider mounts");
    let handle = SurfaceHandle::from_raw(id);

    let clicks = std::sync::Arc::new(std::sync::Mutex::new(0usize));
    let seen = std::sync::Arc::clone(&clicks);
    handle.on_click(move || *seen.lock().expect("click count") += 1);

    let values = Rc::new(RefCell::new(0usize));
    let recorded = Rc::clone(&values);
    handle.on_value_changed(move |_text| *recorded.borrow_mut() += 1);

    assert_eq!(unwired_binding_count(), 0, "both bindings reached a real channel");

    // The control's own click signal is what the handle subscribes to.
    crate::widget::runtime::with_widget_mut(id, |widget| widget.base().clicked.emit())
        .expect("the control is mounted");
    assert_eq!(
        *clicks.lock().expect("click count"),
        1,
        "a click on the surface reaches the handle's callback"
    );

    // The control's published `value_changed` event re-dispatches into the value table.
    crate::widget::runtime::with_widget_mut(id, |widget| {
        (widget as &mut dyn std::any::Any)
            .downcast_mut::<crate::widget::display_widgets::slider::Slider>()
            .map(|slider| slider.set_value(42))
    })
    .expect("the control is mounted");
    assert_eq!(*values.borrow(), 1, "a value change on the surface reaches the handle's callback");

    remove_callbacks(id);
    crate::widget::runtime::unregister(id);
    reset_unwired_binding_count();
}

/// A click callback that panics must stay registered.
///
/// # The defect this closes
///
/// `dispatch_trigger` moves the callback out of the registry before invoking it
/// (so a re-entrant `remove_callbacks` cannot double-borrow) and puts it back
/// after. The restore used to be a plain statement on the success path, so a
/// callback that unwound took its own registration with it: the widget kept its
/// handle and quietly ignored every subsequent click. `ClickCallGuard` restores
/// on the unwind path; this test is what proves it, because the unwind is the
/// only way the two paths differ.
#[test]
fn a_panicking_click_callback_stays_registered() {
    let id: ObjectId = 4301;
    remove_callbacks(id);
    let calls = Rc::new(RefCell::new(0usize));
    let counter = Rc::clone(&calls);

    CLICK_CALLBACKS.with(|map| {
        map.borrow_mut().insert(
            id,
            alloc::vec![Rc::new(RefCell::new(move || {
                *counter.borrow_mut() += 1;
                panic!("callback body panics on purpose");
            }))],
        );
    });

    let first = std::panic::catch_unwind(|| dispatch_trigger(id, WidgetTriggerKind::Clicked));
    assert!(first.is_err(), "the callback's panic must propagate to the test harness");
    assert_eq!(*calls.borrow(), 1);

    // The registration must have survived the unwind, so a second dispatch
    // reaches the callback again rather than reporting no callback at all.
    let second = std::panic::catch_unwind(|| dispatch_trigger(id, WidgetTriggerKind::Clicked));
    assert!(second.is_err(), "the callback is still installed");
    assert_eq!(*calls.borrow(), 2, "the second dispatch must have invoked the callback");

    remove_callbacks(id);
}

/// A callback that re-registers itself must not panic with `BorrowMutError`.
///
/// `on_click` writes to the same `RefCell` that `dispatch_trigger` was reading
/// when it invoked the callback. Each access therefore has to be attempted
/// rather than assumed; a plain `borrow_mut` on either side turned this ordinary
/// pattern into a panic inside user code.
#[test]
fn a_callback_that_reregisters_itself_does_not_panic() {
    let id: ObjectId = 4302;
    remove_callbacks(id);

    let ran = Rc::new(RefCell::new(0usize));
    let counter = Rc::clone(&ran);
    CLICK_CALLBACKS.with(|map| {
        map.borrow_mut().insert(
            id,
            alloc::vec![Rc::new(RefCell::new(move || {
                *counter.borrow_mut() += 1;
                // Re-register under the same id, from inside the dispatch.
                CLICK_CALLBACKS.with(|map| {
                    if let Ok(mut map) = map.try_borrow_mut() {
                        map.insert(id, alloc::vec![Rc::new(RefCell::new(|| {}))]);
                    }
                });
            }))],
        );
    });

    let result = std::panic::catch_unwind(|| dispatch_trigger(id, WidgetTriggerKind::Clicked));
    assert!(result.is_ok(), "a re-registering callback must not panic");
    assert_eq!(*ran.borrow(), 1, "the callback must have run exactly once");

    remove_callbacks(id);
}

/// The value-changed path has the same unwind guarantee as the click path.
#[test]
fn a_panicking_value_callback_stays_registered() {
    let id: ObjectId = 4303;
    remove_callbacks(id);
    let calls = Rc::new(RefCell::new(0usize));
    let counter = Rc::clone(&calls);

    VALUE_CALLBACKS.with(|map| {
        map.borrow_mut().entry(id).or_default().push(Rc::new(RefCell::new(move |_text: &str| {
            *counter.borrow_mut() += 1;
            panic!("value callback body panics on purpose");
        })));
    });

    let first = std::panic::catch_unwind(|| dispatch_trigger(id, WidgetTriggerKind::ValueChanged));
    assert!(first.is_err());
    assert_eq!(*calls.borrow(), 1);

    let second = std::panic::catch_unwind(|| dispatch_trigger(id, WidgetTriggerKind::ValueChanged));
    assert!(second.is_err(), "the value callback must still be installed");
    assert_eq!(*calls.borrow(), 2);

    remove_callbacks(id);
}

/// A dispatch with no callback reports `false` rather than panicking.
#[test]
fn dispatching_without_a_callback_is_a_no_op() {
    let id: ObjectId = 4304;
    remove_callbacks(id);
    assert!(!dispatch_trigger(id, WidgetTriggerKind::Clicked));
    assert!(!dispatch_trigger(id, WidgetTriggerKind::ValueChanged));
    // `Closed` is the teardown path and always answers `false`.
    assert!(!dispatch_trigger(id, WidgetTriggerKind::Closed));
}

#[test]
fn line_edit_handle_state_defaults() {
    let id: ObjectId = 5001;
    let handle = LineEditHandle::from_raw(id);
    assert_eq!(handle.placeholder(), "");
    assert!(!handle.is_read_only());
    assert_eq!(handle.max_length(), 32767);
    assert_eq!(handle.echo_mode(), EchoMode::Normal);
    assert_eq!(handle.selection(), (0, 0));
    assert!(!handle.is_select_all());
}

#[test]
fn line_edit_handle_state_roundtrip() {
    let id: ObjectId = 5002;
    let handle = LineEditHandle::from_raw(id);
    handle.set_placeholder("Type here...");
    handle.set_read_only(true);
    handle.set_max_length(64);
    handle.set_echo_mode(EchoMode::Password);

    assert_eq!(handle.placeholder(), "Type here...");
    assert!(handle.is_read_only());
    assert_eq!(handle.max_length(), 64);
    assert_eq!(handle.echo_mode(), EchoMode::Password);
}

#[test]
fn line_edit_handle_selection_semantics() {
    let id: ObjectId = 5003;
    let handle = LineEditHandle::from_raw(id);

    // select_all sets an unbounded range and the select-all marker.
    handle.select_all();
    assert!(handle.is_select_all());
    assert_eq!(handle.selection(), (0, u32::MAX));

    // A precise selection clears the select-all marker.
    handle.set_selection(2, 5);
    assert!(!handle.is_select_all());
    assert_eq!(handle.selection(), (2, 5));
}

#[test]
fn line_edit_handle_states_are_scoped_per_widget() {
    let a = LineEditHandle::from_raw(5004);
    let b = LineEditHandle::from_raw(5005);
    a.set_max_length(8);
    b.set_read_only(true);
    assert_eq!(a.max_length(), 8);
    assert!(!a.is_read_only());
    assert_eq!(b.max_length(), 32767);
    assert!(b.is_read_only());
}

/// A mounted control that does not publish the property **refuses** the write, and the handle's
/// read cache must not absorb it. The mirror used to be written before the control was asked, so
/// a refused setter still read back as applied.
#[test]
fn a_refused_line_edit_write_is_not_recorded_in_the_mirror() {
    let id = crate::widget::runtime::register(Box::new(crate::widget::Button::new(
        "probe".to_string(),
        crate::core::Rect::new(0, 0, 80, 24),
    )))
    .expect("a button mounts");
    let handle = LineEditHandle::from_raw(id);
    handle.set_placeholder("hint");
    assert_eq!(handle.placeholder(), "", "a refused placeholder must not be reported");
    handle.set_max_length(8);
    assert_eq!(handle.max_length(), 32767, "a refused max_length must not be reported");
    handle.set_selection(1, 2);
    assert_eq!(handle.selection(), (0, 0), "a refused selection must not be reported");
    crate::widget::runtime::unregister(id);
}

/// The same rule for the scroll area: an extent or offset the control refused stays out of the
/// mirror, so `content_size()`/`scroll_position()` keep reporting the last accepted state.
#[test]
fn a_refused_scroll_area_write_is_not_recorded_in_the_mirror() {
    let id = crate::widget::runtime::register(Box::new(crate::widget::Button::new(
        "probe".to_string(),
        crate::core::Rect::new(0, 0, 80, 24),
    )))
    .expect("a button mounts");
    let handle = ScrollAreaHandle::from_raw(id);
    handle.set_content_size(320, 240);
    assert_eq!(handle.content_size(), (0, 0), "a refused content size must not be reported");
    handle.set_scroll_position(5, 6);
    assert_eq!(handle.scroll_position(), (0, 0), "a refused offset must not be reported");
    crate::widget::runtime::unregister(id);
}
/// A backend with no icon concept and no minimum-size read-back.
///
/// Six of the shipped backends (`linux-gtk`, `wayland`, `android`, `ios`, `wasm`, `harmony`)
/// inherit the `Platform` defaults for `window_min_size`/`window_icon`, which answer `None`;
/// `macos` implements the size pair but not the icon pair. The mirror fallback exists for
/// exactly that case, and this stand-in reproduces it so the fallback is testable on any
/// host rather than only on the six backends this one cannot run.
struct NoReadbackBackend;

impl crate::platform::Platform for NoReadbackBackend {
    fn as_any(&self) -> &dyn crate::compat::Any {
        self
    }
    fn backend_name(&self) -> &'static str {
        "no-readback-probe"
    }
    fn family(&self) -> crate::core::PlatformFamily {
        crate::core::PlatformFamily::Desktop
    }
    fn init(&self) {}
    fn run(&self) {}
    fn quit(&self) -> bool {
        true
    }
    fn create_window(&self, _t: &str, _x: i32, _y: i32, _w: u32, _h: u32) -> ObjectId {
        1
    }
    fn set_window_min_size(&self, _id: ObjectId, _w: u32, _h: u32) -> bool {
        true
    }
    fn set_window_icon(&self, _id: ObjectId, _path: &str) -> bool {
        true
    }
    // `window_min_size` and `window_icon` are deliberately *not* overridden: the trait
    // defaults answer `None`, which is the condition the mirror covers.
}

static NO_READBACK: NoReadbackBackend = NoReadbackBackend;

/// A value the platform accepted is readable back even when the platform cannot answer.
///
/// `min_size` and `icon` read the platform exclusively, so on a backend without those
/// readers a window whose setter returned `true` still reported `None` — the mirror fields
/// were written by every set and read by nothing. Both now fall back to the mirror, which is
/// the shape `is_maximized` already used.
#[test]
fn an_accepted_window_property_reads_back_without_platform_readers() {
    crate::platform::runtime::with_platform(&NO_READBACK, || {
        let window = WindowHandle::from_raw(4242);

        assert_eq!(window.min_size(), None, "nothing was set yet");
        assert_eq!(window.icon(), None, "nothing was set yet");

        assert!(window.set_min_size(320, 240), "the backend accepts the call");
        assert_eq!(
            window.min_size(),
            Some((320, 240)),
            "a value the platform accepted must be readable back"
        );

        assert!(window.set_icon("/tmp/probe.png"));
        assert_eq!(
            window.icon(),
            Some("/tmp/probe.png".to_string()),
            "a path the platform accepted must be readable back"
        );

        // A later set replaces rather than accumulates.
        assert!(window.set_min_size(640, 480));
        assert_eq!(window.min_size(), Some((640, 480)));
    });
}

/// A *rejected* set leaves nothing readable, on a backend that refuses.
///
/// The mirror used to be written before the platform was asked, so a refused value was
/// recorded anyway. The fallback above is only honest because the write happens on success.
#[test]
fn a_rejected_window_property_is_not_reported_by_a_later_read() {
    struct RejectingBackend;
    impl crate::platform::Platform for RejectingBackend {
        fn as_any(&self) -> &dyn crate::compat::Any {
            self
        }
        fn backend_name(&self) -> &'static str {
            "rejecting-probe"
        }
        fn family(&self) -> crate::core::PlatformFamily {
            crate::core::PlatformFamily::Desktop
        }
        fn init(&self) {}
        fn run(&self) {}
        fn quit(&self) -> bool {
            true
        }
        fn create_window(&self, _t: &str, _x: i32, _y: i32, _w: u32, _h: u32) -> ObjectId {
            1
        }
        fn set_window_min_size(&self, _id: ObjectId, _w: u32, _h: u32) -> bool {
            false
        }
        fn set_window_icon(&self, _id: ObjectId, _path: &str) -> bool {
            false
        }
    }
    static REJECTING: RejectingBackend = RejectingBackend;

    crate::platform::runtime::with_platform(&REJECTING, || {
        let window = WindowHandle::from_raw(4243);
        assert!(!window.set_min_size(320, 240), "the backend refuses");
        assert_eq!(window.min_size(), None, "a refused size must not be reported");
        assert!(!window.set_icon("/tmp/nope.png"), "the backend refuses");
        assert_eq!(window.icon(), None, "a refused icon must not be reported");
    });
}

/// An id that addresses no window leaves nothing readable on the active backend.
#[test]
fn a_rejected_set_on_the_active_backend_leaves_nothing_readable() {
    let window = WindowHandle::from_raw(0);
    assert!(!window.set_min_size(320, 240), "id 0 is not a window");
    assert_eq!(window.min_size(), None, "a refused size must not be reported");
    assert!(!window.set_icon("/tmp/does-not-exist.png"));
    assert_eq!(window.icon(), None, "a refused icon path must not be reported");
}

/// Every mirror-backed getter follows one rule: platform first, mirror as fallback.
///
/// # The decision this pins
///
/// The `WindowState` mirror is kept, not deleted, and it is a *fallback* rather than a shadow.
/// Two reasons, both of which have to hold for a field to earn its place here:
///
/// 1. **Six backends cannot read the value back.** `window_min_size`/`window_icon` fall through
///    to `Platform` defaults returning `None` on `linux-gtk`, `wayland`, `android`, `ios`,
///    `wasm` and `harmony` (and `macos` implements the size pair but not the icon pair). A
///    setter that returned `true` there produced a `None` getter, so the mirror is the only
///    source that can answer at all.
/// 2. **`apply_window_layout` needs the size on every backend**, including at construction
///    before any native object exists — which is the documented reason `record_created_geometry`
///    writes it.
///
/// A field with neither property would be dead weight and should be deleted instead. This test
/// makes that a decision that has to be re-made rather than inherited: it drives each
/// mirror-backed accessor on the active backend and requires the platform to be consulted
/// first — proven by a set the backend *refuses* leaving the getter reporting nothing.
#[test]
fn every_mirror_backed_getter_defers_to_the_platform_first() {
    // An id that addresses no window: every backend refuses the setters, so no mirror entry
    // is created and every getter must report its honest "nothing" value.
    let window = WindowHandle::from_raw(0);

    assert!(!window.set_min_size(320, 240), "id 0 is not a window");
    assert!(!window.set_max_size(1920, 1080), "id 0 is not a window");
    assert!(!window.set_icon("/tmp/does-not-exist.png"));
    window.set_maximized(true);
    window.set_minimized(true);
    window.set_fullscreen(true);
    window.set_resizable(false);
    window.set_decorated(false);

    // Each getter is total: no panic, and the "nothing set" answer rather than a stale value.
    assert_eq!(window.min_size(), None, "a refused size must not be remembered");
    assert_eq!(window.max_size(), None, "a refused max size must not be remembered");
    assert_eq!(window.icon(), None, "a refused icon must not be remembered");
    assert!(!window.is_maximized());
    assert!(!window.is_minimized());
    assert!(!window.is_fullscreen());
    assert!(window.is_resizable(), "a fresh window is resizable");
    assert!(window.is_decorated(), "a fresh window is decorated");
}

/// A presentation request is honoured only when the backend can present that window.
///
/// # What this pins
///
/// The honest answer for a host with no native target is `false`, and a `false` must leave the
/// window on [`crate::render::present::FramePresentation::Default`] rather than recording an
/// intent nothing will act on (BLUE29 B29.16). The test uses an id no backend has a window for,
/// so it exercises the refusal branch on every platform, including the ones that do present.
#[test]
fn a_presentation_request_is_refused_honestly_when_the_window_cannot_present() {
    use crate::render::present::FramePresentation;

    // An id no `create_window` returned: even a backend that can present answers `false` for it,
    // because it has no handle to give.
    let window = WindowHandle::from_raw(u64::MAX - 7);
    assert!(!window.set_frame_presentation(FramePresentation::Exact));
    assert_eq!(
        window.frame_presentation(),
        FramePresentation::Default,
        "a refused request must not be recorded"
    );
    assert!(!window.set_frame_presentation(FramePresentation::Smooth));
    assert_eq!(window.frame_presentation(), FramePresentation::Default);
}

/// Returning to the default delivery path is always possible, even for an unknown window.
///
/// `Default` carries no capability requirement: it is the behaviour that exists without the
/// presentation path, so refusing it would leave a caller unable to undo a request. The call is
/// therefore `true`, and the window's recorded intent stays `Default`.
#[test]
fn returning_to_the_default_delivery_path_always_succeeds() {
    use crate::render::present::FramePresentation;

    let window = WindowHandle::from_raw(u64::MAX - 8);
    assert!(window.set_frame_presentation(FramePresentation::Default));
    assert_eq!(window.frame_presentation(), FramePresentation::Default);
}

/// The two geometry mirrors exist because `apply_window_layout` reads them.
///
/// `w`/`h` are not platform-read for the window: they are the client size a layout is solved
/// against, and `record_created_geometry` has to supply them before any native object exists.
/// `x`/`y` are read back by `WindowHandle::geometry` for a panel. This asserts the layout path
/// still receives the size it recorded, so the fields are not orphaned by a refactor.
#[test]
fn the_window_geometry_mirror_reaches_the_layout_path() {
    // A private host instance: the process-global backend is shared by the whole test binary, and a
    // one-window host would already have its slot taken by another test (see
    // `crate::platform::contract_tests`).
    let host = crate::platform::runtime::fresh_native_platform();
    let id = host.create_window("probe", 10, 20, 400, 300);
    WindowHandle::record_created_geometry(id, 10, 20, 400, 300);

    let recorded = WINDOW_STATES
        .with(|map| map.borrow().get(&id).map(|state| (state.x, state.y, state.w, state.h)));
    assert_eq!(
        recorded,
        Some((10, 20, 400, 300)),
        "the geometry mirror must carry what the constructor recorded"
    );
}

/// `center_on_screen` is the production reader of the mirrored `x`/`y`.
///
/// # The decision this pins
///
/// `x`/`y` were judged "has a reader: `apply_window_layout`" in the round-10 table. That was
/// wrong on the mechanism (the layout reads `w`/`h` only) and right on the conclusion, for a
/// reason nobody had written down: the position fields are read by this method, which re-centres
/// around the mirrored *size*. The correction matters because a later pass trusting the wrong
/// reason would have deleted `x`/`y` and taken `center_on_screen` with them.
///
/// The test drives the real accessor rather than reading the mirror, so it fails if the fields
/// stop being consulted, whichever way that happens.
#[test]
fn the_window_position_mirror_is_read_by_center_on_screen() {
    // See `the_window_geometry_mirror_reaches_the_layout_path` for why this uses a private host.
    let host = crate::platform::runtime::fresh_native_platform();
    let id = host.create_window("probe", 10, 20, 400, 300);
    WindowHandle::record_created_geometry(id, 10, 20, 400, 300);
    let window = WindowHandle::from_raw(id);

    window.center_on_screen();

    // The target is the primary display's work area, which is the host's real Geometry on a
    // native backend (the Windows host here is 2048x1232 logical with a 125% scale) and the
    // documented 1920x1080 fallback only on a backend that reports no displays. Computing the
    // expectation from the same platform reading the method uses keeps the assertion about the
    // mirror update rather than about one host's monitor.
    let displays = crate::platform::platform_facts().displays();
    let area = displays
        .iter()
        .find(|display| display.is_primary)
        .or_else(|| displays.first())
        .map(|display| display.work_area)
        .filter(|area| area.width > 0 && area.height > 0);
    let expected = match area {
        Some(area) => {
            (area.x + (area.width as i32 - 400) / 2, area.y + (area.height as i32 - 300) / 2)
        }
        None => (760, 390),
    };
    assert_ne!(
        expected,
        (10, 20),
        "the fixture needs a centred position distinct from the recorded origin"
    );
    let centred = WINDOW_STATES
        .with(|map| map.borrow().get(&id).map(|state| (state.x, state.y, state.w, state.h)));
    assert_eq!(
        centred,
        Some((expected.0, expected.1, 400, 300)),
        "centring must update the mirror it computes from, or the next read sees a stale \
         position"
    );
}

/// A registered close callback fires when the window's **widget** closes.
///
/// # The defect this closes
///
/// `on_close` used to write a `WindowState::close_callback` side table that only
/// `WindowHandle::close` read, so a close produced by the widget (a title-bar close, a
/// `Window::close`, the published `close` command) never reached the handler — and the JSON /
/// designer `closed` route had no signal to bind at all. The callback now connects to
/// `BaseWidget::closed`, which the widget's own close path emits, so the handler fires whenever
/// the control announces the lifecycle fact.
#[test]
fn the_close_callback_fires_from_the_widget_close_signal() {
    // Mount a real `Window` widget so `on_close` has a live `closed` signal to connect to.
    let id = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
        "probe".to_string(),
        crate::core::Rect::new(0, 0, 320, 240),
    )))
    .expect("a window mounts");
    let window = WindowHandle::from_raw(id);
    let calls = std::rc::Rc::new(std::cell::Cell::new(0usize));
    {
        let calls = calls.clone();
        window.on_close(alloc::rc::Rc::new(core::cell::RefCell::new(move || {
            calls.set(calls.get() + 1);
        })));
    }

    // The signal path, not the handle method: this is what a widget-level close does.
    assert!(crate::close_widget(id), "a mounted widget receives the close signal");
    assert_eq!(
        calls.get(),
        1,
        "a registered on_close must fire when the widget's closed signal is emitted"
    );

    crate::widget::runtime::unregister(id);
}

/// `close()` with nothing registered must not panic.
#[test]
fn closing_a_window_without_a_close_callback_is_not_a_panic() {
    // See `the_window_geometry_mirror_reaches_the_layout_path` for why this uses a private host.
    let host = crate::platform::runtime::fresh_native_platform();
    let id = host.create_window("probe", 0, 0, 320, 240);
    WindowHandle::from_raw(id).close();
}

/// D08-A-01: `remove_callbacks` must disconnect the widget's own click signal,
/// so an explicitly removed handler really stops firing.
#[test]
fn remove_callbacks_unsubscribes_the_production_click_signal() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    let id = crate::widget::runtime::register(Box::new(crate::widget::Button::new(
        "probe".to_string(),
        crate::core::Rect::new(0, 0, 80, 24),
    )))
    .expect("a button mounts");
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    {
        let calls = calls.clone();
        // Register through the real production path, not the legacy table. The
        // slot must be `Send`, so the counter is an `Arc<AtomicUsize>`.
        register_click_callback(id, move || {
            calls.fetch_add(1, Ordering::SeqCst);
        });
    }
    // Sanity: it is connected and fires once.
    let _ = crate::widget::runtime::with_widget_mut(id, |widget| widget.base().clicked.emit());
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the click callback must fire before removal");

    remove_callbacks(id);
    let _ = crate::widget::runtime::with_widget_mut(id, |widget| widget.base().clicked.emit());
    assert_eq!(calls.load(Ordering::SeqCst), 1, "a removed click callback must not fire again");

    crate::widget::runtime::unregister(id);
}

/// D08-A-01: the same for the close signal.
#[test]
fn remove_callbacks_unsubscribes_the_production_close_signal() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    let id = crate::widget::runtime::register(Box::new(crate::widget::Window::new(
        "probe".to_string(),
        crate::core::Rect::new(0, 0, 320, 240),
    )))
    .expect("a window mounts");
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    {
        let calls = calls.clone();
        register_close_callback(id, move || {
            calls.fetch_add(1, Ordering::SeqCst);
        });
    }
    let _ = crate::widget::runtime::with_widget_mut(id, |widget| widget.base().closed.emit());
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the close callback must fire before removal");

    remove_callbacks(id);
    let _ = crate::widget::runtime::with_widget_mut(id, |widget| widget.base().closed.emit());
    assert_eq!(calls.load(Ordering::SeqCst), 1, "a removed close callback must not fire again");

    crate::widget::runtime::unregister(id);
}

/// D08-A-02: a value callback that removes its own subscription during
/// dispatch must not be resurrected by the guard's restore.
#[test]
fn cancelling_a_value_callback_from_inside_it_stays_cancelled() {
    let id: ObjectId = 4310;
    remove_callbacks(id);
    let ran = alloc::rc::Rc::new(core::cell::Cell::new(0usize));
    let counter = ran.clone();
    VALUE_CALLBACKS.with(|map| {
        map.borrow_mut().insert(
            id,
            alloc::vec![alloc::rc::Rc::new(core::cell::RefCell::new(move |_text: &str| {
                counter.set(counter.get() + 1);
                // Remove the subscription from inside the dispatch.
                remove_callbacks(id);
            }))],
        );
    });

    assert!(dispatch_trigger(id, WidgetTriggerKind::ValueChanged), "the callback runs once");
    assert_eq!(ran.get(), 1);
    // The guard must not restore the callbacks the callback itself removed.
    assert!(!dispatch_trigger(id, WidgetTriggerKind::ValueChanged));
    assert_eq!(ran.get(), 1, "a callback that cancelled itself must not run again");
    remove_callbacks(id);
}

/// A panicking value callback must still be restored, because a panic does not
/// change the removal generation (the guard's restore path is unchanged there).
///
/// The existing `a_panicking_value_callback_stays_registered` covers the same
/// guarantee; this variant additionally runs after the generation mechanism was
/// added, pinning that it did not break the panic path.
#[test]
fn a_panicking_value_callback_survives_the_generation_guard() {
    let id: ObjectId = 4311;
    remove_callbacks(id);
    let ran = std::sync::Arc::new(core::sync::atomic::AtomicUsize::new(0));
    let counter = ran.clone();
    VALUE_CALLBACKS.with(|map| {
        map.borrow_mut().insert(
            id,
            alloc::vec![alloc::rc::Rc::new(core::cell::RefCell::new(move |_text: &str| {
                counter.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
                panic!("intentional");
            }))],
        );
    });

    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dispatch_trigger(id, WidgetTriggerKind::ValueChanged);
    }));
    assert_eq!(ran.load(core::sync::atomic::Ordering::SeqCst), 1);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dispatch_trigger(id, WidgetTriggerKind::ValueChanged);
    }));
    assert_eq!(
        ran.load(core::sync::atomic::Ordering::SeqCst),
        2,
        "a panicking callback must stay registered"
    );
    remove_callbacks(id);
}

/// The `WindowState` fields, each with the reason it is allowed to exist.
///
/// # Why this list is a test and not a comment
///
/// Rule #99 says every mirror field is either a *fallback* (the platform may return `None`,
/// and production code reads the mirror in that case) or *deleted*. "Written but never read"
/// is a dangling mirror that drifts into a false fact. The list below is parsed against the
/// struct by the test, so adding a field fails here until someone states which of the two
/// categories it is in -- and the named test is what makes the claim checkable rather than
/// asserted.
///
/// `close_callback` used to be on this list ("authoritative here: `close()` is the only
/// reader"). It was **deleted**: a callback stored in the mirror was a second route a close
/// could travel, and only `WindowHandle::close` produced it — the widget's own `closed` signal
/// never reached it. `on_close` now connects that signal instead, so there is nothing to keep in
/// the mirror.
#[test]
fn every_window_state_field_is_classified_and_backed_by_a_test() {
    /// (field, why it is allowed to exist, the test that proves the reason)
    const CLASSIFICATION: &[(&str, &str, &str)] = &[
        (
            "x",
            "read by `center_on_screen`",
            "the_window_position_mirror_is_read_by_center_on_screen",
        ),
        (
            "y",
            "read by `center_on_screen`",
            "the_window_position_mirror_is_read_by_center_on_screen",
        ),
        (
            "w",
            "fallback: layout size, and `center_on_screen`",
            "the_window_geometry_mirror_reaches_the_layout_path",
        ),
        (
            "h",
            "fallback: layout size, and `center_on_screen`",
            "the_window_geometry_mirror_reaches_the_layout_path",
        ),
        (
            "icon",
            "fallback: 6 backends return `None` from `window_icon`",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "min_w",
            "fallback: 6 backends return `None` from `window_min_size`",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "min_h",
            "fallback: 6 backends return `None` from `window_min_size`",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "max_w",
            "only read: `Platform` has no `window_max_size` read",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "max_h",
            "only read: `Platform` has no `window_max_size` read",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "maximized",
            "fallback via `mirrored_flag`",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "minimized",
            "fallback via `mirrored_flag`",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "fullscreen",
            "fallback via `mirrored_flag`",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "resizable",
            "fallback via `mirrored_flag`",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "decorated",
            "fallback via `mirrored_flag`",
            "every_mirror_backed_getter_defers_to_the_platform_first",
        ),
        (
            "applied",
            "bookkeeping, read by `apply_window_layout`'s repeat-size guard",
            "the_applied_layout_guard_skips_a_repeat_size",
        ),
    ];

    // The test reads its own source file: `include_str!` is resolved relative to the
    // file that contains the macro, which is this one.
    let source = include_str!("window.rs");
    let struct_body = source
        .split_once("struct WindowState {")
        .expect("`WindowState` must still be declared in this file")
        .1
        .split_once('}')
        .expect("`WindowState` must still be a braced struct")
        .0;
    let mut declared: Vec<&str> = struct_body
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            // The struct's fields are `pub(crate)` now that it lives in `window.rs`; the
            // classification table names the field, not its visibility.
            let line = line
                .strip_prefix("pub(crate) ")
                .or_else(|| line.strip_prefix("pub "))
                .unwrap_or(line);
            let (name, _) = line.split_once(':')?;
            let name = name.trim();
            if name.is_empty()
                || name.starts_with("//")
                || !name.ends_with(|c: char| c.is_alphanumeric() || c == '_')
            {
                return None;
            }
            Some(name)
        })
        .collect();
    declared.sort_unstable();

    let mut classified: Vec<&str> = CLASSIFICATION.iter().map(|(f, _, _)| *f).collect();
    classified.sort_unstable();
    assert_eq!(
        declared, classified,
        "every `WindowState` field must be classified with a reason and a named test: a new \
         field is a dangling mirror until someone says which kind it is"
    );

    for (field, reason, test) in CLASSIFICATION {
        assert!(!reason.trim().is_empty(), "`{field}` needs a stated reason");
        assert!(
            source.contains(&format!("fn {test}(")) || TEST_NAMES.contains(test),
            "`{field}` names test `{test}`, which does not exist"
        );
    }
}

/// LY3-01: a repeated pass at the same client size is skipped, a resize re-runs it, and a
/// newly registered layout runs even at an unchanged size.
#[test]
fn the_applied_layout_guard_skips_a_repeat_size() {
    use crate::core::Rect;

    /// A layout that counts how many times it was asked.
    struct Counting(Rc<core::cell::Cell<u32>>);

    impl crate::layout::Layout for Counting {
        fn as_any(&self) -> &dyn core::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
            self
        }
        fn add_widget(&mut self, _widget_id: ObjectId, _stretch: u32) {}
        fn remove_widget(&mut self, _widget_id: ObjectId) {}
        fn update(&self, rect: Rect, widgets: &mut dyn FnMut(ObjectId, Rect)) {
            self.0.set(self.0.get() + 1);
            widgets(1, rect);
        }
        fn arrange(
            &self,
            rect: Rect,
            _children: &[crate::layout::ChildInfo],
            widgets: &mut dyn FnMut(ObjectId, Rect),
        ) {
            self.update(rect, widgets);
        }
        fn arrange_with_context(
            &self,
            rect: Rect,
            _children: &[crate::layout::ChildInfo],
            _context: &crate::layout::LayoutContext,
            widgets: &mut dyn FnMut(ObjectId, Rect),
        ) {
            self.update(rect, widgets);
        }
        fn update_with_context(
            &self,
            rect: Rect,
            _context: &crate::layout::LayoutContext,
            widgets: &mut dyn FnMut(ObjectId, Rect),
        ) {
            self.update(rect, widgets);
        }
    }

    const WINDOW: ObjectId = 0x4C59_0001;
    WINDOW_STATES.with(|map| {
        map.borrow_mut().insert(WINDOW, WindowState { w: 800, h: 600, ..WindowState::default() });
    });
    let runs = Rc::new(core::cell::Cell::new(0));
    LAYOUTS.with(|map| {
        map.borrow_mut().insert(WINDOW, Box::new(Counting(Rc::clone(&runs))));
    });

    apply_window_layout(WINDOW);
    assert_eq!(runs.get(), 1, "the first pass asks the layout");

    apply_window_layout(WINDOW);
    assert_eq!(runs.get(), 1, "an unchanged size must not re-solve the tree (LY3-01)");

    WINDOW_STATES.with(|map| {
        map.borrow_mut().get_mut(&WINDOW).expect("the window state is present").w = 801;
    });
    apply_window_layout(WINDOW);
    assert_eq!(runs.get(), 2, "a resize must re-solve");

    invalidate_applied_layout(WINDOW);
    apply_window_layout(WINDOW);
    assert_eq!(runs.get(), 3, "a freshly registered layout runs even at the same size");

    LAYOUTS.with(|map| map.borrow_mut().remove(&WINDOW));
    WINDOW_STATES.with(|map| map.borrow_mut().remove(&WINDOW));
    LAYOUT_CONTEXT_SCALES.with(|map| map.borrow_mut().remove(&WINDOW));
}

/// The test names this module is expected to define, so the classification table above can be
/// checked from inside the module it describes.
const TEST_NAMES: &[&str] = &[
    "the_window_position_mirror_is_read_by_center_on_screen",
    "the_window_geometry_mirror_reaches_the_layout_path",
    "every_mirror_backed_getter_defers_to_the_platform_first",
    "the_applied_layout_guard_skips_a_repeat_size",
];

/// RW-63: the new handle families are id-backed views of the same object.
#[test]
fn the_new_handles_are_id_backed_views() {
    assert_eq!(CodeEditorHandle::from_raw(7).raw_id(), 7);
    assert_eq!(CanvasHandle::from_raw(8).raw_id(), 8);
    assert_eq!(PropertyGridHandle::from_raw(9).raw_id(), 9);
    assert_eq!(CommandPaletteHandle::from_raw(10).raw_id(), 10);
}

/// RW-63: a handle can read the geometry the widget layer holds.
#[test]
fn a_handle_reads_the_widget_geometry_and_focus() {
    let id = crate::widget::runtime::register(Box::new(crate::widget::Button::new(
        "probe".to_string(),
        crate::core::Rect::new(3, 4, 80, 24),
    )))
    .expect("a button mounts");
    let handle = ButtonHandle::from_raw(id);
    assert_eq!(handle.geometry(), Some(crate::core::Rect::new(3, 4, 80, 24)));
    assert!(!handle.is_focused(), "a fresh control does not own focus");
    assert_eq!(ButtonHandle::from_raw(id + 10_000).geometry(), None);
    crate::widget::runtime::unregister(id);
}

/// RW-63: a handle observes the control's **own** focus signals, not a second state table.
#[test]
fn a_handle_observes_focus_gained_and_lost() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let id = crate::widget::runtime::register(Box::new(crate::widget::Button::new(
        "focus probe".to_string(),
        crate::core::Rect::new(0, 0, 80, 24),
    )))
    .expect("a button mounts");
    let handle = ButtonHandle::from_raw(id);

    let gained = Arc::new(AtomicUsize::new(0));
    let lost = Arc::new(AtomicUsize::new(0));
    assert!(handle.on_focus_gained({
        let counter = Arc::clone(&gained);
        move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    }));
    assert!(handle.on_focus_lost({
        let counter = Arc::clone(&lost);
        move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }
    }));

    // The observer sits on the control's own signal, so RW-45's count can see it — including on
    // a kind like `Button` whose `event_signal_dyn` override answers only for its own arms.
    #[cfg(full_widgets)]
    assert_eq!(crate::signal::subscriber_count(id, "focus_gained"), Some(1));

    assert!(crate::widget::runtime::focus_widget(id));
    assert_eq!(gained.load(Ordering::SeqCst), 1, "gaining focus runs the observer once");
    assert_eq!(lost.load(Ordering::SeqCst), 0);

    // Focusing the control that already owns focus is not a change; the router refuses it.
    assert!(!crate::widget::runtime::focus_widget(id));
    assert_eq!(gained.load(Ordering::SeqCst), 1, "a repeated focus must not re-emit");

    assert!(crate::widget::runtime::clear_focus());
    assert_eq!(lost.load(Ordering::SeqCst), 1, "clearing focus runs the lost observer");

    // An id that names no mounted control has no signal to attach to.
    assert!(!ButtonHandle::from_raw(id + 10_000).on_focus_gained(|| {}));

    // RW-63 uninstall closure: the slot lives on the control's own signal, so unmounting the
    // control takes the slot with it. A late focus request must not reach the old observer.
    crate::widget::runtime::unregister(id);
    assert!(!crate::widget::runtime::focus_widget(id));
    assert!(!crate::widget::runtime::clear_focus());
    assert_eq!(gained.load(Ordering::SeqCst), 1, "a dropped control cannot emit focus again");
    assert_eq!(lost.load(Ordering::SeqCst), 1, "the last clear already ran the lost observer");
}

/// RW-4: the tab handle forwards the typed tab APIs.
#[cfg(widgets_unstripped)]
#[test]
fn the_tab_handle_forwards_the_typed_tab_apis() {
    let id = crate::widget::runtime::register(Box::new(crate::widget::TabWidget::new(
        crate::core::Rect::new(0, 0, 300, 200),
    )))
    .expect("a tab widget mounts");
    let handle = TabWidgetHandle::from_raw(id);

    assert!(handle.insert_tab(0, "A", None));
    assert!(handle.insert_tab(1, "B", None));
    assert_eq!(handle.tab_count(), 2);
    assert!(handle.set_tab_tooltip(0, "First"));
    assert!(handle.set_tab_enabled(0, true));
    assert!(handle.set_tab_visible(1, false));
    assert!(handle.move_tab(0, 1));
    assert!(handle.set_item_icon_source(0, None));

    let saved = handle.save_state().expect("a mounted tab widget serialises");
    assert!(handle.restore_state(&saved));
    assert!(!handle.restore_state(b"bad"), "a malformed blob is refused");

    // An out-of-range index is reported rather than silently dropped.
    assert!(!handle.set_tab_visible(99, true));
    assert!(!handle.set_tab_enabled(99, true));
    assert!(handle.insert_tab(99, "C", None), "an insert past the end appends");
    assert_eq!(handle.tab_count(), 3);

    remove_callbacks(id);
    crate::widget::runtime::unregister(id);
}

/// RW-63: the tool bar handle reaches the item APIs the host previously had to downcast for.
#[cfg(full_widgets)]
#[test]
fn the_tool_bar_handle_reaches_the_item_apis() {
    let id = crate::widget::runtime::register(Box::new(
        crate::widget::menu_toolbar::tool_bar::ToolBar::new(crate::core::Rect::new(0, 0, 300, 36)),
    ))
    .expect("a tool bar mounts");
    let handle = ToolBarHandle::from_raw(id);

    assert_eq!(handle.item_count(), 0);
    assert_eq!(handle.add_action("open", "Open"), Some(0));
    assert_eq!(handle.item_count(), 1);
    assert!(handle.set_item_enabled(0, false));
    assert_eq!(handle.item_enabled(0), Some(false));
    assert!(handle.set_item_tooltip(0, "Open a file"));
    assert!(
        handle.set_orientation(crate::widget::menu_toolbar::tool_bar::ToolBarOrientation::Vertical)
    );
    assert!(handle.set_icon_size(20.0));
    assert!(handle.remove_item(0));
    assert!(!handle.remove_item(0));
    assert!(handle.clear());

    remove_callbacks(id);
    crate::widget::runtime::unregister(id);
}

/// RW-122: a row container's selection has a generic read/write pair, so a preview can capture and
/// restore it the same way it does `scroll_row`.
#[test]
fn selection_row_round_trips_on_a_row_container() {
    let mut list = crate::widget::ListBox::new(crate::core::Rect::new(0, 0, 120, 90));
    list.add_items(alloc::vec![String::from("a"), String::from("b"), String::from("c")]);
    let id = crate::widget::runtime::register(Box::new(list)).expect("a list box mounts");
    let handle = SurfaceHandle::from_raw(id);

    assert_eq!(handle.selection_row(), None, "a fresh list has no selected row");
    assert!(handle.set_selection_row(1));
    assert_eq!(handle.selection_row(), Some(1));

    // A control with no selected-row property answers the honest negative rather than 0/false
    // success.
    let button = crate::widget::runtime::register(Box::new(crate::widget::Button::new(
        String::from("probe"),
        crate::core::Rect::new(0, 0, 80, 24),
    )))
    .expect("a button mounts");
    let button_handle = SurfaceHandle::from_raw(button);
    assert_eq!(button_handle.selection_row(), None);
    assert!(!button_handle.set_selection_row(0));

    crate::widget::runtime::unregister(button);
    remove_callbacks(id);
    crate::widget::runtime::unregister(id);
}

/// RW-123: the typed message-box handle reaches the host label overrides, so a host does not have
/// to downcast the control itself.
#[test]
fn the_message_box_handle_reaches_button_text_overrides() {
    use crate::widget::dialog::message_box::StandardButton;

    let mut box_widget =
        crate::widget::dialog::MessageBox::new(crate::core::Rect::new(0, 0, 360, 180));
    box_widget.set_buttons(alloc::vec![StandardButton::Save]);
    let id = crate::widget::runtime::register(Box::new(box_widget)).expect("a message box mounts");
    let handle = MessageBoxHandle::from_raw(id);

    assert_eq!(
        handle.button_text(StandardButton::Save),
        Some(StandardButton::Save.translated_label())
    );
    assert!(handle.set_button_text(StandardButton::Save, "保存"));
    assert_eq!(handle.button_text(StandardButton::Save).as_deref(), Some("保存"));
    assert!(handle.clear_button_text(StandardButton::Save));
    assert_eq!(
        handle.button_text(StandardButton::Save),
        Some(StandardButton::Save.translated_label())
    );

    crate::widget::runtime::unregister(id);
}

/// A menu-bar trigger callback may re-register itself, and its registration survives a panic.
///
/// # The defect this closes
///
/// `on_triggered` keeps the user closure behind `Arc<Mutex<F>>` and used to call it while holding
/// the lock (W6-39). Re-entering the handle API from inside the callback is ordinary — a host may
/// wire a second observer — and a callback that panicked poisoned the mutex, after which every
/// later trigger was skipped with a warning: the binding died silently. The closure is now taken
/// out of the slot, the lock released, and the closure put back, so neither the re-entry nor the
/// unwind runs under a held lock.
#[cfg(full_widgets)]
#[test]
fn a_menu_bar_callback_survives_reentry_and_a_panic() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let id = crate::widget::runtime::register(Box::new(
        crate::widget::menu_toolbar::menu_bar::MenuBar::new(crate::core::Rect::new(0, 0, 200, 24)),
    ))
    .expect("a menu bar mounts");
    let handle = MenuBarHandle::from_raw(id);
    // Emit the bar's own signal from outside any registry borrow, so the callback really can
    // re-enter the handle API the way a host would.
    let triggered = crate::widget::runtime::read_widget(id, |widget| {
        (widget as &dyn core::any::Any)
            .downcast_ref::<crate::widget::menu_toolbar::menu_bar::MenuBar>()
            .map(|bar| bar.triggered.clone())
    })
    .flatten()
    .expect("the bar's trigger signal is readable");

    let calls = Arc::new(AtomicUsize::new(0));
    let later = Arc::new(AtomicUsize::new(0));
    let first = Arc::clone(&calls);
    let second = Arc::clone(&later);
    let reentered = handle.clone();
    handle.on_triggered(move |_title: String| {
        if first.fetch_add(1, Ordering::SeqCst) == 0 {
            // Re-register from inside the running callback: this must not need the first slot's
            // lock, and the second observer must be installed for the next trigger.
            let second = Arc::clone(&second);
            reentered.on_triggered(move |_title: String| {
                second.fetch_add(1, Ordering::SeqCst);
            });
            panic!("menu callback body panics on purpose");
        }
    });

    let first_emit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        triggered.emit(String::from("File"));
    }));
    assert!(first_emit.is_err(), "the callback's panic must reach the test harness");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // A poisoned callback lock used to make this emission skip the original callback entirely.
    // The take-and-restore guard leaves nothing locked, so both the restored callback and the one
    // registered during the first call run.
    let second_emit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        triggered.emit(String::from("Edit"));
    }));
    assert!(second_emit.is_ok(), "the second trigger must not panic");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "the original callback is still installed");
    assert_eq!(later.load(Ordering::SeqCst), 1, "the re-registered callback runs");

    remove_callbacks(id);
    crate::widget::runtime::unregister(id);
}

/// A list-box context-menu callback has the same re-entry and unwind contract as the menu one.
///
/// `ListBoxHandle::on_context_menu_requested` is one of the sites that keeps its closure behind
/// `Arc<Mutex<F>>`; it used to invoke the closure under the lock, so a re-entering or panicking
/// handler either deadlocked the same API or lost the binding to a poisoned mutex (W6-39).
#[test]
fn a_list_box_context_menu_callback_survives_reentry_and_a_panic() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let id = crate::widget::runtime::register(Box::new(crate::widget::ListBox::new(
        crate::core::Rect::new(0, 0, 120, 90),
    )))
    .expect("a list box mounts");
    let handle = ListBoxHandle::from_raw(id);
    let requested = crate::widget::runtime::read_widget(id, |widget| {
        (widget as &dyn core::any::Any)
            .downcast_ref::<crate::widget::input_widgets::listbox::ListBox>()
            .map(|list| list.context_menu_requested.clone())
    })
    .flatten()
    .expect("the list box's context-menu signal is readable");

    let calls = Arc::new(AtomicUsize::new(0));
    let later = Arc::new(AtomicUsize::new(0));
    let first = Arc::clone(&calls);
    let second = Arc::clone(&later);
    let reentered = handle.clone();
    handle.on_context_menu_requested(move |_pos: crate::core::Point| {
        if first.fetch_add(1, Ordering::SeqCst) == 0 {
            let second = Arc::clone(&second);
            reentered.on_context_menu_requested(move |_pos: crate::core::Point| {
                second.fetch_add(1, Ordering::SeqCst);
            });
            panic!("list-box callback body panics on purpose");
        }
    });

    let point = crate::core::Point { x: 8, y: 12 };
    let first_emit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        requested.emit(point);
    }));
    assert!(first_emit.is_err(), "the callback's panic must reach the test harness");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let second_emit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        requested.emit(point);
    }));
    assert!(second_emit.is_ok(), "the second request must not panic");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "the original callback is still installed");
    assert_eq!(later.load(Ordering::SeqCst), 1, "the re-registered callback runs");

    remove_callbacks(id);
    crate::widget::runtime::unregister(id);
}

/// A tab-strip context-menu callback has the same re-entry and unwind contract as the other two.
///
/// `TabWidgetHandle::on_context_menu_requested` held the same `Arc<Mutex<F>>` across its call
/// (W6-39); a handler that re-entered the API or panicked either deadlocked or lost its binding.
#[cfg(widgets_unstripped)]
#[test]
fn a_tab_strip_context_menu_callback_survives_reentry_and_a_panic() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let id = crate::widget::runtime::register(Box::new(crate::widget::TabWidget::new(
        crate::core::Rect::new(0, 0, 300, 200),
    )))
    .expect("a tab widget mounts");
    let handle = TabWidgetHandle::from_raw(id);
    let requested = crate::widget::runtime::read_widget(id, |widget| {
        (widget as &dyn core::any::Any)
            .downcast_ref::<crate::widget::TabWidget>()
            .map(|tabs| tabs.context_menu_requested.clone())
    })
    .flatten()
    .expect("the tab strip's context-menu signal is readable");

    let calls = Arc::new(AtomicUsize::new(0));
    let later = Arc::new(AtomicUsize::new(0));
    let first = Arc::clone(&calls);
    let second = Arc::clone(&later);
    let reentered = handle.clone();
    handle.on_context_menu_requested(move |_pos: crate::core::Point| {
        if first.fetch_add(1, Ordering::SeqCst) == 0 {
            let second = Arc::clone(&second);
            reentered.on_context_menu_requested(move |_pos: crate::core::Point| {
                second.fetch_add(1, Ordering::SeqCst);
            });
            panic!("tab-strip callback body panics on purpose");
        }
    });

    let point = crate::core::Point { x: 16, y: 6 };
    let first_emit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        requested.emit(point);
    }));
    assert!(first_emit.is_err(), "the callback's panic must reach the test harness");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let second_emit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        requested.emit(point);
    }));
    assert!(second_emit.is_ok(), "the second request must not panic");
    assert_eq!(calls.load(Ordering::SeqCst), 2, "the original callback is still installed");
    assert_eq!(later.load(Ordering::SeqCst), 1, "the re-registered callback runs");

    remove_callbacks(id);
    crate::widget::runtime::unregister(id);
}

/// The cross-thread click and close callbacks survive a re-entry and an unwind.
///
/// # The defect this closes
///
/// These are the two sites that keep a std `Mutex` on purpose, so another thread can reach the
/// closure (`on_click_cross_thread` / `on_close_cross_thread`). Both used to lock it across the
/// user call: a callback that re-registered itself ran under the lock, and a callback that
/// panicked poisoned it, after which every later click or close was skipped with a warning. The
/// closure is now taken out of the slot before it runs and restored afterwards.
#[test]
fn cross_thread_callbacks_survive_reentry_and_a_panic() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let id = crate::widget::runtime::register(Box::new(crate::widget::Button::new(
        String::from("probe"),
        crate::core::Rect::new(0, 0, 80, 24),
    )))
    .expect("a button mounts");
    let handle = ButtonHandle::from_raw(id);
    let clicked = crate::widget::runtime::read_widget(id, |widget| widget.base().clicked.clone())
        .expect("the button's click signal is readable");
    let closed = crate::widget::runtime::read_widget(id, |widget| widget.base().closed.clone())
        .expect("the button's close signal is readable");

    let clicks = Arc::new(AtomicUsize::new(0));
    let later = Arc::new(AtomicUsize::new(0));
    let first = Arc::clone(&clicks);
    let second = Arc::clone(&later);
    let reentered = handle.clone();
    handle.on_click_cross_thread(move || {
        if first.fetch_add(1, Ordering::SeqCst) == 0 {
            let second = Arc::clone(&second);
            reentered.on_click_cross_thread(move || {
                second.fetch_add(1, Ordering::SeqCst);
            });
            panic!("cross-thread click callback panics on purpose");
        }
    });

    let first_click = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        clicked.emit();
    }));
    assert!(first_click.is_err(), "the callback's panic must reach the test harness");
    assert_eq!(clicks.load(Ordering::SeqCst), 1);

    let second_click = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        clicked.emit();
    }));
    assert!(second_click.is_ok(), "the second click must not panic");
    assert_eq!(clicks.load(Ordering::SeqCst), 2, "the original callback is still installed");
    assert_eq!(later.load(Ordering::SeqCst), 1, "the re-registered callback runs");

    // The close site has the same shape and the same guarantee.
    let closes = Arc::new(AtomicUsize::new(0));
    let close_count = Arc::clone(&closes);
    handle.on_close_cross_thread(move || {
        close_count.fetch_add(1, Ordering::SeqCst);
        panic!("cross-thread close callback panics on purpose");
    });
    let first_close = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        closed.emit();
    }));
    assert!(first_close.is_err(), "the close callback's panic must reach the test harness");
    let second_close = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        closed.emit();
    }));
    assert!(second_close.is_err(), "the close callback must still be installed");
    assert_eq!(closes.load(Ordering::SeqCst), 2, "the close callback ran twice, not once");

    remove_callbacks(id);
    crate::widget::runtime::unregister(id);
}
