// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! GTK window and input delivery for directly owned mini backends.

use super::types::{LinuxHandleKind, LinuxPlatform};
use crate::compat::{Mutex, VecDeque};
use crate::core::MutexExt;
use crate::event::Event;
use crate::platform::portable::FrameBuffer;
use gtk::prelude::*;
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

pub(crate) struct MiniDisplayWatch {
    display: gtk::gdk::Display,
    signals: [Option<gtk::glib::SignalHandlerId>; 3],
}

impl MiniDisplayWatch {
    fn new(display: &gtk::gdk::Display, ime: Weak<super::mini_ime::MiniGtkIme>) -> Self {
        let closed_ime = ime.clone();
        let closed = display.connect_closed(move |_, _| {
            if let Some(ime) = closed_ime.upgrade() {
                ime.set_host_ready(false);
            }
        });
        let added_ime = ime.clone();
        let added = display.connect_seat_added(move |display, _| {
            if let Some(ime) = added_ime.upgrade() {
                ime.set_host_ready(!display.is_closed());
            }
        });
        let removed = display.connect_seat_removed(move |display, removed| {
            if let Some(ime) = ime.upgrade() {
                let has_seat = display.list_seats().iter().any(|candidate| candidate != removed);
                let ready = !display.is_closed() && has_seat;
                ime.set_host_ready(ready);
                if !ready && !display.is_closed() {
                    ime.sync_gtk_contexts();
                }
            }
        });
        Self { display: display.clone(), signals: [Some(closed), Some(added), Some(removed)] }
    }
}

impl Drop for MiniDisplayWatch {
    fn drop(&mut self) {
        // GDK disposes these handlers when the display closes.
        if self.display.is_closed() {
            return;
        }
        for signal in &mut self.signals {
            if let Some(signal) = signal.take() {
                self.display.disconnect(signal);
            }
        }
    }
}

/// Events delivered to a mini host that owns its controls directly.
#[derive(Debug, Clone)]
pub enum LinuxWindowEvent {
    /// GTK changed the toplevel's keyboard focus.
    Focus {
        /// Backend window identifier.
        window: u64,
        /// Whether the window is active.
        focused: bool,
    },
    /// GTK allocated a new client size.
    Resize {
        /// Backend window identifier.
        window: u64,
        /// Client width in logical pixels.
        width: u32,
        /// Client height in logical pixels.
        height: u32,
    },
    /// GTK requested a close; the host decides whether to destroy the window.
    CloseRequested {
        /// Backend window identifier.
        window: u64,
    },
    /// A non-IME input event for the host to route to its controls.
    Input {
        /// Backend window identifier.
        window: u64,
        /// The translated input event.
        event: Event,
    },
}

impl LinuxWindowEvent {
    fn window(&self) -> u64 {
        match self {
            Self::Focus { window, .. }
            | Self::Resize { window, .. }
            | Self::CloseRequested { window }
            | Self::Input { window, .. } => *window,
        }
    }
}

#[derive(Default)]
pub(crate) struct MiniEventQueue {
    live: BTreeSet<u64>,
    events: VecDeque<LinuxWindowEvent>,
}

impl MiniEventQueue {
    fn push(&mut self, event: LinuxWindowEvent) -> bool {
        if self.live.contains(&event.window()) {
            self.events.push_back(event);
            return true;
        }
        false
    }

    pub(crate) fn remove_window(&mut self, window: u64) {
        self.live.remove(&window);
        self.events.retain(|event| event.window() != window);
    }
}

fn queue(events: &Arc<Mutex<MiniEventQueue>>, event: LinuxWindowEvent) {
    if events.lock_guard().push(event) {
        crate::platform::frame_wait::wake();
    }
}

impl LinuxPlatform {
    pub(crate) fn watch_mini_display(&self) {
        let display = gtk::gdk::Display::default().filter(|display| !display.is_closed());
        let ready = display.as_ref().is_some_and(|display| display.default_seat().is_some());
        self.native.with(|native| {
            if native.mini_display_watch.as_ref().map(|watch| &watch.display) == display.as_ref() {
                return;
            }
            native.mini_display_watch = display
                .as_ref()
                .map(|display| MiniDisplayWatch::new(display, Arc::downgrade(&self.mini_ime)));
        });
        self.mini_ime.set_host_ready(ready);
    }

    /// Installs or removes IME delivery for host-owned mini widgets.
    ///
    /// IME capability indicates that a handler, display and seat are present.
    /// `ImeBridge::is_active` indicates that the focused control has a GTK
    /// input context; neither guarantees that an external input-method service
    /// has finished setting up its context. In particular, input immediately
    /// after a keyboard hotplug is not yet reliably delivered to the IME.
    pub fn set_ime_event_handler(&self, handler: Option<super::MiniGtkImeHandler>) {
        self.mini_ime.set_delivery(handler);
    }

    /// Returns the next GTK window or non-IME input event.
    ///
    /// The host runs the backend on the GTK thread and routes input to its own controls.
    pub fn poll_window_event(&self) -> Option<LinuxWindowEvent> {
        self.mini_events.lock_guard().events.pop_front()
    }

