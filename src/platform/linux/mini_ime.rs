// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! GTK IME support for controls owned and dispatched by a mini host.
//!
//! The host must register a delivery handler, attach one context per window, report
//! toplevel focus with `set_window_focus`, then call `ImeBridge::focus_in/out` for its
//! text controls, and offer both key presses and releases to `filter_keypress`
//! before normal key/text dispatch. A consumed key must not also produce text.
//! Take the context out of its slot and call `release` on the GTK thread before
//! destroying the drawing area or reattaching that window. Do not do that
//! reentrantly from a delivery callback
//! while the slot is borrowed; defer teardown instead.
//!
//! Bridge methods are thread-safe. GTK work is performed on the GTK default main
//! context; the host must run that context on the GTK initialization thread.
//! Delivery runs on the calling thread, without the state lock held. Handlers must
//! synchronize their own widget access and should use weak references to the host.
//! A delivery already in progress may finish after focus or the handler changes.
//! Handlers must not panic through a GTK signal callback.
//! Window focus changes discard control focus; the host must report the focused
//! control again on each window focus-in.
//! Return false when a control cannot receive an event; GTK cannot undo a key
//! already consumed by its input method, so the host must also clear focus or
//! remove delivery when the target ceases to be eligible. Each focus session
//! uses a fresh GTK context so delayed signals from old sessions are discarded.
//! An unconsumed key is discarded with a warning if its route changes while GTK
//! filters it; it cannot safely be delivered to the next control.
//!
//! The bridge keeps one attachment per host window and at most one pending GLib
//! idle. Pending deliveries can grow if a handler blocks or produces events
//! reentrantly; consumed GTK keys cannot be replayed if a commit is discarded.

#![cfg(all(unix_desktop, feature = "gtk-native", alloc_frugal))]

use std::borrow::ToOwned;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak as RcWeak};
use std::string::{String, ToString};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread_local;
use std::vec::Vec;

use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;

use crate::core::ObjectId;
use crate::event::Event;
use crate::platform::ime::{ImeBridge, ImeCandidatePosition, ImeComposition};

/// Returns whether the host delivered an event to the indicated control.
pub type MiniGtkImeHandler = Arc<dyn Fn(u64, &Event) -> bool + Send + Sync>;

static NEXT_CONTEXT: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static CONTEXTS: RefCell<HashMap<u64, RcWeak<Context>>> = RefCell::new(HashMap::new());
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Route {
    context: u64,
    widget: ObjectId,
    generation: u64,
}

#[derive(Clone, Copy)]
struct Attachment {
    id: u64,
    mapped: bool,
}

struct Delivery {
    handler: MiniGtkImeHandler,
    widget: ObjectId,
    event: Event,
    route: Option<Route>,
}

#[derive(Default)]
struct State {
    host_ready: bool,
    attachments: HashMap<u64, Attachment>,
    window: Option<u64>,
    widget: Option<ObjectId>,
    handler: Option<MiniGtkImeHandler>,
    candidate: Option<ImeCandidatePosition>,
    generation: u64,
    ready: Option<Route>,
    queue: VecDeque<Delivery>,
    delivering: bool,
    scheduled: bool,
}

impl State {
    fn route(&self) -> Option<Route> {
        if !self.host_ready {
            return None;
        }
        self.handler.as_ref()?;
        let attachment = self.attachments.get(&self.window?)?;
        if !attachment.mapped {
            return None;
        }
        Some(Route { context: attachment.id, widget: self.widget?, generation: self.generation })
    }

    fn invalidate(&mut self) {
        if let (Some(route), Some(handler)) = (self.route(), self.handler.clone()) {
            self.push(Delivery {
                handler,
                widget: route.widget,
                event: Event::ImePreedit { text: String::new(), cursor: None },
                route: None,
            });
        }
        self.generation = self.generation.wrapping_add(1);
        self.ready = None;
    }

    fn enqueue(&mut self, route: Route, event: Event) {
        if self.route() == Some(route) {
            if let Some(handler) = self.handler.clone() {
                self.push(Delivery { handler, widget: route.widget, event, route: Some(route) });
            }
        }
    }

