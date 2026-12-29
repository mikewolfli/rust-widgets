// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Thread-safe handles to GTK-thread-owned state.
//!
//! Only IDs cross threads. A worker's last platform drop requests retirement on the GTK
//! context without moving any GTK object into a `Send` closure. If that loop has stopped,
//! the registry retains ownership until the loop resumes or the GTK thread exits; its TLS
//! destructor then releases the contexts and windows on their owner thread. No GTK reference
//! is leaked, forgotten, or unref'd by a worker, and retirement never waits on the GTK thread.

use super::types::LinuxNativeState;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

std::thread_local! {
    static STATES: RefCell<HashMap<u64, NativeEntry>> =
        RefCell::new(HashMap::new());
}

static NEXT_ID: Mutex<u64> = Mutex::new(1);

#[derive(Default)]
struct Retirement {
    resident: bool,
    source: Option<gtk::glib::SourceId>,
}

struct NativeEntry {
    state: Rc<RefCell<LinuxNativeState>>,
    retirement: Arc<Mutex<Retirement>>,
}

impl Drop for NativeEntry {
    fn drop(&mut self) {
        let source = {
            let mut retirement = self.retirement.lock().unwrap_or_else(|error| error.into_inner());
            retirement.resident = false;
            retirement.source.take()
        };
        if let Some(source) = source {
            source.remove();
        }
    }
}

pub(crate) struct NativeSlot {
    id: u64,
    retirement: Arc<Mutex<Retirement>>,
    // Cross-thread liveness queries contain IDs only, never GTK references.
    windows: Mutex<BTreeSet<u64>>,
}

impl NativeSlot {
    pub(crate) fn new() -> Self {
        let mut next = NEXT_ID.lock().unwrap_or_else(|error| error.into_inner());
        let id = *next;
        *next = next.checked_add(1).expect("GTK state IDs exhausted");
        Self {
            id,
            retirement: Arc::new(Mutex::new(Retirement::default())),
            windows: Mutex::new(BTreeSet::new()),
        }
    }

    pub(crate) fn with<R>(&self, f: impl FnOnce(&mut LinuxNativeState) -> R) -> R {
        assert!(gtk::is_initialized_main_thread(), "GTK state accessed off its owner thread");
        let state = STATES.with(|states| {
            let mut states = states.borrow_mut();
            let entry = states.entry(self.id).or_insert_with(|| {
                self.retirement.lock().unwrap_or_else(|error| error.into_inner()).resident = true;
                NativeEntry {
                    state: Rc::new(RefCell::new(LinuxNativeState::default())),
                    retirement: self.retirement.clone(),
                }
            });
            Rc::clone(&entry.state)
        });
        let mut state = state.borrow_mut();
        f(&mut state)
    }

    pub(crate) fn insert_window(&self, id: u64) {
        self.windows.lock().unwrap_or_else(|error| error.into_inner()).insert(id);
    }

    pub(crate) fn remove_window(&self, id: u64) {
        self.windows.lock().unwrap_or_else(|error| error.into_inner()).remove(&id);
    }

    pub(crate) fn contains_window(&self, id: u64) -> bool {
        self.windows.lock().unwrap_or_else(|error| error.into_inner()).contains(&id)
    }
}

fn retire(id: u64) -> bool {
    let state = STATES
        .try_with(|states| states.borrow().get(&id).map(|entry| Rc::clone(&entry.state)))
        .ok()
        .flatten();
    let Some(state) = state else {
        // TLS teardown may already have released this slot.
        return true;
    };
    let Ok(native) = state.try_borrow_mut() else {
        return false;
    };
    if !native.can_dispose() {
        return false;
    }
    drop(native);
    let entry = STATES.with(|states| states.borrow_mut().remove(&id));
    drop(entry);
    drop(state);
    true
}

impl Drop for NativeSlot {
    fn drop(&mut self) {
        if gtk::is_initialized_main_thread() && retire(self.id) {
            return;
        }
        let mut retirement = self.retirement.lock().unwrap_or_else(|error| error.into_inner());
        if !retirement.resident {
            return;
        }
        let id = self.id;
        retirement.source = Some(gtk::glib::idle_add(move || {
            // A foreign host must not dispatch GTK's default context on a worker.
            if !gtk::is_initialized_main_thread() {
                log::error!("[linux] GTK retirement requires its owner to dispatch the context");
                return gtk::glib::ControlFlow::Continue;
            }
            if retire(id) {
                gtk::glib::ControlFlow::Break
            } else {
                // A reentrant IME delivery still owns a context borrow; retry after it returns.
                gtk::glib::ControlFlow::Continue
            }
        }));
    }
}

impl LinuxNativeState {
    fn can_dispose(&self) -> bool {
        let windows_ready =
            self.ime_contexts.values().all(|context| context.try_borrow_mut().is_ok());
        #[cfg(widgets_unstripped)]
        {
            windows_ready
                && self.canvas_ime_contexts.values().all(|context| context.try_borrow_mut().is_ok())
        }
        #[cfg(not(widgets_unstripped))]
        {
            windows_ready
        }
    }
}