    /// Updates the window's reusable RGBA frame on the GTK thread.
    ///
    /// The callback draws directly into the retained buffer and returns `true` when the frame
    /// is ready. This avoids copying a second full frame on allocation-frugal hosts.
    /// A nested update of the same window is rejected. If the callback destroys the window,
    /// this returns `false`; a GTK draw reentered during the callback is queued for later.
    pub fn update_frame(&self, window: u64, update: impl FnOnce(&mut FrameBuffer) -> bool) -> bool {
        if !gtk::is_initialized_main_thread() {
            log::error!("[linux] update_frame must run on the GTK thread");
            return false;
        }
        let Some((target, area)) = self.native.with(|native| {
            let Some(target) = native.mini_frames.get(&window).cloned() else {
                log::error!("[linux] update_frame: unknown window {window}");
                return None;
            };
            let Some(area) = native.window_painters.get(&window).cloned() else {
                log::error!("[linux] update_frame: window {window} has no drawing area");
                return None;
            };
            Some((target, area))
        }) else {
            return false;
        };
        let Ok(mut frame) = target.try_borrow_mut() else {
            log::error!("[linux] update_frame: window {window} is already drawing");
            return false;
        };
        if !update(&mut frame) {
            log::error!("[linux] update_frame: drawing failed for window {window}");
            return false;
        }
        let geometry = frame.geometry();
        if geometry.width == 0 || geometry.height == 0 {
            log::error!("[linux] update_frame: empty frame for window {window}");
            return false;
        }
        drop(frame);
        if !self.native.with(|native| {
            native
                .mini_frames
                .get(&window)
                .is_some_and(|current| std::rc::Rc::ptr_eq(current, &target))
        }) {
            log::error!("[linux] update_frame: window {window} was destroyed during drawing");
            return false;
        }
        area.queue_draw();
        true
    }
}