    fn push(&mut self, delivery: Delivery) {
        self.queue.push_back(delivery);
    }
}

type Shared = Arc<Mutex<State>>;

fn lock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn preedit_cursor(text: &str, cursor: i32) -> Option<Option<usize>> {
    if cursor == -1 {
        return Some(None);
    }
    let offset = usize::try_from(cursor).ok()?;
    text.char_indices()
        .map(|(byte, _)| byte)
        .chain(std::iter::once(text.len()))
        .nth(offset)
        .map(Some)
}

// One drainer per bridge preserves event order, including reentrant handler calls.
fn drain(state: &Shared) {
    struct Guard(Option<Shared>);
    impl Drop for Guard {
        fn drop(&mut self) {
            if let Some(state) = &self.0 {
                lock(state).delivering = false;
            }
        }
    }
    {
        let mut state = lock(state);
        if state.delivering {
            return;
        }
        state.delivering = true;
    }
    let mut guard = Guard(Some(state.clone()));
    loop {
        let item = {
            let mut state = lock(state);
            match state.queue.pop_front() {
                Some(item) if item.route.is_some_and(|route| state.route() != Some(route)) => {
                    continue;
                }
                Some(item) => item,
                None => {
                    // Clear under the same lock used by producers, avoiding a missed wakeup.
                    state.delivering = false;
                    guard.0 = None;
                    return;
                }
            }
        };
        if !(item.handler)(item.widget, &item.event) {
            log::warn!("[gtk mini IME] host rejected event for widget {}", item.widget);
        }
    }
}

fn contexts_for(state: &Shared) -> Vec<Rc<Context>> {
    CONTEXTS.with(|contexts| {
        contexts
            .borrow()
            .values()
            .filter_map(RcWeak::upgrade)
            .filter(|context| Arc::ptr_eq(&context.state, state))
            .collect()
    })
}

fn sync_contexts(state: &Shared) -> bool {
    let mut ready = true;
    for context in contexts_for(state) {
        let Some(slot) = context.slot.borrow().upgrade() else {
            continue;
        };
        match slot.try_borrow_mut() {
            Ok(slot) => {
                if let Some(ime) = slot.as_ref() {
                    ime.sync();
                }
            }
            Err(_) => ready = false,
        };
    }
    ready
}

fn schedule(state: &Shared) {
    schedule_sync(state, false);
}

fn schedule_sync(state: &Shared, retry: bool) {
    {
        let mut state = lock(state);
        if state.scheduled {
            return;
        }
        state.scheduled = true;
    }
    let state = state.clone();
    let sync = move || {
        lock(&state).scheduled = false;
        if !sync_contexts(&state) {
            schedule_sync(&state, true);
        }
    };
    if retry {
        glib::timeout_add_once(std::time::Duration::from_millis(10), sync);
    } else {
        glib::idle_add_once(sync);
    }
}

/// Thread-safe routing state; GTK objects remain on the GTK thread.
pub(crate) struct MiniGtkIme {
    state: Shared,
}

impl MiniGtkIme {
    pub(crate) fn new() -> Self {
        Self { state: Arc::new(Mutex::new(State::default())) }
    }

    /// Replacing/removing a handler clears the old recipient's preedit.
    pub(crate) fn set_delivery(&self, handler: Option<MiniGtkImeHandler>) {
        let old = {
            let mut state = lock(&self.state);
            if match (&state.handler, &handler) {
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            } {
                return;
            }
            state.invalidate();
            std::mem::replace(&mut state.handler, handler)
        };
        drop(old);
        schedule(&self.state);
        drain(&self.state);
    }

    pub(crate) fn ready_for_delivery(&self) -> bool {
        let state = lock(&self.state);
        state.host_ready && state.handler.is_some()
    }

    pub(crate) fn set_host_ready(&self, ready: bool) {
        {
            let mut state = lock(&self.state);
            if state.host_ready == ready {
                return;
            }
            if !ready {
                state.invalidate();
                state.window = None;
                state.widget = None;
                state.candidate = None;
            }
            state.host_ready = ready;
        }
        schedule(&self.state);
        drain(&self.state);
    }

