// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Custom-painted control backend: paints every control on a host surface.

use crate::compat::Mutex;
#[cfg(all(full_widgets, not(embedded_surface)))]
use crate::compat::{lock, Arc};
use crate::control_backend::types::CustomControlState;

/// Backend that paints every control on a surface it owns.
///
/// It holds no per-widget state of its own: control state belongs to the widget
/// object, reached through `widget::runtime`. What remains in
/// `CustomControlState` is host policy that a widget cannot express (see its
/// docs).
pub struct CustomPaintControlBackend {
    #[cfg(all(full_widgets, not(embedded_surface)))]
    pub(crate) state: Arc<Mutex<CustomControlState>>,
    #[cfg(not(all(full_widgets, not(embedded_surface))))]
    pub(crate) state: Mutex<CustomControlState>,
}

impl CustomPaintControlBackend {
    /// Creates the custom-painted control backend.
    pub fn new() -> Self {
        let state = Mutex::new(CustomControlState::default());
        #[cfg(all(full_widgets, not(embedded_surface)))]
        let state = Arc::new(state);
        Self { state }
    }
}

#[cfg(all(
    target_os = "macos",
    full_widgets,
    not(embedded_surface),
    any(feature = "macos", feature = "cocoa-legacy")
))]
impl Drop for CustomPaintControlBackend {
    fn drop(&mut self) {
        host_resize::remove_state(&self.state);
    }
}

crate::impl_default_via_new!(CustomPaintControlBackend);

#[cfg(all(
    target_os = "macos",
    full_widgets,
    not(embedded_surface),
    any(feature = "macos", feature = "cocoa-legacy")
))]
mod host_resize {
    use super::*;
    use crate::core::ObjectId;
    use crate::platform::WidgetTriggerKind;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::{OnceLock, Weak};

    type State = Mutex<CustomControlState>;
    type Route = (ObjectId, Weak<State>);

    static ROUTES: OnceLock<Mutex<HashMap<ObjectId, Route>>> = OnceLock::new();

    fn routes() -> &'static Mutex<HashMap<ObjectId, Route>> {
        ROUTES.get_or_init(|| Mutex::new(HashMap::new()))
    }

    #[derive(Default)]
    struct OwnedRoutes(HashMap<ObjectId, Route>);

    impl Drop for OwnedRoutes {
        fn drop(&mut self) {
            for (host, (widget, state)) in self.0.drain() {
                remove_matching(host, widget, &state);
            }
        }
    }

    thread_local! {
        static OWNED: RefCell<OwnedRoutes> = RefCell::new(OwnedRoutes::default());
    }

    fn remove_matching(host: ObjectId, widget: ObjectId, state: &Weak<State>) {
        let mut routes = lock(routes());
        if routes
            .get(&host)
            .is_some_and(|(owner, current)| *owner == widget && Weak::ptr_eq(current, state))
        {
            routes.remove(&host);
            if let Some(state) = state.upgrade() {
                let mut state = lock(&state);
                state.widget_trigger_queue.retain(|event| event.widget_id != widget);
                state.window_client_sizes.remove(&widget);
            }
        }
    }

    pub(crate) fn register(host: ObjectId, widget: ObjectId, state: &Arc<State>) {
        let state = Arc::downgrade(state);
        lock(routes()).insert(host, (widget, state.clone()));
        OWNED.with(|owned| {
            owned.borrow_mut().0.insert(host, (widget, state));
        });
    }

    pub(crate) fn remove(host: ObjectId) {
        let mut routes = lock(routes());
        let route = routes.remove(&host);
        if let Some((widget, state)) = route {
            if let Some(state) = state.upgrade() {
                let mut state = lock(&state);
                state.widget_trigger_queue.retain(|event| event.widget_id != widget);
                state.window_client_sizes.remove(&widget);
            }
        }
    }

    pub(crate) fn remove_state(state: &Arc<State>) {
        let state_ref = Arc::downgrade(state);
        let mut routes = lock(routes());
        let removed = routes
            .iter()
            .filter_map(|(host, (widget, current))| {
                Weak::ptr_eq(current, &state_ref).then_some((*host, *widget))
            })
            .collect::<Vec<_>>();
        for (host, widget) in removed {
            routes.remove(&host);
            let mut state = lock(state);
            state.widget_trigger_queue.retain(|event| event.widget_id != widget);
            state.window_client_sizes.remove(&widget);
        }
    }

    pub(crate) fn unregister(host: ObjectId, widget: ObjectId) {
        let route = OWNED
            .try_with(|owned| {
                let mut owned = owned.borrow_mut();
                if owned.0.get(&host).is_some_and(|(owner, _)| *owner == widget) {
                    owned.0.remove(&host)
                } else {
                    None
                }
            })
            .ok()
            .flatten();
        if let Some((owner, state)) = route {
            if owner == widget {
                remove_matching(host, widget, &state);
            }
        }
    }

    pub(crate) fn reassociate(previous: ObjectId, host: ObjectId, widget: ObjectId) {
        let route = OWNED
            .try_with(|owned| {
                let mut owned = owned.borrow_mut();
                if owned.0.get(&previous).is_some_and(|(owner, _)| *owner == widget) {
                    owned.0.remove(&previous)
                } else {
                    None
                }
            })
            .ok()
            .flatten();
        let Some((owner, state)) = route else {
            return;
        };
        let mut routes = lock(routes());
        if routes
            .get(&previous)
            .is_some_and(|(owner, current)| *owner == widget && Weak::ptr_eq(current, &state))
        {
            routes.remove(&previous);
        }
        if state.upgrade().is_some() {
            routes.insert(host, (owner, state.clone()));
            let _ = OWNED.try_with(|owned| {
                owned.borrow_mut().0.insert(host, (owner, state));
            });
        }
    }

    pub(crate) fn queue(host: ObjectId, width: u32, height: u32) -> Option<bool> {
        let mut routes = lock(routes());
        let (widget, state) = routes.get(&host)?;
        let Some(state) = state.upgrade() else {
            routes.remove(&host);
            return Some(false);
        };
        let mut state = lock(&state);
        state.window_client_sizes.insert(*widget, (width, height));
        let already_pending = state
            .widget_trigger_queue
            .iter()
            .any(|event| event.widget_id == *widget && event.kind == WidgetTriggerKind::Resized);
        if !already_pending {
            state.widget_trigger_queue.push_back(crate::platform::WidgetTriggerEvent {
                widget_id: *widget,
                kind: WidgetTriggerKind::Resized,
            });
        }
        drop(state);
        drop(routes);
        if !already_pending {
            crate::platform::frame_wait::wake();
        }
        Some(true)
    }
}

#[cfg(all(
    target_os = "macos",
    full_widgets,
    not(embedded_surface),
    any(feature = "macos", feature = "cocoa-legacy")
))]
pub(crate) use host_resize::{
    queue as queue_host_resize, reassociate as reassociate_host_resize,
    register as register_host_resize, remove as remove_host_resize,
    unregister as unregister_host_resize,
};

#[cfg(all(full_widgets, not(embedded_surface)))]
pub(crate) fn note_menu_selection(
    state: &Mutex<CustomControlState>,
    menu: crate::core::ObjectId,
    index: usize,
) {
    let mut state = lock(state);
    let entry = state
        .menu_entries
        .iter()
        .find(|(_, (owner, row))| *owner == menu && *row == index)
        .map(|(id, _)| *id);
    if let Some(entry) = entry {
        state.menu_trigger_queue.push_back(entry);
        drop(state);
        crate::platform::frame_wait::wake();
    }
}