pub(crate) fn create_window(
    platform: &LinuxPlatform,
    id: u64,
    title: &str,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
) -> bool {
    if !gtk::is_initialized_main_thread() {
        // A host without a display, or a caller off the toolkit thread, cannot build a
        // GTK toplevel. Like the desktop GTK path, keep the state-only window record so
        // the id stays addressable and text/geometry stay consistent.
        log::debug!(
            "[linux] mini GTK create_window: GTK is not initialized on this thread; \
             registering a state-only window (id={id})"
        );
        return true;
    }
    let (Ok(width_native), Ok(height_native)) = (i32::try_from(width), i32::try_from(height))
    else {
        log::error!("[linux] create_window: dimensions exceed GTK limits");
        return false;
    };
    if width_native <= 0 || height_native <= 0 {
        log::error!("[linux] create_window: dimensions must be nonzero");
        return false;
    }
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title(title);
    window.set_default_size(width_native, height_native);
    window.move_(x, y);
    let area = gtk::DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_can_focus(true);
    area.add_events(
        gtk::gdk::EventMask::BUTTON_PRESS_MASK
            | gtk::gdk::EventMask::BUTTON_RELEASE_MASK
            | gtk::gdk::EventMask::POINTER_MOTION_MASK
            | gtk::gdk::EventMask::SCROLL_MASK
            | gtk::gdk::EventMask::KEY_PRESS_MASK
            | gtk::gdk::EventMask::KEY_RELEASE_MASK
            | gtk::gdk::EventMask::LEAVE_NOTIFY_MASK,
    );
    area.connect_map(|area| area.grab_focus());
    window.add(&area);

    let frame = std::rc::Rc::new(core::cell::RefCell::new(FrameBuffer::new()));
    let draw_frame = std::rc::Rc::clone(&frame);
    area.connect_draw(move |area, context| {
        let Ok(frame) = draw_frame.try_borrow() else {
            log::warn!("[linux] mini GTK: deferring a draw while the frame is being updated");
            area.queue_draw();
            return gtk::glib::Propagation::Proceed;
        };
        let geometry = frame.geometry();
        if geometry.width != 0 && geometry.height != 0 {
            super::mini_blit::blit_rgba(context, &frame);
        }
        gtk::glib::Propagation::Proceed
    });

    let ime = super::mini_ime::MiniGtkIme::attach(&platform.mini_ime, &area, id);
    let key_ime = std::rc::Rc::downgrade(&ime);
    let events = Arc::clone(&platform.mini_events);
    window.connect_key_press_event(move |_, event| {
        if key_ime
            .upgrade()
            .is_some_and(|ime| ime.borrow().as_ref().is_some_and(|ime| ime.filter_keypress(event)))
        {
            return gtk::glib::Propagation::Stop;
        }
        let modifiers = super::key_input::modifier_bits(event);
        let translated = if let Some(ch) = super::key_input::printable_char(event) {
            let mut buffer = [0; 4];
            Event::text_input(ch.encode_utf8(&mut buffer) as &str)
        } else {
            Event::key_press(
                super::key_input::logical_key(
                    *event.keyval(),
                    super::key_input::is_control_chord(modifiers),
                ),
                modifiers,
            )
        };
        queue(&events, LinuxWindowEvent::Input { window: id, event: translated });
        gtk::glib::Propagation::Stop
    });
    let key_ime = std::rc::Rc::downgrade(&ime);
    let events = Arc::clone(&platform.mini_events);
    window.connect_key_release_event(move |_, event| {
        if key_ime
            .upgrade()
            .is_some_and(|ime| ime.borrow().as_ref().is_some_and(|ime| ime.filter_keypress(event)))
        {
            return gtk::glib::Propagation::Stop;
        }
        let modifiers = super::key_input::modifier_bits(event);
        let key = super::key_input::logical_key(
            *event.keyval(),
            super::key_input::is_control_chord(modifiers),
        );
        queue(
            &events,
            LinuxWindowEvent::Input { window: id, event: Event::key_release(key, modifiers) },
        );
        gtk::glib::Propagation::Stop
    });
    let events = Arc::clone(&platform.mini_events);
    area.connect_button_press_event(move |area, event| {
        area.grab_focus();
        let (x, y) = event.position();
        let event = Event::mouse_press_with(
            x as i32,
            y as i32,
            event.button(),
            super::key_input::modifier_state_bits(event.state()),
        );
        queue(&events, LinuxWindowEvent::Input { window: id, event });
        gtk::glib::Propagation::Proceed
    });
    let events = Arc::clone(&platform.mini_events);
    area.connect_button_release_event(move |_, event| {
        let (x, y) = event.position();
        let event = Event::mouse_release(
            x as i32,
            y as i32,
            event.button(),
            super::key_input::modifier_state_bits(event.state()),
        );
        queue(&events, LinuxWindowEvent::Input { window: id, event });
        gtk::glib::Propagation::Proceed
    });
    let events = Arc::clone(&platform.mini_events);
    area.connect_motion_notify_event(move |_, event| {
        let (x, y) = event.position();
        queue(
            &events,
            LinuxWindowEvent::Input { window: id, event: Event::mouse_move(x as i32, y as i32) },
        );
        gtk::glib::Propagation::Proceed
    });
    let events = Arc::clone(&platform.mini_events);
    area.connect_scroll_event(move |_, event| {
        let (dx, dy) = match event.direction() {
            gtk::gdk::ScrollDirection::Up => (0.0, -1.0),
            gtk::gdk::ScrollDirection::Down => (0.0, 1.0),
            gtk::gdk::ScrollDirection::Left => (-1.0, 0.0),
            gtk::gdk::ScrollDirection::Right => (1.0, 0.0),
            _ => event.delta(),
        };
        let event = Event::Wheel {
            delta: crate::core::Point::new(dx.round() as i32, dy.round() as i32),
            modifiers: super::key_input::modifier_state_bits(event.state()),
        };
        queue(&events, LinuxWindowEvent::Input { window: id, event });
        gtk::glib::Propagation::Proceed
    });
    let events = Arc::clone(&platform.mini_events);
    let state = Arc::clone(&platform.state);
    window.connect_size_allocate(move |_, allocation| {
        let width = allocation.width().max(0) as u32;
        let height = allocation.height().max(0) as u32;
        let Some((x, y, _, _)) = state.widget_geometry(id) else {
            log::error!("[linux] mini GTK resize for unknown window {id}");
            return;
        };
        if !state.is_kind(id, LinuxHandleKind::Window)
            || !state.set_geometry(id, x, y, width, height)
        {
            log::error!("[linux] rejected mini GTK resize for window {id}");
            return;
        }
        queue(&events, LinuxWindowEvent::Resize { window: id, width, height });
    });
    let events = Arc::clone(&platform.mini_events);
    window.connect_delete_event(move |_, _| {
        queue(&events, LinuxWindowEvent::CloseRequested { window: id });
        gtk::glib::Propagation::Stop
    });
    let events = Arc::clone(&platform.mini_events);
    let bridge = Arc::clone(&platform.mini_ime);
    let focus_ime = std::rc::Rc::downgrade(&ime);
    window.connect_notify_local(Some("is-active"), move |window, _| {
        let focused = window.is_active();
        bridge.set_window_focus(id, focused);
        if !focused {
            if let Some(slot) = focus_ime.upgrade() {
                match slot.try_borrow_mut() {
                    Ok(slot) => {
                        if let Some(context) = slot.as_ref() {
                            context.sync();
                        }
                    }
                    Err(_) => {
                        log::warn!("[gtk mini IME] deferring focus-out during key dispatch");
                    }
                }
            }
        }
        queue(&events, LinuxWindowEvent::Focus { window: id, focused });
    });
    platform.mini_events.lock_guard().live.insert(id);
    platform.native.with(|native| {
        native.windows.insert(id, window.clone());
        native.window_painters.insert(id, area);
        native.mini_frames.insert(id, frame);
        native.ime_contexts.insert(id, ime);
        native.widgets.insert(id, window.upcast::<gtk::Widget>());
    });
    platform.native.insert_window(id);
    platform.state.set_visible(id, false);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::portable::SurfaceGeometry;
    use crate::platform::{Platform, WidgetTriggerKind};

    #[test]
    fn mini_queue_preserves_order_and_purges_destroyed_windows() {
        let mut events = MiniEventQueue::default();
        events.live.insert(1);
        events.live.insert(2);
        events.push(LinuxWindowEvent::Focus { window: 1, focused: true });
        events.push(LinuxWindowEvent::Resize { window: 2, width: 40, height: 30 });
        events.push(LinuxWindowEvent::CloseRequested { window: 1 });
        events.remove_window(1);
        events.push(LinuxWindowEvent::Focus { window: 1, focused: false });
        assert!(matches!(
            events.events.pop_front(),
            Some(LinuxWindowEvent::Resize { window: 2, width: 40, height: 30 })
        ));
        assert!(events.events.is_empty());
    }

    #[test]
    fn mini_resize_updates_owned_window_and_reports_trigger() {
        let platform = LinuxPlatform::new();
        let window = platform.insert_widget(LinuxHandleKind::Window, "mini", 7, 9, 80, 60);
        assert!(!platform.queue_resize_trigger(0, 100, 50));
        assert!(platform.queue_resize_trigger(window, 100, 50));
        assert_eq!(platform.window_client_size(window), Some((100, 50)));
        assert_eq!(platform.state.widget_geometry(window), Some((7, 9, 100, 50)));
        let event = platform.poll_widget_trigger_event().expect("resize trigger");
        assert_eq!((event.widget_id, event.kind), (window, WidgetTriggerKind::Resized));
    }

    #[test]
    #[ignore = "requires a process without a GTK display"]
    fn mini_ime_handler_alone_does_not_claim_a_display() {
        assert!(std::env::var_os("DISPLAY").is_none());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_none());
        assert!(!gtk::is_initialized(), "run this test in a fresh process");
        let platform = LinuxPlatform::new();
        platform.set_ime_event_handler(Some(Arc::new(|_, _| true)));
        platform.init();
        assert!(!platform.capabilities().ime, "a handler cannot replace a GTK display");
        assert!(platform.ime_bridge().is_none());
        platform.set_ime_event_handler(None);
    }

    #[test]
    #[ignore = "requires an isolated GTK display without a seat"]
    fn mini_ime_handler_alone_does_not_claim_a_seat() {
        assert!(gtk::init().is_ok(), "test requires an isolated GTK display");
        let display = gtk::gdk::Display::default().expect("GTK display");
        assert!(display.default_seat().is_none(), "test requires a display without a seat");
        let platform = LinuxPlatform::new();
        platform.set_ime_event_handler(Some(Arc::new(|_, _| true)));
        platform.init();
        assert!(!platform.capabilities().ime, "a handler cannot replace a GTK seat");
        assert!(platform.ime_bridge().is_none());
        platform.set_ime_event_handler(None);
    }

    #[test]
    #[ignore = "requires an isolated GTK display that can be closed"]
    fn mini_ime_capability_is_revoked_when_display_closes() {
        let platform = LinuxPlatform::new();
        platform.init();
        platform.init();
        platform.set_ime_event_handler(Some(Arc::new(|_, _| true)));
        assert!(platform.capabilities().ime, "test requires a GTK display and seat");
        let display = gtk::gdk::Display::default().expect("private GTK display");
        display.close();
        assert!(!platform.capabilities().ime, "closed displays cannot provide IME");
        assert!(platform.ime_bridge().is_none());
    }

    #[test]
    #[ignore = "requires an isolated GTK display with a seat"]
    fn mini_ime_capability_tracks_seat_signals() {
        let platform = LinuxPlatform::new();
        platform.init();
        platform.set_ime_event_handler(Some(Arc::new(|_, _| true)));
        let other = LinuxPlatform::new();
        other.init();
        other.set_ime_event_handler(Some(Arc::new(|_, _| true)));
        let display = gtk::gdk::Display::default().expect("private GTK display");
        let seat = display.default_seat().expect("private GTK seat");
        assert_eq!(display.list_seats().len(), 1, "test requires exactly one seat");
        assert!(platform.capabilities().ime);
        assert!(other.capabilities().ime);
        display.emit_by_name::<()>("seat-removed", &[&seat]);
        assert!(!platform.capabilities().ime, "removing the only seat must revoke IME");
        assert!(!other.capabilities().ime);
        assert!(platform.ime_bridge().is_none());
        drop(platform);
        display.emit_by_name::<()>("seat-added", &[&seat]);
        assert!(other.capabilities().ime, "adding a seat must restore IME");
        assert!(other.ime_bridge().is_some());
        other.set_ime_event_handler(None);
    }

    #[test]
    #[ignore = "requires an isolated GTK display with a seat"]
    fn mini_ime_rejects_retained_bridge_after_seat_removal() {
        check_mini_ime_seat_removal(false);
    }

    #[test]
    #[ignore = "requires an isolated GTK display with a seat"]
    fn mini_ime_seat_removal_defers_if_key_dispatch_is_busy() {
        check_mini_ime_seat_removal(true);
    }

    fn check_mini_ime_seat_removal(busy: bool) {
        use crate::platform::ime::ImeComposition;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        let platform = LinuxPlatform::new();
        platform.init();
        let window = platform.create_window("mini-ime-seat", 0, 0, 100, 80);
        assert_ne!(window, 0);
        assert!(platform.set_widget_visible(window, true));
        let area = platform.native.with(|native| native.window_painters[&window].clone());
        let context = gtk::glib::MainContext::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !area.is_mapped() && Instant::now() < deadline {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(area.is_mapped(), "window must be mapped");
        let (sender, receiver) = mpsc::channel();
        platform.set_ime_event_handler(Some(Arc::new(move |_, event| {
            sender.send(event.clone()).is_ok()
        })));
        platform.mini_ime.set_window_focus(window, true);
        let ime = platform.ime_bridge().expect("ready IME");
        ime.focus_in(101);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ime.is_active() && Instant::now() < deadline {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ime.is_active(), "IME must be active before seat removal");
        ime.set_composition(&ImeComposition {
            text: "ni".into(),
            cursor_position: Some(2),
            selection_length: 0,
        });
        assert!(matches!(receiver.try_recv(), Ok(Event::ImePreedit { text, .. }) if text == "ni"));
        let display = gtk::gdk::Display::default().expect("private GTK display");
        let seat = display.default_seat().expect("private GTK seat");
        assert_eq!(display.list_seats().len(), 1);
        let slot = platform.native.with(|native| native.ime_contexts[&window].clone());
        let dispatch = busy.then(|| slot.borrow());
        display.emit_by_name::<()>("seat-removed", &[&seat]);
        assert!(!platform.capabilities().ime);
        assert!(!ime.is_active(), "retained IME bridge must become inactive");
        assert_eq!(
            slot.borrow().as_ref().is_some_and(|context| context.has_gtk_route()),
            busy,
            "seat removal GTK context focus-out timing"
        );
        if busy {
            for _ in 0..3 {
                std::thread::sleep(Duration::from_millis(15));
                for _ in 0..20 {
                    if !context.pending() {
                        break;
                    }
                    context.iteration(false);
                }
            }
            assert!(
                slot.borrow().as_ref().is_some_and(|context| context.has_gtk_route()),
                "idle sync must not reenter a borrowed GTK IME context"
            );
        }
        drop(dispatch);
        let deadline = Instant::now() + Duration::from_secs(5);
        while slot.borrow().as_ref().is_some_and(|context| context.has_gtk_route())
            && Instant::now() < deadline
        {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!slot.borrow().as_ref().is_some_and(|context| context.has_gtk_route()));
        assert!(
            matches!(receiver.try_recv(), Ok(Event::ImePreedit { text, .. }) if text.is_empty())
        );
        ime.commit_text("stale");
        assert!(receiver.try_recv().is_err(), "removed seat must not deliver commits");
        display.emit_by_name::<()>("seat-added", &[&seat]);
        assert!(platform.capabilities().ime);
        assert!(!ime.is_active(), "restoring a seat must not restore stale focus");
        platform.mini_ime.set_window_focus(window, true);
        ime.focus_in(101);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ime.is_active() && Instant::now() < deadline {
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ime.is_active(), "IME must recover after the host restores focus");
        ime.commit_text("restored");
        assert!(matches!(receiver.try_recv(), Ok(Event::ImeCommit { text }) if text == "restored"));
        assert!(platform.destroy_widget(window));
    }

    #[test]
    #[ignore = "requires an isolated GTK display with window focus"]
    fn mini_ime_focus_out_immediately_clears_gtk_context() {
        check_mini_ime_focus_out(false);
    }

    #[test]
    #[ignore = "requires an isolated GTK display with window focus"]
    fn mini_ime_focus_out_defers_if_key_dispatch_is_busy() {
        check_mini_ime_focus_out(true);
    }

    fn check_mini_ime_focus_out(busy: bool) {
        use std::cell::Cell;
        use std::rc::Rc;
        use std::time::{Duration, Instant};

        let platform = LinuxPlatform::new();
        platform.init();
        let first = platform.create_window("first-ime-window", 0, 0, 100, 80);
        assert_ne!(first, 0);
        assert!(platform.set_widget_visible(first, true));
        let main = gtk::glib::MainContext::default();
        let (window, slot) = platform
            .native
            .with(|native| (native.windows[&first].clone(), native.ime_contexts[&first].clone()));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !window.is_active() && Instant::now() < deadline {
            main.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(window.is_active(), "first window must receive focus");
        platform.set_ime_event_handler(Some(Arc::new(|_, _| true)));
        let ime = platform.ime_bridge().expect("ready IME");
        ime.focus_in(101);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ime.is_active() && Instant::now() < deadline {
            main.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ime.is_active(), "first window must have an active IME");
        let observed = Rc::new(Cell::new(None));
        let on_focus_out = observed.clone();
        let observed_slot = slot.clone();
        window.connect_notify_local(Some("is-active"), move |window, _| {
            if !window.is_active() {
                let context = observed_slot.borrow();
                on_focus_out.set(Some(context.as_ref().is_some_and(|ime| ime.has_gtk_route())));
            }
        });
        let dispatch = busy.then(|| slot.borrow());
        let second = platform.create_window("second-ime-window", 0, 0, 100, 80);
        assert_ne!(second, 0);
        assert!(platform.set_widget_visible(second, true));
        let deadline = Instant::now() + Duration::from_secs(5);
        while observed.get().is_none() && Instant::now() < deadline {
            main.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(observed.get(), Some(busy), "old GTK IME focus-out timing");
        drop(dispatch);
        let deadline = Instant::now() + Duration::from_secs(5);
        while slot.borrow().as_ref().is_some_and(|ime| ime.has_gtk_route())
            && Instant::now() < deadline
        {
            main.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!slot.borrow().as_ref().is_some_and(|ime| ime.has_gtk_route()));
        assert!(platform.destroy_widget(second));
        assert!(platform.destroy_widget(first));
    }

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn mini_frame_update_rejects_reentrancy_and_window_destruction() {
        let platform = LinuxPlatform::new();
        platform.init();
        let window = platform.create_window("mini-frame-reentrancy", 0, 0, 32, 32);
        assert_ne!(window, 0);
        let updated = platform.update_frame(window, |frame| {
            assert!(frame.resize(SurfaceGeometry::tight(2, 2)));
            assert!(!platform.update_frame(window, |_| true));
            assert!(platform.destroy_widget(window));
            true
        });
        assert!(!updated, "a destroyed window cannot accept the updated frame");
        assert!(!platform.update_frame(window, |_| true));
    }

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn mini_frame_update_allows_reentrant_gtk_draw() {
        const CHILD: &str = "RW_TEST_MINI_REENTRANT_DRAW_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "platform::linux::mini::tests::mini_frame_update_allows_reentrant_gtk_draw",
                    "--ignored",
                    "--test-threads=1",
                ])
                .env(CHILD, "1")
                .output()
                .expect("run reentrant GTK draw in a child");
            assert!(
                result.status.success(),
                "reentrant draw failed: {}\n{}",
                std::string::String::from_utf8_lossy(&result.stdout),
                std::string::String::from_utf8_lossy(&result.stderr)
            );
            return;
        }

        let platform = LinuxPlatform::new();
        platform.init();
        let window = platform.create_window("mini-reentrant-draw", 0, 0, 32, 32);
        assert_ne!(window, 0);
        assert!(platform.set_widget_visible(window, true));
        let area = platform.native.with(|native| native.window_painters[&window].clone());
        let draws = std::rc::Rc::new(core::cell::Cell::new(0));
        let observed_draws = std::rc::Rc::clone(&draws);
        area.connect_draw(move |_, _| {
            observed_draws.set(observed_draws.get() + 1);
            gtk::glib::Propagation::Proceed
        });
        let main_context = gtk::glib::MainContext::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while draws.get() == 0 && std::time::Instant::now() < deadline {
            main_context.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(draws.get() > 0, "the initial GTK draw was not delivered");
        let mut surface =
            gtk::cairo::ImageSurface::create(gtk::cairo::Format::Rgb24, 2, 2).unwrap();
        let context = gtk::cairo::Context::new(&surface).unwrap();
        assert!(platform.update_frame(window, |frame| {
            assert!(frame.resize(SurfaceGeometry::tight(2, 2)));
            for pixel in frame.frame_mut().as_chunks_mut::<4>().0 {
                pixel.copy_from_slice(&[255, 0, 0, 255]);
            }
            let _: bool = area.emit_by_name("draw", &[&context]);
            true
        }));
        let initial_draws = draws.get();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while draws.get() == initial_draws && std::time::Instant::now() < deadline {
            main_context.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(draws.get() > initial_draws, "the deferred GTK draw was not delivered");
        let _: bool = area.emit_by_name("draw", &[&context]);
        drop(context);
        let pixels = surface.data().expect("read painted frame");
        #[cfg(target_endian = "little")]
        assert_eq!(&pixels[..4], &[0, 0, 255, 255]);
        #[cfg(target_endian = "big")]
        assert_eq!(&pixels[..4], &[255, 255, 0, 0]);
        drop(pixels);
        assert!(platform.destroy_widget(window));
    }

    #[test]
    #[ignore = "requires isolated Sway, Fcitx5, D-Bus, and a virtual keyboard"]
    fn live_fcitx_ime_reaches_a_mini_owned_line_edit() {
        live_fcitx_ime_case(false);
    }

    #[test]
    #[ignore = "requires isolated Sway, Fcitx5, D-Bus, and a virtual keyboard"]
    fn live_fcitx_wubi_ime_reaches_a_mini_owned_line_edit() {
        live_fcitx_ime_case_with(false, "wbx", "aaaa", "a", "aaaa", "工");
    }

    #[test]
    #[ignore = "requires isolated Sway, Fcitx5, D-Bus, and a virtual keyboard"]
    fn live_fcitx_ime_survives_keyboard_hotplug() {
        live_fcitx_ime_case(false);
        live_fcitx_ime_case(true);
    }

    fn live_fcitx_ime_case(hotplug: bool) {
        live_fcitx_ime_case_with(hotplug, "pinyin", "ni", "n", "ni", "你");
    }

    fn live_fcitx_ime_case_with(
        hotplug: bool,
        input_method: &'static str,
        input: &'static str,
        first_preedit: &'static str,
        full_preedit: &'static str,
        committed: &'static str,
    ) {
        use crate::event::EventHandler;
        use crate::widget::input_widgets::lineedit::LineEdit;
        use crate::widget::Widget;
        use std::io::Write;
        use std::process::Stdio;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        struct Keyboard(std::process::Child);
        impl Drop for Keyboard {
            fn drop(&mut self) {
                match self.0.try_wait() {
                    Ok(Some(_)) => (),
                    Ok(None) => {
                        if let Err(error) = self.0.kill() {
                            eprintln!("failed to stop virtual keyboard: {error}");
                        }
                        if let Err(error) = self.0.wait() {
                            eprintln!("failed to reap virtual keyboard: {error}");
                        }
                    }
                    Err(error) => eprintln!("failed to check virtual keyboard: {error}"),
                }
            }
        }

        fn start_keyboard() -> Keyboard {
            let wtype = std::env::var_os("RW_WTYPE").expect("private wtype");
            let swaymsg = std::env::var_os("RW_SWAYMSG").expect("private swaymsg");
            let keyboard_count = || {
                let output = std::process::Command::new(&swaymsg)
                    .args(["-t", "get_inputs"])
                    .output()
                    .expect("list private compositor inputs");
                assert!(output.status.success(), "swaymsg failed: {output:?}");
                std::str::from_utf8(&output.stdout)
                    .expect("sway input JSON")
                    .matches("wlr_virtual_keyboard_v1")
                    .count()
            };
            let previous_keyboards = keyboard_count();
            let mut keyboard = Keyboard(
                std::process::Command::new(&wtype)
                    .args(["-d", "250", "-", "-s", "3000", "-k", "space", "-s", "1000"])
                    .stdin(Stdio::piped())
                    .spawn()
                    .expect("start virtual keyboard"),
            );
            let deadline = Instant::now() + Duration::from_secs(8);
            while keyboard_count() <= previous_keyboards {
                assert!(
                    keyboard.0.try_wait().expect("check virtual keyboard").is_none(),
                    "virtual keyboard exited before registration"
                );
                assert!(Instant::now() < deadline, "virtual keyboard did not register");
                std::thread::sleep(Duration::from_millis(10));
            }
            keyboard
        }

        assert_eq!(std::env::var("GTK_IM_MODULE").as_deref(), Ok("fcitx"));
        let keyboard = (!hotplug).then(start_keyboard);
        let platform = Arc::new(LinuxPlatform::new());
        platform.init();
        let window = platform.create_window("LiveMiniGtkIme", 0, 0, 200, 120);
        assert_ne!(window, 0);
        assert!(platform.set_widget_visible(window, true));

        let host = Arc::clone(&platform);
        let worker = std::thread::spawn(move || {
            struct QuitOnDrop(Arc<LinuxPlatform>);
            impl Drop for QuitOnDrop {
                fn drop(&mut self) {
                    self.0.quit();
                }
            }
            let _quit = QuitOnDrop(Arc::clone(&host));
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                if matches!(
                    host.poll_window_event(),
                    Some(LinuxWindowEvent::Focus { window: id, focused: true }) if id == window
                ) {
                    break;
                }
                assert!(Instant::now() < deadline, "GTK window did not receive focus");
                std::thread::sleep(Duration::from_millis(10));
            }

            let mut field = LineEdit::new(crate::core::Rect::new(0, 0, 100, 24));
            field.set_focused(true);
            let widget = field.base().id();
            let (sender, receiver) = mpsc::channel();
            assert!(!host.capabilities().ime, "IME needs a host delivery handler");
            assert!(host.ime_bridge().is_none(), "unwired GTK IME must not be exposed");
            host.set_ime_event_handler(Some(Arc::new(move |id, event| {
                id == widget && sender.send(event.clone()).is_ok()
            })));
            assert!(host.capabilities().ime, "IME readiness must not require control focus");
            let ime = host.ime_bridge().expect("registered GTK IME");
            assert!(!ime.is_active(), "IME is not active before control focus");
            ime.focus_in(widget);
            let deadline = Instant::now() + Duration::from_secs(8);
            while !ime.is_active() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(ime.is_active(), "GTK IME did not become active");
            assert!(host.capabilities().ime);
            let select = std::process::Command::new("fcitx5-remote")
                .args(["-s", input_method])
                .output()
                .expect("select input method");
            assert!(select.status.success(), "fcitx5-remote failed: {select:?}");
            let mut keyboard = keyboard.unwrap_or_else(start_keyboard);
            keyboard
                .0
                .stdin
                .take()
                .expect("virtual keyboard stdin")
                .write_all(input.as_bytes())
                .expect("send input to virtual keyboard");
            let dispatch_window_events = |field: &mut LineEdit| {
                while let Some(event) = host.poll_window_event() {
                    match event {
                        LinuxWindowEvent::Focus { window: id, focused: true } if id == window => {
                            ime.focus_in(widget);
                        }
                        LinuxWindowEvent::Input { window: id, event } if id == window => {
                            field.handle_event(&event);
                        }
                        _ => {}
                    }
                }
            };
            let deadline = Instant::now() + Duration::from_secs(8);
            while field.composition() != Some(first_preedit) && Instant::now() < deadline {
                dispatch_window_events(&mut field);
                if let Ok(event) = receiver.recv_timeout(Duration::from_millis(20)) {
                    field.handle_event(&event);
                }
            }
            assert_eq!(
                field.composition(),
                Some(first_preedit),
                "first IME key did not reach the field; field text: {:?}",
                field.text()
            );
            assert_eq!(field.text(), "", "first IME key was also delivered as normal text");
            let deadline = Instant::now() + Duration::from_secs(8);
            while field.composition() != Some(full_preedit) && Instant::now() < deadline {
                dispatch_window_events(&mut field);
                if let Ok(event) = receiver.recv_timeout(Duration::from_millis(20)) {
                    field.handle_event(&event);
                }
            }
            assert_eq!(field.composition(), Some(full_preedit), "preedit did not reach the field");
            let deadline = Instant::now() + Duration::from_secs(8);
            while field.text() != committed && Instant::now() < deadline {
                dispatch_window_events(&mut field);
                if let Ok(event) = receiver.recv_timeout(Duration::from_millis(20)) {
                    field.handle_event(&event);
                }
            }
            assert_eq!(field.text(), committed);
            assert_eq!(field.composition(), None);
            assert!(keyboard.0.wait().expect("wait for virtual keyboard").success());
            ime.focus_out(widget);
            assert!(host.capabilities().ime, "IME readiness must survive control focus-out");
            assert!(!ime.is_active(), "IME must stop being active after control focus-out");
            host.set_ime_event_handler(None);
            assert!(!host.capabilities().ime, "removing delivery must revoke IME capability");
            assert!(host.ime_bridge().is_none(), "removed handler must not expose GTK IME");
        });
        platform.run();
        worker.join().expect("mini GTK IME host");
        assert!(platform.destroy_widget(window));
    }

    #[test]
    #[ignore = "requires an isolated GTK display, Sway IPC and virtual keyboard"]
    fn live_mini_gtk_window_frame_events_and_quit() {
        use std::time::{Duration, Instant};

        let platform = Arc::new(LinuxPlatform::new());
        platform.init();
        assert!(gtk::is_initialized_main_thread());
        let title = std::format!("rw-mini-gtk-{}", std::process::id());
        let window = platform.create_window(&title, 0, 0, 100, 80);
        assert_ne!(window, 0);
        assert!(platform.set_widget_visible(window, true));

        assert!(platform.update_frame(window, |frame| {
            assert!(frame.resize(SurfaceGeometry { width: 2, height: 2, stride: 12 }));
            frame.frame_mut().copy_from_slice(&[
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255,
            ]);
            true
        }));
        assert!(!platform.update_frame(window + 999, |_| true));
        platform.native.with(|native| {
            let stored = native.mini_frames.get(&window).expect("stored frame").borrow();
            assert_eq!(stored.geometry(), SurfaceGeometry { width: 2, height: 2, stride: 12 });
            assert_eq!(
                stored.frame(),
                &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255]
            );
        });

        let host = Arc::clone(&platform);
        let worker = std::thread::spawn(move || {
            struct QuitOnDrop(Arc<LinuxPlatform>);
            impl Drop for QuitOnDrop {
                fn drop(&mut self) {
                    self.0.quit();
                }
            }
            let _quit = QuitOnDrop(Arc::clone(&host));
            let swaymsg = std::env::var("RW_SWAYMSG").expect("private swaymsg");
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                let tree = std::process::Command::new(&swaymsg)
                    .args(["-t", "get_tree"])
                    .output()
                    .expect("query Sway tree");
                assert!(tree.status.success(), "Sway tree query failed: {tree:?}");
                if std::string::String::from_utf8_lossy(&tree.stdout).contains(&title) {
                    break;
                }
                assert!(Instant::now() < deadline, "GTK window did not appear in Sway");
                std::thread::sleep(Duration::from_millis(20));
            }
            // A headless Sway seat starts without keyboard capability. Keep a real protocol
            // keyboard connected before waiting for GTK focus, and through key/close delivery.
            struct VirtualKeyboard(std::process::Child);
            impl Drop for VirtualKeyboard {
                fn drop(&mut self) {
                    if let Err(error) = self.0.kill() {
                        eprintln!("virtual keyboard cleanup: {error}");
                    }
                    self.0.wait().expect("reap virtual keyboard");
                }
            }
            let wtype = std::env::var_os("RW_WTYPE").expect("private wtype");
            let mut keyboard = VirtualKeyboard(
                std::process::Command::new(&wtype)
                    .args(["-s", "60000"])
                    .spawn()
                    .expect("connect virtual keyboard"),
            );
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                assert!(
                    keyboard.0.try_wait().expect("check virtual keyboard").is_none(),
                    "virtual keyboard exited before focus"
                );
                let inputs = std::process::Command::new(&swaymsg)
                    .args(["-t", "get_inputs"])
                    .output()
                    .expect("query Sway input devices");
                assert!(inputs.status.success(), "Sway input query failed: {inputs:?}");
                if std::string::String::from_utf8_lossy(&inputs.stdout)
                    .contains("wlr_virtual_keyboard_v1")
                {
                    break;
                }
                assert!(Instant::now() < deadline, "Sway did not register the virtual keyboard");
                std::thread::sleep(Duration::from_millis(20));
            }
            let result = std::process::Command::new(&swaymsg)
                .arg(std::format!(
                    "[title=\"{title}\"] floating enable, resize set width 250 px height 180 px, focus"
                ))
                .output()
                .expect("resize window");
            assert!(result.status.success(), "sway resize failed: {result:?}");
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut focused = false;
            let mut resized = false;
            while Instant::now() < deadline && !(focused && resized) {
                match host.poll_window_event() {
                    Some(LinuxWindowEvent::Focus { window: id, focused: value })
                        if id == window =>
                    {
                        focused = value;
                    }
                    Some(LinuxWindowEvent::Resize { window: id, width: 250, height: 180 })
                        if id == window =>
                    {
                        resized = true;
                    }
                    _ => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            assert!(focused, "GTK window did not receive focus");
            assert!(resized, "GTK window did not receive requested size");
            assert_eq!(host.window_client_size(window), Some((250, 180)));
            let result = std::process::Command::new(&wtype)
                .args(["-k", "Escape"])
                .output()
                .expect("type Escape");
            assert!(result.status.success(), "virtual keyboard failed: {result:?}");
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut escape = false;
            while Instant::now() < deadline && !escape {
                match host.poll_window_event() {
                    Some(LinuxWindowEvent::Input {
                        window: id,
                        event: Event::KeyPress { key, .. },
                    }) if id == window && key == crate::event::key_codes::ESCAPE => escape = true,
                    _ => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            assert!(escape, "GTK key event did not reach the host");
            let result = std::process::Command::new(&swaymsg)
                .arg(std::format!("[title=\"{title}\"] kill"))
                .output()
                .expect("request close");
            assert!(result.status.success(), "sway close failed: {result:?}");
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if matches!(
                    host.poll_window_event(),
                    Some(LinuxWindowEvent::CloseRequested { window: id }) if id == window
                ) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("GTK close request did not reach the host");
        });
        platform.run();
        worker.join().expect("window event worker");
        assert!(platform.destroy_widget(window));
        assert!(platform.poll_window_event().is_none());
    }
}