    pub(crate) fn sync_gtk_contexts(&self) {
        assert!(gtk::is_initialized_main_thread(), "GTK IME sync must run on the GTK thread");
        if !sync_contexts(&self.state) {
            log::warn!("[gtk mini IME] deferring host-loss sync during key dispatch");
        }
    }

    /// The host reports actual toplevel focus, not merely drawing-area focus.
    /// An out-of-order focus-out from a different window is ignored.
    pub(crate) fn set_window_focus(&self, window: u64, focused: bool) {
        {
            let mut state = lock(&self.state);
            if focused && !state.host_ready {
                return;
            }
            let next = if focused {
                Some(window)
            } else if state.window == Some(window) {
                None
            } else {
                return;
            };
            if state.window == next {
                return;
            }
            state.invalidate();
            state.window = next;
            state.widget = None;
            state.candidate = None;
        }
        schedule(&self.state);
        drain(&self.state);
    }

    /// Attach on the GTK thread. Reattaching the same window invalidates its old context.
    pub(crate) fn attach(
        self: &Arc<Self>,
        area: &gtk::DrawingArea,
        window: u64,
    ) -> Rc<RefCell<Option<MiniGtkImeContext>>> {
        assert!(gtk::is_initialized_main_thread(), "GTK IME attach must run on the GTK thread");
        let id = NEXT_CONTEXT.fetch_add(1, Ordering::Relaxed);
        let context = Rc::new(Context {
            id,
            window,
            state: self.state.clone(),
            im: RefCell::new(gtk::IMMulticontext::new()),
            slot: RefCell::new(RcWeak::new()),
            area: area.downgrade(),
            route: Cell::new(None),
            epoch: Cell::new(0),
            released: Cell::new(false),
            signals: RefCell::new(None),
        });
        CONTEXTS.with(|contexts| {
            contexts.borrow_mut().insert(id, Rc::downgrade(&context));
        });
        {
            let mut state = lock(&self.state);
            if state.window == Some(window) && state.attachments.contains_key(&window) {
                state.invalidate();
            }
            state.attachments.insert(
                window,
                Attachment { id, mapped: area.is_mapped() && area.window().is_some() },
            );
        }
        if let Some(window) = area.window() {
            let im = context.im.borrow().clone();
            im.set_client_window(Some(&window));
        }
        let weak = Rc::downgrade(&context);
        let map = area.connect_map(move |area| {
            if let Some(context) = weak.upgrade() {
                if let Some(window) = area.window() {
                    let im = context.im.borrow().clone();
                    im.set_client_window(Some(&window));
                    context.set_mapped(true);
                    context.sync();
                }
            }
        });
        let weak = Rc::downgrade(&context);
        let unmap = area.connect_unmap(move |_| {
            if let Some(context) = weak.upgrade() {
                context.set_mapped(false);
                context.sync();
                let im = context.im.borrow().clone();
                im.set_client_window(None::<&gdk::Window>);
            }
        });
        *context.signals.borrow_mut() = Some((map, unmap));
        let slot = Rc::new(RefCell::new(Some(MiniGtkImeContext { context: context.clone() })));
        *context.slot.borrow_mut() = Rc::downgrade(&slot);
        context.sync();
        schedule(&self.state);
        drain(&self.state);
        slot
    }
}

impl ImeBridge for MiniGtkIme {
    fn focus_in(&self, widget_id: ObjectId) {
        {
            let mut state = lock(&self.state);
            if !state.host_ready {
                drop(state);
                log::warn!("[gtk mini IME] cannot focus a control without a display and seat");
                return;
            }
            if state.widget == Some(widget_id) {
                return;
            }
            state.invalidate();
            state.widget = Some(widget_id);
            state.candidate = None;
        }
        schedule(&self.state);
        drain(&self.state);
    }

    fn focus_out(&self, widget_id: ObjectId) {
        {
            let mut state = lock(&self.state);
            if state.widget != Some(widget_id) {
                return;
            }
            state.invalidate();
            state.widget = None;
            state.candidate = None;
        }
        schedule(&self.state);
        drain(&self.state);
    }