impl Drop for LinuxNativeState {
    fn drop(&mut self) {
        assert!(gtk::is_initialized_main_thread(), "GTK state destroyed off its owner thread");
        for (_, slot) in std::mem::take(&mut self.ime_contexts) {
            let context = slot.borrow_mut().take();
            if let Some(context) = context {
                context.release();
            }
        }

        #[cfg(widgets_unstripped)]
        for (_, slot) in std::mem::take(&mut self.canvas_ime_contexts) {
            let context = slot.borrow_mut().take();
            if let Some(context) = context {
                context.release();
            }
        }
        for window in self.windows.values() {
            // SAFETY: this TLS state can only be created, accessed and dropped on GTK's
            // initialization thread. All IME contexts were released before widget teardown;
            // the remaining fields only unref their objects and never query destroyed widgets.
            unsafe {
                gtk::prelude::WidgetExtManual::destroy(window);
            }
        }
        if !self.windows.is_empty() {
            if let Some(display) = gtk::gdk::Display::default() {
                display.flush();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{linux::LinuxPlatform, Platform};
    use gtk::prelude::*;
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::{Duration, Instant};
    use std::vec::Vec;

    #[test]
    #[ignore = "requires an isolated GTK display; owns GTK on a dedicated test thread"]
    fn gtk_last_platform_drop_retires_on_owner_including_after_loop_stop() {
        let (sender, finalized) = mpsc::channel();
        let owner = thread::spawn(move || {
            let owner = thread::current().id();
            let platform = Arc::new(LinuxPlatform::new());
            platform.init();
            assert!(gtk::is_initialized_main_thread());
            let window = platform.create_window("retire-pumped", 0, 0, 80, 60);
            assert_ne!(window, 0);
            let (weak_window, weak_context) = platform.native.with(|native| {
                let window = native.windows.get(&window).unwrap();
                let notify = sender.clone();
                window.add_weak_ref_notify(move || {
                    notify.send(("pumped.window", thread::current().id())).unwrap();
                });
                let area = native.window_painters.values().next().unwrap();
                let notify = sender.clone();
                area.add_weak_ref_notify(move || {
                    notify.send(("pumped.area", thread::current().id())).unwrap();
                });
                (window.downgrade(), Rc::downgrade(native.ime_contexts.values().next().unwrap()))
            });
            {
                let context = weak_context.upgrade().unwrap();
                let _in_key_dispatch = context.borrow();
                assert!(!platform.destroy_widget(window), "busy IME teardown must be refused");
                assert!(platform.native.contains_window(window), "refusal must retain ownership");
                assert!(
                    platform.native.with(|native| native.windows.contains_key(&window)),
                    "refusal must not partially remove the window"
                );
            }
            thread::scope(|scope| {
                let platform = &platform;
                scope
                    .spawn(move || assert!(!platform.destroy_widget(window)))
                    .join()
                    .expect("worker destroy is refused");
            });
            assert!(platform.native.contains_window(window));
            let explicit = platform.create_window("explicit-owner-destroy", 0, 0, 80, 60);
            assert_ne!(explicit, 0);
            let explicit_weak =
                platform.native.with(|native| native.windows.get(&explicit).unwrap().downgrade());
            assert!(platform.destroy_widget(explicit));
            assert!(explicit_weak.upgrade().is_none(), "owner destruction must release the window");
            assert!(!platform.destroy_widget(explicit));
            let context = weak_context.upgrade().unwrap();
            let in_key_dispatch = context.borrow();
            thread::spawn(move || drop(platform)).join().expect("last worker platform drop");
            assert!(weak_window.upgrade().is_some(), "worker must not destroy the GTK object");
            assert!(weak_context.upgrade().is_some(), "owner still retains the IME context");
            gtk::glib::MainContext::default().iteration(false);
            assert!(weak_window.upgrade().is_some(), "in-flight IME borrow must defer retirement");
            drop(in_key_dispatch);
            drop(context);
            let deadline = Instant::now() + Duration::from_secs(5);
            while weak_window.upgrade().is_some() {
                assert!(Instant::now() < deadline, "GTK retirement did not run");
                gtk::glib::MainContext::default().iteration(false);
            }
            assert!(weak_context.upgrade().is_none(), "retirement must release IME ownership");

            let main_loop = gtk::glib::MainLoop::new(None, false);
            let stop = main_loop.clone();
            gtk::glib::idle_add_once(move || stop.quit());
            main_loop.run();
            assert!(!main_loop.is_running());
            let platform = Arc::new(LinuxPlatform::new());
            platform.init();
            let window = platform.create_window("retire-without-pump", 0, 0, 80, 60);
            assert_ne!(window, 0);
            let weak_window = platform.native.with(|native| {
                let window = native.windows.get(&window).unwrap();
                let notify = sender.clone();
                window.add_weak_ref_notify(move || {
                    notify.send(("thread-exit.window", thread::current().id())).unwrap();
                });
                let area = native.window_painters.values().next().unwrap();
                let notify = sender.clone();
                area.add_weak_ref_notify(move || {
                    notify.send(("thread-exit.area", thread::current().id())).unwrap();
                });
                window.downgrade()
            });
            let retirement = platform.native.retirement.clone();
            thread::spawn(move || drop(platform)).join().expect("drop after stopping the loop");
            assert!(weak_window.upgrade().is_some(), "no loop has dispatched retirement");
            // Deliberately do not dispatch again: TLS must destroy both objects at thread exit.
            (owner, retirement)
        });
        let (owner, retirement) = owner.join().expect("GTK owner thread, including TLS teardown");
        let retirement = retirement.lock().unwrap();
        assert!(
            !retirement.resident && retirement.source.is_none(),
            "retirement source must not leak"
        );
        let records: Vec<_> = finalized.try_iter().collect();
        assert_eq!(records.len(), 4, "every owned GTK object must be finalized: {records:?}");
        for label in ["pumped.window", "pumped.area", "thread-exit.window", "thread-exit.area"] {
            assert!(
                records.contains(&(label, owner)),
                "{label} was not finalized on the GTK owner"
            );
        }
        eprintln!("GTK owner {owner:?}: finalized {records:?}; retirement source cleared");
    }
}
