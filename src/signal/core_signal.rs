// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Core signal implementation with thread-safe slot storage.
//!
//! Provides [`Signal<T>`] — a typed signal that delivers its payload to registered slots in
//! one of two calling conventions: `connect` hands the callback an `Arc<T>`, `connect_ref`
//! hands it `&T`. Slots are stored in a `RwLock`-protected `HashMap` for
//! concurrent read (emit) and exclusive write (connect/disconnect/block).
//!
//! # Why two conventions
//!
//! `connect` predates the borrowed path: it allocates an `Arc<T>` per emit, and a deferred
//! delivery allocated a second one. `connect_ref` reads the payload by reference, so an emit
//! whose slots are all borrowed allocates nothing; `emit` materialises the shared `Arc`
//! lazily, and only when it actually reaches an `Arc`-payload slot.
//!
//! # Architecture
//!
//! ```text
//! Signal<T>
//!   └── Arc<SignalInner<T>>
//!         └── RwLock<HashMap<ConnectionHandle, SlotEntry<T>>>
//!               ├── slot: Arc<SlotSlot<T>>
//!               │     ├── callback: Mutex<SlotCallback<T>>  — Owned or Borrowed
//!               │     └── pending: Mutex<VecDeque<T>>
//!               ├── once: AtomicBool   — auto-disconnect after first emit
//!               ├── blocked: AtomicBool — skip this slot on emit
//!               └── priority: Priority  — High > Normal > Low
//! ```
//!
//! On emit, slots are sorted by priority into three buckets and invoked
//! High → Normal → Low.  Inside each bucket, slots fire in insertion order.

use crate::compat::{lock, read_lock, write_lock, Box, HashMap, Vec};
use crate::compat::{Mutex, RwLock, VecDeque};
use alloc::sync::Arc;
use crate::compat::atomic::AtomicU64;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Slot execution priority. Higher-priority slots fire before lower-priority ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Priority {
    /// High priority — fired first.
    High,
    /// Normal priority — default.
    #[default]
    Normal,
    /// Low priority — fired last.
    Low,
}

impl Priority {
    fn rank(&self) -> u8 {
        match self {
            Priority::High => 0,
            Priority::Normal => 1,
            Priority::Low => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
/// Opaque connection handle used to disconnect a slot.
pub struct ConnectionHandle(pub u64);

static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);

/// A connected slot's callback, in one of two calling conventions.
///
/// Both live in the same slot map so a signal can mix them:
///
/// * [`SlotCallback::Owned`] is the published `connect(FnMut(Arc<T>))` form. It needs a
///   shared `Arc<T>`, which `emit` allocates **lazily and once**, and only when at least
///   one such slot is actually reached.
/// * [`SlotCallback::Borrowed`] is the `connect_ref(FnMut(&T))` form. It is handed a
///   reference to the value `emit` already owns, so a signal whose slots are all borrowed
///   allocates nothing per emit. This is the hot path: every control signal is emitted
///   through the event bridge, which only reads its payload.
///
enum SlotCallback<T: Clone + Send + 'static> {
    Owned(Box<dyn FnMut(Arc<T>) + Send + Sync + 'static>),
    Borrowed(Box<dyn FnMut(&T) + Send + Sync + 'static>),
}

impl<T: Clone + Send + 'static> SlotCallback<T> {
    /// Invokes the callback with the value carried by the emit pass.
    ///
    /// An `Owned` callback materialises the shared `Arc` on demand; once materialised the
    /// same `Arc` serves every remaining slot in the pass.
    fn call(&mut self, value: &mut EmitValue<'_, T>) {
        match self {
            Self::Borrowed(callback) => callback(value.as_ref()),
            Self::Owned(callback) => callback(value.shared().clone()),
        }
    }

    /// Invokes the callback with a value the drain loop already owns.
    ///
    /// Separate from [`Self::call`] so an `Owned` callback can move the queued `T` into the
    /// `Arc` it needs, instead of cloning it out of a borrow first.
    fn call_owned(&mut self, value: T) {
        match self {
            Self::Borrowed(callback) => callback(&value),
            Self::Owned(callback) => callback(Arc::new(value)),
        }
    }
}

/// The value an emit pass hands to its slots.
///
/// `emit` starts with a borrow of the value it owns on its stack. Only an `Owned` slot
/// forces the `Shared` form, so an all-borrowed signal never allocates an `Arc`.
enum EmitValue<'a, T: Clone> {
    Borrowed(&'a T),
    Shared(Arc<T>),
}

impl<T: Clone> EmitValue<'_, T> {
    fn as_ref(&self) -> &T {
        match self {
            Self::Borrowed(value) => value,
            Self::Shared(value) => value,
        }
    }

    /// Returns the shared form, materialising it from the borrow on first use.
    fn shared(&mut self) -> &Arc<T> {
        if matches!(self, Self::Borrowed(_)) {
            let owned = self.as_ref().clone();
            *self = Self::Shared(Arc::new(owned));
        }
        match self {
            Self::Shared(value) => value,
            Self::Borrowed(_) => unreachable!("materialised above"),
        }
    }
}

/// A slot's callback and its deferred-delivery queue, so concurrent emits neither drop a value nor
/// hold a lock across a callback that may emit another signal.
///
/// # Why a per-slot `Arc` with a pending queue (BLUE-issues E-21 and E-29)
///
/// `emit` must invoke a `FnMut`, which needs exclusive access to the closure. Taking the callback
/// **out** of the slot map for the call (leaving `None`) made a concurrent emit on another thread see
/// a connected, unblocked slot as absent and silently drop its value (E-21). Holding a lock across the
/// callback fixed that but deadlocked when two signals forwarded into each other across threads: each
/// thread held one slot's lock while waiting for the other's (E-29).
///
/// The queue breaks the cycle. The callback mutex is taken with `try_lock`:
/// * **success** \u2014 run the callback, then drain any values another thread deferred while we held it;
/// * **failure** \u2014 the slot is executing elsewhere. Rather than block (which can cycle) or drop (which
///   loses the value), the value is appended to `pending` and the running thread delivers it before it
///   releases. No lock is ever held while acquiring another slot's lock, so no lock-order cycle can
///   form, and no value is dropped.
struct SlotSlot<T: Clone + Send + 'static> {
    callback: Mutex<SlotCallback<T>>,
    /// Values deferred by a concurrent emit whose `try_lock` found the callback busy.
    ///
    /// Stored as owned `T` rather than `Arc<T>` so this type is `Send + Sync` from `T: Send` alone,
    /// matching `Signal<T>`'s public bound. FIFO order preserves the order in which concurrent
    /// emitters acquired this queue; each value is re-wrapped in an `Arc` when delivered.
    pending: Mutex<VecDeque<T>>,
    /// Whether some thread currently owns the drain loop for this slot.
    ///
    /// # Why a bare "drain until empty" loop is not enough (E-21)
    ///
    /// The drain loop used to run under the callback mutex only: it popped until `pending` looked
    /// empty and then released the callback. A deferrer that acquired `pending` **after** that last
    /// failed pop but **before** the callback lock was released pushed its value into a queue whose
    /// drainer had already given up — the value stayed queued with no owner, delivered only if a
    /// later emit happened to arrive (the comment claimed "delivered before release", which this
    /// window falsified).
    ///
    /// `draining` is checked and mutated **under the `pending` mutex**, so a deferrer and the
    /// drainer cannot disagree about who is responsible: the deferrer pushes and, if no drainer is
    /// active, becomes the drainer itself; the drainer clears the flag under the same lock only
    /// after confirming the queue is empty, so a push that lands after the check sees `draining ==
    /// false` and drains it. No value is left queue-ownerless and none is dropped.
    draining: Mutex<bool>,
}

impl<T: Clone + Send + 'static> SlotSlot<T> {
    fn new(callback: SlotCallback<T>) -> Self {
        Self {
            callback: Mutex::new(callback),
            pending: Mutex::new(VecDeque::new()),
            draining: Mutex::new(false),
        }
    }

    /// Runs `value` on this slot if the callback is free, otherwise defers it.
    ///
    /// Returns `true` if the callback ran here (the caller then owns draining the queue).
    fn deliver(&self, value: &mut EmitValue<'_, T>) -> bool {
        let Some(mut callback) = crate::compat::try_lock_recover(&self.callback) else {
            // Busy: defer rather than block (which could cycle) or drop (which loses the value).
            self.defer(value);
            return false;
        };
        // We hold the callback mutex, so we own the drain phase for this pass.
        *lock(&self.draining) = true;
        callback.call(value);
        // Deliver everything another thread queued while we held the callback, before releasing it.
        // The pending mutex and the `draining` flag are coordinated so a deferrer racing our exit
        // cannot leave a value in a queue nobody owns (E-21).
        loop {
            let mut pending = lock(&self.pending);
            if let Some(queued) = pending.pop_front() {
                drop(pending);
                callback.call_owned(queued);
                continue;
            }
            // Queue is empty: publish that no drainer is active, still under the same lock, so a
            // deferrer that pushes now sees `draining == false` and takes over the drain itself.
            *lock(&self.draining) = false;
            break;
        }
        true
    }

    /// Enqueues `value`, taking over the drain loop if no other thread owns it.
    fn defer(&self, value: &EmitValue<'_, T>) {
        // Push under the pending lock; ownership is decided under the `draining` flag, which the
        // active drainer also consults under the same lock, so the two cannot disagree about who
        // is responsible for the value we just queued.
        lock(&self.pending).push_back(value.as_ref().clone());
        // If a drainer is active it re-checks `pending` under this same lock and will deliver our
        // value. Otherwise we become the drainer.
        self.drain_if_orphaned();
    }

    /// Runs the deferred queue if no thread currently owns the drain phase.
    fn drain_if_orphaned(&self) {
        {
            let mut draining = lock(&self.draining);
            if *draining {
                return;
            }
            *draining = true;
        }
        // We own the drain phase. The previous owner releases the callback mutex only as its
        // `deliver` returns, so a `try_lock` here may still fail for the instant right after it
        // cleared `draining`. Spin briefly; then, because we have already claimed ownership and the
        // holder is finishing its (now empty) drain rather than blocking on our slot, take the
        // callback lock for real. This guarantees the value we queued is delivered.
        let mut callback = match crate::compat::try_lock_recover(&self.callback) {
            Some(guard) => guard,
            None => {
                for _ in 0..64 {
                    std::thread::yield_now();
                    if let Some(mut guard) = crate::compat::try_lock_recover(&self.callback) {
                        return self.finish_drain(&mut guard);
                    }
                }
                lock(&self.callback)
            }
        };
        self.finish_drain(&mut callback);
    }

    /// Drains `pending` through `callback`, then releases ownership of the drain phase.
    fn finish_drain<D: core::ops::DerefMut<Target = SlotCallback<T>>>(&self, callback: &mut D) {
        loop {
            let mut pending = lock(&self.pending);
            if let Some(queued) = pending.pop_front() {
                drop(pending);
                callback.call_owned(queued);
                continue;
            }
            *lock(&self.draining) = false;
            break;
        }
    }
}