    fn commit_text(&self, text: &str) {
        let mut state = lock(&self.state);
        if let Some(route) = state.route() {
            state.enqueue(route, Event::ImeCommit { text: text.to_owned() });
        }
        drop(state);
        drain(&self.state);
    }

    fn set_composition(&self, composition: &ImeComposition) {
        let mut state = lock(&self.state);
        if let Some(route) = state.route() {
            let position_is_valid = match composition.cursor_position {
                Some(position) => {
                    position <= composition.text.len()
                        && composition.text.is_char_boundary(position)
                }
                None => true,
            };
            if position_is_valid {
                state.enqueue(
                    route,
                    Event::ImePreedit {
                        text: composition.text.clone(),
                        cursor: composition.cursor_position,
                    },
                );
            }
        }
        drop(state);
        drain(&self.state);
    }

    fn set_candidate_window_position(&self, position: ImeCandidatePosition) {
        lock(&self.state).candidate = Some(position);
        schedule(&self.state);
    }

    fn is_active(&self) -> bool {
        let state = lock(&self.state);
        state.route().is_some_and(|route| state.ready == Some(route))
    }
}

struct Context {
    id: u64,
    window: u64,
    state: Shared,
    im: RefCell<gtk::IMMulticontext>,
    slot: RefCell<RcWeak<RefCell<Option<MiniGtkImeContext>>>>,
    area: glib::WeakRef<gtk::DrawingArea>,
    route: Cell<Option<Route>>,
    epoch: Cell<u64>,
    released: Cell<bool>,
    signals: RefCell<Option<(glib::SignalHandlerId, glib::SignalHandlerId)>>,
}

impl Context {
    fn set_mapped(&self, mapped: bool) {
        let mut state = lock(&self.state);
        if state
            .attachments
            .get(&self.window)
            .is_some_and(|a| a.id == self.id && a.mapped != mapped)
        {
            if state.window == Some(self.window) {
                state.invalidate();
            }
            if let Some(attachment) = state.attachments.get_mut(&self.window) {
                attachment.mapped = mapped;
            }
        }
        drop(state);
        drain(&self.state);
    }

    fn connect_signals(self: &Rc<Self>, im: &gtk::IMMulticontext, epoch: u64) {
        let weak = Rc::downgrade(self);
        im.connect_preedit_changed(move |im| {
            let Some(context) = weak.upgrade() else { return };
            if context.epoch.get() != epoch {
                return;
            }
            let (text, _, cursor) = im.preedit_string();
            let Some(cursor) = preedit_cursor(&text, cursor) else {
                return;
            };
            context.deliver(Event::ImePreedit { text: text.to_string(), cursor });
        });
        let weak = Rc::downgrade(self);
        im.connect_preedit_end(move |_| {
            if let Some(context) = weak.upgrade() {
                if context.epoch.get() == epoch {
                    context.deliver(Event::ImePreedit { text: String::new(), cursor: None });
                }
            }
        });
        let weak = Rc::downgrade(self);
        im.connect_commit(move |_, text| {
            if let Some(context) = weak.upgrade() {
                if context.epoch.get() != epoch {
                    return;
                }
                // Queue both together, so reentrant handlers cannot reorder a commit.
                if let Some(route) = context.route.get() {
                    let mut state = lock(&context.state);
                    state.enqueue(route, Event::ImePreedit { text: String::new(), cursor: None });
                    state.enqueue(route, Event::ImeCommit { text: text.to_owned() });
                    drop(state);
                    drain(&context.state);
                }
            }
        });
    }

    fn deliver(&self, event: Event) {
        if let Some(route) = self.route.get() {
            lock(&self.state).enqueue(route, event);
            drain(&self.state);
        }
    }

