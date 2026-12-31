// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Linux AT-SPI2 accessibility bridge.
//!
//! Connects to the AT-SPI2 registry via D-Bus (using `zbus`) to expose widget
//! accessibility information and emit events to screen readers and other
//! assistive technologies.
//!
//! Architecture
//! ============
//!
//! ┌──────────────────────────────────────────────────────────────────┐
//! │  Application Process                                              │
//! │  ┌─────────────────────────────┐   D-Bus (a11y bus)              │
//! │  │ LinuxAccessibilityBridge    │ ──────────────────►              │
//! │  │  ┌───────────────────────┐  │    org.a11y.atspi.Registry      │
//! │  │  │ zbus::Connection      │──┤    ┌─────────────────────────┐  │
//! │  │  │  event signals        │  │    │ Focus / property change│  │
//! │  │  └───────────────────────┘  │    │ listeners               │  │
//! │  │  ┌───────────────────────┐  │    └─────────────────────────┘  │
//! │  │  │ ObjectServer exports  │  │    ┌─────────────────────────┐  │
//! │  │  │  org.a11y.atspi.      │  │    │ AT-SPI client queries   │  │
//! │  │  │  Accessible per node  │──┼──► │ GetRole/GetName/GetState│  │
//! │  │  └───────────────────────┘  │    └─────────────────────────┘  │
//! │  └─────────────────────────────┘                                 │
//! └──────────────────────────────────────────────────────────────────┘
//!
//! # Object export and the event source (D09-A11Y-01)
//!
//! Before D09-A11Y-01 the bridge emitted events with a source path of
//! `/org/a11y/atspi/accessible/{id}` that it never registered on the bus, and it implemented no
//! AT-SPI object interface. The registry accepted the event, but a client that then queried the
//! source path found no application object there — the event named something that did not exist.
//!
//! The fix is a real export: each widget for which [`AccessibilityBridge::submit_node_state`] runs
//! is served on the bus as an `org.a11y.atspi.Accessible` object at exactly the path the events
//! name, backed by the widget's [`A11yState`] (see `AtspiAccessible`). `unregister_node` removes
//! the object. Queued events are checked against the exported node's current generation before
//! emission.
//!
//! The export needs a live connection (the a11y bus or the session bus). When there is none — the
//! `linux-a11y` feature is off, or no bus is reachable — the bridge is an in-memory store and
//! [`LinuxAccessibilityBridge::atspi_object_export_supported`] answers `false`; that is the honest
//! capability statement the defect asks for, rather than emitting events that name no object.
//!
//! Reference: AT-SPI2 D-Bus Protocol Specification
//!   <https://gitlab.gnome.org/GNOME/at-spi2-core/-/blob/main/docs/at-spi-dbus-dev.md>

use super::{A11yRole, A11yState, AccessibilityBridge};
use crate::compat::{lock, HashMap, Mutex, String, ToString};
#[cfg(feature = "linux-a11y")]
use crate::compat::{Box, Vec};
use crate::core::ObjectId;

/// Error message logged when the `linux-a11y` feature is disabled.
#[cfg(not(feature = "linux-a11y"))]
const FEATURE_DISABLED: &str =
    "[Linux AT-SPI] linux-a11y feature not enabled — using in-memory store only";

/// The D-Bus well-known bus name for the AT-SPI registry.
#[cfg(feature = "linux-a11y")]
const ATSPI_REGISTRY_BUS_NAME: &str = "org.a11y.atspi.Registry";

#[cfg(feature = "linux-a11y")]
const ATSPI_ROOT_PATH: &str = "/org/a11y/atspi/accessible/root";

#[cfg(feature = "linux-a11y")]
const ATSPI_CACHE_PATH: &str = "/org/a11y/atspi/cache";

/// The AT-SPI `Accessible` interface name, exported per widget object.
#[cfg(feature = "linux-a11y")]
const ATSPI_ACCESSIBLE_INTERFACE: &str = "org.a11y.atspi.Accessible";

/// One queued AT-SPI event.
///
/// The state cell identifies the mounted generation even if the numeric id is reused.
#[cfg(feature = "linux-a11y")]
enum A11yEvent {
    Notify {
        event_type: String,
        id: ObjectId,
        state: std::sync::Arc<Mutex<A11yState>>,
        detail1: i32,
        detail2: i32,
        value: String,
    },
}

fn atspi_state_events(state: &A11yState) -> [(&'static str, bool); 7] {
    [
        ("Object:StateChanged:enabled", state.enabled),
        ("Object:StateChanged:focused", state.focused),
        ("Object:StateChanged:selected", state.selected),
        ("Object:StateChanged:expanded", state.expanded),
        ("Object:StateChanged:indeterminate", state.mixed),
        ("Object:StateChanged:checkable", state.checked.is_some()),
        ("Object:StateChanged:checked", state.checked == Some(true)),
    ]
}

#[cfg(feature = "linux-a11y")]
#[derive(Default)]
// Overflow keeps the latest event for each node generation and event type, in last-update order.
struct PendingA11yEvents {
    next: u128,
    order: std::collections::BTreeMap<u128, A11yEvent>,
    keys: HashMap<(ObjectId, String, usize), u128>,
}

#[cfg(feature = "linux-a11y")]
impl PendingA11yEvents {
    fn insert(&mut self, event: A11yEvent) {
        let A11yEvent::Notify { id, ref event_type, ref state, .. } = event;
        let key = (id, event_type.clone(), std::sync::Arc::as_ptr(state) as usize);
        let position = self.next;
        self.next = self.next.wrapping_add(1);
        if let Some(previous) = self.keys.insert(key, position) {
            self.order.remove(&previous);
        }
        self.order.insert(position, event);
    }

    fn discard(&mut self, id: ObjectId) {
        let order = &mut self.order;
        self.keys.retain(|(node_id, _, _), position| {
            if *node_id == id {
                order.remove(position);
                false
            } else {
                true
            }
        });
    }
}

#[cfg(feature = "linux-a11y")]
struct A11yEventSender {
    sender: std::sync::mpsc::SyncSender<A11yEvent>,
    pending: std::sync::Arc<Mutex<PendingA11yEvents>>,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(feature = "linux-a11y")]
impl A11yEventSender {
    fn send(&self, event: A11yEvent) -> Result<(), std::sync::mpsc::SendError<A11yEvent>> {
        use std::sync::mpsc::TrySendError;

        let mut pending = lock(&self.pending);
        if !self.alive.load(std::sync::atomic::Ordering::Acquire) {
            return Err(std::sync::mpsc::SendError(event));
        }
        if !pending.order.is_empty() {
            pending.insert(event);
            return Ok(());
        }
        match self.sender.try_send(event) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(event)) => {
                log::warn!("[Linux AT-SPI] Event queue full; coalescing pending state changes");
                pending.insert(event);
                Ok(())
            }
            Err(TrySendError::Disconnected(event)) => Err(std::sync::mpsc::SendError(event)),
        }
    }
}

#[cfg(feature = "linux-a11y")]
fn queue_accessibility_snapshot(
    sender: &A11yEventSender,
    nodes: &HashMap<ObjectId, LinuxNode>,
) -> Result<(), std::sync::mpsc::SendError<A11yEvent>> {
    for (&id, node) in nodes.iter().filter(|(_, node)| node.exported) {
        let state = lock(&node.state);
        sender.send(A11yEvent::Notify {
            event_type: "Object:PropertyChange:accessible-name".to_string(),
            id,
            state: node.state.clone(),
            detail1: 0,
            detail2: 0,
            value: state.label.clone(),
        })?;
        sender.send(A11yEvent::Notify {
            event_type: "Object:PropertyChange:accessible-value".to_string(),
            id,
            state: node.state.clone(),
            detail1: 0,
            detail2: 0,
            value: state.value.clone(),
        })?;
        for (event_type, enabled) in atspi_state_events(&state) {
            sender.send(A11yEvent::Notify {
                event_type: event_type.to_string(),
                id,
                state: node.state.clone(),
                detail1: i32::from(enabled),
                detail2: 0,
                value: String::new(),
            })?;
        }
    }
    Ok(())
}

#[cfg(feature = "linux-a11y")]
struct A11yWorkerGuard {
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    stopped: bool,
}

#[cfg(feature = "linux-a11y")]
impl Drop for A11yWorkerGuard {
    fn drop(&mut self) {
        self.alive.store(false, std::sync::atomic::Ordering::Release);
        if !self.stopped {
            log::error!("[Linux AT-SPI] Event worker exited unexpectedly");
        }
    }
}

/// Start the single background thread that emits AT-SPI events.
///
/// The worker owns its connection and drains a bounded queue so callers do not wait on D-Bus.
#[cfg(feature = "linux-a11y")]
fn start_event_worker(
    conn: zbus::Connection,
    nodes: std::sync::Arc<Mutex<HashMap<ObjectId, LinuxNode>>>,
    lifecycle: std::sync::Arc<Mutex<()>>,
    epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
    worker_epoch: u64,
) -> std::io::Result<A11yEventSender> {
    use std::sync::mpsc::TryRecvError;

    let (tx, rx) = std::sync::mpsc::sync_channel::<A11yEvent>(64);
    let pending = std::sync::Arc::new(Mutex::new(PendingA11yEvents::default()));
    let worker_pending = pending.clone();
    let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let worker_alive = alive.clone();
    std::thread::Builder::new().name("atspi-events".to_string()).spawn(move || {
        let mut guard = A11yWorkerGuard { alive: worker_alive, stopped: false };
        let deliver = |event| match event {
            A11yEvent::Notify { event_type, id, state, detail1, detail2, value } => {
                let _lifecycle = lock(&lifecycle);
                let live = epoch.load(std::sync::atomic::Ordering::Acquire) == worker_epoch
                    && lock(&nodes).get(&id).is_some_and(|node| {
                        node.exported && std::sync::Arc::ptr_eq(&node.state, &state)
                    });
                if !live {
                    log::debug!("[Linux AT-SPI] Suppressing stale {event_type} for id={id}");
                    return;
                }
                LinuxAccessibilityBridge::emit_atspi_event(
                    &conn,
                    &event_type,
                    id,
                    detail1,
                    detail2,
                    &value,
                );
            }
        };
        while let Ok(event) = rx.recv() {
            deliver(event);
            loop {
                let next = {
                    let mut pending = lock(&worker_pending);
                    match rx.try_recv() {
                        Ok(event) => Ok(event),
                        Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => {
                            pending.keys.clear();
                            pending.next = 0;
                            Err(std::mem::take(&mut pending.order))
                        }
                    }
                };
                match next {
                    Ok(event) => deliver(event),
                    Err(batch) if batch.is_empty() => break,
                    Err(batch) => {
                        for event in batch.into_values() {
                            deliver(event);
                        }
                    }
                }
            }
        }
        guard.stopped = true;
    })?;
    Ok(A11yEventSender { sender: tx, pending, alive })
}

/// The D-Bus object path that a widget's exported `org.a11y.atspi.Accessible` lives at.
///
/// `None` for an id whose path would be invalid; the ids are decimal integers, so in practice this
/// always succeeds, but the caller must not `expect` a value that arrives from a caller-supplied id.
#[cfg(feature = "linux-a11y")]
fn object_path_for(id: ObjectId) -> Option<zbus::zvariant::ObjectPath<'static>> {
    zbus::zvariant::ObjectPath::try_from(format!("/org/a11y/atspi/accessible/{id}")).ok()
}

/// Map an [`A11yRole`] to the AT-SPI `AtspiRole` numeric id.
///
/// Reference: `atspi-constants.h` (`AtspiRole`) in at-spi2-core.
/// <https://gitlab.gnome.org/GNOME/at-spi2-core/-/blob/main/atspi/atspi-constants.h>
pub fn atspi_role_id(role: &A11yRole) -> u32 {
    // AT-SPI role numbers for the roles this crate publishes. The values are the stable
    // `AtspiRole` enum members; keeping the mapping here (rather than in the D-Bus interface method)
    // is what makes it a pure, testable function like `windows::uia_control_type_id`.
    match role {
        A11yRole::Unknown => 67,     // ATSPI_ROLE_UNKNOWN
        A11yRole::Button => 43,      // ATSPI_ROLE_PUSH_BUTTON
        A11yRole::Label => 29,       // ATSPI_ROLE_LABEL
        A11yRole::TextField => 79,   // ATSPI_ROLE_ENTRY
        A11yRole::CheckBox => 7,     // ATSPI_ROLE_CHECK_BOX
        A11yRole::RadioButton => 44, // ATSPI_ROLE_RADIO_BUTTON
        A11yRole::Slider => 51,      // ATSPI_ROLE_SLIDER
        A11yRole::ProgressBar => 42, // ATSPI_ROLE_PROGRESS_BAR
        A11yRole::List => 31,        // ATSPI_ROLE_LIST
        A11yRole::Table => 55,       // ATSPI_ROLE_TABLE
        A11yRole::Image => 27,       // ATSPI_ROLE_IMAGE
        A11yRole::Link => 88,        // ATSPI_ROLE_LINK
        A11yRole::Heading => 83,     // ATSPI_ROLE_HEADING
        A11yRole::Paragraph => 73,   // ATSPI_ROLE_PARAGRAPH
        A11yRole::Group => 99,       // ATSPI_ROLE_GROUPING
        A11yRole::Window => 69,      // ATSPI_ROLE_WINDOW
        A11yRole::Dialog => 16,      // ATSPI_ROLE_DIALOG
        A11yRole::Menu => 34,        // ATSPI_ROLE_MENU_BAR
        A11yRole::MenuItem => 35,    // ATSPI_ROLE_MENU_ITEM
        A11yRole::Tab => 38,         // ATSPI_ROLE_PAGE_TAB_LIST
        A11yRole::Switch => 62,      // ATSPI_ROLE_TOGGLE_BUTTON
        A11yRole::Alert => 2,        // ATSPI_ROLE_ALERT
        A11yRole::ComboBox => 11,    // ATSPI_ROLE_COMBO_BOX
        A11yRole::SpinButton => 52,  // ATSPI_ROLE_SPIN_BUTTON
        A11yRole::StatusBar => 54,   // ATSPI_ROLE_STATUS_BAR
        A11yRole::ToolTip => 64,     // ATSPI_ROLE_TOOL_TIP
        A11yRole::Tree => 65,        // ATSPI_ROLE_TREE
    }
}

/// The AT-SPI `State` bitset (two `u32` words) for a node's [`A11yState`].
///
/// AT-SPI encodes state as a 64-bit bitfield split into `(low, high)`; this maps the states this
/// crate publishes onto their documented bit positions. Bits not derived from `state` (busy, modal,
/// etc.) stay clear, which is the honest statement "this crate does not publish that fact".
///
/// Reference: `AtspiStateType` in `atspi-constants.h`.
pub fn atspi_state_bits(state: &A11yState) -> (u32, u32) {
    let mut low: u32 = 0;
    let mut high: u32 = 0;
    if state.enabled {
        low |= 1 << 8; // ATSPI_STATE_ENABLED
    }
    if state.focused {
        low |= 1 << 12; // ATSPI_STATE_FOCUSED
    }
    if state.selected {
        low |= 1 << 23; // ATSPI_STATE_SELECTED
    }
    if let Some(checked) = state.checked {
        high |= 1 << 9; // ATSPI_STATE_CHECKABLE
        if checked {
            low |= 1 << 4; // ATSPI_STATE_CHECKED
        }
    }
    if state.expanded {
        low |= 1 << 10; // ATSPI_STATE_EXPANDED
    }
    if state.mixed {
        high |= 1; // ATSPI_STATE_INDETERMINATE
    }
    (low, high)
}

/// The D-Bus object served for one widget, implementing `org.a11y.atspi.Accessible`.
///
/// The state lives behind an `Arc<Mutex<..>>` shared with the bridge, so a later
/// `submit_node_state` for the same widget updates the already-exported object in place — a client
/// that re-queries the same path sees the new state rather than a stale one from mount time.
#[cfg(feature = "linux-a11y")]
#[derive(Clone)]
pub struct AtspiAccessible {
    /// The node's current state, shared with the bridge's store.
    state: std::sync::Arc<Mutex<A11yState>>,
    /// This node's own object path, returned as the AT-SPI "parent/child self" identity.
    path: String,
    tree: Option<AtspiTree>,
}

#[cfg(feature = "linux-a11y")]
impl AtspiAccessible {
    /// Creates an accessible object backed by shared `state`.
    pub fn new(state: std::sync::Arc<Mutex<A11yState>>, path: String) -> Self {
        Self { state, path, tree: None }
    }

    fn node_id(&self) -> zbus::fdo::Result<ObjectId> {
        self.path
            .rsplit('/')
            .next()
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| zbus::fdo::Error::Failed(format!("invalid node path {}", self.path)))
    }
}

#[cfg(feature = "linux-a11y")]
#[derive(Clone)]
struct AtspiTree {
    bus_name: String,
    nodes: std::sync::Arc<Mutex<HashMap<ObjectId, LinuxNode>>>,
}

#[cfg(feature = "linux-a11y")]
type AtspiReference = (String, zbus::zvariant::OwnedObjectPath);

#[cfg(feature = "linux-a11y")]
type AtspiCacheItem = (
    AtspiReference,
    AtspiReference,
    AtspiReference,
    i32,
    i32,
    Vec<String>,
    String,
    u32,
    String,
    Vec<u32>,
);

#[cfg(feature = "linux-a11y")]
fn retained_children(
    before: &[ObjectId],
    after: &[ObjectId],
) -> std::collections::HashSet<ObjectId> {
    let positions: HashMap<_, _> =
        after.iter().enumerate().map(|(index, id)| (*id, index)).collect();
    let mut tails = Vec::new();
    let mut tail_indices = Vec::new();
    let mut previous = vec![None; before.len()];
    for (index, id) in before.iter().enumerate() {
        let Some(&position) = positions.get(id) else {
            continue;
        };
        let slot = tails.partition_point(|tail| *tail < position);
        if slot > 0 {
            previous[index] = Some(tail_indices[slot - 1]);
        }
        if slot == tails.len() {
            tails.push(position);
            tail_indices.push(index);
        } else {
            tails[slot] = position;
            tail_indices[slot] = index;
        }
    }
    let mut retained = std::collections::HashSet::new();
    let mut cursor = tail_indices.last().copied();
    while let Some(index) = cursor {
        retained.insert(before[index]);
        cursor = previous[index];
    }
    retained
}

#[cfg(feature = "linux-a11y")]
impl AtspiTree {
    fn reference(&self, id: Option<ObjectId>) -> zbus::fdo::Result<AtspiReference> {
        let path = match id {
            Some(id) => object_path_for(id).ok_or_else(|| {
                zbus::fdo::Error::Failed(format!("invalid accessible path for {id}"))
            })?,
            None => zbus::zvariant::ObjectPath::try_from(ATSPI_ROOT_PATH)
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?,
        };
        Ok((self.bus_name.clone(), path.into()))
    }

    fn parent_index(
        nodes: &HashMap<ObjectId, LinuxNode>,
    ) -> zbus::fdo::Result<HashMap<ObjectId, Option<ObjectId>>> {
        let mut parents: HashMap<ObjectId, Option<ObjectId>> = HashMap::new();
        for (&candidate, node) in nodes {
            if !node.exported {
                continue;
            }
            for &child in &lock(&node.state).children {
                if child == candidate {
                    return Err(zbus::fdo::Error::Failed(format!(
                        "accessible node {child} is its own parent"
                    )));
                }
                if !nodes.get(&child).is_some_and(|node| node.exported) {
                    continue;
                }
                parents
                    .entry(child)
                    .and_modify(|parent| {
                        if *parent != Some(candidate) {
                            *parent = None;
                        }
                    })
                    .or_insert(Some(candidate));
            }
        }
        let mut visited = std::collections::HashSet::new();
        for &id in parents.keys() {
            let mut path = std::collections::HashSet::new();
            let mut current = id;
            while !visited.contains(&current) {
                if !path.insert(current) {
                    return Err(zbus::fdo::Error::Failed(format!(
                        "accessible tree contains a cycle at node {current}"
                    )));
                }
                match parents.get(&current) {
                    Some(Some(parent)) => current = *parent,
                    Some(None) | None => break,
                }
            }
            visited.extend(path);
        }
        Ok(parents)
    }

    fn parent_id(
        parents: &HashMap<ObjectId, Option<ObjectId>>,
        id: ObjectId,
    ) -> zbus::fdo::Result<Option<ObjectId>> {
        match parents.get(&id) {
            Some(None) => {
                Err(zbus::fdo::Error::Failed(format!("accessible node {id} has multiple parents")))
            }
            Some(Some(parent)) => Ok(Some(*parent)),
            None => Ok(None),
        }
    }

    fn children(&self, id: Option<ObjectId>) -> zbus::fdo::Result<Vec<AtspiReference>> {
        let nodes = lock(&self.nodes);
        let parents = Self::parent_index(&nodes)?;
        let candidates = match id {
            Some(id) => nodes
                .get(&id)
                .filter(|node| node.exported)
                .map(|node| lock(&node.state).children.clone())
                .ok_or_else(|| zbus::fdo::Error::Failed(format!("node {id} is not exported")))?,
            None => {
                let mut ids: Vec<_> =
                    nodes.iter().filter_map(|(&id, node)| node.exported.then_some(id)).collect();
                ids.sort_unstable();
                ids
            }
        };
        let mut seen = std::collections::HashSet::new();
        let mut children = Vec::new();
        for child in candidates {
            if Some(child) == id
                || !seen.insert(child)
                || !nodes.get(&child).is_some_and(|node| node.exported)
            {
                continue;
            }
            if Self::parent_id(&parents, child)? == id {
                children.push(self.reference(Some(child))?);
            }
        }
        Ok(children)
    }

    fn parent(&self, id: ObjectId) -> zbus::fdo::Result<AtspiReference> {
        let nodes = lock(&self.nodes);
        if !nodes.get(&id).is_some_and(|node| node.exported) {
            return Err(zbus::fdo::Error::Failed(format!("node {id} is not exported")));
        }
        self.reference(Self::parent_id(&Self::parent_index(&nodes)?, id)?)
    }

    fn topology(&self) -> zbus::fdo::Result<HashMap<Option<ObjectId>, Vec<ObjectId>>> {
        let nodes = lock(&self.nodes);
        Self::topology_from_nodes(&nodes)
    }

    fn topology_from_nodes(
        nodes: &HashMap<ObjectId, LinuxNode>,
    ) -> zbus::fdo::Result<HashMap<Option<ObjectId>, Vec<ObjectId>>> {
        let parents = Self::parent_index(nodes)?;
        let mut topology = HashMap::new();
        topology.insert(None, Vec::new());
        for (&id, node) in nodes.iter().filter(|(_, node)| node.exported) {
            if Self::parent_id(&parents, id)?.is_none() {
                topology.get_mut(&None).expect("root was inserted").push(id);
            }
            let mut seen = std::collections::HashSet::new();
            let mut children = Vec::new();
            for &child in &lock(&node.state).children {
                if seen.insert(child)
                    && nodes.get(&child).is_some_and(|node| node.exported)
                    && Self::parent_id(&parents, child)? == Some(id)
                {
                    children.push(child);
                }
            }
            topology.insert(Some(id), children);
        }
        topology.get_mut(&None).expect("root was inserted").sort_unstable();
        Ok(topology)
    }