struct SlotEntry<T: Clone + Send + 'static> {
    /// Present while the entry is connected; absent only after logical removal.
    slot: Option<Arc<SlotSlot<T>>>,
    /// Whether the slot auto-disconnects after its first delivery.
    ///
    /// An atomic rather than a `bool` because emit reads it under a shared lock and only the
    /// first emitter may claim the slot by flipping it to `false`; that claim is what replaces
    /// the per-slot write lock the emit path used to take (W-P05).
    once: AtomicBool,
    /// Whether this slot is skipped on emit.
    ///
    /// An atomic for the same reason: `block`/`unblock` are control-plane operations and must
    /// not force every emit to take an exclusive lock merely to read a flag.
    blocked: AtomicBool,
    priority: Priority,
}

// Marks a slot as currently executing **on this thread**, so a same-thread re-entrant emit skips it
// instead of dead-locking on its own mutex.
//
// The set is keyed by `(signal identity, connection handle)`, which together identify one slot.
// A plain comment rather than `///`: `thread_local!` does not turn leading doc comments into item
// docs, and the `cfg` in between would make them dangle anyway.
thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static EXECUTING_SLOTS: core::cell::RefCell<crate::compat::Vec<(usize, ConnectionHandle)>> =
        core::cell::RefCell::new(crate::compat::Vec::new());
}

// Reused snapshot buffer for the multi-subscriber emit path. A nested emit (a callback that
// emits the same or another signal) finds it busy and falls back to a local `Vec`, so the reuse
// can never panic on a re-entrant borrow.
thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static EMIT_SNAPSHOT: core::cell::RefCell<crate::compat::Vec<ConnectionHandle>> =
        core::cell::RefCell::new(crate::compat::Vec::new());
}

/// Whether `(identity, handle)` is currently executing on this thread.
fn slot_running_here(identity: usize, handle: ConnectionHandle) -> bool {
    EXECUTING_SLOTS.with(|set| set.borrow().contains(&(identity, handle)))
}

/// Records `(identity, handle)` as executing on this thread for the guard's lifetime.
struct SlotRunning(usize, ConnectionHandle);

impl SlotRunning {
    fn new(identity: usize, handle: ConnectionHandle) -> Self {
        EXECUTING_SLOTS.with(|set| set.borrow_mut().push((identity, handle)));
        Self(identity, handle)
    }
}

impl Drop for SlotRunning {
    fn drop(&mut self) {
        EXECUTING_SLOTS.with(|set| {
            let mut set = set.borrow_mut();
            if let Some(pos) = set.iter().position(|entry| *entry == (self.0, self.1)) {
                set.remove(pos);
            }
        });
    }
}

struct SignalInner<T: Clone + Send + 'static> {
    slots: RwLock<HashMap<ConnectionHandle, SlotEntry<T>>>,
    /// Connection order per priority bucket (index = `Priority::rank`).
    ///
    /// Maintained on connect/disconnect/priority change/once-removal, so emit never sorts: it
    /// copies the bucket handles into a per-thread snapshot (reused between emits) and walks that
    /// in High → Normal → Low, connection order. The old emit path instead snapshotted the
    /// `HashMap`, whose order is unspecified, and sorted it on every emission; keeping the order in
    /// storage makes the documented "High → Normal → Low, then connection order" contract a
    /// property of the data rather than work repeated per frame.
    order: RwLock<[Vec<ConnectionHandle>; 3]>,
    /// Nesting depth of [`Signal::block_all`]. Emit is a no-op while this is non-zero.
    ///
    /// An atomic rather than a `Mutex<bool>` because emit reads it on every call, while the
    /// control-plane operations (batching a document load) are rare. Counting rather than a plain
    /// flag makes nested RAII guards safe: an inner guard lifting its pause must not resume a
    /// signal the outer guard is still holding.
    paused: AtomicUsize,
}

impl<T: Clone + Send + 'static> SignalInner<T> {
    fn new() -> Self {
        Self {
            slots: RwLock::new(HashMap::new()),
            order: RwLock::new([Vec::new(), Vec::new(), Vec::new()]),
            paused: AtomicUsize::new(0),
        }
    }

    fn block_all(&self) -> usize {
        self.paused.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Decrements the pause depth. Returns `true` when the pause is fully lifted, `false` while
    /// another guard still holds it (and when the signal was not paused at all).
    fn unblock_all(&self) -> bool {
        let mut current = self.paused.load(Ordering::Acquire);
        loop {
            if current == 0 {
                return false;
            }
            match self.paused.compare_exchange_weak(
                current,
                current - 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return current == 1,
                Err(actual) => current = actual,
            }
        }
    }

    fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire) > 0
    }

    fn push_order(&self, handle: ConnectionHandle, priority: Priority) {
        write_lock(&self.order)[priority.rank() as usize].push(handle);
    }

    fn remove_order(&self, handle: ConnectionHandle, priority: Priority) {
        let mut order = write_lock(&self.order);
        let bucket = &mut order[priority.rank() as usize];
        if let Some(position) = bucket.iter().position(|candidate| *candidate == handle) {
            bucket.remove(position);
        }
    }

    fn disconnect(&self, handle: ConnectionHandle) -> bool {
        // Remove under the lock, but drop the removed entry **after** the lock is
        // released. The entry owns an `Arc<SlotSlot<T>>`, whose callback closure
        // owns everything the user captured. Dropping that value while still
        // holding the slot-map write lock lets a captured value's `Drop` re-enter
        // this signal (for example an `Arc<ConnectionScope>` whose last reference
        // drops, whose `Scope::drop` calls the registered disconnector, which
        // calls `disconnect` again) and self-deadlock on the non-reentrant write
        // lock. `removed` is destructured after the guard's scope ends, so the
        // user value is destroyed with no lock held.
        let removed = write_lock(&self.slots).remove(&handle);
        if let Some(entry) = removed.as_ref() {
            self.remove_order(handle, entry.priority);
        }
        let present = removed.is_some();
        drop(removed);
        present
    }

    fn block(&self, handle: ConnectionHandle) -> bool {
        match read_lock(&self.slots).get(&handle) {
            Some(entry) => {
                entry.blocked.store(true, Ordering::Release);
                true
            }
            None => false,
        }
    }

    fn unblock(&self, handle: ConnectionHandle) -> bool {
        match read_lock(&self.slots).get(&handle) {
            Some(entry) => {
                entry.blocked.store(false, Ordering::Release);
                true
            }
            None => false,
        }
    }

    fn is_blocked(&self, handle: ConnectionHandle) -> Option<bool> {
        read_lock(&self.slots).get(&handle).map(|entry| entry.blocked.load(Ordering::Acquire))
    }

    fn set_priority(&self, handle: ConnectionHandle, priority: Priority) -> bool {
        let previous = {
            let mut slots = write_lock(&self.slots);
            let Some(entry) = slots.get_mut(&handle) else {
                return false;
            };
            let previous = entry.priority;
            entry.priority = priority;
            previous
        };
        if previous != priority {
            self.remove_order(handle, previous);
            self.push_order(handle, priority);
        }
        true
    }
}

/// Owner scope that automatically disconnects tracked signal connections on drop.
#[derive(Default)]
pub struct ConnectionScope {
    disconnectors: Mutex<Vec<Box<dyn FnOnce() + Send + 'static>>>,
}

impl ConnectionScope {
    /// Create an empty connection scope.
    pub fn new() -> Self {
        Self::default()
    }

    /// Manually clear all tracked connections without dropping the scope.
    pub fn clear(&self) {
        // Take the disconnectors out under the lock and run them **after** releasing
        // it. Each disconnector is a user-owned value (it closes over the signal and
        // handle), and running one may drop a slot's captured values — which can
        // re-enter this scope (a captured `Arc<ConnectionScope>` whose last reference
        // drops calls `clear`) and self-deadlock on the scope's non-reentrant mutex.
        // Draining into a local and invoking it with no lock held removes that cycle.
        let pending: Vec<Box<dyn FnOnce() + Send + 'static>> =
            core::mem::take(&mut *lock(&self.disconnectors));
        for disconnector in pending {
            disconnector();
        }
    }

    /// Returns the number of connections currently tracked by this scope.
    pub fn disconnect_count(&self) -> usize {
        lock(&self.disconnectors).len()
    }