    fn sync(self: &Rc<Self>) {
        if self.released.get() {
            return;
        }
        let (route, candidate) = {
            let state = lock(&self.state);
            (state.route().filter(|route| route.context == self.id), state.candidate)
        };
        if self.route.get() != route {
            self.epoch.set(self.epoch.get().wrapping_add(1));
            let old = self.im.borrow().clone();
            if self.route.replace(None).is_some() {
                old.focus_out();
                old.reset();
            }
            if let Some(route) = route {
                if lock(&self.state).route() != Some(route) {
                    return;
                }
                let im = gtk::IMMulticontext::new();
                im.set_use_preedit(true);
                if let Some(window) = self.area.upgrade().and_then(|area| area.window()) {
                    im.set_client_window(Some(&window));
                }
                self.connect_signals(&im, self.epoch.get());
                *self.im.borrow_mut() = im.clone();
                self.route.set(Some(route));
                im.focus_in();
                let mut state = lock(&self.state);
                if state.route() == Some(route) && self.route.get() == Some(route) {
                    state.ready = Some(route);
                }
            }
        }
        if self.route.get().is_some() && self.route.get() == lock(&self.state).route() {
            if let (Some(position), Some(area)) = (candidate, self.area.upgrade()) {
                if let (Some(client), Some(toplevel)) =
                    (area.window(), area.toplevel().and_then(|widget| widget.window()))
                {
                    let (_, client_x, client_y) = client.origin();
                    let (_, top_x, top_y) = toplevel.origin();
                    let im = self.im.borrow().clone();
                    im.set_cursor_location(&gdk::Rectangle::new(
                        position.x.saturating_add(top_x).saturating_sub(client_x),
                        position.y.saturating_add(top_y).saturating_sub(client_y),
                        1,
                        1,
                    ));
                }
            }
        }
    }

    fn detach(&self) {
        if self.released.replace(true) {
            return;
        }
        {
            let mut state = lock(&self.state);
            if state.attachments.get(&self.window).is_some_and(|a| a.id == self.id) {
                if state.window == Some(self.window) {
                    state.invalidate();
                }
                state.attachments.remove(&self.window);
            }
        }
        // The native-state TLS destructor may run after this weak-only index has exited.
        let _ = CONTEXTS.try_with(|contexts| {
            contexts.borrow_mut().remove(&self.id);
        });
        if let Some((map, unmap)) = self.signals.borrow_mut().take() {
            if let Some(area) = self.area.upgrade() {
                area.disconnect(map);
                area.disconnect(unmap);
            }
        }
        schedule(&self.state);
        drain(&self.state);
    }
}

/// GTK-thread-only context. The host owns the returned slot.
pub(crate) struct MiniGtkImeContext {
    context: Rc<Context>,
}

impl MiniGtkImeContext {
    pub(crate) fn sync(&self) {
        self.context.sync();
    }

    #[cfg(test)]
    pub(crate) fn has_gtk_route(&self) -> bool {
        self.context.route.get().is_some()
    }

    pub(crate) fn filter_keypress(&self, event: &gdk::EventKey) -> bool {
        self.filter_keypress_with(|im| im.filter_keypress(event))
    }

    fn filter_keypress_with(&self, filter: impl FnOnce(&gtk::IMMulticontext) -> bool) -> bool {
        self.context.sync();
        let route = self.context.route.get();
        if route.is_none() || lock(&self.context.state).route() != route {
            return false;
        }
        let im = self.context.im.borrow().clone();
        if filter(&im) {
            return true;
        }
        if lock(&self.context.state).route() != route {
            log::warn!("[gtk mini IME] discarding a key after its focus session changed");
            return true;
        }
        false
    }

    pub(crate) fn release(self) {
        self.context.detach();
        self.context.epoch.set(self.context.epoch.get().wrapping_add(1));
        let im = self.context.im.borrow().clone();
        if self.context.route.replace(None).is_some() {
            im.focus_out();
        }
        im.reset();
        im.set_client_window(None::<&gdk::Window>);
    }
}