    fn cache_items(&self) -> zbus::fdo::Result<Vec<AtspiCacheItem>> {
        let nodes = lock(&self.nodes);
        let topology = Self::topology_from_nodes(&nodes)?;
        let root_children = topology.get(&None).expect("topology has a root");
        let root_count = i32::try_from(root_children.len())
            .map_err(|_| zbus::fdo::Error::Failed("child count exceeds i32".to_string()))?;
        let application = self.reference(None)?;
        let desktop = (
            ATSPI_REGISTRY_BUS_NAME.to_string(),
            zbus::zvariant::OwnedObjectPath::try_from(ATSPI_ROOT_PATH)
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?,
        );
        let executable =
            std::env::current_exe().map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        let name =
            executable.file_name().map(|name| name.to_string_lossy().into_owned()).ok_or_else(
                || zbus::fdo::Error::Failed("executable name is unavailable".to_string()),
            )?;
        let mut items = vec![(
            application.clone(),
            application.clone(),
            desktop,
            -1,
            root_count,
            vec![ATSPI_ACCESSIBLE_INTERFACE.to_string(), "org.a11y.atspi.Application".to_string()],
            name,
            75,
            String::new(),
            vec![0, 0],
        )];
        let mut queue = std::collections::VecDeque::new();
        for (index, &id) in root_children.iter().enumerate() {
            queue.push_back((id, None, index));
        }
        while let Some((id, parent, index)) = queue.pop_front() {
            let children = topology
                .get(&Some(id))
                .ok_or_else(|| zbus::fdo::Error::Failed(format!("missing node {id}")))?;
            items.push(self.cache_node(&nodes, id, parent, index, children.len())?);
            for (child_index, &child) in children.iter().enumerate() {
                queue.push_back((child, Some(id), child_index));
            }
        }
        Ok(items)
    }

    fn cache_node(
        &self,
        nodes: &HashMap<ObjectId, LinuxNode>,
        id: ObjectId,
        parent: Option<ObjectId>,
        index: usize,
        child_count: usize,
    ) -> zbus::fdo::Result<AtspiCacheItem> {
        let node = nodes
            .get(&id)
            .filter(|node| node.exported)
            .ok_or_else(|| zbus::fdo::Error::Failed(format!("node {id} is not exported")))?;
        let state = lock(&node.state);
        let (low, high) = atspi_state_bits(&state);
        Ok((
            self.reference(Some(id))?,
            self.reference(None)?,
            self.reference(parent)?,
            i32::try_from(index)
                .map_err(|_| zbus::fdo::Error::Failed("child index exceeds i32".to_string()))?,
            i32::try_from(child_count)
                .map_err(|_| zbus::fdo::Error::Failed("child count exceeds i32".to_string()))?,
            vec![ATSPI_ACCESSIBLE_INTERFACE.to_string()],
            state.label.clone(),
            atspi_role_id(&state.role),
            state.description.clone(),
            vec![low, high],
        ))
    }

    fn cache_item(&self, id: ObjectId) -> zbus::fdo::Result<AtspiCacheItem> {
        let nodes = lock(&self.nodes);
        let topology = Self::topology_from_nodes(&nodes)?;
        let (parent, index) = topology
            .iter()
            .find_map(|(&parent, children)| {
                children.iter().position(|&child| child == id).map(|index| (parent, index))
            })
            .ok_or_else(|| zbus::fdo::Error::Failed(format!("node {id} has no tree position")))?;
        let children = topology
            .get(&Some(id))
            .ok_or_else(|| zbus::fdo::Error::Failed(format!("missing node {id}")))?;
        self.cache_node(&nodes, id, parent, index, children.len())
    }
}

#[cfg(feature = "linux-a11y")]
// zbus generates public signal-trait methods without forwarding their documentation.
#[allow(missing_docs)]
mod cache_dbus {
    use super::*;

    pub(super) struct AtspiCache {
        pub(super) tree: AtspiTree,
    }

    #[zbus::interface(name = "org.a11y.atspi.Cache")]
    impl AtspiCache {
        #[zbus(property, name = "version")]
        fn version(&self) -> u32 {
            1
        }

        fn get_items(&self) -> zbus::fdo::Result<Vec<AtspiCacheItem>> {
            self.tree.cache_items()
        }

        #[zbus(signal)]
        pub(super) async fn add_accessible(
            emitter: &zbus::object_server::SignalEmitter<'_>,
            node: AtspiCacheItem,
        ) -> zbus::Result<()>;

        #[zbus(signal)]
        pub(super) async fn remove_accessible(
            emitter: &zbus::object_server::SignalEmitter<'_>,
            node: AtspiReference,
        ) -> zbus::Result<()>;
    }
}

#[cfg(feature = "linux-a11y")]
use cache_dbus::AtspiCache;

#[cfg(feature = "linux-a11y")]
#[zbus::interface(name = "org.a11y.atspi.Accessible")]
impl AtspiAccessible {
    /// `GetRole` — the AT-SPI `AtspiRole` id for this node.
    fn get_role(&self) -> u32 {
        let guard = lock(&self.state);
        atspi_role_id(&guard.role)
    }

    /// `GetName` — the accessible name.
    fn get_name(&self) -> String {
        lock(&self.state).label.clone()
    }

    #[zbus(property)]
    fn name(&self) -> String {
        self.get_name()
    }

    /// `GetDescription` — the longer description / help text.
    fn get_description(&self) -> String {
        lock(&self.state).description.clone()
    }

    #[zbus(property)]
    fn description(&self) -> String {
        self.get_description()
    }

    /// `GetState` — the two AT-SPI state words in a D-Bus array.
    fn get_state(&self) -> Vec<u32> {
        let (low, high) = atspi_state_bits(&lock(&self.state));
        vec![low, high]
    }

    /// `GetChildCount` — number of direct children this node reports.
    fn get_child_count(&self) -> zbus::fdo::Result<u32> {
        let count = if self.tree.is_some() {
            self.get_children()?.len()
        } else {
            lock(&self.state).children.len()
        };
        u32::try_from(count)
            .map_err(|_| zbus::fdo::Error::Failed("child count exceeds u32".to_string()))
    }

    #[zbus(property)]
    fn child_count(&self) -> zbus::fdo::Result<i32> {
        i32::try_from(self.get_child_count()?)
            .map_err(|_| zbus::fdo::Error::Failed("child count exceeds i32".to_string()))
    }

    fn get_children(&self) -> zbus::fdo::Result<Vec<AtspiReference>> {
        let tree = self.tree.as_ref().ok_or_else(|| {
            zbus::fdo::Error::NotSupported("accessible tree is not attached".to_string())
        })?;
        tree.children(Some(self.node_id()?))
    }

    #[zbus(property)]
    fn parent(&self) -> zbus::fdo::Result<AtspiReference> {
        let tree = self.tree.as_ref().ok_or_else(|| {
            zbus::fdo::Error::NotSupported("accessible tree is not attached".to_string())
        })?;
        tree.parent(self.node_id()?)
    }

    fn get_parent(&self) -> zbus::fdo::Result<(AtspiReference,)> {
        self.parent().map(|parent| (parent,))
    }

    fn get_child_at_index(&self, index: i32) -> zbus::fdo::Result<(AtspiReference,)> {
        let children = self.get_children()?;
        usize::try_from(index)
            .ok()
            .and_then(|index| children.get(index).cloned())
            .map(|child| (child,))
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("invalid child index {index}")))
    }

    fn get_index_in_parent(&self) -> zbus::fdo::Result<i32> {
        let tree = self.tree.as_ref().ok_or_else(|| {
            zbus::fdo::Error::NotSupported("accessible tree is not attached".to_string())
        })?;
        let id = self.node_id()?;
        let parent = {
            let nodes = lock(&tree.nodes);
            AtspiTree::parent_id(&AtspiTree::parent_index(&nodes)?, id)?
        };
        let reference = tree.reference(Some(id))?;
        let index = tree.children(parent)?.iter().position(|child| child == &reference);
        match index {
            Some(index) => i32::try_from(index)
                .map_err(|_| zbus::fdo::Error::Failed("child index exceeds i32".to_string())),
            None => Ok(-1),
        }
    }

    fn get_application(&self) -> zbus::fdo::Result<(AtspiReference,)> {
        self.tree
            .as_ref()
            .ok_or_else(|| {
                zbus::fdo::Error::NotSupported("accessible tree is not attached".to_string())
            })?
            .reference(None)
            .map(|application| (application,))
    }

    /// `GetInterfaces` — the interfaces this object implements. Only `Accessible` is exported; the
    /// component/action/text interfaces are not, and saying so lets a client skip them rather than
    /// call into a path that will refuse.
    fn get_interfaces(&self) -> Vec<String> {
        vec![ATSPI_ACCESSIBLE_INTERFACE.to_string()]
    }
}

#[cfg(feature = "linux-a11y")]
struct AtspiApplication {
    id: i32,
}

#[cfg(feature = "linux-a11y")]
#[zbus::interface(name = "org.a11y.atspi.Application")]
impl AtspiApplication {
    #[zbus(property)]
    fn toolkit_name(&self) -> &str {
        "rust-widgets"
    }

    #[zbus(property)]
    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    #[zbus(property)]
    fn atspi_version(&self) -> &str {
        "2.1"
    }

    #[zbus(property)]
    fn id(&self) -> i32 {
        self.id
    }

    #[zbus(property)]
    fn set_id(&mut self, id: i32) {
        self.id = id;
    }

    fn get_locale(&self, category: u32) -> zbus::fdo::Result<String> {
        match category {
            0 => {
                #[cfg(feature = "i18n")]
                {
                    crate::i18n::current_language().ok_or_else(|| {
                        zbus::fdo::Error::NotSupported(
                            "application language is not set".to_string(),
                        )
                    })
                }
                #[cfg(not(feature = "i18n"))]
                {
                    Err(zbus::fdo::Error::NotSupported(
                        "application language is not available".to_string(),
                    ))
                }
            }
            1..=5 => Err(zbus::fdo::Error::NotSupported(format!(
                "locale category {category} is not available"
            ))),
            _ => Err(zbus::fdo::Error::InvalidArgs(format!("invalid locale category {category}"))),
        }
    }
}

struct LinuxNode {
    state: std::sync::Arc<Mutex<A11yState>>,
    exported: bool,
}

#[cfg(feature = "linux-a11y")]
struct AtspiRoot {
    tree: AtspiTree,
}

#[cfg(feature = "linux-a11y")]
#[zbus::interface(name = "org.a11y.atspi.Accessible")]
impl AtspiRoot {
    #[zbus(property)]
    fn name(&self) -> zbus::fdo::Result<String> {
        let path =
            std::env::current_exe().map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or_else(|| zbus::fdo::Error::Failed("executable name is unavailable".to_string()))
    }

    #[zbus(property)]
    fn description(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn parent(&self) -> zbus::fdo::Result<AtspiReference> {
        let path = zbus::zvariant::OwnedObjectPath::try_from(ATSPI_ROOT_PATH)
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        Ok((ATSPI_REGISTRY_BUS_NAME.to_string(), path))
    }

    #[zbus(property)]
    fn child_count(&self) -> zbus::fdo::Result<i32> {
        i32::try_from(self.get_children()?.len())
            .map_err(|_| zbus::fdo::Error::Failed("child count exceeds i32".to_string()))
    }

    fn get_children(&self) -> zbus::fdo::Result<Vec<AtspiReference>> {
        self.tree.children(None)
    }

    fn get_child_at_index(&self, index: i32) -> zbus::fdo::Result<(AtspiReference,)> {
        let children = self.get_children()?;
        usize::try_from(index)
            .ok()
            .and_then(|index| children.get(index).cloned())
            .map(|child| (child,))
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("invalid child index {index}")))
    }

    fn get_role(&self) -> u32 {
        75
    }

    fn get_state(&self) -> Vec<u32> {
        vec![0, 0]
    }

    fn get_application(&self) -> zbus::fdo::Result<(AtspiReference,)> {
        self.tree.reference(None).map(|application| (application,))
    }

    fn get_interfaces(&self) -> Vec<String> {
        vec![ATSPI_ACCESSIBLE_INTERFACE.to_string(), "org.a11y.atspi.Application".to_string()]
    }
}

#[cfg(feature = "linux-a11y")]
#[derive(Clone)]
struct AtspiMonitorState {
    connection: std::sync::Arc<Mutex<Option<zbus::Connection>>>,
    event_tx: std::sync::Arc<Mutex<Option<A11yEventSender>>>,
    epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
    nodes: std::sync::Arc<Mutex<HashMap<ObjectId, LinuxNode>>>,
    lifecycle: std::sync::Arc<Mutex<()>>,
    topology: std::sync::Arc<Mutex<HashMap<Option<ObjectId>, Vec<ObjectId>>>>,
    available: std::sync::Arc<std::sync::atomic::AtomicBool>,
    root_exported: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// Linux AT-SPI2 bridge implementation.
///
/// This bridge connects to the AT-SPI2 D-Bus registry (on the a11y bus, whose address is read from
/// `AT_SPI_BUS` or `AT_SPI_BUS_ADDRESS` environment variable, or discovered from the session bus).
/// It stores each widget's full [`A11yState`] in-process, exports it on the bus as an
/// `org.a11y.atspi.Accessible` object, and emits D-Bus events when widget properties change.
pub struct LinuxAccessibilityBridge {
    /// Widget accessibility names (label / accessible-name).
    names: Mutex<HashMap<ObjectId, String>>,
    /// Full accessibility state per widget (D09-A11Y-02).
    ///
    /// The pre-D09-A11Y-02 bridge kept only `names`; this store is what lets a client ask what a
    /// control *is*. The `Arc<Mutex<..>>` inner type is shared with the exported D-Bus object so an
    /// update reaches both without a round trip.
    nodes: std::sync::Arc<Mutex<HashMap<ObjectId, LinuxNode>>>,
    lifecycle: std::sync::Arc<Mutex<()>>,
    #[cfg(feature = "linux-a11y")]
    topology: std::sync::Arc<Mutex<HashMap<Option<ObjectId>, Vec<ObjectId>>>>,
    /// D-Bus connection to the a11y bus (or session bus fallback).
    /// This is `Some` only when the `linux-a11y` feature is enabled AND a
    /// connection was successfully established.
    #[cfg(feature = "linux-a11y")]
    dbus_connection: std::sync::Arc<Mutex<Option<zbus::Connection>>>,
    /// Queue handle for the background AT-SPI event emitter.
    ///
    /// `None` when no bus was reachable: there is nobody to emit to.
    #[cfg(feature = "linux-a11y")]
    event_tx: std::sync::Arc<Mutex<Option<A11yEventSender>>>,
    #[cfg(feature = "linux-a11y")]
    event_epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
    #[cfg(feature = "linux-a11y")]
    registry_available: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(feature = "linux-a11y")]
    root_exported: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(feature = "linux-a11y")]
    registry_monitor: Option<(std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>)>,
    #[cfg(not(feature = "linux-a11y"))]
    registry_available: bool,
    /// Placeholder field when `linux-a11y` feature is disabled.
    #[cfg(not(feature = "linux-a11y"))]
    dbus_connection: Mutex<Option<()>>,
}