    fn track(&self, disconnector: Box<dyn FnOnce() + Send + 'static>) {
        lock(&self.disconnectors).push(disconnector);
    }
}

impl Drop for ConnectionScope {
    fn drop(&mut self) {
        // Same reason as [`ConnectionScope::clear`]: run the disconnectors (and any
        // user values they free) with the scope's mutex released, so a re-entrant
        // disconnector cannot deadlock.
        let pending: Vec<Box<dyn FnOnce() + Send + 'static>> =
            core::mem::take(&mut *lock(&self.disconnectors));
        for disconnector in pending {
            disconnector();
        }
    }
}

/// Generic signal type with typed payload, `once` slots, and scoped auto-disconnect.
#[derive(Clone)]
pub struct Signal<T: Clone + Send + 'static> {
    inner: Arc<SignalInner<T>>,
}

impl<T: Clone + Send + 'static> Signal<T> {
    /// Create an empty signal.
    pub fn new() -> Self {
        Self { inner: Arc::new(SignalInner::new()) }
    }

    /// Connect a slot and return its connection handle.
    pub fn connect<F>(&self, slot: F) -> ConnectionHandle
    where
        F: FnMut(Arc<T>) + Send + Sync + 'static,
    {
        self.connect_with_priority(slot, Priority::Normal)
    }

    /// Connect a slot that reads its payload by reference.
    ///
    /// # Why this exists
    ///
    /// [`Self::connect`] hands every callback an `Arc<T>`, so each emit allocates one (and a
    /// deferred delivery allocates another). A callback that only *reads* the value — the event
    /// bridge forwarding a control event is the canonical case — can take `&T` instead and let
    /// `emit` pass a borrow of the value it already owns. An emit whose slots are all borrowed
    /// allocates nothing.
    ///
    /// This is additive: `connect` keeps its published signature and behaviour, and a signal may
    /// mix both kinds (see `SlotCallback`).
    pub fn connect_ref<F>(&self, slot: F) -> ConnectionHandle
    where
        F: FnMut(&T) + Send + Sync + 'static,
    {
        self.connect_with_priority_ref(slot, Priority::Normal)
    }

    /// Connect an owned-payload slot with a specific priority.
    /// High-priority slots fire before Normal, Normal before Low.
    pub fn connect_with_priority<F>(&self, slot: F, priority: Priority) -> ConnectionHandle
    where
        F: FnMut(Arc<T>) + Send + Sync + 'static,
    {
        self.insert_slot(SlotCallback::Owned(Box::new(slot)), false, priority)
    }

    /// Connect a borrowed-payload slot with a specific priority.
    pub fn connect_with_priority_ref<F>(&self, slot: F, priority: Priority) -> ConnectionHandle
    where
        F: FnMut(&T) + Send + Sync + 'static,
    {
        self.insert_slot(SlotCallback::Borrowed(Box::new(slot)), false, priority)
    }

    /// Connect a slot that is invoked once and then disconnected automatically.
    pub fn connect_once<F>(&self, slot: F) -> ConnectionHandle
    where
        F: FnMut(Arc<T>) + Send + Sync + 'static,
    {
        self.insert_slot(SlotCallback::Owned(Box::new(slot)), true, Priority::Normal)
    }

    /// Connect a borrowed-payload once-slot.
    pub fn connect_once_ref<F>(&self, slot: F) -> ConnectionHandle
    where
        F: FnMut(&T) + Send + Sync + 'static,
    {
        self.insert_slot(SlotCallback::Borrowed(Box::new(slot)), true, Priority::Normal)
    }

    /// Inserts one slot entry and records its place in the priority order.
    fn insert_slot(
        &self,
        callback: SlotCallback<T>,
        once: bool,
        priority: Priority,
    ) -> ConnectionHandle {
        let sequence = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        let handle = ConnectionHandle(sequence);
        write_lock(&self.inner.slots).insert(
            handle,
            SlotEntry {
                slot: Some(Arc::new(SlotSlot::new(callback))),
                once: AtomicBool::new(once),
                blocked: AtomicBool::new(false),
                priority,
            },
        );
        self.inner.push_order(handle, priority);
        handle
    }

    /// Connect a slot bound to a connection scope. It disconnects when the scope is dropped.
    pub fn connect_scoped<F>(&self, owner: &ConnectionScope, slot: F) -> ConnectionHandle
    where
        F: FnMut(Arc<T>) + Send + Sync + 'static,
    {
        let handle = self.connect(slot);
        self.track_owner(owner, handle);
        handle
    }

    /// Connect a borrowed-payload slot bound to a connection scope.
    pub fn connect_ref_scoped<F>(&self, owner: &ConnectionScope, slot: F) -> ConnectionHandle
    where
        F: FnMut(&T) + Send + Sync + 'static,
    {
        let handle = self.connect_ref(slot);
        self.track_owner(owner, handle);
        handle
    }

    /// Connect a once-slot bound to a connection scope.
    pub fn connect_once_scoped<F>(&self, owner: &ConnectionScope, slot: F) -> ConnectionHandle
    where
        F: FnMut(Arc<T>) + Send + Sync + 'static,
    {
        let handle = self.connect_once(slot);
        self.track_owner(owner, handle);
        handle
    }

    /// Connect a borrowed-payload once-slot bound to a connection scope.
    pub fn connect_once_ref_scoped<F>(&self, owner: &ConnectionScope, slot: F) -> ConnectionHandle
    where
        F: FnMut(&T) + Send + Sync + 'static,
    {
        let handle = self.connect_once_ref(slot);
        self.track_owner(owner, handle);
        handle
    }

    /// Disconnect slot by handle. Returns true if the handle was valid.
    pub fn disconnect(&self, handle: ConnectionHandle) -> bool {
        self.inner.disconnect(handle)
    }

    /// Disconnect all slots registered on this signal.
    pub fn disconnect_all(&self) {
        // Take the map under the lock and drop it **after** releasing. The entries
        // own the user closures' captures, so clearing while holding the write lock
        // would drop those captures with the lock held — a capture whose `Drop`
        // re-enters this signal (see [`SignalInner::disconnect`]) would then
        // self-deadlock. The guard is dropped at the end of the statement that
        // takes the map, and `drained` is destroyed with no lock held.
        let drained = core::mem::take(&mut *write_lock(&self.inner.slots));
        {
            let mut order = write_lock(&self.inner.order);
            for bucket in order.iter_mut() {
                bucket.clear();
            }
        }
        drop(drained);
    }

    /// Temporarily block a slot without disconnecting it. Returns true if the handle was valid.
    pub fn block(&self, handle: ConnectionHandle) -> bool {
        self.inner.block(handle)
    }

    /// Unblock a previously blocked slot. Returns true if the handle was valid.
    pub fn unblock(&self, handle: ConnectionHandle) -> bool {
        self.inner.unblock(handle)
    }

    /// Returns `Some(true/false)` if the handle exists, `None` if invalid.
    pub fn is_blocked(&self, handle: ConnectionHandle) -> Option<bool> {
        self.inner.is_blocked(handle)
    }

    /// Pauses every connection on this signal, returning the new nesting depth.
    ///
    /// An emit while paused delivers to nobody, including once-slots (they stay connected and
    /// fire after the pause is lifted). Use [`Self::silence`] for the RAII form, which pairs every
    /// `block_all` with an `unblock_all` even on an unwind.
    pub fn block_all(&self) -> usize {
        self.inner.block_all()
    }

    /// Lifts one level of [`Self::block_all`]. Returns `true` when no pause remains.
    pub fn unblock_all(&self) -> bool {
        self.inner.unblock_all()
    }

    /// Whether this signal is currently paused.
    pub fn is_paused(&self) -> bool {
        self.inner.is_paused()
    }

    /// Pauses this signal for the guard's lifetime.
    ///
    /// This is the shape a batch operation wants: create the guard, mutate the model, drop the
    /// guard, and emit one final change afterwards. Nested guards are counted, so an inner scope
    /// cannot resume delivery the outer scope is still holding.
    pub fn silence(&self) -> SignalSilenceGuard<T> {
        self.block_all();
        SignalSilenceGuard { signal: self.clone() }
    }

    /// Returns `true` if the handle is still connected (valid).
    pub fn is_connected(&self, handle: ConnectionHandle) -> bool {
        read_lock(&self.inner.slots).contains_key(&handle)
    }

    /// A process-unique identity for this signal instance.
    ///
    /// # Why an identity is needed
    ///
    /// Two signals of the same type and name are still different signals, and a query that
    /// asks "is *this* control's event wired?" must compare the actual signal, not merely its
    /// name. Without an identity, a subscription made on one instance's signal (an `A` that was
    /// wired) made every sibling instance (`B`, which was never wired) report itself wired, because
    /// the binder could only see that a forward existed for that *event name*. This is the address
    /// of the shared `SignalInner`, so all clones of one signal answer with the same value and a
    /// distinct signal answers with a different one.
    ///
    /// # Why an address rather than a counter
    ///
    /// The value is only ever compared for equality against another identity taken from a signal
    /// that is alive at the same time, so it never needs to be globally unique across the process's
    /// lifetime — only distinct between two live signals, which distinct `Arc` allocations are.
    /// It must not outlive the signal it was taken from; callers compare it while both signals are
    /// reachable (the binder stores it beside the handle it refers to, and only compares it while
    /// resolving a live control's own signal).
    pub fn identity(&self) -> usize {
        Arc::as_ptr(&self.inner) as usize
    }

    /// Change the priority of an existing connection. Returns true if the handle was valid.
    pub fn set_priority(&self, handle: ConnectionHandle, priority: Priority) -> bool {
        self.inner.set_priority(handle, priority)
    }

    /// Emit a cloned value to all connected (non-blocked) slots.
    ///
    /// The slot list is snapshotted under a read lock. Each slot is then looked
    /// up under a short map lock and invoked without holding the signal lock.
    /// Its callback has a per-slot mutex; a concurrent emit that finds it busy
    /// defers its value to that slot's pending queue rather than blocking and
    /// risking a cross-signal deadlock or dropping the value. Once-slots are
    /// removed under the map lock before their callback is invoked, so only one
    /// concurrent emit can claim them. Callbacks may safely call `connect`,
    /// `disconnect`, `disconnect_all`, `block`, `unblock`, or `emit` on **the
    /// same Signal** without deadlocking. Self-disconnect from within an ordinary
    /// callback is honored because the entry is removed from the map and never put back.
    ///
    /// Slots are invoked in priority order (High → Normal → Low).
    /// Blocked slots are skipped entirely.
    ///
    /// # Re-entrancy
    ///
    /// A slot that emits the **same** signal re-enters this function. The
    /// re-entrant pass deliberately skips any slot whose callback is currently
    /// executing. This makes recursive emission
    /// terminate rather than recurse without bound — a slot that emits the signal
    /// it is handling would otherwise loop forever.
    ///
    /// The observable consequence, and it is deliberate: **a re-entrant emit does
    /// not deliver to the slot(s) already on the stack.** It delivers to every other
    /// slot, and to slots connected after the outer pass took its snapshot.
    /// `a_re_entrant_emit_skips_the_slot_still_on_the_stack` pins this.
    ///
    /// # Concurrent emission from other threads
    ///
    /// Re-entrancy is a *same-thread* fact: the slot is on this thread's stack. An emit on a
    /// **different** thread is not re-entrancy, and the value it carries must not be dropped merely
    /// because this thread happens to be inside a callback. Each slot's callback lives behind its own
    /// mutex, so a concurrent emit defers its value to that slot and the running thread delivers it
    /// after the current callback; it never holds a signal-global lock (BLUE-issues E-21 and E-29).
    pub fn emit(&self, value: T) {
        // A borrow, not `Arc::new(value)`: the emit pass hands each slot a reference, and only
        // materialises a shared `Arc` if it reaches a legacy `connect(FnMut(Arc<T>))` slot.
        self.emit_inner(EmitValue::Borrowed(&value));
    }

    /// Emits the value `build` produces, and builds nothing when nobody is listening.
    ///
    /// # Why this exists
    ///
    /// `emit(self.text.clone())` clones the payload **before** the signal can answer "is anyone
    /// connected", so a control with no subscriber still pays for a payload it will drop. For the
    /// text-change family that payload is the value (up to a whole document), paid on every
    /// keystroke.
    ///
    /// With no slot connected `emit` iterates an empty map and stores nothing, so skipping the
    /// build is **observably identical**: no callback runs, no state is written, and the paused
    /// case is the same early return.
    ///
    /// # Cost
    ///
    /// One `slot_count()` read, which is the same short read lock `emit` takes anyway.
    pub fn emit_lazy(&self, build: impl FnOnce() -> T) {
        if self.slot_count() == 0 {
            return;
        }
        self.emit(build());
    }

    /// The emit pass: snapshot the slot list, then invoke each slot in priority order.
    fn emit_inner(&self, mut value: EmitValue<'_, T>) {
        // Whole-signal pause: a batch load can silence a `changed` signal without disconnecting it
        // or blocking each slot individually. Skipping the value entirely (rather than queueing
        // it) is the documented contract: the signal reports "something happened", and a paused
        // consumer will read the current state after the batch, so replaying intermediate values
        // would only make it do the same work repeatedly.
        if self.inner.is_paused() {
            return;
        }
        let identity = self.identity();

        // Fast path: a signal with exactly one subscriber has no order to compute, so the
        // snapshot buffer and the sort are pure overhead. That is the shape of nearly every
        // control signal — one handler on `value_changed` — and it used to pay a heap
        // allocation and a sort on every emit. The claim below is the same one the loop
        // performs, so blocked slots, once-slots and re-entrancy behave identically.
        let single_subscriber = {
            let slots = read_lock(&self.inner.slots);
            let mut handles = slots.keys();
            match (handles.next(), handles.next()) {
                (Some(&only), None) => Some(only),
                _ => None,
            }
        };
        if let Some(handle) = single_subscriber {
            self.deliver_to(identity, handle, &mut value);
            return;
        }

        // 1. Snapshot handles from the maintain-order buckets. No sort: `order` is kept in
        //    High → Normal → Low, and connection order within each bucket.
        //
        // The snapshot buffer is reused per thread (see `EMIT_SNAPSHOT`), so a multi-subscriber
        // emit does not allocate a `Vec` on every call. A re-entrant emit finds the buffer
        // borrowed and takes the local-`Vec` fallback below.
        let snapshot_is_reused = EMIT_SNAPSHOT.with(|cell| {
            let Ok(mut snapshot) = cell.try_borrow_mut() else {
                return false;
            };
            snapshot.clear();
            {
                let order = read_lock(&self.inner.order);
                for bucket in order.iter() {
                    snapshot.extend(bucket.iter().copied());
                }
            }

            // 2. Invoke each slot, in order. The guard intentionally lives across the callbacks:
            // a nested emit falls back to its own buffer rather than aliasing this one.
            for &handle in snapshot.iter() {
                self.deliver_to(identity, handle, &mut value);
            }
            true
        });
        if snapshot_is_reused {
            return;
        }

        let mut snapshot: Vec<ConnectionHandle> = Vec::new();
        {
            let order = read_lock(&self.inner.order);
            for bucket in order.iter() {
                snapshot.extend(bucket.iter().copied());
            }
        }
        for handle in snapshot {
            self.deliver_to(identity, handle, &mut value);
        }
    }

    /// Claim one slot from the map and run it.
    ///
    /// The claim happens under a single short write lock: a once-slot is removed there, so only
    /// one concurrent emit can own it, and a `blocked` entry is skipped without ever cloning its
    /// callback. The callback itself runs with **no signal lock held** — that is what removes the
    /// cross-signal lock cycle (E-29) — and behind its own per-slot mutex, which is what lets a
    /// concurrent emit defer its value instead of dropping it (E-21).
    fn deliver_to(&self, identity: usize, handle: ConnectionHandle, value: &mut EmitValue<'_, T>) {
        // Snapshot the slot under a **shared** lock and read the control flags atomically.
        //
        // # Why not a write lock per slot (W-P05)
        //
        // The old claim took `slots.write()` for every slot of every emit, so an N-slot signal
        // paid N exclusive acquisitions and concurrent emitters collided on all of them. Nothing
        // in the common path needs exclusivity: cloning the slot's `Arc` and reading `blocked`
        // are shared operations. Only a **once** slot needs to remove itself, and that is the one
        // case that upgrades to a write lock below.
        let (slot, was_once, priority) = {
            let slots = read_lock(&self.inner.slots);
            let Some(entry) = slots.get(&handle) else {
                return;
            };
            if entry.blocked.load(Ordering::Acquire) {
                return;
            }
            (entry.slot.clone(), entry.once.load(Ordering::Acquire), entry.priority)
        };
        let Some(slot) = slot else {
            // Disconnected by a prior callback in this pass.
            return;
        };
        if was_once {
            // Upgrade to the write lock only to claim the once slot. `swap` decides the winner:
            // exactly one emitter observes `true`, and only that emitter may deliver.
            let claimed = {
                let mut slots = write_lock(&self.inner.slots);
                match slots.get(&handle) {
                    Some(entry) if entry.once.swap(false, Ordering::AcqRel) => {
                        slots.remove(&handle);
                        true
                    }
                    _ => false,
                }
            };
            if !claimed {
                // Another emitter claimed it first (or it was disconnected meanwhile).
                return;
            }
            // A once-slot leaves both the map and the order bucket, so a later emit does not
            // walk a handle that no longer resolves.
            self.inner.remove_order(handle, priority);
        }

        // A same-thread re-entrant emit must skip the slot already on the stack: its callback is
        // executing on this very thread, so running it again would recurse without bound. The
        // documented contract is that the slot does not run twice from one stack. Cross-thread
        // callers are NOT skipped — they defer their value to the running thread (see `deliver`).
        if slot_running_here(identity, handle) {
            return;
        }

        // Record that this slot is executing on this thread before running it, so a nested emit of
        // the same signal skips it instead of recursing. The guard clears the marker on normal
        // return and on an unwind out of the callback.
        let _running = SlotRunning::new(identity, handle);

        // `deliver` takes the per-slot callback with `try_lock`: it runs the callback here when
        // free, and otherwise **defers** the value to the thread already running it. No lock is
        // held while another slot's lock is acquired, so a mutual cross-signal forward cannot
        // dead-lock, and a concurrent emit cannot drop its value (BLUE-issues E-21, E-29).
        let _ = slot.deliver(value);
    }

    /// Return number of currently connected slots.
    pub fn slot_count(&self) -> usize {
        read_lock(&self.inner.slots).len()
    }

    fn track_owner(&self, owner: &ConnectionScope, handle: ConnectionHandle) {
        let weak = Arc::downgrade(&self.inner);
        owner.track(Box::new(move || {
            if let Some(inner) = weak.upgrade() {
                let _ = inner.disconnect(handle);
            }
        }));
    }
}