impl Drop for MiniGtkImeContext {
    fn drop(&mut self) {
        self.context.detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn gtk_character_offsets_are_converted_to_utf8_boundaries() {
        assert_eq!(preedit_cursor("中a", 0), Some(Some(0)));
        assert_eq!(preedit_cursor("中a", 1), Some(Some(3)));
        assert_eq!(preedit_cursor("中a", 2), Some(Some(4)));
        assert_eq!(preedit_cursor("中a", -1), Some(None));
        assert_eq!(preedit_cursor("中a", 3), None);
        assert_eq!(preedit_cursor("中a", -2), None);
    }

    #[test]
    fn pending_commits_are_delivered_in_order_beyond_previous_limit() {
        let state = Arc::new(Mutex::new(State::default()));
        let (tx, rx) = mpsc::channel();
        let handler: MiniGtkImeHandler = Arc::new(move |_, event| {
            tx.send(event_text(event).0.to_owned()).unwrap();
            true
        });
        for index in 0..66 {
            lock(&state).push(Delivery {
                handler: Arc::clone(&handler),
                widget: 1,
                event: Event::ImeCommit { text: index.to_string() },
                route: None,
            });
        }
        drain(&state);
        for index in 0..66 {
            assert_eq!(rx.recv().unwrap(), index.to_string());
        }
        assert!(rx.try_recv().is_err());
    }

    fn event_text(event: &Event) -> (&str, Option<usize>) {
        match event {
            Event::ImePreedit { text, cursor } => (text, *cursor),
            Event::ImeCommit { text } => (text, None),
            _ => panic!("unexpected event"),
        }
    }

    fn configured() -> (MiniGtkIme, mpsc::Receiver<(u64, String, Option<usize>)>) {
        let ime = MiniGtkIme::new();
        ime.set_host_ready(true);
        let (tx, rx) = mpsc::channel();
        ime.set_delivery(Some(Arc::new(move |id, event| {
            let (text, cursor) = event_text(event);
            tx.send((id, text.to_owned(), cursor)).unwrap();
            true
        })));
        {
            let mut state = lock(&ime.state);
            state.attachments.insert(1, Attachment { id: 11, mapped: true });
            state.attachments.insert(2, Attachment { id: 22, mapped: true });
        }
        ime.set_window_focus(1, true);
        ime.focus_in(101);
        (ime, rx)
    }

    #[test]
    fn window_changes_invalidate_routes_and_require_new_control_focus() {
        let (ime, rx) = configured();
        let old = lock(&ime.state).route().unwrap();
        ime.set_window_focus(2, true);
        assert_eq!(rx.recv().unwrap(), (101, String::new(), None));
        assert!(lock(&ime.state).route().is_none());
        ime.focus_in(202);
        let current = lock(&ime.state).route().unwrap();
        assert_eq!(current.context, 22);
        {
            let mut state = lock(&ime.state);
            state.enqueue(old, Event::ImeCommit { text: "stale".into() });
            state.enqueue(current, Event::ImeCommit { text: "new".into() });
        }
        drain(&ime.state);
        assert_eq!(rx.recv().unwrap(), (202, "new".into(), None));
        assert!(rx.try_recv().is_err());
        ime.set_window_focus(1, false);
        assert!(lock(&ime.state).route() == Some(current));
    }

    #[test]
    fn replacement_clears_old_handler_and_composition_offsets_are_checked() {
        let (ime, old_rx) = configured();
        let (tx, rx) = mpsc::channel();
        ime.set_delivery(Some(Arc::new(move |id, event| {
            let (text, cursor) = event_text(event);
            tx.send((id, text.to_owned(), cursor)).unwrap();
            true
        })));
        assert_eq!(old_rx.recv().unwrap(), (101, String::new(), None));
        ime.set_composition(&ImeComposition {
            text: "中a".into(),
            cursor_position: Some(1),
            selection_length: 0,
        });
        assert!(rx.try_recv().is_err());
        ime.set_composition(&ImeComposition {
            text: "中a".into(),
            cursor_position: Some(3),
            selection_length: 0,
        });
        assert_eq!(rx.recv().unwrap(), (101, "中a".into(), Some(3)));
        ime.set_composition(&ImeComposition {
            text: "中a".into(),
            cursor_position: None,
            selection_length: 0,
        });
        assert_eq!(rx.recv().unwrap(), (101, "中a".into(), None));
        ime.set_delivery(None);
        assert_eq!(rx.recv().unwrap(), (101, String::new(), None));
        assert!(!ime.ready_for_delivery());
        assert!(!ime.is_active());
    }

    #[test]
    fn reentrant_handler_preserves_queue_order_and_can_change_focus() {
        let ime = Arc::new(MiniGtkIme::new());
        ime.set_host_ready(true);
        {
            let mut state = lock(&ime.state);
            state.attachments.insert(1, Attachment { id: 11, mapped: true });
        }
        ime.set_window_focus(1, true);
        ime.focus_in(9);
        let (tx, rx) = mpsc::channel();
        let weak = Arc::downgrade(&ime);
        ime.set_delivery(Some(Arc::new(move |id, event| {
            let (text, _) = event_text(event);
            tx.send((id, text.to_owned())).unwrap();
            if text == "first" {
                weak.upgrade().unwrap().focus_out(id);
            }
            true
        })));
        ime.commit_text("first");
        assert_eq!(rx.recv().unwrap(), (9, "first".into()));
        assert_eq!(rx.recv().unwrap(), (9, String::new()));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    #[ignore = "requires a working GTK display"]
    fn gtk_signals_are_routed_and_old_contexts_are_isolated() {
        gtk::init().expect("GTK display");
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        let area = gtk::DrawingArea::new();
        window.add(&area);
        window.show_all();
        while gtk::events_pending() {
            gtk::main_iteration();
        }

        let bridge = Arc::new(MiniGtkIme::new());
        bridge.set_host_ready(true);
        let (tx, rx) = mpsc::channel();
        bridge.set_delivery(Some(Arc::new(move |id, event| {
            let (text, _) = event_text(event);
            tx.send((id, text.to_owned())).unwrap();
            true
        })));
        let slot = bridge.attach(&area, 1);
        bridge.set_window_focus(1, true);
        bridge.focus_in(101);
        let context = slot.borrow().as_ref().unwrap().context.clone();
        context.sync();
        assert!(bridge.is_active());
        bridge.set_candidate_window_position(ImeCandidatePosition { x: 10, y: 20 });
        context.sync();
        let old = context.im.borrow().clone();
        old.emit_by_name::<()>("commit", &[&"first"]);
        assert_eq!(rx.recv().unwrap(), (101, String::new()));
        assert_eq!(rx.recv().unwrap(), (101, "first".into()));

        bridge.focus_in(102);
        assert_eq!(rx.recv().unwrap(), (101, String::new()));
        context.sync();
        old.emit_by_name::<()>("commit", &[&"stale"]);
        assert!(rx.try_recv().is_err());
        let current = context.im.borrow().clone();
        current.emit_by_name::<()>("commit", &[&"second"]);
        assert_eq!(rx.recv().unwrap(), (102, String::new()));
        assert_eq!(rx.recv().unwrap(), (102, "second".into()));

        bridge.focus_out(102);
        assert_eq!(rx.recv().unwrap(), (102, String::new()));
        let key = gdk::Event::new(gdk::EventType::KeyPress).downcast::<gdk::EventKey>().unwrap();
        assert!(!slot.borrow().as_ref().unwrap().filter_keypress(&key));

        bridge.focus_in(102);
        context.sync();
        current.emit_by_name::<()>("commit", &[&"stale-same-widget"]);
        assert!(rx.try_recv().is_err(), "a prior session cannot commit after refocusing");
        let refocused = context.im.borrow().clone();
        refocused.emit_by_name::<()>("commit", &[&"refocused"]);
        assert_eq!(rx.recv().unwrap(), (102, String::new()));
        assert_eq!(rx.recv().unwrap(), (102, "refocused".into()));

        assert!(
            !slot.borrow().as_ref().unwrap().filter_keypress_with(|_| false),
            "an unconsumed key must continue when focus has not changed"
        );
        let filtered = slot.borrow().as_ref().unwrap().filter_keypress_with(|_| {
            bridge.focus_in(103);
            false
        });
        assert!(filtered, "an old control's key must not reach the new control");
        assert_eq!(rx.recv().unwrap(), (102, String::new()));

        let filtered = slot.borrow().as_ref().unwrap().filter_keypress_with(|_| {
            bridge.focus_out(103);
            bridge.focus_in(103);
            false
        });
        assert!(filtered, "a prior session's key must not reach the refocused control");
        assert_eq!(rx.recv().unwrap(), (103, String::new()));

        slot.borrow_mut().take().unwrap().release();
        window.close();
    }
}