impl LinuxAccessibilityBridge {
    /// Create a new Linux AT-SPI2 bridge.
    ///
    /// Attempts to connect immediately. With `linux-a11y` enabled, a monitor retries a lost or
    /// unavailable bus while the bridge retains widget state in memory.
    pub fn new() -> Self {
        let (conn, session_fallback) = Self::try_connect();
        let nodes = std::sync::Arc::new(Mutex::new(HashMap::new()));
        let lifecycle = std::sync::Arc::new(Mutex::new(()));
        #[cfg(feature = "linux-a11y")]
        let topology = std::sync::Arc::new(Mutex::new(HashMap::new()));
        #[cfg(feature = "linux-a11y")]
        let owner = conn.as_ref().and_then(|connection| match Self::registry_owner(connection) {
            Ok(owner) => owner,
            Err(error) => {
                log::warn!("[Linux AT-SPI] Failed to identify registry owner: {error}");
                None
            }
        });
        #[cfg(feature = "linux-a11y")]
        let registered = conn.as_ref().zip(owner.as_deref()).is_some_and(|(connection, owner)| {
            Self::register_application(connection, nodes.clone(), owner)
        });
        #[cfg(feature = "linux-a11y")]
        let root_exported = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(registered));
        #[cfg(feature = "linux-a11y")]
        let event_epoch = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        #[cfg(feature = "linux-a11y")]
        let sender = conn.as_ref().and_then(|connection| {
            match start_event_worker(
                connection.clone(),
                nodes.clone(),
                lifecycle.clone(),
                event_epoch.clone(),
                0,
            ) {
                Ok(sender) => Some(sender),
                Err(error) => {
                    log::warn!("[Linux AT-SPI] Failed to start the event worker: {error}");
                    None
                }
            }
        });
        #[cfg(feature = "linux-a11y")]
        let registry_available =
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(registered && sender.is_some()));
        #[cfg(feature = "linux-a11y")]
        let event_tx = std::sync::Arc::new(Mutex::new(sender));
        #[cfg(feature = "linux-a11y")]
        let dbus_connection = std::sync::Arc::new(Mutex::new(conn.clone()));
        #[cfg(feature = "linux-a11y")]
        let registry_monitor = Self::start_registry_monitor(
            AtspiMonitorState {
                connection: dbus_connection.clone(),
                event_tx: event_tx.clone(),
                epoch: event_epoch.clone(),
                nodes: nodes.clone(),
                lifecycle: lifecycle.clone(),
                topology: topology.clone(),
                available: registry_available.clone(),
                root_exported: root_exported.clone(),
            },
            owner.filter(|_| registered),
            session_fallback,
        );
        #[cfg(not(feature = "linux-a11y"))]
        let registry_available = false;
        #[cfg(not(feature = "linux-a11y"))]
        let _ = session_fallback;
        if conn.is_some() {
            log::info!("[Linux AT-SPI] Bridge initialized with D-Bus connection to a11y bus");
        } else {
            log::info!(
                "[Linux AT-SPI] Bridge initialized in local-only mode \
                 (no D-Bus connection)"
            );
        }
        Self {
            names: Mutex::new(HashMap::new()),
            nodes: nodes.clone(),
            lifecycle: lifecycle.clone(),
            #[cfg(feature = "linux-a11y")]
            topology,
            #[cfg(feature = "linux-a11y")]
            event_tx,
            #[cfg(feature = "linux-a11y")]
            event_epoch,
            registry_available,
            #[cfg(feature = "linux-a11y")]
            root_exported,
            #[cfg(feature = "linux-a11y")]
            registry_monitor,
            #[cfg(feature = "linux-a11y")]
            dbus_connection,
            #[cfg(not(feature = "linux-a11y"))]
            dbus_connection: Mutex::new(conn),
        }
    }

    /// Whether this bridge can export AT-SPI objects on the bus (D09-A11Y-01).
    ///
    /// `true` only while a D-Bus connection is open: without one there is no `ObjectServer` to
    /// export an object at a widget's path. This does not establish that the AT-SPI registry is
    /// present; use [`Self::atspi_registry_available`] for the registration result.
    pub fn atspi_object_export_supported(&self) -> bool {
        #[cfg(feature = "linux-a11y")]
        {
            lock(&self.dbus_connection).as_ref().is_some_and(|conn| !conn.is_closed())
        }
        #[cfg(not(feature = "linux-a11y"))]
        {
            false
        }
    }

    /// Whether the registry accepted the application root and its event worker is running.
    pub fn atspi_registry_available(&self) -> bool {
        #[cfg(feature = "linux-a11y")]
        {
            self.registry_available.load(std::sync::atomic::Ordering::Acquire)
                && self.atspi_object_export_supported()
                && lock(&self.event_tx)
                    .as_ref()
                    .is_some_and(|sender| sender.alive.load(std::sync::atomic::Ordering::Acquire))
        }
        #[cfg(not(feature = "linux-a11y"))]
        {
            self.registry_available
        }
    }

    /// The number of live nodes whose D-Bus object export succeeded.
    pub fn exported_object_count(&self) -> usize {
        lock(&self.nodes).values().filter(|node| node.exported).count()
    }

    /// Try to establish a D-Bus connection to the AT-SPI a11y bus.
    ///
    /// Connection strategy (in order):
    /// 1. Try `AT_SPI_BUS`, then the standard `AT_SPI_BUS_ADDRESS`, if set.
    /// 2. Ask the session bus's `org.a11y.Bus` service for the accessibility bus address.
    /// 3. If discovery fails, retain the legacy session-bus connection.
    #[cfg(feature = "linux-a11y")]
    fn try_connect() -> (Option<zbus::Connection>, bool) {
        for variable in ["AT_SPI_BUS", "AT_SPI_BUS_ADDRESS"] {
            let Ok(bus_addr) = std::env::var(variable) else {
                continue;
            };
            log::info!("[Linux AT-SPI] Connecting to a11y bus at {variable}={bus_addr}");
            let connection =
                zbus::connection::Builder::address(bus_addr.as_str()).and_then(|builder| {
                    pollster::block_on(
                        builder.method_timeout(std::time::Duration::from_secs(2)).build(),
                    )
                });
            match connection {
                Ok(conn) => {
                    log::info!("[Linux AT-SPI] Connected via {variable}");
                    return (Some(conn), false);
                }
                Err(e) => {
                    log::warn!("[Linux AT-SPI] {variable} connection failed: {e}");
                }
            }
        }

        let session = zbus::connection::Builder::session().and_then(|builder| {
            pollster::block_on(builder.method_timeout(std::time::Duration::from_secs(2)).build())
        });
        let session = match session {
            Ok(session) => session,
            Err(e) => {
                log::warn!("[Linux AT-SPI] Session bus connection failed: {e}");
                return (None, false);
            }
        };
        match Self::discover_a11y_bus(&session) {
            Ok(conn) => {
                log::info!("[Linux AT-SPI] Connected to the discovered accessibility bus");
                return (Some(conn), false);
            }
            Err(e) => log::warn!("[Linux AT-SPI] Accessibility bus discovery failed: {e}"),
        }
        log::info!("[Linux AT-SPI] Connected to session bus");
        (Some(session), true)
    }

    /// Stub when `linux-a11y` feature is disabled.
    #[cfg(not(feature = "linux-a11y"))]
    fn try_connect() -> (Option<()>, bool) {
        log::info!("{FEATURE_DISABLED}");
        (None, false)
    }

    #[cfg(feature = "linux-a11y")]
    fn discover_a11y_bus(session: &zbus::Connection) -> zbus::Result<zbus::Connection> {
        let address = pollster::block_on(async {
            let proxy =
                zbus::Proxy::new(session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus").await?;
            proxy.call::<_, _, String>("GetAddress", &()).await
        })?;
        let builder = zbus::connection::Builder::address(address.as_str())?;
        pollster::block_on(builder.method_timeout(std::time::Duration::from_secs(2)).build())
    }

    #[cfg(feature = "linux-a11y")]
    fn registry_owner(conn: &zbus::Connection) -> zbus::Result<Option<String>> {
        pollster::block_on(async {
            let daemon = zbus::Proxy::new(
                conn,
                "org.freedesktop.DBus",
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
            )
            .await?;
            match daemon.call::<_, _, String>("GetNameOwner", &(ATSPI_REGISTRY_BUS_NAME,)).await {
                Ok(owner) => Ok(Some(owner)),
                Err(zbus::Error::MethodError(name, _, _))
                    if name.as_str() == "org.freedesktop.DBus.Error.NameHasNoOwner" =>
                {
                    Ok(None)
                }
                Err(error) => Err(error),
            }
        })
    }

    #[cfg(feature = "linux-a11y")]
    fn embed_application(conn: &zbus::Connection, registry: &str) -> zbus::Result<()> {
        pollster::block_on(async {
            let name = conn.unique_name().ok_or_else(|| {
                zbus::Error::Failure("connection has no unique bus name".to_string())
            })?;
            let proxy =
                zbus::Proxy::new(conn, registry, ATSPI_ROOT_PATH, "org.a11y.atspi.Socket").await?;
            let path = zbus::zvariant::ObjectPath::try_from(ATSPI_ROOT_PATH)?;
            proxy
                .call::<_, _, (String, zbus::zvariant::OwnedObjectPath)>(
                    "Embed",
                    &((name.as_str(), path),),
                )
                .await?;
            Ok(())
        })
    }

    #[cfg(feature = "linux-a11y")]
    fn install_connection(state: &AtspiMonitorState, new_connection: zbus::Connection) -> bool {
        use std::sync::atomic::Ordering;

        let _lifecycle = lock(&state.lifecycle);
        let entries: Vec<_> = lock(&state.nodes)
            .iter()
            .map(|(&id, node)| (id, node.state.clone(), node.exported))
            .collect();
        let mut exported = Vec::new();
        for (id, node_state, _) in &entries {
            if Self::export_object(&new_connection, *id, node_state, &state.nodes) {
                exported.push(*id);
            } else {
                break;
            }
        }
        if exported.len() != entries.len() || new_connection.is_closed() {
            for id in exported {
                Self::unexport_object(&new_connection, id);
            }
            log::warn!("[Linux AT-SPI] Failed to restore exported nodes");
            return false;
        }
        let worker_epoch = state.epoch.load(Ordering::Acquire).wrapping_add(1);
        let sender = match start_event_worker(
            new_connection.clone(),
            state.nodes.clone(),
            state.lifecycle.clone(),
            state.epoch.clone(),
            worker_epoch,
        ) {
            Ok(sender) => sender,
            Err(error) => {
                log::warn!("[Linux AT-SPI] Failed to start event worker: {error}");
                for id in exported {
                    Self::unexport_object(&new_connection, id);
                }
                return false;
            }
        };
        state.epoch.store(worker_epoch, Ordering::Release);
        drop(lock(&state.event_tx).take());
        let old = lock(&state.connection).take();
        if let Some(old) = old {
            if state.root_exported.swap(false, Ordering::AcqRel) {
                if let Err(error) = pollster::block_on(
                    old.object_server().remove::<AtspiCache, _>(ATSPI_CACHE_PATH),
                ) {
                    log::warn!("[Linux AT-SPI] Failed to remove old cache: {error}");
                }
                if let Err(error) = pollster::block_on(
                    old.object_server().remove::<AtspiApplication, _>(ATSPI_ROOT_PATH),
                ) {
                    log::warn!("[Linux AT-SPI] Failed to remove old application: {error}");
                }
                if let Err(error) =
                    pollster::block_on(old.object_server().remove::<AtspiRoot, _>(ATSPI_ROOT_PATH))
                {
                    log::warn!("[Linux AT-SPI] Failed to remove old root: {error}");
                }
            }
            for (id, _, was_exported) in &entries {
                if *was_exported {
                    Self::unexport_object(&old, *id);
                }
            }
        }
        {
            let mut nodes = lock(&state.nodes);
            for id in exported {
                if let Some(node) = nodes.get_mut(&id) {
                    node.exported = true;
                }
            }
        }
        lock(&state.topology).clear();
        *lock(&state.event_tx) = Some(sender);
        *lock(&state.connection) = Some(new_connection);
        true
    }

    #[cfg(feature = "linux-a11y")]
    fn start_registry_monitor(
        state: AtspiMonitorState,
        initial_owner: Option<String>,
        initial_fallback: bool,
    ) -> Option<(std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>)> {
        use std::sync::atomic::Ordering;
        use std::sync::mpsc::RecvTimeoutError;
        use std::time::{Duration, Instant};

        let AtspiMonitorState {
            connection,
            event_tx,
            epoch,
            nodes,
            lifecycle,
            topology,
            available,
            root_exported,
        } = state.clone();
        let available_on_failure = available.clone();
        let (stop, receiver) = std::sync::mpsc::channel();
        let thread =
            std::thread::Builder::new().name("atspi-registry".to_string()).spawn(move || {
                let mut registered_owner = initial_owner;
                let mut query_failed = false;
                let mut last_attempt_owner = None;
                let mut next_attempt = Instant::now();
                let mut retry_delay = Duration::from_millis(250);
                let mut next_bus_attempt = Instant::now();
                let mut bus_retry_delay = Duration::from_millis(250);
                let mut session_fallback = initial_fallback;
                let mut next_discovery = Instant::now();
                let mut discovery_failed = false;
                let mut worker_recovery_needed =
                    registered_owner.is_some() && lock(&event_tx).is_none();
                loop {
                    match receiver.recv_timeout(Duration::from_millis(250)) {
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                    let mut conn = lock(&connection).clone();
                    if conn.as_ref().is_some_and(zbus::Connection::is_closed) {
                        available.store(false, Ordering::Release);
                        root_exported.store(false, Ordering::Release);
                        let _lifecycle = lock(&lifecycle);
                        epoch.fetch_add(1, Ordering::AcqRel);
                        drop(lock(&event_tx).take());
                        for node in lock(&nodes).values_mut() {
                            node.exported = false;
                        }
                        lock(&connection).take();
                        lock(&topology).clear();
                        registered_owner = None;
                        last_attempt_owner = None;
                        next_bus_attempt = Instant::now();
                        bus_retry_delay = Duration::from_millis(250);
                        conn = None;
                    }
                    let Some(conn) = conn else {
                        if Instant::now() < next_bus_attempt {
                            continue;
                        }
                        let (new_connection, new_fallback) = Self::try_connect();
                        if let Some(new_connection) = new_connection {
                            if Self::install_connection(&state, new_connection) {
                                worker_recovery_needed = false;
                                session_fallback = new_fallback;
                                next_discovery = Instant::now();
                                bus_retry_delay = Duration::from_millis(250);
                                continue;
                            }
                        }
                        next_bus_attempt = Instant::now() + bus_retry_delay;
                        bus_retry_delay = (bus_retry_delay * 2).min(Duration::from_secs(4));
                        continue;
                    };
                    let worker_stopped = {
                        let sender = lock(&event_tx);
                        sender.as_ref().is_some_and(|sender| !sender.alive.load(Ordering::Acquire))
                    };
                    if worker_stopped {
                        let _lifecycle = lock(&lifecycle);
                        epoch.fetch_add(1, Ordering::AcqRel);
                        drop(lock(&event_tx).take());
                        worker_recovery_needed = true;
                        log::warn!("[Linux AT-SPI] Restarting stopped event worker");
                    }
                    if lock(&event_tx).is_none() {
                        if Instant::now() < next_attempt {
                            continue;
                        }
                        let _lifecycle = lock(&lifecycle);
                        match start_event_worker(
                            conn.clone(),
                            nodes.clone(),
                            lifecycle.clone(),
                            epoch.clone(),
                            epoch.load(Ordering::Acquire),
                        ) {
                            Ok(sender) => {
                                let nodes = lock(&nodes);
                                if worker_recovery_needed && root_exported.load(Ordering::Acquire) {
                                    if let Err(error) = queue_accessibility_snapshot(&sender, &nodes) {
                                        log::warn!(
                                            "[Linux AT-SPI] Failed to queue recovery snapshot: {error}"
                                        );
                                        continue;
                                    }
                                }
                                *lock(&event_tx) = Some(sender);
                                worker_recovery_needed = false;
                            }
                            Err(error) => {
                                log::warn!("[Linux AT-SPI] Failed to start event worker: {error}");
                                next_attempt = Instant::now() + retry_delay;
                                retry_delay = (retry_delay * 2).min(Duration::from_secs(4));
                                continue;
                            }
                        }
                    }
                    let owner = match Self::registry_owner(&conn) {
                        Ok(owner) => {
                            query_failed = false;
                            owner
                        }
                        Err(error) => {
                            if !query_failed {
                                log::warn!("[Linux AT-SPI] Registry owner query failed: {error}");
                                query_failed = true;
                            }
                            available.store(false, Ordering::Release);
                            registered_owner = None;
                            continue;
                        }
                    };
                    if session_fallback && owner.is_none() && Instant::now() >= next_discovery {
                        next_discovery = Instant::now() + Duration::from_secs(2);
                        match Self::discover_a11y_bus(&conn) {
                            Ok(discovered) => {
                                discovery_failed = false;
                                if Self::install_connection(&state, discovered) {
                                    session_fallback = false;
                                    registered_owner = None;
                                    last_attempt_owner = None;
                                    continue;
                                }
                            }
                            Err(error) => {
                                if !discovery_failed {
                                    log::warn!("[Linux AT-SPI] Late bus discovery failed: {error}");
                                    discovery_failed = true;
                                }
                            }
                        }
                    }
                    if owner == registered_owner {
                        available.store(owner.is_some(), Ordering::Release);
                        continue;
                    }
                    available.store(false, Ordering::Release);
                    registered_owner = None;
                    let Some(owner) = owner else {
                        last_attempt_owner = None;
                        retry_delay = Duration::from_millis(250);
                        continue;
                    };
                    if last_attempt_owner.as_ref() != Some(&owner) {
                        last_attempt_owner = Some(owner.clone());
                        next_attempt = Instant::now();
                        retry_delay = Duration::from_millis(250);
                    }
                    if Instant::now() < next_attempt {
                        continue;
                    }
                    let _lifecycle = lock(&lifecycle);
                    let registered = if root_exported.load(Ordering::Acquire) {
                        match Self::embed_application(&conn, &owner) {
                            Ok(()) => true,
                            Err(error) => {
                                log::warn!(
                                    "[Linux AT-SPI] Registry re-registration failed: {error}"
                                );
                                false
                            }
                        }
                    } else {
                        let registered = Self::register_application(&conn, nodes.clone(), &owner);
                        root_exported.store(registered, Ordering::Release);
                        registered
                    };
                    if registered {
                        if let Some(name) = conn.unique_name() {
                            let tree =
                                AtspiTree { bus_name: name.to_string(), nodes: nodes.clone() };
                            match tree.topology() {
                                Ok(current) => *lock(&topology) = current,
                                Err(error) => {
                                    log::warn!(
                                        "[Linux AT-SPI] Cannot refresh invalid tree: {error}"
                                    );
                                }
                            }
                        }
                        registered_owner = Some(owner);
                        available.store(true, Ordering::Release);
                    } else {
                        next_attempt = Instant::now() + retry_delay;
                        retry_delay = (retry_delay * 2).min(Duration::from_secs(4));
                    }
                }
            });
        match thread {
            Ok(thread) => Some((stop, thread)),
            Err(error) => {
                log::warn!("[Linux AT-SPI] Failed to start registry monitor: {error}");
                available_on_failure.store(false, Ordering::Release);
                None
            }
        }
    }

    #[cfg(feature = "linux-a11y")]
    fn register_application(
        conn: &zbus::Connection,
        nodes: std::sync::Arc<Mutex<HashMap<ObjectId, LinuxNode>>>,
        registry: &str,
    ) -> bool {
        let Some(name) = conn.unique_name() else {
            log::warn!("[Linux AT-SPI] Connection has no unique bus name");
            return false;
        };
        let bus_name = name.to_string();
        let tree = AtspiTree { bus_name, nodes };
        let root = AtspiRoot { tree: tree.clone() };
        match pollster::block_on(conn.object_server().at(ATSPI_ROOT_PATH, root)) {
            Ok(true) => {}
            Ok(false) => {
                log::warn!("[Linux AT-SPI] Application root is already occupied");
                return false;
            }
            Err(error) => {
                log::warn!("[Linux AT-SPI] Failed to export application root: {error}");
                return false;
            }
        }
        match pollster::block_on(
            conn.object_server().at(ATSPI_ROOT_PATH, AtspiApplication { id: -1 }),
        ) {
            Ok(true) => {}
            result => {
                log::warn!("[Linux AT-SPI] Failed to export application interface: {result:?}");
                if let Err(error) =
                    pollster::block_on(conn.object_server().remove::<AtspiRoot, _>(ATSPI_ROOT_PATH))
                {
                    log::warn!("[Linux AT-SPI] Failed to remove application root: {error}");
                }
                return false;
            }
        }
        match pollster::block_on(conn.object_server().at(ATSPI_CACHE_PATH, AtspiCache { tree })) {
            Ok(true) => {}
            result => {
                log::warn!("[Linux AT-SPI] Failed to export cache interface: {result:?}");
                if let Err(error) = pollster::block_on(
                    conn.object_server().remove::<AtspiApplication, _>(ATSPI_ROOT_PATH),
                ) {
                    log::warn!("[Linux AT-SPI] Failed to remove application interface: {error}");
                }
                if let Err(error) =
                    pollster::block_on(conn.object_server().remove::<AtspiRoot, _>(ATSPI_ROOT_PATH))
                {
                    log::warn!("[Linux AT-SPI] Failed to remove application root: {error}");
                }
                return false;
            }
        }
        let result = Self::embed_application(conn, registry);
        match result {
            Ok(()) => true,
            Err(error) => {
                log::warn!("[Linux AT-SPI] Failed to register application: {error}");
                if let Err(error) = pollster::block_on(
                    conn.object_server().remove::<AtspiCache, _>(ATSPI_CACHE_PATH),
                ) {
                    log::warn!("[Linux AT-SPI] Failed to remove unregistered cache: {error}");
                }
                if let Err(error) = pollster::block_on(
                    conn.object_server().remove::<AtspiApplication, _>(ATSPI_ROOT_PATH),
                ) {
                    log::warn!("[Linux AT-SPI] Failed to remove application interface: {error}");
                }
                if let Err(error) =
                    pollster::block_on(conn.object_server().remove::<AtspiRoot, _>(ATSPI_ROOT_PATH))
                {
                    log::warn!("[Linux AT-SPI] Failed to remove unregistered root: {error}");
                }
                false
            }
        }
    }

    #[cfg(feature = "linux-a11y")]
    fn sync_tree_events(&self) {
        if !self.registry_available.load(std::sync::atomic::Ordering::Acquire)
            || !self.atspi_object_export_supported()
        {
            return;
        }
        let guard = lock(&self.dbus_connection);
        let Some(conn) = guard.as_ref() else {
            log::warn!("[Linux AT-SPI] Cannot report tree changes without a connection");
            return;
        };
        let Some(name) = conn.unique_name() else {
            log::warn!("[Linux AT-SPI] Cannot report tree changes without a bus name");
            return;
        };
        let tree = AtspiTree { bus_name: name.to_string(), nodes: self.nodes.clone() };
        let current = match tree.topology() {
            Ok(topology) => topology,
            Err(error) => {
                log::warn!("[Linux AT-SPI] Cannot report invalid tree: {error}");
                return;
            }
        };
        let mut previous = lock(&self.topology);
        let mut parents: Vec<_> = previous.keys().chain(current.keys()).copied().collect();
        parents.sort_unstable();
        parents.dedup();
        let mut removals = Vec::new();
        let mut additions = Vec::new();
        for parent in parents {
            if !current.contains_key(&parent) {
                continue;
            }
            let before = previous.get(&parent).map(Vec::as_slice).unwrap_or(&[]);
            let after = current.get(&parent).map(Vec::as_slice).unwrap_or(&[]);
            if before == after {
                continue;
            }
            let retained = retained_children(before, after);
            for (index, &child) in before.iter().enumerate().rev() {
                if !retained.contains(&child) {
                    removals.push((parent, "remove", index, child));
                }
            }
            for (index, &child) in after.iter().enumerate() {
                if !retained.contains(&child) {
                    additions.push((parent, "add", index, child));
                }
            }
        }
        for (parent, operation, index, child) in removals.into_iter().chain(additions) {
            let Ok(index) = i32::try_from(index) else {
                log::warn!("[Linux AT-SPI] Child index exceeds i32 for parent {parent:?}");
                continue;
            };
            let source = match parent {
                Some(id) => object_path_for(id),
                None => zbus::zvariant::ObjectPath::try_from(ATSPI_ROOT_PATH).ok(),
            };
            let (Some(source), Some(child_path)) = (source, object_path_for(child)) else {
                log::warn!("[Linux AT-SPI] Invalid child event path for {child}");
                continue;
            };
            let properties = std::collections::HashMap::<String, zbus::zvariant::OwnedValue>::new();
            let value = zbus::zvariant::Value::new((name.as_str(), child_path));
            let event = (operation, index, 0_i32, value, properties);
            if let Err(error) = pollster::block_on(conn.emit_signal(
                None::<&str>,
                &source,
                "org.a11y.atspi.Event.Object",
                "ChildrenChanged",
                &event,
            )) {
                log::warn!("[Linux AT-SPI] Failed to emit child {operation}: {error}");
            }
        }
        let old_parents: HashMap<_, _> = previous
            .iter()
            .flat_map(|(parent, children)| children.iter().map(move |child| (*child, *parent)))
            .collect();
        let new_parents: HashMap<_, _> = current
            .iter()
            .flat_map(|(parent, children)| children.iter().map(move |child| (*child, *parent)))
            .collect();
        for (&child, &parent) in &new_parents {
            if old_parents.get(&child).is_none_or(|old| *old == parent) {
                continue;
            }
            let Some(source) = object_path_for(child) else {
                log::warn!("[Linux AT-SPI] Invalid parent-change source for {child}");
                continue;
            };
            let parent_path = match parent {
                Some(id) => object_path_for(id),
                None => zbus::zvariant::ObjectPath::try_from(ATSPI_ROOT_PATH).ok(),
            };
            let Some(parent_path) = parent_path else {
                log::warn!("[Linux AT-SPI] Invalid parent-change target for {child}");
                continue;
            };
            let properties = std::collections::HashMap::<String, zbus::zvariant::OwnedValue>::new();
            let value = zbus::zvariant::Value::new((name.as_str(), parent_path));
            let event = ("accessible-parent", 0_i32, 0_i32, value, properties);
            if let Err(error) = pollster::block_on(conn.emit_signal(
                None::<&str>,
                &source,
                "org.a11y.atspi.Event.Object",
                "PropertyChange",
                &event,
            )) {
                log::warn!("[Linux AT-SPI] Failed to emit parent change for {child}: {error}");
            }
        }
        *previous = current;
    }

    #[cfg(feature = "linux-a11y")]
    fn emit_cache_added(&self, id: ObjectId) {
        if !self.root_exported.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let guard = lock(&self.dbus_connection);
        let Some(conn) = guard.as_ref().filter(|conn| !conn.is_closed()) else {
            log::warn!("[Linux AT-SPI] Cannot announce cache addition without a connection");
            return;
        };
        let Some(name) = conn.unique_name() else {
            log::warn!("[Linux AT-SPI] Cannot announce cache addition without a bus name");
            return;
        };
        let tree = AtspiTree { bus_name: name.to_string(), nodes: self.nodes.clone() };
        let item = match tree.cache_item(id) {
            Ok(item) => item,
            Err(error) => {
                log::warn!("[Linux AT-SPI] Cannot construct cache addition for {id}: {error}");
                return;
            }
        };
        let emitter = match zbus::object_server::SignalEmitter::new(conn, ATSPI_CACHE_PATH) {
            Ok(emitter) => emitter,
            Err(error) => {
                log::warn!("[Linux AT-SPI] Cannot create cache emitter for {id}: {error}");
                return;
            }
        };
        if let Err(error) = pollster::block_on(AtspiCache::add_accessible(&emitter, item)) {
            log::warn!("[Linux AT-SPI] Failed to announce cache addition for {id}: {error}");
        }
    }

    #[cfg(feature = "linux-a11y")]
    fn emit_cache_removed(&self, id: ObjectId) {
        if !self.root_exported.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let guard = lock(&self.dbus_connection);
        let Some(conn) = guard.as_ref().filter(|conn| !conn.is_closed()) else {
            log::warn!("[Linux AT-SPI] Cannot announce cache removal without a connection");
            return;
        };
        let (Some(name), Some(path)) = (conn.unique_name(), object_path_for(id)) else {
            log::warn!("[Linux AT-SPI] Cannot construct cache removal for {id}");
            return;
        };
        let emitter = match zbus::object_server::SignalEmitter::new(conn, ATSPI_CACHE_PATH) {
            Ok(emitter) => emitter,
            Err(error) => {
                log::warn!("[Linux AT-SPI] Cannot create cache emitter for {id}: {error}");
                return;
            }
        };
        if let Err(error) = pollster::block_on(AtspiCache::remove_accessible(
            &emitter,
            (name.to_string(), path.into()),
        )) {
            log::warn!("[Linux AT-SPI] Failed to announce cache removal for {id}: {error}");
        }
    }

    #[cfg(feature = "linux-a11y")]
    fn emit_cached_property_change(
        &self,
        id: ObjectId,
        detail: &str,
        value: zbus::zvariant::Value<'_>,
    ) {
        if !self.root_exported.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        let guard = lock(&self.dbus_connection);
        let Some(conn) = guard.as_ref().filter(|conn| !conn.is_closed()) else {
            log::warn!("[Linux AT-SPI] Cannot report {detail} for {id} without a connection");
            return;
        };
        let Some(path) = object_path_for(id) else {
            log::warn!("[Linux AT-SPI] Cannot report {detail} for invalid id={id}");
            return;
        };
        let properties = std::collections::HashMap::<String, zbus::zvariant::OwnedValue>::new();
        let event = (detail, 0_i32, 0_i32, value, properties);
        if let Err(error) = pollster::block_on(conn.emit_signal(
            None::<&str>,
            path,
            "org.a11y.atspi.Event.Object",
            "PropertyChange",
            &event,
        )) {
            log::warn!("[Linux AT-SPI] Failed to report {detail} for {id}: {error}");
        }
    }

    /// Export `state` as an `org.a11y.atspi.Accessible` D-Bus object at the widget's path.
    ///
    /// Returns whether the object is now exported. When there is no live connection there is no
    /// object server to export into, so this answers `false` and the caller must not emit events that
    /// name this path (D09-A11Y-01).
    #[cfg(feature = "linux-a11y")]
    fn export_object(
        conn: &zbus::Connection,
        id: ObjectId,
        state: &std::sync::Arc<Mutex<A11yState>>,
        nodes: &std::sync::Arc<Mutex<HashMap<ObjectId, LinuxNode>>>,
    ) -> bool {
        let Some(path) = object_path_for(id) else {
            log::warn!("[Linux AT-SPI] Refusing to export an unrepresentable object path for {id}");
            return false;
        };
        let Some(name) = conn.unique_name() else {
            log::warn!("[Linux AT-SPI] Cannot export node without a unique bus name");
            return false;
        };
        let mut service = AtspiAccessible::new(state.clone(), path.to_string());
        service.tree = Some(AtspiTree { bus_name: name.to_string(), nodes: nodes.clone() });
        let object_server = conn.object_server();
        match pollster::block_on(object_server.at(path, service)) {
            Ok(true) => true,
            Ok(false) => {
                log::warn!("[Linux AT-SPI] Object path for id={id} is already occupied");
                false
            }
            Err(e) => {
                log::warn!("[Linux AT-SPI] Failed to export object for id={id}: {e}");
                false
            }
        }
    }

    /// Remove the D-Bus object exported for `id`, if any.
    #[cfg(feature = "linux-a11y")]
    fn unexport_object(conn: &zbus::Connection, id: ObjectId) {
        let Some(path) = object_path_for(id) else {
            return;
        };
        let blocking = conn.object_server();
        match pollster::block_on(blocking.remove::<AtspiAccessible, _>(path)) {
            Ok(_destroyed) => {
                log::debug!("[Linux AT-SPI] Unexported object for id={id}");
            }
            Err(e) => {
                log::warn!("[Linux AT-SPI] Failed to unexport object for id={id}: {e}");
            }
        }
    }

    /// Broadcast an AT-SPI object signal from the exported node's path.
    #[cfg(feature = "linux-a11y")]
    fn emit_atspi_event(
        conn: &zbus::Connection,
        event_type: &str,
        id: ObjectId,
        detail1: i32,
        detail2: i32,
        value: &str,
    ) {
        let Some(source_path) = object_path_for(id) else {
            log::warn!("[Linux AT-SPI] Refusing to emit {event_type} for unrepresentable id={id}");
            return;
        };

        let (member, detail) =
            if let Some(detail) = event_type.strip_prefix("Object:PropertyChange:") {
                ("PropertyChange", detail)
            } else if let Some(detail) = event_type.strip_prefix("Object:StateChanged:") {
                ("StateChanged", detail)
            } else if event_type == "Focus:" {
                ("StateChanged", "focused")
            } else {
                log::warn!("[Linux AT-SPI] Unrecognized event type {event_type}");
                return;
            };
        let properties = std::collections::HashMap::<String, zbus::zvariant::OwnedValue>::new();
        let event = (detail, detail1, detail2, zbus::zvariant::Value::new(value), properties);
        match pollster::block_on(conn.emit_signal(
            None::<&str>,
            &source_path,
            "org.a11y.atspi.Event.Object",
            member,
            &event,
        )) {
            Ok(_) => {
                log::debug!(
                    "[Linux AT-SPI] Event emitted: {event_type} \
                     path={source_path} detail1={detail1} detail2={detail2}"
                );
            }
            Err(e) => {
                log::warn!("[Linux AT-SPI] Signal {event_type} failed: {e}");
            }
        }
    }

    /// Dispatch event emission — handles both the feature-gated D-Bus path
    /// and the fallback no-op path.
    ///
    /// Without `linux-a11y` there is no bus and no object can be exported, so no event is ever
    /// emitted.
    #[cfg(not(feature = "linux-a11y"))]
    fn dispatch_event(&self, event_type: &str, id: ObjectId, detail1: i32, detail2: i32) {
        // Keep the field's purpose visible in builds without the D-Bus feature: there is no bus,
        // so no event is ever emitted, but the node store still exists.
        let _ = &self.dbus_connection;
        let _ = (event_type, id, detail1, detail2);
    }

    /// Dispatch event emission — handles both the feature-gated D-Bus path
    /// and the fallback no-op path.
    ///
    /// # The export gate (D09-A11Y-01)
    ///
    /// An event is queued only for an exported node; the worker checks its generation again
    /// under the lifecycle lock before emission.
    #[cfg(feature = "linux-a11y")]
    fn dispatch_event(&self, event_type: &str, id: ObjectId, detail1: i32, detail2: i32) {
        let (state_cell, value) = {
            let nodes = lock(&self.nodes);
            let Some(node) = nodes.get(&id).filter(|node| node.exported) else {
                log::debug!("[Linux AT-SPI] Suppressing {event_type} for unexported id={id}");
                return;
            };
            let state = lock(&node.state);
            let value = match event_type {
                "Object:PropertyChange:accessible-name" => state.label.clone(),
                "Object:PropertyChange:accessible-value" => state.value.clone(),
                _ => String::new(),
            };
            (node.state.clone(), value)
        };
        if object_path_for(id).is_none() {
            log::warn!("[Linux AT-SPI] Refusing to emit {event_type} for unrepresentable id={id}");
            return;
        }
        let guard = lock(&self.event_tx);
        let Some(ref tx) = *guard else {
            log::warn!("[Linux AT-SPI] Cannot queue {event_type} for id={id}: no event worker");
            return;
        };
        let event = A11yEvent::Notify {
            event_type: event_type.to_string(),
            id,
            state: state_cell,
            detail1,
            detail2,
            value,
        };
        if let Err(e) = tx.send(event) {
            log::warn!(
                "[Linux AT-SPI] Dropping {event_type} for id={id}: event worker unavailable ({e})"
            );
        }
    }
}

crate::impl_default_via_new!(LinuxAccessibilityBridge);

#[cfg(feature = "linux-a11y")]
impl Drop for LinuxAccessibilityBridge {
    fn drop(&mut self) {
        if let Some((stop, thread)) = self.registry_monitor.take() {
            if stop.send(()).is_err() {
                log::warn!("[Linux AT-SPI] Registry monitor stopped unexpectedly");
            }
            if thread.join().is_err() {
                log::warn!("[Linux AT-SPI] Registry monitor panicked");
            }
        }
        let _lifecycle = lock(&self.lifecycle);
        let registry_available = self.registry_available.load(std::sync::atomic::Ordering::Acquire)
            && self.atspi_object_export_supported();
        self.event_epoch.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        drop(lock(&self.event_tx).take());
        let guard = lock(&self.dbus_connection);
        let Some(conn) = guard.as_ref() else {
            return;
        };
        if registry_available {
            let result = pollster::block_on(async {
                let name = conn.unique_name().ok_or_else(|| {
                    zbus::Error::Failure("connection has no unique bus name".to_string())
                })?;
                let path = zbus::zvariant::ObjectPath::try_from(ATSPI_ROOT_PATH)?;
                let proxy = zbus::Proxy::new(
                    conn,
                    ATSPI_REGISTRY_BUS_NAME,
                    ATSPI_ROOT_PATH,
                    "org.a11y.atspi.Socket",
                )
                .await?;
                proxy.call::<_, _, ()>("Unembed", &((name.as_str(), path),)).await
            });
            if let Err(error) = result {
                log::warn!("[Linux AT-SPI] Failed to unregister application: {error}");
            }
        }
        if self.root_exported.load(std::sync::atomic::Ordering::Acquire) {
            if let Err(error) =
                pollster::block_on(conn.object_server().remove::<AtspiCache, _>(ATSPI_CACHE_PATH))
            {
                log::warn!("[Linux AT-SPI] Failed to remove cache interface: {error}");
            }
            if let Err(error) = pollster::block_on(
                conn.object_server().remove::<AtspiApplication, _>(ATSPI_ROOT_PATH),
            ) {
                log::warn!("[Linux AT-SPI] Failed to remove application interface: {error}");
            }
            if let Err(error) =
                pollster::block_on(conn.object_server().remove::<AtspiRoot, _>(ATSPI_ROOT_PATH))
            {
                log::warn!("[Linux AT-SPI] Failed to remove application root: {error}");
            }
        }
        let exported: Vec<_> = core::mem::take(&mut *lock(&self.nodes))
            .into_iter()
            .filter_map(|(id, node)| node.exported.then_some(id))
            .collect();
        for id in exported {
            Self::unexport_object(conn, id);
        }
    }
}

impl AccessibilityBridge for LinuxAccessibilityBridge {
    fn set_accessibility_name(&self, id: ObjectId, name: &str) {
        let mut names = lock(&self.names);
        names.insert(id, name.to_string());
        if let Some(node) = lock(&self.nodes).get(&id) {
            lock(&node.state).label = name.to_string();
        }
    }

    fn accessibility_name(&self, id: ObjectId) -> Option<String> {
        lock(&self.names).get(&id).cloned()
    }

    /// Stores the full node state and exports it as a queryable AT-SPI object (D09-A11Y-01/-02).
    ///
    /// The name is kept in `names` as well so the two views cannot disagree; the object is exported
    /// when a connection is live, and updated in place when the same widget is submitted again
    /// (mount followed by a state change) because the exported object shares the node's state cell.
    fn submit_node_state(&self, id: ObjectId, state: &A11yState) {
        let _lifecycle = lock(&self.lifecycle);
        let mut names = lock(&self.names);
        let mut nodes = lock(&self.nodes);
        names.insert(id, state.label.clone());
        let node = nodes.entry(id).or_insert_with(|| LinuxNode {
            state: std::sync::Arc::new(Mutex::new(state.clone())),
            exported: false,
        });
        let mut old_state = lock(&node.state);
        #[cfg(feature = "linux-a11y")]
        let mut tree_changed = node.exported && old_state.children != state.children;
        #[cfg(feature = "linux-a11y")]
        let role_changed = node.exported && old_state.role != state.role;
        #[cfg(feature = "linux-a11y")]
        let description_changed = node.exported && old_state.description != state.description;
        *old_state = state.clone();
        drop(old_state);
        #[cfg(feature = "linux-a11y")]
        let (node_state, exported) = (node.state.clone(), node.exported);
        #[cfg(feature = "linux-a11y")]
        let mut newly_exported = false;
        drop(nodes);
        drop(names);
        #[cfg(feature = "linux-a11y")]
        {
            let guard = lock(&self.dbus_connection);
            if let Some(ref conn) = *guard {
                if conn.is_closed() {
                    log::debug!(
                        "[Linux AT-SPI] Bus connection is closed; node {id} stored locally"
                    );
                } else if !exported && Self::export_object(conn, id, &node_state, &self.nodes) {
                    if let Some(node) = lock(&self.nodes).get_mut(&id) {
                        node.exported = true;
                        tree_changed = true;
                        newly_exported = true;
                    }
                }
            } else {
                log::debug!(
                    "[Linux AT-SPI] No bus connection: node {id} stored in-memory only \
                     (atspi_object_export_supported() == false)"
                );
            }
        }
        #[cfg(feature = "linux-a11y")]
        if tree_changed {
            self.sync_tree_events();
        }
        #[cfg(feature = "linux-a11y")]
        if newly_exported {
            self.emit_cache_added(id);
        }
        #[cfg(feature = "linux-a11y")]
        if role_changed {
            match i32::try_from(atspi_role_id(&state.role)) {
                Ok(role) => self.emit_cached_property_change(
                    id,
                    "accessible-role",
                    zbus::zvariant::Value::new(role),
                ),
                Err(error) => {
                    log::warn!("[Linux AT-SPI] Invalid role for id={id}: {error}");
                }
            }
        }
        #[cfg(feature = "linux-a11y")]
        if description_changed {
            self.emit_cached_property_change(
                id,
                "accessible-description",
                zbus::zvariant::Value::new(state.description.as_str()),
            );
        }
    }

    fn node_state(&self, id: ObjectId) -> Option<A11yState> {
        lock(&self.nodes).get(&id).map(|node| lock(&node.state).clone())
    }

    /// Removes the node's name, state and exported object (D09-A11Y-03).
    ///
    /// All three are removed together, so the `names` and `nodes` maps both return to baseline and
    /// no object is left exported at a path that no live widget owns.
    fn unregister_node(&self, id: ObjectId) {
        let _lifecycle = lock(&self.lifecycle);
        let mut names = lock(&self.names);
        let mut nodes = lock(&self.nodes);
        names.remove(&id);
        let node = nodes.remove(&id);
        drop(nodes);
        drop(names);
        #[cfg(feature = "linux-a11y")]
        {
            if let Some(sender) = lock(&self.event_tx).as_ref() {
                lock(&sender.pending).discard(id);
            }
            if node.as_ref().is_some_and(|node| node.exported) {
                self.sync_tree_events();
                self.emit_cache_removed(id);
                let guard = lock(&self.dbus_connection);
                if let Some(ref conn) = *guard {
                    Self::unexport_object(conn, id);
                }
            }
        }
        #[cfg(not(feature = "linux-a11y"))]
        let _ = node;
    }

    fn node_count(&self) -> usize {
        lock(&self.nodes).len()
    }

    fn notify_name_changed(&self, id: ObjectId) {
        log::info!("[Linux AT-SPI] notify_name_changed: id={id:?}");
        self.dispatch_event("Object:PropertyChange:accessible-name", id, 0, 0);
    }

    fn notify_value_changed(&self, id: ObjectId) {
        log::info!("[Linux AT-SPI] notify_value_changed: id={id:?}");
        self.dispatch_event("Object:PropertyChange:accessible-value", id, 0, 0);
    }

    fn notify_state_changed(&self, id: ObjectId) {
        log::info!("[Linux AT-SPI] notify_state_changed: id={id:?}");
        if let Some(state) = self.node_state(id) {
            for (event, enabled) in atspi_state_events(&state) {
                self.dispatch_event(event, id, i32::from(enabled), 0);
            }
        }
    }

    fn notify_focus_changed(&self, id: ObjectId) {
        log::info!("[Linux AT-SPI] notify_focus_changed: id={id:?}");
        // detail1 = 1 indicates focus-gained.
        self.dispatch_event("Focus:", id, 1, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(feature = "linux-a11y", unix_desktop, not(alloc_frugal)))]
    #[test]
    #[ignore = "requires a private session bus without a registry"]
    fn mounted_button_name_change_reaches_atspi() {
        use crate::core::Rect;
        use crate::platform::linux::LinuxPlatform;
        use crate::platform::Platform;
        use crate::widget::base_widgets::button::Button;
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::runtime;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let _registry = PrivateRegistry::start();
        let client = zbus::blocking::Connection::session().expect("private session bus");
        let platform: &'static LinuxPlatform = Box::leak(Box::new(LinuxPlatform::new()));
        crate::platform::runtime::with_platform(platform, || {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !platform.capabilities().accessibility && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(platform.capabilities().accessibility, "registry must be available");
            let id = runtime::register(Box::new(Button::new(
                "Before".to_string(),
                Rect::new(0, 0, 20, 20),
            )))
            .expect("mount button");
            let bridge = crate::platform::linux::platform_impl::linux_accessibility_bridge();
            let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
            let destination = server.unique_name().expect("server bus name").to_string();
            let path = object_path_for(id).expect("widget path");
            let event_proxy = zbus::blocking::Proxy::new(
                &client,
                destination.as_str(),
                path.as_str(),
                "org.a11y.atspi.Event.Object",
            )
            .expect("event proxy");
            let mut signals = event_proxy.receive_all_signals().expect("subscribe to events");
            let (sender, receiver) = mpsc::channel();
            let reader = std::thread::spawn(move || loop {
                let message = signals.next().expect("name event");
                if message.header().member().map(|name| name.as_str()) == Some("PropertyChange") {
                    sender.send(message).expect("forward event");
                    break;
                }
            });
            runtime::with_widget_mut(id, |widget| {
                widget_property_set(widget, "text", CapabilityValue::String("After".to_string()))
                    .expect("set text");
            })
            .expect("mounted button");
            let message = receiver.recv_timeout(Duration::from_secs(3)).expect("name signal");
            assert_eq!(message.header().member().map(|name| name.as_str()), Some("PropertyChange"));
            let (kind, _, _, value, _): (
                String,
                i32,
                i32,
                zbus::zvariant::OwnedValue,
                std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
            ) = message.body().deserialize().expect("name signal body");
            assert_eq!(kind, "accessible-name");
            assert_eq!(String::try_from(value).expect("name value"), "After");
            let accessible = zbus::blocking::Proxy::new(
                &client,
                destination.as_str(),
                path.as_str(),
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .expect("accessible proxy");
            let name: String = accessible.get_property("Name").expect("accessible name");
            assert_eq!(name, "After");
            reader.join().expect("event reader");
            assert!(runtime::unregister(id));
        });
    }

    #[cfg(all(feature = "linux-a11y", unix_desktop, not(alloc_frugal)))]
    #[test]
    #[ignore = "requires a private session bus without a registry"]
    fn mounted_progress_value_change_reaches_atspi() {
        use crate::core::Rect;
        use crate::platform::linux::LinuxPlatform;
        use crate::platform::Platform;
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::display_widgets::progressbar::ProgressBar;
        use crate::widget::runtime;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let _registry = PrivateRegistry::start();
        let client = zbus::blocking::Connection::session().expect("private session bus");
        let platform: &'static LinuxPlatform = Box::leak(Box::new(LinuxPlatform::new()));
        crate::platform::runtime::with_platform(platform, || {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !platform.capabilities().accessibility && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(platform.capabilities().accessibility, "registry must be available");
            let id = runtime::register(Box::new(ProgressBar::new(Rect::new(0, 0, 20, 20))))
                .expect("mount progress bar");
            let bridge = crate::platform::linux::platform_impl::linux_accessibility_bridge();
            let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
            let destination = server.unique_name().expect("server bus name").to_string();
            let path = object_path_for(id).expect("widget path");
            let event_proxy = zbus::blocking::Proxy::new(
                &client,
                destination.as_str(),
                path.as_str(),
                "org.a11y.atspi.Event.Object",
            )
            .expect("event proxy");
            let mut signals = event_proxy.receive_all_signals().expect("subscribe to events");
            let (sender, receiver) = mpsc::channel();
            let reader = std::thread::spawn(move || loop {
                let message = signals.next().expect("value event");
                if message.header().member().map(|name| name.as_str()) == Some("PropertyChange") {
                    sender.send(message).expect("forward event");
                    break;
                }
            });
            runtime::with_widget_mut(id, |widget| {
                widget_property_set(widget, "value", CapabilityValue::Int(50)).expect("set value");
            })
            .expect("mounted progress bar");
            let message = receiver.recv_timeout(Duration::from_secs(3)).expect("value signal");
            let (kind, _, _, value, _): (
                String,
                i32,
                i32,
                zbus::zvariant::OwnedValue,
                std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
            ) = message.body().deserialize().expect("value signal body");
            assert_eq!(kind, "accessible-value");
            assert_eq!(String::try_from(value).expect("value payload"), "50");
            assert_eq!(bridge.node_state(id).expect("node").value, "50");
            reader.join().expect("event reader");
            assert!(runtime::unregister(id));
        });
    }

    #[cfg(all(feature = "linux-a11y", unix_desktop, not(alloc_frugal)))]
    #[test]
    #[ignore = "requires a private session bus without a registry"]
    fn linked_numeric_value_changes_reach_atspi() {
        use crate::core::Rect;
        use crate::platform::linux::LinuxPlatform;
        use crate::platform::Platform;
        use crate::widget::display_widgets::slider::{LinkMode, Slider};
        use crate::widget::input_widgets::spinbox::SpinBox;
        use crate::widget::runtime;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let _registry = PrivateRegistry::start();
        let client = zbus::blocking::Connection::session().expect("private session bus");
        let platform: &'static LinuxPlatform = Box::leak(Box::new(LinuxPlatform::new()));
        crate::platform::runtime::with_platform(platform, || {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !platform.capabilities().accessibility && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(platform.capabilities().accessibility, "registry must be available");
            let rect = Rect::new(0, 0, 20, 20);
            let spin = SpinBox::new(rect);
            let mut slider = Slider::new(rect);
            slider.bind_to_spin_box(&spin);
            slider.set_link_mode(LinkMode::TwoWay);
            let spin_id = runtime::register(Box::new(spin)).expect("mount spin box");
            let slider_id = runtime::register(Box::new(slider)).expect("mount slider");
            let bridge = crate::platform::linux::platform_impl::linux_accessibility_bridge();
            let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
            let destination = server.unique_name().expect("server bus name").to_string();
            let (sender, receiver) = mpsc::channel();
            let mut readers = Vec::new();
            for id in [spin_id, slider_id] {
                let path = object_path_for(id).expect("widget path");
                let proxy = zbus::blocking::Proxy::new(
                    &client,
                    destination.as_str(),
                    path.as_str(),
                    "org.a11y.atspi.Event.Object",
                )
                .expect("event proxy");
                let mut signals = proxy.receive_all_signals().expect("subscribe to events");
                let sender = sender.clone();
                readers.push(std::thread::spawn(move || loop {
                    let message = signals.next().expect("value event");
                    if message.header().member().map(|name| name.as_str()) == Some("PropertyChange")
                    {
                        sender.send((id, message)).expect("forward event");
                        break;
                    }
                }));
            }
            runtime::with_widget_mut(spin_id, |widget| {
                (widget as &mut dyn std::any::Any)
                    .downcast_mut::<SpinBox>()
                    .expect("spin box")
                    .set_value(25);
            })
            .expect("mounted spin box");
            let mut received = std::collections::HashSet::new();
            for _ in 0..2 {
                let (id, message) =
                    receiver.recv_timeout(Duration::from_secs(3)).expect("value signal");
                let (kind, _, _, value, _): (
                    String,
                    i32,
                    i32,
                    zbus::zvariant::OwnedValue,
                    std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
                ) = message.body().deserialize().expect("value signal body");
                assert_eq!(kind, "accessible-value");
                assert_eq!(String::try_from(value).expect("value payload"), "25");
                assert_eq!(bridge.node_state(id).expect("node").value, "25");
                assert!(received.insert(id), "duplicate event source");
            }
            assert_eq!(received, [spin_id, slider_id].into_iter().collect());
            for reader in readers {
                reader.join().expect("event reader");
            }
            assert!(runtime::unregister(slider_id));
            assert!(runtime::unregister(spin_id));
        });
    }

    #[cfg(all(feature = "linux-a11y", unix_desktop, not(alloc_frugal)))]
    #[test]
    #[ignore = "requires a private session bus without a registry"]
    fn protected_line_edit_name_is_redacted_on_atspi() {
        use crate::core::Rect;
        use crate::platform::linux::LinuxPlatform;
        use crate::platform::Platform;
        use crate::widget::input_widgets::text_entry::lineedit::{EchoMode, LineEdit};
        use crate::widget::runtime;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let _registry = PrivateRegistry::start();
        let client = zbus::blocking::Connection::session().expect("private session bus");
        let platform: &'static LinuxPlatform = Box::leak(Box::new(LinuxPlatform::new()));
        crate::platform::runtime::with_platform(platform, || {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !platform.capabilities().accessibility && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(platform.capabilities().accessibility, "registry must be available");
            let mut field = LineEdit::new(Rect::new(0, 0, 20, 20));
            field.set_text("synthetic-secret");
            field.set_echo_mode(EchoMode::Password);
            let id = runtime::register(Box::new(field)).expect("mount field");
            let bridge = crate::platform::linux::platform_impl::linux_accessibility_bridge();
            let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
            let destination = server.unique_name().expect("server bus name").to_string();
            let path = object_path_for(id).expect("widget path");
            let accessible = zbus::blocking::Proxy::new(
                &client,
                destination.as_str(),
                path.as_str(),
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .expect("accessible proxy");
            let name: String = accessible.get_property("Name").expect("protected name");
            assert!(!name.contains("synthetic-secret"));
            let event_proxy = zbus::blocking::Proxy::new(
                &client,
                destination.as_str(),
                path.as_str(),
                "org.a11y.atspi.Event.Object",
            )
            .expect("event proxy");
            let mut signals = event_proxy.receive_all_signals().expect("subscribe to events");
            let (sender, receiver) = mpsc::channel();
            let reader = std::thread::spawn(move || loop {
                let message = signals.next().expect("name event");
                if message.header().member().map(|name| name.as_str()) == Some("PropertyChange") {
                    sender.send(message).expect("forward event");
                    break;
                }
            });
            runtime::with_widget_mut(id, |widget| {
                (widget as &mut dyn std::any::Any)
                    .downcast_mut::<LineEdit>()
                    .expect("line edit")
                    .set_echo_mode(EchoMode::NoEcho);
            })
            .expect("mounted field");
            let message = receiver.recv_timeout(Duration::from_secs(3)).expect("name signal");
            let (kind, _, _, value, _): (
                String,
                i32,
                i32,
                zbus::zvariant::OwnedValue,
                std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
            ) = message.body().deserialize().expect("name signal body");
            assert_eq!(kind, "accessible-name");
            assert!(!String::try_from(value).expect("name payload").contains("synthetic-secret"));
            reader.join().expect("event reader");
            assert!(runtime::unregister(id));
        });
    }

    use crate::platform::accessibility::A11yRole;

    #[cfg(feature = "linux-a11y")]
    struct BusProbe {
        address: String,
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    #[cfg(feature = "linux-a11y")]
    #[zbus::interface(name = "org.a11y.Bus")]
    impl BusProbe {
        fn get_address(&self) -> String {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.address.clone()
        }
    }

    #[cfg(feature = "linux-a11y")]
    struct MutableBusProbe {
        address: std::sync::Arc<Mutex<String>>,
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    #[cfg(feature = "linux-a11y")]
    #[zbus::interface(name = "org.a11y.Bus")]
    impl MutableBusProbe {
        fn get_address(&self) -> String {
            let address = lock(&self.address).clone();
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            address
        }
    }

    #[cfg(feature = "linux-a11y")]
    struct RejectingRegistry {
        attempts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    #[cfg(feature = "linux-a11y")]
    #[zbus::interface(name = "org.a11y.atspi.Socket")]
    impl RejectingRegistry {
        fn embed(&self, _application: AtspiReference) -> zbus::fdo::Result<AtspiReference> {
            self.attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(zbus::fdo::Error::Failed("registration rejected for test".to_string()))
        }
    }

    #[cfg(feature = "linux-a11y")]
    struct PrivateRegistry(std::process::Child);

    #[cfg(feature = "linux-a11y")]
    impl PrivateRegistry {
        fn start() -> Self {
            Self(
                std::process::Command::new("/usr/libexec/at-spi2-registryd")
                    .spawn()
                    .expect("start private registry"),
            )
        }

        fn start_on(address: &str) -> Self {
            Self(
                std::process::Command::new("/usr/libexec/at-spi2-registryd")
                    .env("DBUS_SESSION_BUS_ADDRESS", address)
                    .env("AT_SPI_BUS_ADDRESS", address)
                    .env("AT_SPI_BUS", address)
                    .spawn()
                    .expect("start private registry"),
            )
        }

        fn stop(&mut self) {
            if self.0.try_wait().expect("check private registry").is_none() {
                self.0.kill().expect("stop private registry");
                self.0.wait().expect("reap private registry");
            }
        }
    }

    #[cfg(feature = "linux-a11y")]
    impl Drop for PrivateRegistry {
        fn drop(&mut self) {
            self.stop();
        }
    }

    #[cfg(feature = "linux-a11y")]
    struct PrivateBus {
        child: Option<std::process::Child>,
        path: std::path::PathBuf,
    }

    #[cfg(feature = "linux-a11y")]
    impl PrivateBus {
        fn start(address: &str, path: &std::path::Path) -> Self {
            use std::time::{Duration, Instant};

            let child = std::process::Command::new("dbus-daemon")
                .args(["--session", "--nofork", &format!("--address={address}")])
                .spawn()
                .expect("start private bus");
            let bus = Self { child: Some(child), path: path.to_path_buf() };
            let deadline = Instant::now() + Duration::from_secs(3);
            while !path.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(path.exists(), "private bus socket was not created");
            bus
        }

        fn stop(&mut self) {
            if let Some(mut child) = self.child.take() {
                if child.try_wait().expect("check private bus").is_none() {
                    child.kill().expect("stop private bus");
                    child.wait().expect("reap private bus");
                }
                if let Err(error) = std::fs::remove_file(&self.path) {
                    assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "remove private socket");
                }
            }
        }
    }

    #[cfg(feature = "linux-a11y")]
    impl Drop for PrivateBus {
        fn drop(&mut self) {
            self.stop();
        }
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires a private, initially absent D-Bus socket"]
    fn bus_start_and_restart_reexport_existing_nodes() {
        use std::time::{Duration, Instant};

        let path = std::env::var("RW_TEST_PRIVATE_ATSPI_BUS_PATH").expect("private socket path");
        let path = std::path::Path::new(&path);
        assert!(!path.exists(), "private bus socket must initially be absent");
        let address = format!("unix:path={}", path.display());
        assert_eq!(std::env::var("AT_SPI_BUS").as_deref(), Ok(address.as_str()));
        assert_eq!(std::env::var("AT_SPI_BUS_ADDRESS").as_deref(), Ok(address.as_str()));
        assert_eq!(std::env::var("DBUS_SESSION_BUS_ADDRESS").as_deref(), Ok(address.as_str()));
        let wait_for = |condition: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !condition() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            condition()
        };
        let bridge = LinuxAccessibilityBridge::new();
        assert!(!bridge.atspi_object_export_supported());
        bridge.submit_node_state(42, &state(A11yRole::Button, "Before bus"));
        let mut bus = PrivateBus::start(&address, path);
        let mut registry = PrivateRegistry::start();
        assert!(wait_for(&|| bridge.atspi_registry_available()), "late bus did not connect");
        assert!(bridge.atspi_object_export_supported());
        assert_eq!(bridge.exported_object_count(), 1);
        registry.stop();
        bus.stop();
        assert!(
            wait_for(&|| !bridge.atspi_object_export_supported()),
            "closed bus must not claim object export"
        );
        bridge.unregister_node(42);
        bridge.submit_node_state(43, &state(A11yRole::Button, "During outage"));
        let _bus = PrivateBus::start(&address, path);
        let _registry = PrivateRegistry::start();
        assert!(wait_for(&|| bridge.atspi_registry_available()), "restarted bus did not connect");
        let client = zbus::blocking::Connection::session().expect("restarted private bus");
        let registry = zbus::blocking::Proxy::new(
            &client,
            ATSPI_REGISTRY_BUS_NAME,
            ATSPI_ROOT_PATH,
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("registry root");
        let applications: Vec<AtspiReference> =
            registry.call("GetChildren", &()).expect("registry applications");
        assert_eq!(applications.len(), 1);
        let application = zbus::blocking::Proxy::new(
            &client,
            applications[0].0.as_str(),
            applications[0].1.as_str(),
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("application root");
        let children: Vec<AtspiReference> =
            application.call("GetChildren", &()).expect("application children");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].1.as_str(), "/org/a11y/atspi/accessible/43");
        let cache = zbus::blocking::Proxy::new(
            &client,
            applications[0].0.as_str(),
            ATSPI_CACHE_PATH,
            "org.a11y.atspi.Cache",
        )
        .expect("reconnected cache");
        let items: Vec<AtspiCacheItem> = cache.call("GetItems", &()).expect("reconnected snapshot");
        assert!(items.iter().any(|item| item.0 == children[0] && item.6 == "During outage"));
        assert!(items.iter().all(|item| item.0 .1.as_str() != "/org/a11y/atspi/accessible/42"));
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(applications[0].0.as_str())
            .expect("application sender")
            .interface("org.a11y.atspi.Event.Object")
            .expect("object interface")
            .member("PropertyChange")
            .expect("property change")
            .build();
        let mut messages = zbus::blocking::MessageIterator::for_match_rule(rule, &client, Some(4))
            .expect("subscribe to reconnected events");
        let (sender, receiver) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            sender
                .send(messages.next().expect("signal stream").expect("property event"))
                .expect("send observed event");
        });
        bridge.notify_name_changed(43);
        let message = receiver.recv_timeout(Duration::from_secs(2)).expect("reconnected event");
        assert_eq!(
            message.header().path().map(|path| path.as_str().to_string()).as_deref(),
            Some("/org/a11y/atspi/accessible/43")
        );
        reader.join().expect("signal reader");
    }

    #[cfg(all(feature = "linux-a11y", unix_desktop, not(alloc_frugal)))]
    #[test]
    #[ignore = "requires a private, initially absent D-Bus socket"]
    fn bus_restart_restores_mounted_platform_widgets() {
        use crate::core::Rect;
        use crate::platform::linux::LinuxPlatform;
        use crate::platform::Platform;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::runtime;
        use std::time::{Duration, Instant};

        let path = std::env::var("RW_TEST_PRIVATE_ATSPI_BUS_PATH").expect("private socket path");
        let path = std::path::Path::new(&path);
        assert!(!path.exists(), "private bus socket must initially be absent");
        let address = format!("unix:path={}", path.display());
        assert_eq!(std::env::var("AT_SPI_BUS").as_deref(), Ok(address.as_str()));
        assert_eq!(std::env::var("AT_SPI_BUS_ADDRESS").as_deref(), Ok(address.as_str()));
        assert_eq!(std::env::var("DBUS_SESSION_BUS_ADDRESS").as_deref(), Ok(address.as_str()));
        let platform: &'static LinuxPlatform = Box::leak(Box::new(LinuxPlatform::new()));
        crate::platform::runtime::with_platform(platform, || {
            let wait_for = |condition: &dyn Fn() -> bool| {
                let deadline = Instant::now() + Duration::from_secs(5);
                while !condition() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
                condition()
            };
            assert!(!platform.capabilities().accessibility);
            let original = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 20, 20))))
                .expect("mount widget without bus");
            let mut bus = PrivateBus::start(&address, path);
            let mut registry = PrivateRegistry::start();
            assert!(wait_for(&|| platform.capabilities().accessibility), "late bus readiness");
            assert!(platform
                .accessibility_bridge()
                .expect("bridge")
                .node_state(original)
                .is_some());
            registry.stop();
            bus.stop();
            assert!(wait_for(&|| !platform.capabilities().accessibility), "bus loss");
            assert!(runtime::unregister(original));
            let replacement = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("mount widget during outage");
            let _bus = PrivateBus::start(&address, path);
            let _registry = PrivateRegistry::start();
            assert!(wait_for(&|| platform.capabilities().accessibility), "reconnected bus");
            let client = zbus::blocking::Connection::session().expect("restarted private bus");
            let registry = zbus::blocking::Proxy::new(
                &client,
                ATSPI_REGISTRY_BUS_NAME,
                ATSPI_ROOT_PATH,
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .expect("registry root");
            let applications: Vec<AtspiReference> =
                registry.call("GetChildren", &()).expect("registry applications");
            assert_eq!(applications.len(), 1);
            let application = zbus::blocking::Proxy::new(
                &client,
                applications[0].0.as_str(),
                applications[0].1.as_str(),
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .expect("application root");
            let children: Vec<AtspiReference> =
                application.call("GetChildren", &()).expect("application children");
            assert_eq!(children.len(), 1);
            assert_eq!(
                children[0].1.as_str(),
                object_path_for(replacement).expect("replacement path").as_str()
            );
            let bridge = platform.accessibility_bridge().expect("reconnected bridge");
            assert!(bridge.node_state(original).is_none());
            assert!(runtime::unregister(replacement));
        });
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires separate private session and accessibility buses"]
    fn late_bus_discovery_migrates_existing_nodes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let address = std::env::var("RW_TEST_A11Y_BUS_ADDRESS").expect("private accessibility bus");
        let session = zbus::blocking::Connection::session().expect("private session bus");
        let daemon = zbus::blocking::Proxy::new(
            &session,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )
        .expect("session daemon");
        let owner: bool = daemon.call("NameHasOwner", &("org.a11y.Bus",)).expect("service owner");
        assert!(!owner, "private session must not already have an accessibility bus service");
        let bridge = LinuxAccessibilityBridge::new();
        assert!(bridge.atspi_object_export_supported(), "session bus fallback");
        assert!(!bridge.atspi_registry_available());
        bridge.submit_node_state(42, &state(A11yRole::Button, "Existing"));
        let original = lock(&bridge.dbus_connection).clone().expect("session connection");
        let original_proxy = zbus::blocking::Proxy::new(
            &session,
            original.unique_name().expect("application name").as_str(),
            "/org/a11y/atspi/accessible/42",
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("session node proxy");
        let name: String = original_proxy.get_property("Name").expect("node on session bus");
        assert_eq!(name, "Existing");
        let _registry = PrivateRegistry::start_on(&address);
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let reported_address =
            std::sync::Arc::new(Mutex::new("unix:path=/nonexistent/rust-widgets-a11y".to_string()));
        let _service = pollster::block_on(
            zbus::connection::Builder::session()
                .expect("private session bus")
                .name("org.a11y.Bus")
                .expect("accessibility bus service name")
                .serve_at(
                    "/org/a11y/bus",
                    MutableBusProbe { address: reported_address.clone(), calls: calls.clone() },
                )
                .expect("accessibility bus service")
                .build(),
        )
        .expect("start accessibility bus service");
        let deadline = Instant::now() + Duration::from_secs(3);
        while calls.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(calls.load(Ordering::SeqCst) > 0, "discovery was not retried");
        assert!(!bridge.atspi_registry_available(), "invalid address must not claim availability");
        let name: String = original_proxy.call("GetName", &()).expect("original node remains");
        assert_eq!(name, "Existing");
        *lock(&reported_address) = address.clone();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !bridge.atspi_registry_available() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(bridge.atspi_registry_available(), "late accessibility bus was not discovered");
        let client = zbus::blocking::connection::Builder::address(address.as_str())
            .expect("accessibility bus address")
            .build()
            .expect("accessibility bus client");
        let registry = zbus::blocking::Proxy::new(
            &client,
            ATSPI_REGISTRY_BUS_NAME,
            ATSPI_ROOT_PATH,
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("registry root");
        let applications: Vec<AtspiReference> =
            registry.call("GetChildren", &()).expect("registry applications");
        assert_eq!(applications.len(), 1);
        let application = zbus::blocking::Proxy::new(
            &client,
            applications[0].0.as_str(),
            applications[0].1.as_str(),
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("application root");
        let children: Vec<AtspiReference> =
            application.call("GetChildren", &()).expect("application children");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].1.as_str(), "/org/a11y/atspi/accessible/42");
        assert!(
            original_proxy.call::<_, _, String>("GetName", &()).is_err(),
            "the old session-bus object must be removed after migration"
        );
        let migrated = zbus::blocking::Proxy::new(
            &client,
            children[0].0.as_str(),
            children[0].1.as_str(),
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("migrated node");
        let name: String = migrated.call("GetName", &()).expect("migrated node name");
        assert_eq!(name, "Existing");
        let cache = zbus::blocking::Proxy::new(
            &client,
            applications[0].0.as_str(),
            ATSPI_CACHE_PATH,
            "org.a11y.atspi.Cache",
        )
        .expect("migrated cache");
        let items: Vec<AtspiCacheItem> = cache.call("GetItems", &()).expect("migrated snapshot");
        assert!(items.iter().any(|item| item.0 == children[0] && item.6 == "Existing"));
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires a private session bus without a registry"]
    fn rejected_registry_registration_remains_unavailable_and_retries_with_backoff() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let attempts = std::sync::Arc::new(AtomicUsize::new(0));
        let _registry = pollster::block_on(
            zbus::connection::Builder::session()
                .expect("private session bus")
                .name(ATSPI_REGISTRY_BUS_NAME)
                .expect("registry name")
                .serve_at(ATSPI_ROOT_PATH, RejectingRegistry { attempts: attempts.clone() })
                .expect("registry interface")
                .build(),
        )
        .expect("start rejecting registry");
        let bridge = LinuxAccessibilityBridge::new();
        assert!(!bridge.atspi_registry_available());
        let deadline = Instant::now() + Duration::from_secs(3);
        while attempts.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let before = attempts.load(Ordering::SeqCst);
        assert!(before >= 2, "rejected registration was not retried");
        std::thread::sleep(Duration::from_millis(900));
        let after = attempts.load(Ordering::SeqCst);
        assert!(after - before <= 3, "registration retries must be bounded");
        assert!(!bridge.atspi_registry_available(), "rejection must not claim availability");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires a private session bus without a registry"]
    fn registry_restart_updates_capability_and_reregisters_application() {
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let client = zbus::blocking::Connection::session().expect("private session bus");
        let daemon = zbus::blocking::Proxy::new(
            &client,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )
        .expect("bus daemon");
        let owner = || -> bool {
            daemon.call("NameHasOwner", &(ATSPI_REGISTRY_BUS_NAME,)).expect("registry owner")
        };
        let wait_for = |condition: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !condition() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            condition()
        };
        assert!(!owner(), "private bus must not already have a registry");
        let mut registry = PrivateRegistry::start();
        assert!(wait_for(&owner), "private registry did not start");
        let bridge = LinuxAccessibilityBridge::new();
        assert!(bridge.atspi_registry_available(), "initial registration");
        bridge.submit_node_state(42, &state(A11yRole::Button, "Persistent"));
        let destination = lock(&bridge.dbus_connection)
            .as_ref()
            .and_then(|conn| conn.unique_name())
            .expect("application bus name")
            .to_string();

        registry.stop();
        assert!(wait_for(&|| !owner()), "private registry did not stop");
        assert!(
            wait_for(&|| !bridge.atspi_registry_available()),
            "capability remains true after the registry disappears"
        );
        bridge.unregister_node(42);
        bridge.submit_node_state(43, &state(A11yRole::Button, "Created while offline"));

        let mut registry = PrivateRegistry::start();
        assert!(wait_for(&owner), "private registry did not restart");
        assert!(wait_for(&|| bridge.atspi_registry_available()), "registry did not reconnect");
        let root = zbus::blocking::Proxy::new(
            &client,
            ATSPI_REGISTRY_BUS_NAME,
            ATSPI_ROOT_PATH,
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("registry root");
        assert!(
            wait_for(&|| {
                root.call::<_, _, Vec<AtspiReference>>("GetChildren", &())
                    .is_ok_and(|children| children.iter().any(|(name, _)| name == &destination))
            }),
            "application was not re-embedded"
        );
        let application = zbus::blocking::Proxy::new(
            &client,
            destination.as_str(),
            ATSPI_ROOT_PATH,
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("application root");
        let children: Vec<AtspiReference> =
            application.call("GetChildren", &()).expect("application children");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].1.as_str(), "/org/a11y/atspi/accessible/43");
        registry.stop();
        assert!(wait_for(&|| !bridge.atspi_registry_available()));
        drop(bridge);
        assert!(
            application.call::<_, _, Vec<AtspiReference>>("GetChildren", &()).is_err(),
            "application root must be removed after a disconnected bridge is dropped"
        );
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires a private session bus without a registry"]
    fn registry_started_after_bridge_registers_existing_nodes() {
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let client = zbus::blocking::Connection::session().expect("private session bus");
        let daemon = zbus::blocking::Proxy::new(
            &client,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )
        .expect("bus daemon");
        let owner: bool =
            daemon.call("NameHasOwner", &(ATSPI_REGISTRY_BUS_NAME,)).expect("registry owner");
        assert!(!owner, "private bus must not already have a registry");
        let bridge = LinuxAccessibilityBridge::new();
        assert!(!bridge.atspi_registry_available());
        bridge.submit_node_state(42, &state(A11yRole::Button, "Existing"));
        let _registry = PrivateRegistry::start();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !bridge.atspi_registry_available() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(bridge.atspi_registry_available(), "late registry did not register the bridge");
        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let root = zbus::blocking::Proxy::new(
            &client,
            server.unique_name().expect("application name").as_str(),
            ATSPI_ROOT_PATH,
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("application root");
        let children: Vec<AtspiReference> =
            root.call("GetChildren", &()).expect("application children");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].1.as_str(), "/org/a11y/atspi/accessible/42");
    }

    #[cfg(all(feature = "linux-a11y", unix_desktop, not(alloc_frugal)))]
    #[test]
    #[ignore = "requires a private session bus without a registry"]
    fn registry_started_after_widget_mount_exposes_the_mounted_widget() {
        use crate::core::Rect;
        use crate::platform::linux::LinuxPlatform;
        use crate::platform::Platform;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::runtime;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let client = zbus::blocking::Connection::session().expect("private session bus");
        let platform: &'static LinuxPlatform = Box::leak(Box::new(LinuxPlatform::new()));
        crate::platform::runtime::with_platform(platform, || {
            let assert_exported = |id| {
                let registry = zbus::blocking::Proxy::new(
                    &client,
                    ATSPI_REGISTRY_BUS_NAME,
                    ATSPI_ROOT_PATH,
                    ATSPI_ACCESSIBLE_INTERFACE,
                )
                .expect("registry root");
                let applications: Vec<AtspiReference> =
                    registry.call("GetChildren", &()).expect("registry applications");
                assert_eq!(applications.len(), 1);
                let application = zbus::blocking::Proxy::new(
                    &client,
                    applications[0].0.as_str(),
                    applications[0].1.as_str(),
                    ATSPI_ACCESSIBLE_INTERFACE,
                )
                .expect("application root");
                let children: Vec<AtspiReference> =
                    application.call("GetChildren", &()).expect("application children");
                assert_eq!(children.len(), 1);
                assert_eq!(
                    children[0].1.as_str(),
                    object_path_for(id).expect("widget path").as_str()
                );
            };
            assert!(!platform.capabilities().accessibility);
            assert!(platform.accessibility_bridge().is_none());
            let id = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 20, 20))))
                .expect("mount widget without registry");
            let mut focus = crate::event::focus::FocusManager::new();
            crate::platform::a11y_wiring::wire_focus_manager_to_a11y(&mut focus);
            let mut registry = PrivateRegistry::start();
            let deadline = Instant::now() + Duration::from_secs(3);
            while !platform.capabilities().accessibility && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            let bridge = platform.accessibility_bridge().expect("registered bridge");
            assert!(bridge.node_state(id).is_some(), "mounted widget must be exposed");
            assert_exported(id);
            let other = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("mount second widget");
            let server = lock(
                &crate::platform::linux::platform_impl::linux_accessibility_bridge()
                    .dbus_connection,
            )
            .clone()
            .expect("AT-SPI connection");
            let destination = server.unique_name().expect("server bus name").to_string();
            let path = object_path_for(id).expect("widget path");
            let proxy = zbus::blocking::Proxy::new(
                &client,
                destination.as_str(),
                path.as_str(),
                "org.a11y.atspi.Event.Object",
            )
            .expect("event proxy");
            let mut signals = proxy.receive_all_signals().expect("subscribe to events");
            let (sender, receiver) = mpsc::channel();
            let reader = std::thread::spawn(move || {
                for _ in 0..8 {
                    sender.send(signals.next().expect("AT-SPI signal")).expect("forward signal");
                }
            });
            let assert_gain = || {
                let message =
                    receiver.recv_timeout(Duration::from_secs(3)).expect("focus gain signal");
                assert_eq!(
                    message.header().member().map(|name| name.as_str()),
                    Some("StateChanged")
                );
                let (kind, gained, _, _, _): (
                    String,
                    i32,
                    i32,
                    zbus::zvariant::OwnedValue,
                    std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
                ) = message.body().deserialize().expect("focus signal body");
                assert_eq!((kind.as_str(), gained), ("focused", 1));
            };
            let assert_no_gain = || {
                bridge.notify_value_changed(id);
                let message =
                    receiver.recv_timeout(Duration::from_secs(3)).expect("sentinel signal");
                assert_eq!(
                    message.header().member().map(|name| name.as_str()),
                    Some("PropertyChange"),
                    "losing focus must not emit a focus-gained signal"
                );
            };
            assert!(focus.set_focus(id));
            assert_gain();
            assert!(focus.set_focus(other));
            assert_no_gain();
            assert!(focus.set_focus(id));
            assert_gain();
            assert!(focus.clear_focus());
            assert_no_gain();
            focus.register_focusable(id);
            assert!(focus.set_focus(id));
            assert_gain();
            focus.unregister_focusable(id);
            assert_no_gain();
            assert!(focus.set_focus(id));
            assert_gain();
            focus.set_focus_order(Vec::new());
            assert_no_gain();
            reader.join().expect("event reader");
            assert!(runtime::unregister(other));
            registry.stop();
            let deadline = Instant::now() + Duration::from_secs(3);
            while platform.capabilities().accessibility && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(platform.accessibility_bridge().is_none());
            assert!(runtime::unregister(id));
            let replacement = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("mount widget while registry is unavailable");
            let _registry = PrivateRegistry::start();
            let deadline = Instant::now() + Duration::from_secs(3);
            while !platform.capabilities().accessibility && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            let bridge = platform.accessibility_bridge().expect("re-registered bridge");
            assert!(bridge.node_state(id).is_none(), "unmounted widget must be removed");
            assert!(bridge.node_state(replacement).is_some(), "new widget must be exposed");
            assert_exported(replacement);
            assert!(runtime::unregister(replacement));
        });
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    fn object_paths_use_atspi_widget_ids() {
        assert_eq!(
            object_path_for(42).as_ref().map(|path| path.as_str()),
            Some("/org/a11y/atspi/accessible/42")
        );
    }

    #[cfg(feature = "linux-a11y")]
    fn assert_explicit_address_exports_nodes(variable: &str) {
        let address = std::env::var(variable).expect("isolated AT-SPI bus address");
        let bridge = LinuxAccessibilityBridge::new();
        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI bus connection");
        let destination = server.unique_name().expect("server bus name").to_string();
        let client = pollster::block_on(
            zbus::connection::Builder::address(address.as_str()).expect("valid address").build(),
        )
        .expect("isolated client");
        bridge.submit_node_state(42, &state(A11yRole::Button, "Accessible"));
        let name: String = pollster::block_on(async {
            let proxy = zbus::Proxy::new(
                &client,
                destination.as_str(),
                "/org/a11y/atspi/accessible/42",
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("accessible proxy");
            proxy.get_property("Name").await.expect("exported name")
        });
        assert_eq!(name, "Accessible");
        bridge.unregister_node(42);
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated AT-SPI bus address and an unavailable session bus"]
    fn standard_atspi_bus_address_exports_nodes_without_a_session_bus() {
        assert_explicit_address_exports_nodes("AT_SPI_BUS_ADDRESS");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated AT-SPI bus address and an unavailable session bus"]
    fn legacy_atspi_bus_address_exports_nodes_without_a_session_bus() {
        assert_explicit_address_exports_nodes("AT_SPI_BUS");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires unavailable AT-SPI and session bus addresses"]
    fn invalid_explicit_atspi_bus_address_does_not_claim_export() {
        let bridge = LinuxAccessibilityBridge::new();
        bridge.submit_node_state(42, &state(A11yRole::Button, "Local"));
        assert!(!bridge.atspi_object_export_supported());
        assert!(!bridge.atspi_registry_available());
        assert_eq!(bridge.exported_object_count(), 0);
        bridge.unregister_node(42);
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires separate isolated session and AT-SPI buses"]
    fn session_bus_discovers_and_uses_the_accessibility_bus() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let address = std::env::var("RW_TEST_A11Y_BUS_ADDRESS").expect("isolated AT-SPI address");
        let calls = Arc::new(AtomicUsize::new(0));
        let _service = pollster::block_on(
            zbus::connection::Builder::session()
                .expect("isolated session bus")
                .name("org.a11y.Bus")
                .expect("bus name")
                .serve_at(
                    "/org/a11y/bus",
                    BusProbe { address: address.clone(), calls: Arc::clone(&calls) },
                )
                .expect("bus service")
                .build(),
        )
        .expect("start isolated service");

        let bridge = LinuxAccessibilityBridge::new();
        assert_eq!(calls.load(Ordering::SeqCst), 1, "query the accessibility bus service");
        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let destination = server.unique_name().expect("server bus name").to_string();
        let client = pollster::block_on(
            zbus::connection::Builder::address(address.as_str()).expect("valid address").build(),
        )
        .expect("isolated AT-SPI client");
        bridge.submit_node_state(42, &state(A11yRole::Button, "Discovered"));
        let name: String = pollster::block_on(async {
            let proxy = zbus::Proxy::new(
                &client,
                destination.as_str(),
                "/org/a11y/atspi/accessible/42",
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("accessible proxy");
            proxy.get_property("Name").await.expect("node on accessibility bus")
        });
        assert_eq!(name, "Discovered");
        bridge.unregister_node(42);
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated session bus without an AT-SPI registry"]
    fn invalid_discovered_bus_does_not_claim_a_registry() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let calls = Arc::new(AtomicUsize::new(0));
        let _service = pollster::block_on(
            zbus::connection::Builder::session()
                .expect("isolated session bus")
                .name("org.a11y.Bus")
                .expect("bus name")
                .serve_at(
                    "/org/a11y/bus",
                    BusProbe {
                        address: "unix:path=/nonexistent/rust-widgets-no-atspi".to_string(),
                        calls: Arc::clone(&calls),
                    },
                )
                .expect("bus service")
                .build(),
        )
        .expect("start isolated service");
        let bridge = LinuxAccessibilityBridge::new();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(bridge.atspi_object_export_supported(), "legacy session connection remains");
        assert!(!bridge.atspi_registry_available(), "no registry on the session bus");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated real AT-SPI registry"]
    fn isolated_pyatspi_discovers_application_and_nodes() {
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let python =
            std::env::var_os("RW_TEST_PYATSPI_PYTHON").expect("path to Python with pyatspi");
        let _registry = PrivateRegistry::start();
        let bridge = LinuxAccessibilityBridge::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !bridge.atspi_registry_available() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(bridge.atspi_registry_available(), "private registry must be available");
        let connection = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        eprintln!(
            "pyatspi probe: application={} registry={:?}",
            connection.unique_name().expect("application bus name"),
            LinuxAccessibilityBridge::registry_owner(&connection).expect("registry owner")
        );
        let mut parent = state(A11yRole::Group, "Client parent");
        parent.children = vec![43];
        bridge.submit_node_state(42, &parent);
        bridge.submit_node_state(43, &state(A11yRole::Button, "Client button"));
        let output = std::process::Command::new(python)
            .arg("-c")
            .arg(
                r#"
import os
import pyatspi
desktop = pyatspi.Registry.getDesktop(0)
assert desktop.childCount == 1, desktop.childCount
application = desktop.getChildAtIndex(0)
assert application.name == os.path.basename(os.environ["RW_TEST_APP_EXE"]), application.name
assert application.childCount == 1, application.childCount
parent = application.getChildAtIndex(0)
assert parent.name == "Client parent", parent.name
assert parent.childCount == 1, parent.childCount
button = parent.getChildAtIndex(0)
assert button.name == "Client button", button.name
assert button.getRole() == pyatspi.ROLE_PUSH_BUTTON, button.getRole()
assert button.parent.name == "Client parent", button.parent.name
assert button.getIndexInParent() == 0, button.getIndexInParent()
assert button.getApplication().name == application.name
print("pyatspi discovered application and button")
"#,
            )
            .env("RW_TEST_APP_EXE", std::env::current_exe().expect("test executable"))
            .output()
            .expect("run pyatspi client");
        assert!(
            output.status.success(),
            "pyatspi client failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        if !output.stderr.is_empty() {
            eprintln!("pyatspi diagnostics: {}", String::from_utf8_lossy(&output.stderr));
        }
        assert!(
            !String::from_utf8_lossy(&output.stderr).contains("Error in GetItems"),
            "pyatspi cache query failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout)
            .contains("pyatspi discovered application and button"));
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated real AT-SPI registry"]
    fn isolated_cache_tracks_exported_node_lifecycle() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        type Item = (
            AtspiReference,
            AtspiReference,
            AtspiReference,
            i32,
            i32,
            Vec<String>,
            String,
            u32,
            String,
            Vec<u32>,
        );

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let _registry = PrivateRegistry::start();
        let bridge = LinuxAccessibilityBridge::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !bridge.atspi_registry_available() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(bridge.atspi_registry_available(), "private registry must be available");

        let mut parent = state(A11yRole::Group, "Parent");
        parent.children = vec![43];
        bridge.submit_node_state(42, &parent);
        bridge.submit_node_state(43, &state(A11yRole::Button, "Before"));

        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let client = zbus::blocking::Connection::session().expect("private client");
        let proxy = zbus::blocking::Proxy::new(
            &client,
            server.unique_name().expect("unique application name").as_str(),
            "/org/a11y/atspi/cache",
            "org.a11y.atspi.Cache",
        )
        .expect("cache proxy");
        let version: u32 = proxy.get_property("version").expect("cache version");
        assert_eq!(version, 1);
        let introspection = zbus::blocking::Proxy::new(
            &client,
            server.unique_name().expect("unique application name").as_str(),
            ATSPI_CACHE_PATH,
            "org.freedesktop.DBus.Introspectable",
        )
        .expect("cache introspection proxy");
        let xml: String = introspection.call("Introspect", &()).expect("cache introspection");
        assert!(xml.contains("name=\"AddAccessible\""));
        assert!(xml.contains("name=\"RemoveAccessible\""));
        assert!(xml.contains("a((so)(so)(so)iiassusau)"));
        let items: Vec<Item> = proxy.call("GetItems", &()).expect("cache snapshot");
        assert_eq!(items.len(), 3, "snapshot must contain application and both nodes");
        let root = items.iter().find(|item| item.0 .1.as_str() == ATSPI_ROOT_PATH).expect("root");
        assert_eq!(root.4, 1);
        let child = items
            .iter()
            .find(|item| item.0 .1.as_str() == "/org/a11y/atspi/accessible/43")
            .expect("child");
        assert_eq!(child.2 .1.as_str(), "/org/a11y/atspi/accessible/42");
        assert_eq!(child.3, 0);
        assert_eq!(child.6, "Before");
        assert_eq!(child.7, atspi_role_id(&A11yRole::Button));

        let mut added = proxy.receive_signal("AddAccessible").expect("add subscription");
        let mut removed = proxy.receive_signal("RemoveAccessible").expect("remove subscription");
        let (add_tx, add_rx) = mpsc::channel();
        let add_reader = std::thread::spawn(move || {
            add_tx.send(added.next().expect("add signal")).expect("forward add");
        });
        let (remove_tx, remove_rx) = mpsc::channel();
        let remove_reader = std::thread::spawn(move || {
            remove_tx.send(removed.next().expect("remove signal")).expect("forward remove");
        });

        let mut updated = state(A11yRole::Button, "After");
        updated.enabled = false;
        bridge.submit_node_state(43, &updated);
        bridge.notify_name_changed(43);
        bridge.notify_state_changed(43);
        bridge.submit_node_state(44, &state(A11yRole::Label, "Added"));
        let add = add_rx.recv_timeout(Duration::from_secs(3)).expect("cache add event");
        let (item,): (Item,) = add.body().deserialize().expect("standard add signature");
        assert_eq!(item.0 .1.as_str(), "/org/a11y/atspi/accessible/44");
        assert_eq!(item.6, "Added");

        let items: Vec<Item> = proxy.call("GetItems", &()).expect("updated cache snapshot");
        let child = items
            .iter()
            .find(|item| item.0 .1.as_str() == "/org/a11y/atspi/accessible/43")
            .expect("updated child");
        assert_eq!(child.6, "After");
        let (low, high) = atspi_state_bits(&updated);
        assert_eq!(child.9, vec![low, high]);
        bridge.unregister_node(44);
        let remove = remove_rx.recv_timeout(Duration::from_secs(3)).expect("cache remove event");
        let (reference,): (AtspiReference,) =
            remove.body().deserialize().expect("standard remove signature");
        assert_eq!(reference.1.as_str(), "/org/a11y/atspi/accessible/44");
        let items: Vec<Item> = proxy.call("GetItems", &()).expect("final cache snapshot");
        assert!(items.iter().all(|item| item.0 .1.as_str() != reference.1.as_str()));
        add_reader.join().expect("add reader");
        remove_reader.join().expect("remove reader");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated real AT-SPI registry"]
    fn isolated_cache_snapshot_stays_consistent_during_updates() {
        use std::sync::{Arc, Barrier};
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let _registry = PrivateRegistry::start();
        let bridge = Arc::new(LinuxAccessibilityBridge::new());
        let deadline = Instant::now() + Duration::from_secs(3);
        while !bridge.atspi_registry_available() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(bridge.atspi_registry_available(), "private registry must be available");
        let make_state = |index: usize| {
            let role = if index.is_multiple_of(2) { A11yRole::Button } else { A11yRole::Label };
            let mut state = state(role, &format!("Name {index}"));
            state.description = format!("Description {index}");
            state.enabled = index.is_multiple_of(2);
            state
        };
        bridge.submit_node_state(42, &make_state(0));
        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let client = zbus::blocking::Connection::session().expect("private client");
        let proxy = zbus::blocking::Proxy::new(
            &client,
            server.unique_name().expect("unique application name").as_str(),
            ATSPI_CACHE_PATH,
            "org.a11y.atspi.Cache",
        )
        .expect("cache proxy");
        let barrier = Arc::new(Barrier::new(2));
        let writer_barrier = barrier.clone();
        let writer_bridge = bridge.clone();
        let writer = std::thread::spawn(move || {
            for index in 1..=100 {
                writer_barrier.wait();
                writer_bridge.submit_node_state(42, &make_state(index));
                writer_barrier.wait();
            }
        });
        let mut errors = Vec::new();
        for _ in 1..=100 {
            barrier.wait();
            let result: zbus::Result<Vec<AtspiCacheItem>> = proxy.call("GetItems", &());
            match result {
                Ok(items) => {
                    if let Some(item) = items
                        .iter()
                        .find(|item| item.0 .1.as_str() == "/org/a11y/atspi/accessible/42")
                    {
                        match item.6.strip_prefix("Name ").and_then(|value| value.parse().ok()) {
                            Some(index) => {
                                let expected = make_state(index);
                                let (low, high) = atspi_state_bits(&expected);
                                if item.8 != expected.description
                                    || item.7 != atspi_role_id(&expected.role)
                                    || item.9 != [low, high]
                                {
                                    errors.push(format!("inconsistent snapshot: {item:?}"));
                                }
                            }
                            None => errors.push(format!("invalid snapshot name: {}", item.6)),
                        }
                    } else {
                        errors.push("snapshot omitted node 42".to_string());
                    }
                }
                Err(error) => errors.push(format!("snapshot failed: {error}")),
            }
            barrier.wait();
        }
        writer.join().expect("snapshot writer");
        assert!(errors.is_empty(), "{}", errors.join("; "));
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated real AT-SPI registry and pyatspi"]
    fn isolated_pyatspi_cache_tracks_dynamic_nodes() {
        use std::io::{BufRead, Write};
        use std::process::Stdio;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let python = std::env::var_os("RW_TEST_PYATSPI_PYTHON").expect("path to Python");
        let _registry = PrivateRegistry::start();
        let mut bridge = LinuxAccessibilityBridge::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !bridge.atspi_registry_available() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(bridge.atspi_registry_available(), "private registry must be available");
        let mut parent = state(A11yRole::Group, "Parent");
        parent.children = vec![43];
        bridge.submit_node_state(42, &parent);
        bridge.submit_node_state(43, &state(A11yRole::Button, "Before"));

        let mut child = std::process::Command::new(python)
            .args(["-u", "-c"])
            .arg(
                r#"
import sys, time
import pyatspi
from gi.repository import Atspi, GLib

context = GLib.MainContext.default()
def wait_for(predicate):
    deadline = time.monotonic() + 6
    while time.monotonic() < deadline:
        while context.pending():
            context.iteration(False)
        if predicate():
            return
        time.sleep(0.01)
    print("error: name=%r role=%r description=%r flags=%r" %
          (button.name, button.getRole(), button.description, button.cached_properties), flush=True)
    raise AssertionError("timed out waiting for cached accessibility update")

desktop = pyatspi.Registry.getDesktop(0)
app = desktop.getChildAtIndex(0)
app.setCacheMask(Atspi.Cache.ALL)
parent = app.getChildAtIndex(0)
button = parent.getChildAtIndex(0)
assert button.name == "Before"
required = Atspi.Cache.NAME | Atspi.Cache.ROLE | Atspi.Cache.DESCRIPTION
wait_for(lambda: button.cached_properties & required == required)
print("ready", flush=True)
for command in sys.stdin:
    command = command.strip()
    if command == "update":
        wait_for(lambda: button.name == "After" and
                 button.getRole() == pyatspi.ROLE_LABEL and
                 button.description == "Updated description" and
                 not button.getState().contains(pyatspi.STATE_ENABLED))
    elif command == "add":
        def added():
            if parent.childCount != 2:
                return False
            child = parent.getChildAtIndex(1)
            return child is not None and child.name == "Added" and child.parent == parent
        wait_for(added)
        tracked = parent.getChildAtIndex(1)
    elif command == "move":
        def moved():
            global other
            children = [app.getChildAtIndex(i) for i in range(app.childCount)]
            other = next((child for child in children if child and child.name == "Other"), None)
            return (other is not None and parent.childCount == 1 and other.childCount == 1 and
                    other.getChildAtIndex(0) == tracked and tracked.parent == other)
        wait_for(moved)
    elif command == "stress":
        wait_for(lambda: button.name == "Name 99" and
                 button.getRole() == pyatspi.ROLE_LABEL and
                 button.description == "Description 99" and
                 not button.getState().contains(pyatspi.STATE_ENABLED))
    elif command == "recover":
        wait_for(lambda: button.name == "Recovered" and
                 button.getState().contains(pyatspi.STATE_ENABLED))
    elif command == "remove":
        wait_for(lambda: parent.childCount == 1 and other.childCount == 0 and
                 parent.getChildAtIndex(0).name == "Recovered")
    else:
        raise AssertionError("unexpected command " + command)
    print(command, flush=True)
"#,
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start pyatspi client");
        let mut input = child.stdin.take().expect("client stdin");
        let output = child.stdout.take().expect("client stdout");
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in std::io::BufReader::new(output).lines() {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let receive = |expected: &str| {
            let line = receiver
                .recv_timeout(Duration::from_secs(8))
                .expect("client response")
                .expect("read client response");
            assert_eq!(line, expected);
        };
        receive("ready");
        let mut updated = state(A11yRole::Label, "After");
        updated.description = "Updated description".to_string();
        updated.enabled = false;
        bridge.submit_node_state(43, &updated);
        bridge.notify_name_changed(43);
        bridge.notify_state_changed(43);
        writeln!(input, "update").expect("send update");
        receive("update");
        bridge.submit_node_state(44, &state(A11yRole::Label, "Added"));
        parent.children.push(44);
        bridge.submit_node_state(42, &parent);
        writeln!(input, "add").expect("send add");
        receive("add");
        let mut other = state(A11yRole::Group, "Other");
        bridge.submit_node_state(45, &other);
        parent.children.retain(|id| *id != 44);
        bridge.submit_node_state(42, &parent);
        other.children.push(44);
        bridge.submit_node_state(45, &other);
        writeln!(input, "move").expect("send move");
        receive("move");
        for index in 0_usize..100 {
            let role = if index.is_multiple_of(2) { A11yRole::Button } else { A11yRole::Label };
            let mut changed = state(role, &format!("Name {index}"));
            changed.description = format!("Description {index}");
            changed.enabled = index.is_multiple_of(2);
            bridge.submit_node_state(43, &changed);
            bridge.notify_name_changed(43);
            bridge.notify_state_changed(43);
        }
        writeln!(input, "stress").expect("send stress");
        receive("stress");
        let (stop, monitor) = bridge.registry_monitor.take().expect("registry monitor");
        stop.send(()).expect("stop registry monitor");
        monitor.join().expect("join registry monitor");
        lock(&bridge.event_tx)
            .as_ref()
            .expect("event worker")
            .alive
            .store(false, std::sync::atomic::Ordering::Release);
        let mut recovered = state(A11yRole::Label, "Recovered");
        recovered.description = "Description 99".to_string();
        recovered.enabled = true;
        bridge.submit_node_state(43, &recovered);
        bridge.notify_name_changed(43);
        bridge.notify_state_changed(43);
        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let owner = LinuxAccessibilityBridge::registry_owner(&server).expect("registry owner");
        bridge.registry_monitor = LinuxAccessibilityBridge::start_registry_monitor(
            AtspiMonitorState {
                connection: bridge.dbus_connection.clone(),
                event_tx: bridge.event_tx.clone(),
                epoch: bridge.event_epoch.clone(),
                nodes: bridge.nodes.clone(),
                lifecycle: bridge.lifecycle.clone(),
                topology: bridge.topology.clone(),
                available: bridge.registry_available.clone(),
                root_exported: bridge.root_exported.clone(),
            },
            owner,
            false,
        );
        assert!(bridge.registry_monitor.is_some(), "registry monitor restarted");
        writeln!(input, "recover").expect("send recover");
        receive("recover");
        bridge.unregister_node(44);
        writeln!(input, "remove").expect("send removal");
        receive("remove");
        drop(input);
        let result = child.wait_with_output().expect("wait for client");
        reader.join().expect("client reader");
        assert!(
            result.status.success(),
            "pyatspi failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            !String::from_utf8_lossy(&result.stderr).contains("AT-SPI:"),
            "pyatspi diagnostics: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated real AT-SPI registry"]
    fn real_registry_discovers_application_and_exported_node() {
        let client =
            pollster::block_on(zbus::Connection::session()).expect("isolated D-Bus client");
        let bridge = LinuxAccessibilityBridge::new();
        assert!(bridge.atspi_registry_available(), "application registration succeeded");
        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let destination = server.unique_name().expect("server bus name").to_string();
        let mut parent = state(A11yRole::Group, "Parent");
        parent.children = vec![43, 43, 99];
        bridge.submit_node_state(42, &parent);
        bridge.submit_node_state(43, &state(A11yRole::Button, "Accessible"));

        pollster::block_on(async {
            let registry = zbus::Proxy::new(
                &client,
                "org.a11y.atspi.Registry",
                "/org/a11y/atspi/accessible/root",
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("registry root");
            let applications: Vec<(String, zbus::zvariant::OwnedObjectPath)> =
                registry.call("GetChildren", &()).await.expect("registry applications");
            let root = applications
                .iter()
                .find(|(bus, _)| bus == &destination)
                .expect("registry must discover the application");
            let application = zbus::Proxy::new(
                &client,
                destination.as_str(),
                root.1.as_str(),
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("application root");
            let interfaces: Vec<String> =
                application.call("GetInterfaces", &()).await.expect("application interfaces");
            assert!(interfaces.iter().any(|name| name == "org.a11y.atspi.Application"));
            let metadata = zbus::Proxy::new(
                &client,
                destination.as_str(),
                root.1.as_str(),
                "org.a11y.atspi.Application",
            )
            .await
            .expect("application metadata");
            let toolkit: String = metadata.get_property("ToolkitName").await.expect("toolkit");
            assert_eq!(toolkit, "rust-widgets");
            let _: i32 = metadata.get_property("Id").await.expect("application id");
            let children: Vec<(String, zbus::zvariant::OwnedObjectPath)> =
                application.call("GetChildren", &()).await.expect("application children");
            assert_eq!(children.len(), 1, "only top-level nodes belong to the application");
            assert_eq!(children[0].0, destination);
            assert_eq!(children[0].1.as_str(), "/org/a11y/atspi/accessible/42");
            let (indexed_root,): (AtspiReference,) =
                application.call("GetChildAtIndex", &(0_i32,)).await.expect("indexed root");
            assert_eq!(indexed_root, children[0]);
            let (application_ref,): (AtspiReference,) =
                application.call("GetApplication", &()).await.expect("root application");
            assert_eq!(application_ref.1.as_str(), ATSPI_ROOT_PATH);
            let parent = zbus::Proxy::new(
                &client,
                destination.as_str(),
                children[0].1.as_str(),
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("parent node");
            let children: Vec<(String, zbus::zvariant::OwnedObjectPath)> =
                parent.call("GetChildren", &()).await.expect("parent children");
            assert_eq!(children.len(), 1, "dead and duplicate children must not be exposed");
            assert_eq!(children[0].0, destination);
            assert_eq!(children[0].1.as_str(), "/org/a11y/atspi/accessible/43");
            let (indexed_child,): (AtspiReference,) =
                parent.call("GetChildAtIndex", &(0_i32,)).await.expect("indexed child");
            assert_eq!(indexed_child, children[0]);
            assert!(parent
                .call::<_, _, (AtspiReference,)>("GetChildAtIndex", &(1_i32,))
                .await
                .is_err());
            let child = zbus::Proxy::new(
                &client,
                destination.as_str(),
                children[0].1.as_str(),
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("child node");
            let (child_application,): (AtspiReference,) =
                child.call("GetApplication", &()).await.expect("child application");
            assert_eq!(child_application.1.as_str(), ATSPI_ROOT_PATH);
            let actual_parent: (String, zbus::zvariant::OwnedObjectPath) =
                child.get_property("Parent").await.expect("child parent");
            assert_eq!(actual_parent.0, destination);
            assert_eq!(actual_parent.1.as_str(), "/org/a11y/atspi/accessible/42");
            let index: i32 = child.call("GetIndexInParent", &()).await.expect("child index");
            assert_eq!(index, 0);

            bridge.submit_node_state(42, &state(A11yRole::Group, "Parent"));
            let roots: Vec<(String, zbus::zvariant::OwnedObjectPath)> =
                application.call("GetChildren", &()).await.expect("detached roots");
            assert_eq!(roots.len(), 2, "detached child becomes a root");
            let (new_parent,): (AtspiReference,) =
                child.call("GetParent", &()).await.expect("detached parent");
            assert_eq!(new_parent.1.as_str(), ATSPI_ROOT_PATH);

            let mut parent_state = state(A11yRole::Group, "Parent");
            parent_state.children = vec![43];
            bridge.submit_node_state(42, &parent_state);
            let mut other_parent = state(A11yRole::Group, "Other");
            other_parent.children = vec![43];
            bridge.submit_node_state(44, &other_parent);
            assert!(
                application.call::<_, _, Vec<AtspiReference>>("GetChildren", &()).await.is_err(),
                "multiple parents must be reported, not invented"
            );
            bridge.unregister_node(44);
            let mut child_state = state(A11yRole::Button, "Accessible");
            child_state.children = vec![42];
            bridge.submit_node_state(43, &child_state);
            assert!(
                application.call::<_, _, Vec<AtspiReference>>("GetChildren", &()).await.is_err(),
                "cycles must be reported, not hidden"
            );
            child_state.children = vec![43];
            bridge.submit_node_state(43, &child_state);
            assert!(
                application.call::<_, _, Vec<AtspiReference>>("GetChildren", &()).await.is_err(),
                "a self-cycle must be reported, not hidden"
            );
            bridge.submit_node_state(43, &state(A11yRole::Button, "Accessible"));
            bridge.unregister_node(43);
            let children: Vec<(String, zbus::zvariant::OwnedObjectPath)> =
                parent.call("GetChildren", &()).await.expect("updated parent children");
            assert!(children.is_empty(), "unregistered child must disappear");
        });
        bridge.unregister_node(42);
        bridge.submit_node_state(45, &state(A11yRole::Button, "Live until drop"));
        drop(bridge);
        pollster::block_on(async {
            let registry = zbus::Proxy::new(
                &client,
                "org.a11y.atspi.Registry",
                "/org/a11y/atspi/accessible/root",
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("registry root");
            let applications: Vec<(String, zbus::zvariant::OwnedObjectPath)> =
                registry.call("GetChildren", &()).await.expect("registry applications");
            assert!(
                applications.iter().all(|(bus, _)| bus != &destination),
                "dropping bridge must unregister application even while connection is cloned"
            );
            let node = zbus::Proxy::new(
                &client,
                destination.as_str(),
                "/org/a11y/atspi/accessible/45",
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("node proxy");
            assert!(
                node.get_property::<String>("Name").await.is_err(),
                "dropping bridge must unexport its remaining nodes"
            );
        });
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn occupied_application_root_is_not_replaced() {
        let connection =
            pollster::block_on(zbus::Connection::session()).expect("isolated D-Bus connection");
        let original = std::sync::Arc::new(Mutex::new(state(A11yRole::Label, "Occupied")));
        assert!(pollster::block_on(
            connection
                .object_server()
                .at(ATSPI_ROOT_PATH, AtspiAccessible::new(original, ATSPI_ROOT_PATH.to_string()),)
        )
        .expect("install existing root"));
        let nodes = std::sync::Arc::new(Mutex::new(HashMap::new()));
        assert!(!LinuxAccessibilityBridge::register_application(
            &connection,
            nodes,
            ATSPI_REGISTRY_BUS_NAME
        ));
        let client = pollster::block_on(zbus::Connection::session()).expect("isolated client");
        let name: String = pollster::block_on(async {
            let proxy = zbus::Proxy::new(
                &client,
                connection.unique_name().expect("unique name").as_str(),
                ATSPI_ROOT_PATH,
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("existing root proxy");
            proxy.get_property("Name").await.expect("existing root name")
        });

        assert_eq!(name, "Occupied");
        pollster::block_on(
            connection.object_server().remove::<AtspiAccessible, _>(ATSPI_ROOT_PATH),
        )
        .expect("remove existing root");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn occupied_cache_is_not_replaced_and_application_is_rolled_back() {
        let connection =
            pollster::block_on(zbus::Connection::session()).expect("isolated D-Bus connection");
        let original = AtspiCache {
            tree: AtspiTree {
                bus_name: "existing-cache".to_string(),
                nodes: std::sync::Arc::new(Mutex::new(HashMap::new())),
            },
        };
        assert!(pollster::block_on(connection.object_server().at(ATSPI_CACHE_PATH, original))
            .expect("install existing cache"));
        let nodes = std::sync::Arc::new(Mutex::new(HashMap::new()));
        assert!(!LinuxAccessibilityBridge::register_application(
            &connection,
            nodes,
            ATSPI_REGISTRY_BUS_NAME
        ));
        let client = zbus::blocking::Connection::session().expect("isolated client");
        let destination = connection.unique_name().expect("unique name").as_str();
        let cache = zbus::blocking::Proxy::new(
            &client,
            destination,
            ATSPI_CACHE_PATH,
            "org.a11y.atspi.Cache",
        )
        .expect("existing cache");
        let items: Vec<AtspiCacheItem> = cache.call("GetItems", &()).expect("existing snapshot");
        assert_eq!(items[0].0 .0, "existing-cache");
        let root = zbus::blocking::Proxy::new(
            &client,
            destination,
            ATSPI_ROOT_PATH,
            ATSPI_ACCESSIBLE_INTERFACE,
        )
        .expect("root proxy");
        assert!(root.call::<_, _, Vec<AtspiReference>>("GetChildren", &()).is_err());
        assert!(pollster::block_on(
            connection.object_server().remove::<AtspiCache, _>(ATSPI_CACHE_PATH)
        )
        .expect("remove existing cache"));
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session without an AT-SPI registry"]
    fn dropping_unregistered_bridge_unexports_nodes() {
        let bridge = LinuxAccessibilityBridge::new();
        assert!(!bridge.atspi_registry_available());
        let server = lock(&bridge.dbus_connection).clone().expect("isolated D-Bus connection");
        let destination = server.unique_name().expect("unique name").to_string();
        bridge.submit_node_state(42, &state(A11yRole::Button, "Live"));
        bridge.submit_node_state(43, &state(A11yRole::Label, "Other"));
        assert_eq!(bridge.exported_object_count(), 2);
        drop(bridge);
        let client = pollster::block_on(zbus::Connection::session()).expect("isolated client");
        pollster::block_on(async {
            for id in [42, 43] {
                let path = format!("/org/a11y/atspi/accessible/{id}");
                let proxy = zbus::Proxy::new(
                    &client,
                    destination.as_str(),
                    path.as_str(),
                    ATSPI_ACCESSIBLE_INTERFACE,
                )
                .await
                .expect("node proxy");
                assert!(proxy.get_property::<String>("Name").await.is_err());
            }
        });
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session without an AT-SPI registry"]
    fn application_id_property_round_trips() {
        let connection =
            pollster::block_on(zbus::Connection::session()).expect("isolated D-Bus connection");
        assert!(pollster::block_on(
            connection.object_server().at(ATSPI_ROOT_PATH, AtspiApplication { id: -1 })
        )
        .expect("export application interface"));
        let client = pollster::block_on(zbus::Connection::session()).expect("isolated client");
        pollster::block_on(async {
            let proxy = zbus::proxy::Builder::<zbus::Proxy<'_>>::new(&client)
                .destination(connection.unique_name().expect("unique name").as_str())
                .expect("destination")
                .path(ATSPI_ROOT_PATH)
                .expect("path")
                .interface("org.a11y.atspi.Application")
                .expect("interface")
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await
                .expect("application proxy");
            let before: i32 = proxy.get_property("Id").await.expect("initial id");
            assert_eq!(before, -1);
            proxy.set_property("Id", 17_i32).await.expect("set id");
            let after: i32 = proxy.get_property("Id").await.expect("updated id");
            assert_eq!(after, 17);
            assert!(proxy.call::<_, _, String>("GetLocale", &(6_u32,)).await.is_err());
        });
        pollster::block_on(
            connection.object_server().remove::<AtspiApplication, _>(ATSPI_ROOT_PATH),
        )
        .expect("remove application interface");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    fn overflow_coalesces_by_generation_in_last_update_order() {
        let old = std::sync::Arc::new(Mutex::new(state(A11yRole::Button, "Old")));
        let new = std::sync::Arc::new(Mutex::new(state(A11yRole::Button, "New")));
        let other = std::sync::Arc::new(Mutex::new(state(A11yRole::Button, "Other")));
        let event =
            |id, state: &std::sync::Arc<Mutex<A11yState>>, value: String| A11yEvent::Notify {
                event_type: "Object:PropertyChange:accessible-name".to_string(),
                id,
                state: state.clone(),
                detail1: 0,
                detail2: 0,
                value,
            };
        let mut pending = PendingA11yEvents::default();
        pending.insert(event(42, &old, "old".to_string()));
        pending.insert(event(43, &other, "other".to_string()));
        for index in 0..1000 {
            pending.insert(event(42, &new, format!("new-{index}")));
        }
        assert_eq!(pending.order.len(), 3);
        let values: Vec<_> = pending
            .order
            .values()
            .map(|event| match event {
                A11yEvent::Notify { value, .. } => value.as_str(),
            })
            .collect();
        assert_eq!(values, ["old", "other", "new-999"]);
        pending.discard(42);
        assert_eq!(pending.order.len(), 1);
        assert_eq!(pending.keys.len(), 1);
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    fn recovery_snapshot_replays_values_for_exported_nodes() {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;

        let (sender, receiver) = std::sync::mpsc::sync_channel(64);
        let sender = A11yEventSender {
            sender,
            pending: Arc::new(Mutex::new(PendingA11yEvents::default())),
            alive: Arc::new(AtomicBool::new(true)),
        };
        let mut valued = state(A11yRole::Slider, "Volume");
        valued.value = "42".to_string();
        let mut nodes = HashMap::new();
        for (id, exported, state) in [
            (1, true, valued),
            (2, true, state(A11yRole::Button, "Empty")),
            (3, false, state(A11yRole::Slider, "Not exported")),
        ] {
            nodes.insert(id, LinuxNode { state: Arc::new(Mutex::new(state)), exported });
        }
        queue_accessibility_snapshot(&sender, &nodes).expect("queue recovery snapshot");
        let mut values = HashMap::new();
        for event in receiver.try_iter() {
            let A11yEvent::Notify { id, event_type, value, .. } = event;
            if event_type == "Object:PropertyChange:accessible-value" {
                assert!(values.insert(id, value).is_none());
            }
        }
        assert_eq!(values.len(), 2);
        assert_eq!(values.get(&1).map(String::as_str), Some("42"));
        assert_eq!(values.get(&2).map(String::as_str), Some(""));
        assert!(!values.contains_key(&3));
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn stopped_event_worker_is_restarted() {
        use std::sync::atomic::Ordering;
        use std::sync::mpsc;
        use std::time::{Duration, Instant};

        assert_eq!(std::env::var("RW_TEST_PRIVATE_ATSPI").as_deref(), Ok("1"));
        let _registry = PrivateRegistry::start();
        let mut bridge = LinuxAccessibilityBridge::new();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !bridge.atspi_registry_available() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(bridge.atspi_registry_available(), "private registry must be available");
        let mut node = state(A11yRole::Slider, "After restart");
        node.value = "before".to_string();
        bridge.submit_node_state(42, &node);
        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let client = zbus::blocking::Connection::session().expect("isolated client");
        let proxy = zbus::blocking::Proxy::new(
            &client,
            server.unique_name().expect("unique name").as_str(),
            "/org/a11y/atspi/accessible/42",
            "org.a11y.atspi.Event.Object",
        )
        .expect("event proxy");
        let mut signals = proxy.receive_all_signals().expect("subscribe to signals");
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for message in &mut signals {
                if message.header().member().map(|member| member.as_str()) != Some("PropertyChange")
                {
                    continue;
                }
                let (kind, _, _, value, _): (
                    String,
                    i32,
                    i32,
                    zbus::zvariant::OwnedValue,
                    std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
                ) = message.body().deserialize().expect("property change");
                if kind == "accessible-value" {
                    sender.send(String::try_from(value).expect("value payload")).expect("forward");
                    break;
                }
            }
        });
        let (stop, monitor) = bridge.registry_monitor.take().expect("registry monitor");
        stop.send(()).expect("stop registry monitor");
        monitor.join().expect("join registry monitor");
        let old = lock(&bridge.event_tx).as_ref().expect("event worker").alive.clone();
        old.store(false, Ordering::Release);
        assert!(!bridge.atspi_registry_available(), "stopped worker must revoke readiness");
        node.value = "after".to_string();
        bridge.submit_node_state(42, &node);
        let owner = LinuxAccessibilityBridge::registry_owner(&server).expect("registry owner");
        bridge.registry_monitor = LinuxAccessibilityBridge::start_registry_monitor(
            AtspiMonitorState {
                connection: bridge.dbus_connection.clone(),
                event_tx: bridge.event_tx.clone(),
                epoch: bridge.event_epoch.clone(),
                nodes: bridge.nodes.clone(),
                lifecycle: bridge.lifecycle.clone(),
                topology: bridge.topology.clone(),
                available: bridge.registry_available.clone(),
                root_exported: bridge.root_exported.clone(),
            },
            owner,
            false,
        );
        assert!(bridge.registry_monitor.is_some(), "registry monitor restarted");
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let restarted = lock(&bridge.event_tx).as_ref().is_some_and(|sender| {
                !std::sync::Arc::ptr_eq(&sender.alive, &old) && sender.alive.load(Ordering::Acquire)
            });
            if restarted && bridge.atspi_registry_available() {
                break;
            }
            assert!(Instant::now() < deadline, "event worker did not restart");
            std::thread::sleep(Duration::from_millis(20));
        }
        let value = receiver.recv_timeout(Duration::from_secs(3)).expect("value after restart");
        assert_eq!(value, "after");
        reader.join().expect("signal reader");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn queued_overflow_eventually_delivers_latest_state() {
        use std::sync::mpsc;
        use std::time::Duration;

        let bridge = LinuxAccessibilityBridge::new();
        let server = lock(&bridge.dbus_connection).clone().expect("isolated D-Bus connection");
        let client = zbus::blocking::Connection::session().expect("isolated client");
        let proxy = zbus::blocking::Proxy::new(
            &client,
            server.unique_name().expect("unique name").as_str(),
            "/org/a11y/atspi/accessible/42",
            "org.a11y.atspi.Event.Object",
        )
        .expect("event proxy");
        let mut signals = proxy.receive_all_signals().expect("subscribe to signals");
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for message in &mut signals {
                let (kind, _, _, value, _): (
                    String,
                    i32,
                    i32,
                    zbus::zvariant::OwnedValue,
                    std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
                ) = message.body().deserialize().expect("event body");
                let value = String::try_from(value).expect("event value");
                let finished = kind == "accessible-value";
                sender.send((kind, value)).expect("forward event");
                if finished {
                    break;
                }
            }
        });
        bridge.submit_node_state(42, &state(A11yRole::Button, "Initial"));
        let lifecycle = lock(&bridge.lifecycle);
        for index in 0..100 {
            bridge.set_accessibility_name(42, &format!("name-{index}"));
            bridge.notify_name_changed(42);
        }
        drop(lifecycle);

        let mut observed = Vec::new();
        while let Ok(event) = receiver.recv_timeout(Duration::from_millis(250)) {
            observed.push(event);
        }
        bridge.notify_value_changed(42);
        loop {
            let event = receiver.recv_timeout(Duration::from_secs(3)).expect("sentinel event");
            let finished = event.0 == "accessible-value";
            observed.push(event);
            if finished {
                break;
            }
        }
        reader.join().expect("event reader");
        assert_eq!(
            observed.iter().rev().find(|(kind, _)| kind == "accessible-name").map(|(_, v)| v),
            Some(&"name-99".to_string()),
            "latest state was lost or reordered when the event queue filled"
        );
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn queued_event_is_not_sent_for_a_reused_node_id() {
        use std::sync::mpsc;
        use std::time::Duration;

        let bridge = LinuxAccessibilityBridge::new();
        let server = lock(&bridge.dbus_connection).clone().expect("isolated D-Bus connection");
        let client = zbus::blocking::Connection::session().expect("isolated client");
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(server.unique_name().expect("unique name").as_str())
            .expect("sender")
            .interface("org.a11y.atspi.Event.Object")
            .expect("interface")
            .build();
        let mut messages = zbus::blocking::MessageIterator::for_match_rule(rule, &client, Some(4))
            .expect("subscribe to signals");
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            sender.send(messages.next().expect("signal stream").expect("signal")).expect("send");
        });

        bridge.submit_node_state(42, &state(A11yRole::Button, "Old"));
        bridge.submit_node_state(43, &state(A11yRole::Button, "Live"));
        let lifecycle = lock(&bridge.lifecycle);
        bridge.notify_name_changed(42);
        {
            let mut nodes = lock(&bridge.nodes);
            let node = nodes.get_mut(&42).expect("old node");
            node.state = std::sync::Arc::new(Mutex::new(state(A11yRole::Button, "Replacement")));
        }
        bridge.notify_name_changed(43);
        drop(lifecycle);

        let message = receiver.recv_timeout(Duration::from_secs(2)).expect("live event");
        assert_eq!(
            message.header().path().map(|path| path.as_str().to_string()).as_deref(),
            Some("/org/a11y/atspi/accessible/43"),
            "a stale event must not be emitted before the live event"
        );
        reader.join().expect("signal reader");
        bridge.unregister_node(42);
        bridge.unregister_node(43);
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn queued_event_is_not_sent_from_a_replaced_connection_worker() {
        use std::sync::atomic::Ordering;
        use std::sync::mpsc;
        use std::time::Duration;

        let bridge = LinuxAccessibilityBridge::new();
        let server = lock(&bridge.dbus_connection).clone().expect("isolated D-Bus connection");
        let client = zbus::blocking::Connection::session().expect("isolated client");
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(server.unique_name().expect("unique name").as_str())
            .expect("sender")
            .interface("org.a11y.atspi.Event.Object")
            .expect("interface")
            .build();
        let mut messages = zbus::blocking::MessageIterator::for_match_rule(rule, &client, Some(4))
            .expect("subscribe to signals");
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for _ in 0..2 {
                sender
                    .send(messages.next().expect("signal stream").expect("signal"))
                    .expect("send");
            }
        });
        bridge.submit_node_state(42, &state(A11yRole::Button, "Old connection"));
        bridge.submit_node_state(43, &state(A11yRole::Button, "New connection"));
        let lifecycle = lock(&bridge.lifecycle);
        bridge.notify_name_changed(42);
        let new_epoch = bridge.event_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        *lock(&bridge.event_tx) = Some(
            start_event_worker(
                server,
                bridge.nodes.clone(),
                bridge.lifecycle.clone(),
                bridge.event_epoch.clone(),
                new_epoch,
            )
            .expect("replacement worker"),
        );
        bridge.notify_name_changed(43);
        drop(lifecycle);

        let message = receiver.recv_timeout(Duration::from_secs(2)).expect("live event");
        assert_eq!(
            message.header().path().map(|path| path.as_str().to_string()).as_deref(),
            Some("/org/a11y/atspi/accessible/43"),
            "an event queued on the replaced worker must not be emitted"
        );
        assert!(
            matches!(
                receiver.recv_timeout(Duration::from_millis(300)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ),
            "the replaced worker must not emit a delayed event"
        );
        bridge.notify_name_changed(43);
        let sentinel = receiver.recv_timeout(Duration::from_secs(2)).expect("sentinel event");
        assert_eq!(
            sentinel.header().path().map(|path| path.as_str().to_string()).as_deref(),
            Some("/org/a11y/atspi/accessible/43")
        );
        reader.join().expect("signal reader");
        bridge.unregister_node(42);
        bridge.unregister_node(43);
    }

    #[cfg(all(feature = "linux-a11y", not(alloc_frugal)))]
    #[test]
    #[ignore = "requires an isolated real AT-SPI registry"]
    fn real_registry_tracks_mounted_widget_hierarchy() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::{a11y_submit, runtime};

        let bridge: &'static LinuxAccessibilityBridge =
            Box::leak(Box::new(LinuxAccessibilityBridge::new()));
        assert!(bridge.atspi_registry_available());
        assert!(!a11y_submit::install_bridge(bridge));
        let parent = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 20, 20))))
            .expect("register parent");
        let child = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
            .expect("register child");
        runtime::with_widget_mut(parent, |widget| {
            assert!(widget.base_mut().add_child_linked(child));
        })
        .expect("link child");

        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let destination = server.unique_name().expect("server bus name").to_string();
        let client = pollster::block_on(zbus::Connection::session()).expect("isolated client");
        let parent_path = object_path_for(parent).expect("parent path");
        let child_path = object_path_for(child).expect("child path");
        pollster::block_on(async {
            let proxy = zbus::Proxy::new(
                &client,
                destination.as_str(),
                parent_path.as_str(),
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("parent proxy");
            let children: Vec<AtspiReference> =
                proxy.call("GetChildren", &()).await.expect("linked children");
            assert_eq!(children.len(), 1);
            assert_eq!(children[0].0, destination);
            assert_eq!(children[0].1.as_str(), child_path.as_str());
            assert!(runtime::focus_widget(child));
            let child_proxy = zbus::Proxy::new(
                &client,
                destination.as_str(),
                child_path.as_str(),
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("child proxy");
            let focused: Vec<u32> = child_proxy.call("GetState", &()).await.expect("focused state");
            assert_ne!(focused[0] & (1 << 12), 0);
            assert!(runtime::clear_focus());
            let unfocused: Vec<u32> =
                child_proxy.call("GetState", &()).await.expect("unfocused state");
            assert_eq!(unfocused[0] & (1 << 12), 0);
            assert!(runtime::unregister(child));
            let children: Vec<AtspiReference> =
                proxy.call("GetChildren", &()).await.expect("unlinked children");
            assert!(children.is_empty());
        });
        assert!(runtime::unregister(parent));
        assert!(a11y_submit::uninstall_bridge());
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated real AT-SPI registry"]
    fn real_registry_receives_ordered_children_changed_signals() {
        use std::sync::mpsc;
        use std::time::Duration;

        let bridge = LinuxAccessibilityBridge::new();
        assert!(bridge.atspi_registry_available());
        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let destination = server.unique_name().expect("unique name").to_string();
        let client = zbus::blocking::Connection::session().expect("isolated client");
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(destination.as_str())
            .expect("sender")
            .interface("org.a11y.atspi.Event.Object")
            .expect("interface")
            .member("ChildrenChanged")
            .expect("member")
            .build();
        let mut messages = zbus::blocking::MessageIterator::for_match_rule(rule, &client, Some(16))
            .expect("subscribe to child signals");
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for _ in 0..11 {
                let message = messages.next().expect("signal stream").expect("child signal");
                sender.send(message).expect("send observed signal");
            }
        });

        let mut parent = state(A11yRole::Group, "Parent");
        bridge.submit_node_state(42, &parent);
        bridge.submit_node_state(42, &parent);
        bridge.submit_node_state(43, &state(A11yRole::Button, "Child"));
        parent.children = vec![43];
        bridge.submit_node_state(42, &parent);
        parent.children.clear();
        bridge.submit_node_state(42, &parent);
        parent.children = vec![43];
        bridge.submit_node_state(42, &parent);
        bridge.unregister_node(42);
        bridge.unregister_node(43);

        for (source, operation, index, child) in [
            (ATSPI_ROOT_PATH, "add", 0, 42),
            (ATSPI_ROOT_PATH, "add", 1, 43),
            (ATSPI_ROOT_PATH, "remove", 1, 43),
            ("/org/a11y/atspi/accessible/42", "add", 0, 43),
            ("/org/a11y/atspi/accessible/42", "remove", 0, 43),
            (ATSPI_ROOT_PATH, "add", 1, 43),
            (ATSPI_ROOT_PATH, "remove", 1, 43),
            ("/org/a11y/atspi/accessible/42", "add", 0, 43),
            (ATSPI_ROOT_PATH, "remove", 0, 42),
            (ATSPI_ROOT_PATH, "add", 0, 43),
            (ATSPI_ROOT_PATH, "remove", 0, 43),
        ] {
            let message = receiver.recv_timeout(Duration::from_secs(2)).expect("child signal");
            assert_eq!(
                message.header().path().map(|path| path.as_str().to_string()).as_deref(),
                Some(source)
            );
            let (actual_operation, actual_index, detail, value, properties): (
                String,
                i32,
                i32,
                zbus::zvariant::OwnedValue,
                std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
            ) = message.body().deserialize().expect("child signal body");
            let actual_child: (String, zbus::zvariant::OwnedObjectPath) =
                value.try_into().expect("child reference");
            assert_eq!(actual_operation, operation);
            assert_eq!(actual_index, index);
            assert_eq!(detail, 0);
            assert_eq!(actual_child.0, destination);
            assert_eq!(
                actual_child.1.as_str(),
                object_path_for(child).expect("child path").as_str()
            );
            assert!(properties.is_empty());
        }
        reader.join().expect("signal reader");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated real AT-SPI registry"]
    fn real_registry_child_reordering_does_not_remove_unmoved_nodes() {
        use std::sync::mpsc;
        use std::time::Duration;

        let bridge = LinuxAccessibilityBridge::new();
        assert!(bridge.atspi_registry_available());
        let server = lock(&bridge.dbus_connection).clone().expect("AT-SPI connection");
        let destination = server.unique_name().expect("unique name").to_string();
        for id in [43, 44, 45] {
            bridge.submit_node_state(id, &state(A11yRole::Button, "Child"));
        }
        let mut parent = state(A11yRole::Group, "Parent");
        parent.children = vec![43, 44, 45];
        bridge.submit_node_state(42, &parent);

        let client = zbus::blocking::Connection::session().expect("isolated client");
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(destination.as_str())
            .expect("sender")
            .interface("org.a11y.atspi.Event.Object")
            .expect("interface")
            .member("ChildrenChanged")
            .expect("member")
            .build();
        let mut messages = zbus::blocking::MessageIterator::for_match_rule(rule, &client, Some(4))
            .expect("subscribe to child signals");
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for _ in 0..2 {
                sender
                    .send(messages.next().expect("signal stream").expect("child signal"))
                    .expect("send observed signal");
            }
        });
        parent.children = vec![45, 43, 44];
        bridge.submit_node_state(42, &parent);
        for (operation, index) in [("remove", 2), ("add", 0)] {
            let message = receiver.recv_timeout(Duration::from_secs(2)).expect("child signal");
            assert_eq!(
                message.header().path().map(|path| path.as_str().to_string()).as_deref(),
                Some("/org/a11y/atspi/accessible/42")
            );
            let (actual_operation, actual_index, _, value, _): (
                String,
                i32,
                i32,
                zbus::zvariant::OwnedValue,
                std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
            ) = message.body().deserialize().expect("child signal body");
            let actual_child: (String, zbus::zvariant::OwnedObjectPath) =
                value.try_into().expect("child reference");
            assert_eq!((actual_operation.as_str(), actual_index), (operation, index));
            assert_eq!(actual_child.1.as_str(), "/org/a11y/atspi/accessible/45");
        }
        reader.join().expect("signal reader");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn exported_node_tracks_updated_state_and_is_removed() {
        let bridge = LinuxAccessibilityBridge::new();
        let server = lock(&bridge.dbus_connection).clone().expect("isolated D-Bus connection");
        let destination = server.unique_name().expect("server bus name").to_string();
        let client = pollster::block_on(zbus::Connection::session()).expect("D-Bus client");
        let path = "/org/a11y/atspi/accessible/42";
        let read_name = |path| {
            pollster::block_on(async {
                let proxy = zbus::Proxy::new(
                    &client,
                    destination.as_str(),
                    path,
                    ATSPI_ACCESSIBLE_INTERFACE,
                )
                .await
                .expect("accessible proxy");
                proxy.call::<_, _, String>("GetName", &()).await
            })
        };

        bridge.submit_node_state(42, &state(A11yRole::Button, "Before"));
        assert_eq!(read_name(path).expect("initial exported name"), "Before");
        bridge.submit_node_state(42, &state(A11yRole::Button, "After"));
        assert_eq!(read_name(path).expect("updated exported name"), "After");
        bridge.set_accessibility_name(42, "Renamed");
        assert_eq!(read_name(path).expect("renamed exported name"), "Renamed");
        assert_eq!(bridge.node_state(42).expect("updated state").label, "Renamed");
        assert_eq!(bridge.exported_object_count(), 1);
        let occupied = "/org/a11y/atspi/accessible/43";
        let other = std::sync::Arc::new(Mutex::new(state(A11yRole::Label, "Other")));
        assert!(pollster::block_on(
            server.object_server().at(occupied, AtspiAccessible::new(other, occupied.to_string()))
        )
        .expect("install conflicting object"));
        bridge.submit_node_state(43, &state(A11yRole::Button, "Unexported"));
        assert_eq!(bridge.node_count(), 2);
        assert_eq!(bridge.exported_object_count(), 1, "an occupied path is not our export");
        bridge.unregister_node(43);
        assert_eq!(read_name(occupied).expect("conflicting object remains"), "Other");
        pollster::block_on(server.object_server().remove::<AtspiAccessible, _>(occupied))
            .expect("remove conflicting object");
        bridge.unregister_node(42);
        assert_eq!(bridge.exported_object_count(), 0);
        assert!(read_name(path).is_err(), "unregistered object must no longer answer");
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn exported_node_uses_atspi_property_and_state_signatures() {
        let bridge = LinuxAccessibilityBridge::new();
        let server = lock(&bridge.dbus_connection).clone().expect("isolated D-Bus connection");
        let destination = server.unique_name().expect("server bus name").to_string();
        let client = pollster::block_on(zbus::Connection::session()).expect("D-Bus client");
        let mut node = state(A11yRole::Table, "Name");
        node.description = "Description".to_string();
        node.focused = true;
        node.checked = Some(true);
        node.mixed = true;
        bridge.submit_node_state(42, &node);
        pollster::block_on(async {
            let proxy = zbus::Proxy::new(
                &client,
                destination.as_str(),
                "/org/a11y/atspi/accessible/42",
                ATSPI_ACCESSIBLE_INTERFACE,
            )
            .await
            .expect("accessible proxy");
            let name: String = proxy.get_property("Name").await.expect("Name property");
            let description: String =
                proxy.get_property("Description").await.expect("Description property");
            let children: i32 =
                proxy.get_property("ChildCount").await.expect("ChildCount property");
            let role: u32 = proxy.call("GetRole", &()).await.expect("GetRole");
            let states: Vec<u32> = proxy.call("GetState", &()).await.expect("GetState array");
            assert_eq!(name, "Name");
            assert_eq!(description, "Description");
            assert_eq!(children, 0);
            assert_eq!(role, 55);
            assert_eq!(states, vec![(1 << 12) | (1 << 4), (1 << 9) | 1]);
        });
        bridge.unregister_node(42);
    }

    #[cfg(feature = "linux-a11y")]
    #[test]
    #[ignore = "requires an isolated D-Bus session"]
    fn exported_node_emits_atspi_object_signals() {
        use std::sync::mpsc;
        use std::time::Duration;

        let bridge = LinuxAccessibilityBridge::new();
        let server = lock(&bridge.dbus_connection).clone().expect("isolated D-Bus connection");
        let destination = server.unique_name().expect("server bus name").to_string();
        let client = zbus::blocking::Connection::session().expect("D-Bus client");
        let proxy = zbus::blocking::Proxy::new(
            &client,
            destination.as_str(),
            "/org/a11y/atspi/accessible/42",
            "org.a11y.atspi.Event.Object",
        )
        .expect("event proxy");
        let mut signals = proxy.receive_all_signals().expect("subscribe to AT-SPI signals");
        let (sender, receiver) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for _ in 0..17 {
                let message = signals.next().expect("AT-SPI signal stream");
                sender.send(message).expect("send observed signal");
            }
        });

        let mut node = state(A11yRole::Button, "Name");
        node.value = "Value".to_string();
        node.focused = true;
        node.checked = Some(true);
        node.mixed = true;
        bridge.submit_node_state(42, &node);
        bridge.notify_name_changed(42);
        bridge.notify_value_changed(42);
        bridge.notify_focus_changed(42);
        bridge.notify_state_changed(42);
        node.checked = None;
        node.mixed = false;
        bridge.submit_node_state(42, &node);
        bridge.notify_state_changed(42);

        for (member, detail, expected_value, expected_first) in [
            ("PropertyChange", "accessible-name", "Name", 0),
            ("PropertyChange", "accessible-value", "Value", 0),
            ("StateChanged", "focused", "", 1),
            ("StateChanged", "enabled", "", 0),
            ("StateChanged", "focused", "", 1),
            ("StateChanged", "selected", "", 0),
            ("StateChanged", "expanded", "", 0),
            ("StateChanged", "indeterminate", "", 1),
            ("StateChanged", "checkable", "", 1),
            ("StateChanged", "checked", "", 1),
            ("StateChanged", "enabled", "", 0),
            ("StateChanged", "focused", "", 1),
            ("StateChanged", "selected", "", 0),
            ("StateChanged", "expanded", "", 0),
            ("StateChanged", "indeterminate", "", 0),
            ("StateChanged", "checkable", "", 0),
            ("StateChanged", "checked", "", 0),
        ] {
            let message = receiver.recv_timeout(Duration::from_secs(3)).expect("AT-SPI signal");
            assert_eq!(message.header().member().map(|name| name.as_str()), Some(member));
            let (kind, first, second, value, properties): (
                String,
                i32,
                i32,
                zbus::zvariant::OwnedValue,
                std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
            ) = message.body().deserialize().expect("AT-SPI signal signature");
            assert_eq!(kind, detail);
            assert_eq!(first, expected_first);
            assert_eq!(second, 0);
            assert_eq!(String::try_from(value).expect("signal text value"), expected_value);
            assert!(properties.is_empty());
        }
        reader.join().expect("signal reader");
        bridge.unregister_node(42);
    }

    /// Constructs an `A11yState` with a role and label, everything else default.
    fn state(role: A11yRole, label: &str) -> A11yState {
        A11yState { role, label: label.to_string(), ..A11yState::default() }
    }

    #[test]
    fn test_name_store_and_retrieve() {
        let bridge = LinuxAccessibilityBridge::new();
        let id = 42u64;

        // Initially no name
        assert!(bridge.accessibility_name(id).is_none());

        // Set and retrieve
        bridge.set_accessibility_name(id, "Hello Button");
        assert_eq!(bridge.accessibility_name(id).as_deref(), Some("Hello Button"));

        // Overwrite
        bridge.set_accessibility_name(id, "Updated Name");
        assert_eq!(bridge.accessibility_name(id).as_deref(), Some("Updated Name"));
    }

    #[test]
    fn test_different_ids_independent() {
        let bridge = LinuxAccessibilityBridge::new();
        bridge.set_accessibility_name(1, "One");
        bridge.set_accessibility_name(2, "Two");

        assert_eq!(bridge.accessibility_name(1).as_deref(), Some("One"));
        assert_eq!(bridge.accessibility_name(2).as_deref(), Some("Two"));
    }

    #[test]
    fn test_notifications_do_not_panic() {
        // These should not crash regardless of whether the a11y bus is available.
        let bridge = LinuxAccessibilityBridge::new();
        let id = 7u64;

        bridge.submit_node_state(id, &state(A11yRole::Button, "Test"));
        bridge.notify_name_changed(id);
        bridge.notify_value_changed(id);
        bridge.notify_state_changed(id);
        bridge.notify_focus_changed(id);
    }

    #[test]
    fn test_default_equals_new() {
        // Both constructors should produce a working bridge.
        let _default = LinuxAccessibilityBridge::default();
        let _new = LinuxAccessibilityBridge::new();
        // No panic means success — no AT-SPI bus needed.
    }

    #[test]
    fn test_send_sync() {
        fn assert_send<T: Send>() {}
        fn assert_sync<T: Sync>() {}
        assert_send::<LinuxAccessibilityBridge>();
        assert_sync::<LinuxAccessibilityBridge>();
    }

    /// D09-A11Y-02: the *whole* state is stored and read back, not only the label.
    #[test]
    fn submitted_state_is_stored_in_full_not_only_the_label() {
        let bridge = LinuxAccessibilityBridge::new();
        let full = A11yState {
            role: A11yRole::CheckBox,
            label: "Subscribe".to_string(),
            description: "Newsletter opt-in".to_string(),
            enabled: false,
            focused: true,
            selected: true,
            expanded: true,
            value: "on".to_string(),
            checked: Some(true),
            mixed: true,
            children: vec![3, 4],
        };
        bridge.submit_node_state(5, &full);

        let stored = bridge.node_state(5).expect("the node is readable after submit");
        assert_eq!(stored, full, "every field must round-trip through the bridge boundary");
        // And the legacy name view agrees with the label, so the two cannot drift.
        assert_eq!(bridge.accessibility_name(5).as_deref(), Some("Subscribe"));
    }

    /// D09-A11Y-03: unmount removes the entry, so counts return to baseline over many cycles.
    #[test]
    fn unmount_removes_entries_so_counts_return_to_baseline() {
        let bridge = LinuxAccessibilityBridge::new();
        assert_eq!(bridge.node_count(), 0, "a fresh bridge records no nodes");

        for id in 1..=4u64 {
            bridge.submit_node_state(id, &state(A11yRole::Label, "row"));
        }
        // Four distinct ids were submitted, so four entries must be present. This is the growth case
        // the defect described: the map grew with the number of mounts, and the fix is that unmount
        // now takes the entries back out rather than blanking them.
        assert_eq!(bridge.node_count(), 4, "distinct ids accumulate one entry each");
        assert!(
            bridge.accessibility_name(1).is_some(),
            "an earlier id is still present before unmount"
        );

        for id in 1..=4u64 {
            bridge.unregister_node(id);
        }
        assert_eq!(bridge.node_count(), 0, "every unmounted id is gone");
        assert!(bridge.accessibility_name(1).is_none(), "and its name is gone too");
        assert!(bridge.node_state(1).is_none(), "and its state is gone too");
        assert_eq!(bridge.exported_object_count(), 0, "and no object is left exported");
    }

    /// D09-A11Y-01: the capability query is honest about whether objects can be exported.
    ///
    /// In a unit test there is usually no a11y bus, so the answer is `false` — and that is the
    /// assertion: the bridge reports the capability it actually has rather than claiming an export
    /// it did not perform. When a bus *is* present the answer is `true` and the exported count
    /// tracks the live nodes.
    #[test]
    fn object_export_capability_is_reported_honestly() {
        let bridge = LinuxAccessibilityBridge::new();
        if bridge.atspi_object_export_supported() {
            bridge.submit_node_state(70, &state(A11yRole::Button, "ok"));
            assert_eq!(bridge.exported_object_count(), 1, "a live bus exports the node");
            bridge.unregister_node(70);
            assert_eq!(bridge.exported_object_count(), 0, "unmount unexports it");
        } else {
            bridge.submit_node_state(70, &state(A11yRole::Button, "local"));
            assert_eq!(bridge.node_count(), 1);
            assert_eq!(bridge.exported_object_count(), 0, "no bus means no exported objects");
            bridge.unregister_node(70);
        }
    }

    /// The AT-SPI role mapping covers every role this crate publishes and hits the documented ids.
    #[test]
    fn atspi_role_mapping_matches_the_protocol_constants() {
        assert_eq!(atspi_role_id(&A11yRole::Button), 43, "ATSPI_ROLE_PUSH_BUTTON");
        assert_eq!(atspi_role_id(&A11yRole::CheckBox), 7, "ATSPI_ROLE_CHECK_BOX");
        for (role, expected) in [
            (A11yRole::Unknown, 67),
            (A11yRole::TextField, 79),
            (A11yRole::Table, 55),
            (A11yRole::Image, 27),
            (A11yRole::Link, 88),
            (A11yRole::Heading, 83),
            (A11yRole::Paragraph, 73),
            (A11yRole::Group, 99),
            (A11yRole::Window, 69),
            (A11yRole::Dialog, 16),
            (A11yRole::Menu, 34),
            (A11yRole::MenuItem, 35),
            (A11yRole::Tab, 38),
            (A11yRole::Switch, 62),
            (A11yRole::ComboBox, 11),
            (A11yRole::SpinButton, 52),
            (A11yRole::StatusBar, 54),
            (A11yRole::ToolTip, 64),
            (A11yRole::Tree, 65),
        ] {
            assert_eq!(atspi_role_id(&role), expected, "{role:?}");
        }
    }

    /// The AT-SPI state bits reflect the fields this crate publishes, and stay quiet on unchecked.
    #[test]
    fn atspi_state_bits_reflect_published_fields() {
        // Enabled (bit 8) alone.
        let enabled = A11yState { enabled: true, ..A11yState::default() };
        assert_eq!(atspi_state_bits(&enabled), (1 << 8, 0));

        // Focused and selected together.
        let focused_selected = A11yState { focused: true, selected: true, ..A11yState::default() };
        assert_eq!(atspi_state_bits(&focused_selected), ((1 << 12) | (1 << 23), 0));

        let checked = A11yState { checked: Some(true), ..A11yState::default() };
        assert_eq!(atspi_state_bits(&checked), (1 << 4, 1 << 9));
        let unchecked = A11yState { checked: Some(false), ..A11yState::default() };
        assert_eq!(atspi_state_bits(&unchecked), (0, 1 << 9));
        let uncheckable = A11yState { checked: None, ..A11yState::default() };
        assert_eq!(atspi_state_bits(&uncheckable), (0, 0));

        let mixed = A11yState { checked: Some(true), mixed: true, ..A11yState::default() };
        assert_eq!(atspi_state_bits(&mixed).1, (1 << 9) | 1);
        let expanded = A11yState { expanded: true, ..A11yState::default() };
        assert_eq!(atspi_state_bits(&expanded), (1 << 10, 0));
    }
}