/// RAII pause for one signal. Dropping it lifts exactly one [`Signal::block_all`] level.
#[must_use = "dropping the guard immediately lifts the pause it just created"]
pub struct SignalSilenceGuard<T: Clone + Send + 'static> {
    signal: Signal<T>,
}

impl<T: Clone + Send + 'static> SignalSilenceGuard<T> {
    /// Whether the signal is still paused (by this guard or an outer one).
    pub fn is_paused(&self) -> bool {
        self.signal.is_paused()
    }
}

impl<T: Clone + Send + 'static> Drop for SignalSilenceGuard<T> {
    fn drop(&mut self) {
        self.signal.unblock_all();
    }
}

impl<T: Clone + Send + 'static> Default for Signal<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Characterisation tests for [`Signal::emit`].
///
/// # Why these exist
///
/// `emit` is the hot path every one of the crate's ~184 `emit()` call sites goes
/// through, and it carries a subtle re-entrancy contract. The current implementation
/// does **not** take the callback out of the map and restore it around the call. Each
/// slot's callback lives behind its own per-slot `Mutex` ([`SlotSlot`]), and `emit`
/// snapshots the slot list under a short read lock, clones each slot's `Arc`, then runs
/// the callback with **no signal lock held**:
///
/// * taking the callback mutex with `try_lock` runs the callback on this thread;
/// * failing to take it means the slot is executing elsewhere, so the value is appended
///   to that slot's pending queue (never dropped, never blocked on) and the thread that
///   holds the callback delivers it before releasing.
///
/// Because no signal-global lock is ever held across a callback, re-entrant `connect` /
/// `disconnect` / `disconnect_all` / `block` / `unblock` / `emit` are all safe, and a
/// mutual cross-signal forward across threads cannot form a lock-order cycle. A single
/// **once**-slot is removed from the map in the same write-lock region that clones its
/// `Arc`, so only one concurrent emit can claim it. A same-thread re-entrant emit skips
/// the slot already on the stack (tracked in `EXECUTING_SLOTS`) so recursion terminates.
///
/// These tests pin the *current, documented* behaviour. They are deliberately
/// characterisation tests: if one fails after a change to `emit`, the change altered
/// observable semantics, and that must be a deliberate decision rather than a side
/// effect.
#[cfg(test)]
mod emit_behaviour_tests {
    use super::*;
    use crate::compat::lock;
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// Records the order in which slots ran, so ordering assertions read clearly.
    #[derive(Default)]
    struct Trace {
        entries: crate::compat::Mutex<alloc::vec::Vec<&'static str>>,
    }

    impl Trace {
        fn push(&self, label: &'static str) {
            lock(&self.entries).push(label);
        }

        fn snapshot(&self) -> alloc::vec::Vec<&'static str> {
            lock(&self.entries).clone()
        }
    }

    /// A callback that disconnects itself must not be invoked again, must not
    /// panic, and must not be resurrected.
    ///
    /// The per-slot design makes this safe: `disconnect` removes the entry from the map
    /// under the write lock while the callback runs with no signal lock held, and the
    /// callback is never reinserted, so the self-disconnect sticks. A naive "snapshot the
    /// callbacks and call them" loop that put each callback back afterwards would silently
    /// undo the disconnect.
    ///
    /// The handle has to be shared through an atomic, because it does not exist until
    /// `connect` returns — yet the closure passed to `connect` has to be able to name
    /// it. That ordering constraint is why this pattern is written out in full rather
    /// than hidden behind a helper.
    #[test]
    fn a_slot_may_disconnect_itself_from_inside_its_callback() {
        use core::sync::atomic::AtomicU64;

        let signal = Signal::<u32>::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let shared_handle = Arc::new(AtomicU64::new(0));

        let calls_self = Arc::clone(&calls);
        let signal_for_self = signal.clone();
        let handle_slot = Arc::clone(&shared_handle);
        let handle = signal.connect(move |_| {
            calls_self.fetch_add(1, Ordering::SeqCst);
            let own = ConnectionHandle(handle_slot.load(Ordering::SeqCst));
            assert!(
                signal_for_self.disconnect(own),
                "a callback must be able to find and remove its own handle"
            );
        });
        shared_handle.store(handle.0, Ordering::SeqCst);

        signal.emit(1);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "the slot must run exactly once");
        assert!(
            !signal.is_connected(handle),
            "self-disconnect must stick; the removed entry must not be reinstated"
        );

        // A second emit must not reach the disconnected slot.
        signal.emit(2);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "a self-disconnected slot must not be called by the next emit"
        );
    }

    /// A callback that disconnects a *later* slot must prevent that slot from running
    /// in the same emit pass — the snapshot is taken once, but membership is re-checked
    /// per slot before the call.
    #[test]
    fn a_slot_may_disconnect_a_later_slot_in_the_same_pass() {
        let signal = Signal::<u32>::new();
        let trace = Arc::new(Trace::default());

        let target = {
            let trace = Arc::clone(&trace);
            signal.connect(move |_| trace.push("target"))
        };

        let signal_for_cutter = signal.clone();
        let trace_first = Arc::clone(&trace);
        signal.connect_with_priority(
            move |_| {
                trace_first.push("cutter");
                signal_for_cutter.disconnect(target);
            },
            Priority::High,
        );

        signal.emit(1);

        assert_eq!(
            trace.snapshot(),
            alloc::vec!["cutter"],
            "the disconnected slot must be skipped in the same pass"
        );
    }

    /// A callback that connects a *new* slot must not cause that slot to run in the
    /// current pass: the handle list is snapshot before any callback runs.
    ///
    /// The newly connected slot runs on the *next* pass — but which position it holds
    /// is not asserted, because the slot map is a `HashMap` and its iteration order is
    /// unspecified. Asserting order here would make the test flake on a hash seed
    /// rather than catch a real regression.
    #[test]
    fn connecting_inside_a_callback_does_not_run_in_the_same_pass() {
        let signal = Signal::<u32>::new();
        let trace = Arc::new(Trace::default());

        let signal_for_adder = signal.clone();
        let trace_adder = Arc::clone(&trace);
        signal.connect(move |_| {
            trace_adder.push("adder");
            let trace_late = Arc::clone(&trace_adder);
            signal_for_adder.connect(move |_| trace_late.push("late"));
        });

        signal.emit(1);
        assert_eq!(
            trace.snapshot(),
            alloc::vec!["adder"],
            "a slot connected during emit must wait for the next emit"
        );

        lock(&trace.entries).clear();
        signal.emit(2);
        let mut order = trace.snapshot();
        order.sort_unstable();
        assert_eq!(
            order,
            alloc::vec!["adder", "late"],
            "both the original and the newly connected slot must run on the next emit"
        );
        // Two passes ran the adder, so it connected two new slots; plus itself = 3.
        // This is expected accumulation, not a leak: a slot that connects a slot on
        // every emit really does grow the signal.
        assert_eq!(signal.slot_count(), 3);
    }

    /// A re-entrant `emit` on the same signal must not deadlock, and must skip the slot
    /// that is still on the stack.
    ///
    /// # What this pins
    ///
    /// A slot that is currently executing on this thread is recorded in `EXECUTING_SLOTS`,
    /// and a nested emit of the same signal skips any slot recorded there. This is what
    /// makes recursion terminate: without it, a slot that emits the signal it is handling
    /// would recurse without bound. (The check is *same-thread*; an emit on another thread
    /// is not re-entrancy and defers its value to the running thread instead — see
    /// `SlotSlot::deliver`.)
    ///
    /// The test asserts both halves: the nested pass ran at all (so the skip is not
    /// just "nothing happened"), and it ran a *different* slot while excluding the one
    /// on the stack.
    #[test]
    fn a_re_entrant_emit_skips_the_slot_still_on_the_stack() {
        let signal = Signal::<u32>::new();
        let trace = Arc::new(Trace::default());
        let nested_seen = Arc::new(AtomicUsize::new(0));

        // A second slot, at a lower priority, so the recursive slot runs first.
        {
            let trace = Arc::clone(&trace);
            let nested = Arc::clone(&nested_seen);
            signal.connect_with_priority(
                move |_| {
                    trace.push("observer");
                    nested.fetch_add(1, Ordering::SeqCst);
                },
                Priority::Low,
            );
        }

        let signal_for_reentry = signal.clone();
        let trace_recur = Arc::clone(&trace);
        let depth = Arc::new(AtomicUsize::new(0));
        let depth_inner = Arc::clone(&depth);
        signal.connect_with_priority(
            move |_| {
                trace_recur.push("recur");
                if depth_inner.fetch_add(1, Ordering::SeqCst) == 0 {
                    // Re-enter once. The re-entrant pass must skip *this* slot (it is on
                    // the stack) and must therefore reach the observer without looping.
                    signal_for_reentry.emit(0);
                }
            },
            Priority::High,
        );

        signal.emit(1);

        let order = trace.snapshot();
        assert_eq!(
            order.iter().filter(|l| **l == "recur").count(),
            1,
            "the recursive slot must run once, not twice: {order:?}"
        );
        assert!(
            order.iter().filter(|l| **l == "observer").count() >= 2,
            "the re-entrant pass must still reach the other slot: {order:?}"
        );
        assert_eq!(
            nested_seen.load(Ordering::SeqCst),
            2,
            "the observer must have been called by both the outer and the nested pass"
        );
    }

    /// A `once` slot runs on the first emit and is gone afterwards.
    #[test]
    fn a_once_slot_runs_once_and_is_removed() {
        let signal = Signal::<u32>::new();
        let calls = Arc::new(AtomicUsize::new(0));

        let calls_once = Arc::clone(&calls);
        let handle = signal.connect_once(move |_| {
            calls_once.fetch_add(1, Ordering::SeqCst);
        });

        signal.emit(1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(!signal.is_connected(handle), "a once slot must be removed after it runs");

        signal.emit(2);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "a once slot must not run twice");
    }

    /// Concurrent emitters must not both claim a once-slot from the same snapshot.
    #[test]
    fn concurrent_emits_claim_a_once_slot_only_once() {
        use std::sync::Barrier;

        const ROUNDS: usize = 200;
        let signal = Signal::<u32>::new();
        let start = Arc::new(Barrier::new(3));
        let done = Arc::new(Barrier::new(3));
        let mut workers = Vec::new();

        for _ in 0..2 {
            let worker_signal = signal.clone();
            let worker_start = Arc::clone(&start);
            let worker_done = Arc::clone(&done);
            workers.push(std::thread::spawn(move || {
                for round in 0..ROUNDS {
                    worker_start.wait();
                    worker_signal.emit(round as u32);
                    worker_done.wait();
                }
            }));
        }

        for _ in 0..ROUNDS {
            let calls = Arc::new(AtomicUsize::new(0));
            let calls_once = Arc::clone(&calls);
            let handle = signal.connect_once(move |_| {
                calls_once.fetch_add(1, Ordering::SeqCst);
            });

            start.wait();
            done.wait();
            assert_eq!(
                calls.load(Ordering::SeqCst),
                1,
                "simultaneous emitters must invoke a once-slot exactly once"
            );
            assert!(!signal.is_connected(handle), "the once-slot must be removed");
        }

        for worker in workers {
            worker.join().expect("emit worker must not panic");
        }
    }

    /// Values deferred while a callback is busy must retain their arrival order.
    #[test]
    fn concurrent_pending_values_are_delivered_fifo() {
        use std::sync::Barrier;

        let signal = Signal::<u32>::new();
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let observed = Arc::new(std::sync::Mutex::new(Vec::new()));

        let slot_entered = Arc::clone(&entered);
        let slot_release = Arc::clone(&release);
        let slot_observed = Arc::clone(&observed);
        signal.connect(move |value| {
            let value = *value;
            slot_observed.lock().unwrap().push(value);
            if value == 1 {
                slot_entered.wait();
                slot_release.wait();
            }
        });

        let worker_signal = signal.clone();
        let worker = std::thread::spawn(move || worker_signal.emit(1));
        entered.wait();
        signal.emit(2);
        signal.emit(3);
        release.wait();
        worker.join().expect("the in-flight emitter must complete");

        assert_eq!(*observed.lock().unwrap(), vec![1, 2, 3]);
    }

    /// A value deferred as the active drainer is finishing must still be delivered before the
    /// deferring emitter returns (E-21 hand-off window).
    ///
    /// The FIFO test above releases only after both deferred emits have enqueued, so it never
    /// exercises the window the earlier "drain until empty then release" loop left open: a push
    /// landing after the drainer's last failed pop but before it released the callback. Here the
    /// deferred emit is raced against the drainer's exit, and the assertion requires that the
    /// second value is delivered as a consequence of the emit itself — not merely present once a
    /// later emit happens to flush it.
    #[test]
    fn a_value_deferred_as_the_drainer_exits_is_still_delivered() {
        use std::sync::Barrier;

        let signal = Signal::<u32>::new();
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let observed = Arc::new(std::sync::Mutex::new(Vec::new()));

        let slot_entered = Arc::clone(&entered);
        let slot_release = Arc::clone(&release);
        let slot_observed = Arc::clone(&observed);
        signal.connect(move |value| {
            let value = *value;
            slot_observed.lock().unwrap().push(value);
            if value == 1 {
                slot_entered.wait();
                slot_release.wait();
            }
        });

        let worker_signal = signal.clone();
        let worker = std::thread::spawn(move || worker_signal.emit(1));
        entered.wait();
        // Deferred while the first emit holds the callback, then let the drainer finish. The value
        // must be delivered by this deferred emit's own hand-off, with no further emit afterwards.
        let deferred_signal = signal.clone();
        let deferred = std::thread::spawn(move || deferred_signal.emit(2));
        release.wait();
        deferred.join().expect("the deferred emitter must complete");
        worker.join().expect("the in-flight emitter must complete");

        assert_eq!(
            *observed.lock().unwrap(),
            vec![1, 2],
            "the value deferred during the drainer's exit must be delivered"
        );
    }

    /// Blocked slots are skipped, and unblocking restores them.
    #[test]
    fn a_blocked_slot_is_skipped_and_unblocking_restores_it() {
        let signal = Signal::<u32>::new();
        let calls = Arc::new(AtomicUsize::new(0));

        let calls_inner = Arc::clone(&calls);
        let handle = signal.connect(move |_| {
            calls_inner.fetch_add(1, Ordering::SeqCst);
        });

        assert!(signal.block(handle));
        signal.emit(1);
        assert_eq!(calls.load(Ordering::SeqCst), 0, "a blocked slot must not run");
        assert!(signal.is_connected(handle), "blocking must not disconnect");

        assert!(signal.unblock(handle));
        signal.emit(2);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "an unblocked slot must run again");
    }

    /// The single-subscriber fast path must keep the two contracts the snapshot loop was the
    /// only test of: a once-slot is removed before it runs, and a nested emit from inside the
    /// callback does not re-enter it.
    ///
    /// `emit_inner` now skips the snapshot buffer and the sort when a signal has exactly one
    /// subscriber, which is the shape of nearly every control signal. Those two behaviours are
    /// what a fast path can silently lose, so they are pinned against that shape specifically.
    #[test]
    fn a_single_subscriber_still_honours_once_and_re_entrancy() {
        let signal = Signal::<u32>::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let nested = Arc::new(AtomicUsize::new(0));

        let calls_inner = Arc::clone(&calls);
        let nested_inner = Arc::clone(&nested);
        let again = signal.clone();
        signal.connect_once(move |_| {
            calls_inner.fetch_add(1, Ordering::SeqCst);
            nested_inner.fetch_add(1, Ordering::SeqCst);
            again.emit(99);
        });

        signal.emit(1);

        assert_eq!(calls.load(Ordering::SeqCst), 1, "a once-slot runs exactly once");
        assert_eq!(
            nested.load(Ordering::SeqCst),
            1,
            "the nested emit must not re-enter the slot that is still on the stack"
        );
        assert_eq!(signal.slot_count(), 0, "a once-slot is removed by its own emit");
    }

    /// Slots run in priority order, and equal priorities preserve a stable order.
    ///
    /// A `HashMap` has no iteration order, so this is what the `sort_by_key` in
    /// `emit` actually buys: without it the order across a multi-slot signal would be
    /// arbitrary and this test would flake rather than fail honestly.
    #[test]
    fn slots_run_in_priority_order() {
        let signal = Signal::<u32>::new();
        let trace = Arc::new(Trace::default());

        for (label, priority) in [
            ("low", Priority::Low),
            ("normal", Priority::Normal),
            ("high", Priority::High),
            ("normal2", Priority::Normal),
        ] {
            let trace = Arc::clone(&trace);
            signal.connect_with_priority(move |_| trace.push(label), priority);
        }

        signal.emit(1);
        let order = trace.snapshot();

        assert_eq!(order.first(), Some(&"high"), "High must run first");
        assert_eq!(order.last(), Some(&"low"), "Low must run last");
        assert_eq!(order.len(), 4, "every non-blocked slot must run exactly once, got {order:?}");
    }

    /// Changing a connection's priority mid-emit must not corrupt the pass: the
    /// snapshot's order is fixed when emit starts.
    #[test]
    fn set_priority_inside_a_callback_does_not_reorder_the_current_pass() {
        let signal = Signal::<u32>::new();
        let trace = Arc::new(Trace::default());

        let later = {
            let trace = Arc::clone(&trace);
            signal.connect_with_priority(move |_| trace.push("later"), Priority::Low)
        };

        let signal_for_bump = signal.clone();
        let trace_first = Arc::clone(&trace);
        signal.connect_with_priority(
            move |_| {
                trace_first.push("first");
                // Promote the low-priority slot to High. The current pass already
                // snapshotted the order, so this must not move it ahead of us.
                signal_for_bump.set_priority(later, Priority::High);
            },
            Priority::High,
        );

        signal.emit(1);
        assert_eq!(
            trace.snapshot(),
            alloc::vec!["first", "later"],
            "the pass order is fixed at snapshot time"
        );
    }

    /// `disconnect_all` from inside a callback must stop the remaining slots.
    #[test]
    fn disconnect_all_inside_a_callback_stops_the_rest_of_the_pass() {
        let signal = Signal::<u32>::new();
        let trace = Arc::new(Trace::default());

        {
            let trace = Arc::clone(&trace);
            signal.connect_with_priority(move |_| trace.push("second"), Priority::Normal);
        }

        let signal_for_clear = signal.clone();
        let trace_first = Arc::clone(&trace);
        signal.connect_with_priority(
            move |_| {
                trace_first.push("first");
                signal_for_clear.disconnect_all();
            },
            Priority::High,
        );

        signal.emit(1);
        assert_eq!(
            trace.snapshot(),
            alloc::vec!["first"],
            "slots after disconnect_all must be skipped"
        );
        assert_eq!(signal.slot_count(), 0u64 as usize, "no slots must remain");
    }

    /// Dropping a `ConnectionScope` disconnects the connections registered through it,
    /// including one whose callback is currently running.
    #[test]
    fn a_scoped_connection_is_dropped_with_its_scope() {
        let signal = Signal::<u32>::new();
        let calls = Arc::new(AtomicUsize::new(0));

        {
            let scope = ConnectionScope::new();
            let calls_inner = Arc::clone(&calls);
            signal.connect_scoped(&scope, move |_| {
                calls_inner.fetch_add(1, Ordering::SeqCst);
            });
            signal.emit(1);
            assert_eq!(calls.load(Ordering::SeqCst), 1, "the scoped slot must run while alive");
        }

        signal.emit(2);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "the scoped slot must be gone once its scope drops"
        );
    }

    /// Equal-priority slots fire in **connection order**, not in the map's arbitrary order.
    ///
    /// # What this pins
    ///
    /// The module documents "inside each bucket, slots fire in insertion order". The snapshot is
    /// taken from a `HashMap`, whose iteration order is unspecified, so before the `sequence`
    /// tie-breaker the within-priority order was the map's and could differ between runs or map
    /// layouts. This connects several slots at one priority and asserts the run order is exactly the
    /// connection order; it also re-connects after removals to exercise a rearranged map.
    #[test]
    fn equal_priority_slots_fire_in_connection_order() {
        let signal = Signal::<u32>::new();
        let trace = Arc::new(Trace::default());

        let mut handles = alloc::vec::Vec::new();
        for label in ["first", "second", "third", "fourth"] {
            let trace = Arc::clone(&trace);
            handles.push(signal.connect(move |_| trace.push(label)));
        }

        signal.emit(1);
        assert_eq!(
            trace.snapshot(),
            alloc::vec!["first", "second", "third", "fourth"],
            "same-priority slots must run in connection order"
        );

        // Disconnect the first two, then connect a fresh slot. The map is now sparse, so its
        // iteration order is very unlikely to coincide with the surviving connection order; the new
        // slot is the one that records into a second trace.
        signal.disconnect(handles[0]);
        signal.disconnect(handles[1]);
        let trace2 = Arc::new(Trace::default());
        {
            let trace2 = Arc::clone(&trace2);
            signal.connect(move |_| trace2.push("fifth"));
        }
        signal.emit(2);
        // `third` and `fourth` still run, but they append to `trace`; the surviving order there is
        // what pins the tie-break after the map has been rearranged.
        assert_eq!(
            trace.snapshot(),
            alloc::vec!["first", "second", "third", "fourth", "third", "fourth"],
            "the two surviving original slots must run in connection order"
        );
        assert_eq!(trace2.snapshot(), alloc::vec!["fifth"], "the new slot must run once");
    }

    /// A slot that unwinds must not leave the signal with "a slot that counts but never runs".
    ///
    /// # What this pins
    ///
    /// The slot's entry stays in the map for the whole call (only `once` slots are removed,
    /// and they are removed before the callback runs). A callback that panics unwinds
    /// through `emit`, but the entry is untouched, so `slot_count` is unchanged and a later
    /// emit still finds it. The per-slot callback mutex is left poisoned by the unwind;
    /// `deliver` takes it with `try_lock_recover`, which recovers a poisoned lock, so the
    /// next emit reaches the slot rather than treating it as busy/dead.
    #[test]
    fn a_panicking_slot_is_restored_so_later_emits_still_reach_it() {
        let signal = Signal::<u32>::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let should_panic = Arc::new(core::sync::atomic::AtomicBool::new(true));

        let calls_slot = Arc::clone(&calls);
        let panic_flag = Arc::clone(&should_panic);
        signal.connect(move |_| {
            calls_slot.fetch_add(1, Ordering::SeqCst);
            if panic_flag.load(Ordering::SeqCst) {
                panic!("deliberate unwind from a slot callback");
            }
        });

        // The first emit unwinds; the host catches it, exactly as a GUI host would.
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| signal.emit(1)));
        assert!(caught.is_err(), "the callback must have unwound");

        // The slot is still present (its entry was never removed) and a later emit reaches it.
        assert_eq!(signal.slot_count(), 1, "the slot must still be counted after an unwind");
        should_panic.store(false, Ordering::SeqCst);
        signal.emit(2);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "the slot must run on the next emit, not be left as a dead entry"
        );
    }

    /// A concurrent emit on another thread must deliver, not be silently dropped.
    ///
    /// # The defect this pins (BLUE-issue E-21)
    ///
    /// An earlier revision took a slot's callback out of the map while it ran. A second emit
    /// running **concurrently on another thread** therefore found `callback == None` for an entry
    /// that was still connected and not blocked, and skipped it: the value was lost with no queue,
    /// error or diagnostic. Each slot's callback now lives behind its own mutex with a pending
    /// queue; a concurrent emit that finds the callback busy appends its value to that queue and the
    /// running thread delivers it before releasing, so nothing is dropped and no signal-global lock
    /// is held across a callback (which would re-introduce the cross-signal deadlock, BLUE-issue
    /// E-29).
    ///
    /// The first callback is held open on a barrier so the second emit is *guaranteed* to overlap it
    /// rather than merely likely to; the test is deterministic, not timing-dependent.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn a_concurrent_emit_is_delivered_rather_than_silently_dropped() {
        use std::sync::Barrier;

        let signal = Signal::<u32>::new();
        let delivered = Arc::new(AtomicUsize::new(0));
        // Two barriers: the callback signals it has started, then waits for the main thread to say
        // its second emit has been issued (or is blocked waiting for the serialisation lock).
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));

        let delivered_slot = Arc::clone(&delivered);
        let entered_slot = Arc::clone(&entered);
        let release_slot = Arc::clone(&release);
        signal.connect(move |_| {
            delivered_slot.fetch_add(1, Ordering::SeqCst);
            // Only the first delivery blocks; the second must pass straight through.
            if delivered_slot.load(Ordering::SeqCst) == 1 {
                entered_slot.wait();
                release_slot.wait();
            }
        });

        let worker_signal = signal.clone();
        let worker = std::thread::spawn(move || {
            worker_signal.emit(1);
        });

        // Wait until the worker is inside the callback (holding the per-slot callback mutex).
        entered.wait();

        // Now emit a second value from this thread. Before the fix this found the callback taken and
        // dropped the value; now it is queued on the busy slot and delivered by the running thread
        // once its callback returns.
        let emitter_signal = signal.clone();
        let emitter = std::thread::spawn(move || {
            emitter_signal.emit(2);
        });

        // Let the first callback finish so the second emit can proceed, then join both threads.
        release.wait();
        worker.join().expect("the worker thread must not panic");
        emitter.join().expect("the emitter thread must not panic");

        assert_eq!(
            delivered.load(Ordering::SeqCst),
            2,
            "both emits must reach the connected slot; a dropped value is the silent-loss defect"
        );
    }

    /// Two signals that forward into each other across threads must both finish.
    ///
    /// # The defect this pins (BLUE-issue E-29)
    ///
    /// The E-21 fix serialised a whole emit on a **signal-level** mutex. When thread T1 ran `A`'s
    /// callback and, inside it, emitted `B`, while T2 ran `B`'s callback and emitted `A`, T1 held
    /// `A`'s lock waiting for `B`'s while T2 held `B`'s waiting for `A`'s \u2014 a lock-order cycle that
    /// never resolves. Locks are now **per slot** and none is held across the callback, so the two
    /// forwards run in a per-call order that cannot cycle.
    ///
    /// The test uses a two-thread barrier so both callbacks are provably inside their first
    /// delivery before either forwards, and bounded channel receives so a regression fails as a
    /// timeout rather than hanging the suite.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn cross_signal_forwards_across_threads_do_not_deadlock() {
        use std::sync::mpsc;
        use std::sync::Barrier;
        use std::time::Duration;

        let a = Signal::<u32>::new();
        let b = Signal::<u32>::new();
        // Both threads announce they are inside their first callback, then proceed together.
        let both_inside = Arc::new(Barrier::new(2));

        // A's slot forwards payload 1 to B with payload 2 (only for payload 1, so the forward is not
        // an unbounded recursion: payload 2's delivery does not forward again).
        let b_for_a = b.clone();
        let barrier_a = Arc::clone(&both_inside);
        a.connect(move |value: Arc<u32>| {
            if *value == 1 {
                barrier_a.wait();
                b_for_a.emit(2);
            }
        });
        let a_for_b = a.clone();
        let barrier_b = Arc::clone(&both_inside);
        b.connect(move |value: Arc<u32>| {
            if *value == 1 {
                barrier_b.wait();
                a_for_b.emit(2);
            }
        });

        let (done_tx_1, done_rx_1) = mpsc::channel();
        let (done_tx_2, done_rx_2) = mpsc::channel();
        let a1 = a.clone();
        let b2 = b.clone();
        let t1 = std::thread::spawn(move || {
            a1.emit(1);
            let _ = done_tx_1.send(());
        });
        let t2 = std::thread::spawn(move || {
            b2.emit(1);
            let _ = done_tx_2.send(());
        });

        assert!(
            done_rx_1.recv_timeout(Duration::from_secs(5)).is_ok(),
            "thread 1 must complete: a mutual cross-signal forward must not dead-lock"
        );
        assert!(
            done_rx_2.recv_timeout(Duration::from_secs(5)).is_ok(),
            "thread 2 must complete: a mutual cross-signal forward must not dead-lock"
        );
        t1.join().expect("thread 1 must not panic");
        t2.join().expect("thread 2 must not panic");
    }
}

/// Characterisation tests for the "no user value is dropped under an internal
/// lock" invariant (BLUE-issue N-S-30).
///
/// # The defect these pin
///
/// `disconnect` removed a slot's entry inside the same expression that held the
/// slot-map write lock, and `disconnect_all` cleared the map under the lock. Both
/// dropped the entry — and with it the slot's `Arc<SlotSlot<T>>`, hence the user
/// closure and everything it captured — while the lock was held. If a captured
/// value's `Drop` re-enters the signal (an `Arc<ConnectionScope>` whose last
/// reference drops calls its registered disconnector, which calls `disconnect`),
/// the second acquisition deadlocks on the non-reentrant write lock.
///
/// Each test drives the re-entrant path on a worker thread and waits on a bounded
/// channel, so a regression fails as a timeout rather than hanging the suite.
#[cfg(all(test, not(alloc_frugal)))]
mod drop_outside_lock_tests {
    use super::*;
    use alloc::sync::Arc;
    use std::sync::mpsc;
    use std::time::Duration;

    /// The timeout every bounded join waits on. A deadlocked worker never sends, so
    /// the assert fails rather than the test process hanging.
    const BOUND: Duration = Duration::from_secs(5);

    /// Builds the re-entrant trap: a scope that owns a disconnector for `scoped_handle`,
    /// with its only remaining strong reference held by the closure connected at
    /// `capture_handle`. Dropping that closure runs `ConnectionScope::drop`, whose
    /// disconnector re-enters `disconnect` — the cycle the fix must survive.
    ///
    /// Returns the capture handle; `scoped_handle` is connected here and needs no
    /// caller.
    fn arm_reentrant_scope(signal: &Signal<u32>) -> ConnectionHandle {
        let scope = Arc::new(ConnectionScope::new());
        // `connect_scoped` registers a disconnector inside `scope` that disconnects
        // this handle. That is the closure that re-enters the signal when the scope
        // drops.
        let _scoped_handle = signal.connect_scoped(&scope, |_| {});
        // A second connection whose closure holds the last strong reference to the
        // scope. Disconnecting it drops that reference.
        let captured = Arc::clone(&scope);
        let capture_handle = signal.connect(move |_| {
            // Keep the scope alive for the slot's lifetime; the point is the capture,
            // not any action it takes.
            let _ = &captured;
        });
        // Drop the local strong reference so the captured clone in the closure is the
        // last one. Without this the scope would outlive the closure and the trap
        // would not arm.
        drop(scope);
        capture_handle
    }

    /// A single `disconnect` that frees a re-entrant capture must complete.
    #[test]
    fn disconnecting_a_capture_that_reenters_still_completes() {
        let signal = Signal::<u32>::new();
        let handle = arm_reentrant_scope(&signal);

        let (done_tx, done_rx) = mpsc::channel();
        let worker_signal = signal.clone();
        let worker = std::thread::spawn(move || {
            // With the entry removed under the lock and dropped after release, this
            // returns; before the fix the scope's drop re-entered the held lock.
            let removed = worker_signal.disconnect(handle);
            let _ = done_tx.send(removed);
        });

        let removed = done_rx
            .recv_timeout(BOUND)
            .expect("disconnect must complete without dropping the capture under the slot lock");
        assert!(removed, "the capture handle was connected, so disconnect must report true");
        worker.join().expect("the disconnect worker must not panic");
        assert_eq!(
            signal.slot_count(),
            0,
            "dropping the capture also frees the scope, whose disconnector removes the scoped slot"
        );
    }

    /// `disconnect_all` that frees a re-entrant capture must complete.
    #[test]
    fn disconnect_all_with_a_reentrant_capture_still_completes() {
        let signal = Signal::<u32>::new();
        let _ = arm_reentrant_scope(&signal);

        let (done_tx, done_rx) = mpsc::channel();
        let worker_signal = signal.clone();
        let worker = std::thread::spawn(move || {
            worker_signal.disconnect_all();
            let _ = done_tx.send(());
        });

        assert!(
            done_rx.recv_timeout(BOUND).is_ok(),
            "disconnect_all must complete without dropping captures under the slot lock"
        );
        worker.join().expect("the disconnect_all worker must not panic");
        assert_eq!(signal.slot_count(), 0, "every slot must be gone");
    }

    /// A once-slot that is removed by a normal emit while it holds a re-entrant
    /// capture must not deadlock: the once path also drops the entry under the map
    /// lock, after cloning the slot `Arc`, so this pins that the clone keeps the user
    /// value alive until after the lock — i.e. the capture is not destroyed early.
    #[test]
    fn a_once_slot_with_a_reentrant_capture_is_removed_safely() {
        let signal = Signal::<u32>::new();
        let scope = Arc::new(ConnectionScope::new());
        let after = signal.connect_scoped(&scope, |_| {});
        let scoped_signal = signal.clone();
        let captured = Arc::clone(&scope);
        signal.connect_once(move |_| {
            let _ = &captured;
            // Reaching this body proves the once entry survived the claim and that
            // the emit did not run it while holding a lock the capture could re-enter.
            let _ = scoped_signal.is_connected(after);
        });
        drop(scope);

        let (done_tx, done_rx) = mpsc::channel();
        let worker_signal = signal.clone();
        let worker = std::thread::spawn(move || {
            worker_signal.emit(1);
            let _ = done_tx.send(());
        });
        assert!(
            done_rx.recv_timeout(BOUND).is_ok(),
            "a once slot whose capture can re-enter must not deadlock the emit"
        );
        worker.join().expect("the emit worker must not panic");
    }

    /// Clearing a scope must not run its disconnectors while holding the scope lock.
    ///
    /// A disconnector removes a slot whose closure owns a value whose `Drop` calls
    /// `scope.clear()` again. Running the disconnector under the scope's own mutex
    /// made that nested `clear` re-lock the same non-reentrant mutex and deadlock;
    /// draining the disconnectors out before invoking them removes the cycle.
    #[test]
    fn clearing_a_scope_whose_capture_reenters_clear_still_completes() {
        use core::time::Duration;
        use std::sync::mpsc;

        /// A value that asks its scope to clear when dropped — the re-entrant capture.
        struct ReentrantClear {
            scope: Arc<ConnectionScope>,
        }
        impl Drop for ReentrantClear {
            fn drop(&mut self) {
                self.scope.clear();
            }
        }

        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let signal = Signal::<u32>::new();
            let scope = Arc::new(ConnectionScope::new());
            // Two tracked slots. The first is harmless; the second's closure owns a
            // value that re-enters `clear` when it is dropped — which is exactly what
            // happens when a disconnector removes that slot.
            signal.connect_scoped(&scope, |_| {});
            let for_slot = Arc::clone(&scope);
            signal.connect_scoped(&scope, move |_| {
                let _reentrant = ReentrantClear { scope: Arc::clone(&for_slot) };
                let _ = &_reentrant;
            });
            // Clear explicitly while the scope itself is still alive. `drop(scope)`
            // could never reach zero here because the captured value holds a clone of
            // the same scope — which is precisely why the explicit `clear` is the path
            // the re-entrant trap can reach.
            scope.clear();
            let _ = done_tx.send(signal.slot_count());
        });

        let slots = done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("a scope clear/auto-clear must not deadlock on a re-entrant disconnector");
        assert_eq!(slots, 0, "every tracked slot must be disconnected by the scope");
        worker.join().expect("the scope worker must not panic");
    }

    /// The ordinary, non-re-entrant paths keep working: disconnect of an unknown
    /// handle, and clear on an empty signal.
    #[test]
    fn plain_disconnect_and_clear_still_behave() {
        let signal = Signal::<u32>::new();
        assert!(
            !signal.disconnect(ConnectionHandle(u64::MAX)),
            "an unknown handle must report false"
        );
        signal.disconnect_all();
        assert_eq!(signal.slot_count(), 0);

        let handle = signal.connect(|_| {});
        assert!(signal.is_connected(handle));
        assert!(signal.disconnect(handle), "a known handle must report true");
        assert!(!signal.is_connected(handle));
    }

    /// `connect_ref` is the borrowed-payload form: it must observe exactly the value
    /// `emit` carried, and — the reason it exists — it must share the emit pass with the
    /// legacy `Arc`-payload form without either kind missing a delivery (CORE-N02).
    #[test]
    fn borrowed_and_owned_slots_both_receive_every_emit() {
        let signal = Signal::<String>::new();
        let borrowed = Arc::new(crate::compat::Mutex::new(alloc::vec::Vec::new()));
        let owned = Arc::new(core::sync::atomic::AtomicUsize::new(0));

        let borrowed_sink = Arc::clone(&borrowed);
        signal.connect_ref(move |value: &String| {
            lock(&borrowed_sink).push(value.clone());
        });
        signal.connect({
            let owned = Arc::clone(&owned);
            move |value: Arc<String>| {
                assert!(!value.is_empty());
                owned.fetch_add(1, Ordering::SeqCst);
            }
        });

        signal.emit(String::from("first"));
        signal.emit(String::from("second"));

        assert_eq!(
            lock(&borrowed).as_slice(),
            &[String::from("first"), String::from("second")],
            "a borrowed slot must see every emitted value, in order"
        );
        assert_eq!(
            owned.load(Ordering::SeqCst),
            2,
            "an owned slot sharing the same emit pass must receive both values"
        );
    }

    /// `connect_once_ref` must run once and then release the slot, the same contract as
    /// the `Arc`-payload `connect_once`.
    #[test]
    fn a_once_ref_slot_runs_exactly_once() {
        let signal = Signal::<u32>::new();
        let calls = Arc::new(core::sync::atomic::AtomicUsize::new(0));
        let seen = Arc::new(crate::compat::Mutex::new(alloc::vec::Vec::new()));

        {
            let calls = Arc::clone(&calls);
            let seen = Arc::clone(&seen);
            signal.connect_once_ref(move |value: &u32| {
                calls.fetch_add(1, Ordering::SeqCst);
                lock(&seen).push(*value);
            });
        }

        signal.emit(7);
        signal.emit(8);

        assert_eq!(calls.load(Ordering::SeqCst), 1, "a once-slot must run once");
        assert_eq!(lock(&seen).as_slice(), &[7]);
        assert_eq!(signal.slot_count(), 0, "the once-slot must leave the map");
    }
}
