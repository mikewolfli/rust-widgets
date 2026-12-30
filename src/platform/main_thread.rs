// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Work any thread may hand to the loop's own thread.
//!
//! # The problem this solves
//!
//! A host that is not driving the loop still wants things done *on* it: end the session after a
//! deadline (a smoke test that must terminate itself), refresh a status line, poll something the
//! toolkit wants read on its own thread. Every toolkit has its own timer API for that
//! (`NSTimer`, `glib::timeout_add`, `SetTimer`) — and none of them may be *created* from another
//! thread, which is exactly the situation a watcher thread is in.
//!
//! # Why the frame tick is the executor
//!
//! The same seam that makes a cross-thread stop work ([`crate::platform::stop`]): every loop this
//! library owns calls [`crate::drive_frame`] on the thread that owns it, so a queue read there runs
//! its work on that thread — without the library creating a toolkit timer, and without any
//! per-backend code. On AppKit that is the per-window `NSTimer`; on GTK the `glib` timeout
//! closure; everywhere else the loop's own iteration.
//!
//! # Precision, and what a caller may rely on
//!
//! `after` is a **lower bound**. Work becomes due at its deadline and runs on the next frame that
//! follows. The frame cadence is two-tiered since G-503: while a frame is owed the loops run at
//! `FRAME_INTERVAL_MS` (~16 ms), and a still window
//! blocks until a wake or the idle backstop
//! (`IDLE_FRAME_INTERVAL_MS`, 100 ms).
//! `schedule_in` calls `crate::platform::frame_wait::wake`, so the work is still observed
//! immediately on every backend whose loop that call can reach — the polling loops through the
//! condition variable, GTK and Win32 through their wake hooks (PL3-4). On AppKit, whose loop has
//! no cross-thread wake, the latency of scheduled work is bounded by the idle backstop rather than
//! by one frame. A caller that needs sub-frame precision wants a toolkit timer, not this.
//!
//! # Repeating work
//!
//! There is no repeating form on purpose. A callback that wants to run again calls
//! `schedule_in` again at its end, which is one line and makes the *interval* the caller's
//! explicit choice rather than a second mechanism with its own drift (principles #54/#101).

// Standard-library types on purpose, and the module is `#[cfg(not(alloc_frugal))]`: the queue
// needs an allocator, and the profiles that have one are exactly the ones with a platform loop to
// hand work to. A `mini`/`embedded` build has no loop that could run it, so it does not get the
// entry point either — an honest absence rather than a function that always answers `false`.
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::compat::Instant;

/// A callback waiting for the loop's next frame at or after its deadline.
struct Due {
    /// When the work may run. `now` is read once, when the work is queued, so a caller's clock
    /// (not the loop's) decides the deadline.
    at: Instant,
    /// The work. Boxed because the queue holds several shaped-differently closures, and `Send`
    /// because it was handed over from another thread.
    work: Box<dyn FnOnce() + Send + 'static>,
}

/// The queue, created on first use.
///
/// A mutex rather than a channel: the frame tick selects the due items and leaves the rest,
/// while cancellation and callback starts synchronize against the same generation.
struct Queue {
    items: Vec<Due>,
    generation: Arc<AtomicBool>,
    // Mirrored in `generation` under this mutex so frame loops can check it without locking.
    active: bool,
    started: bool,
    sessions: Vec<SessionRecord>,
}

struct SessionRecord {
    running: usize,
    generation: Arc<AtomicBool>,
}

impl Queue {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            generation: Arc::new(AtomicBool::new(true)),
            active: true,
            started: false,
            sessions: Vec::new(),
        }
    }
}

static QUEUE: OnceLock<Mutex<Queue>> = OnceLock::new();

thread_local! {
    static LOOP_GENERATION: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// Identifies the session that owns a loop or an asynchronous frame callback.
#[derive(Clone)]
pub struct SessionToken(Arc<AtomicBool>);

/// Restores the previous loop identity after a nested frame or event loop.
struct LoopScope {
    previous: Option<Arc<AtomicBool>>,
}

impl Drop for LoopScope {
    fn drop(&mut self) {
        LOOP_GENERATION.with(|slot| *slot.borrow_mut() = self.previous.take());
    }
}

impl SessionToken {
    fn enter(&self) -> LoopScope {
        let previous = LOOP_GENERATION.with(|slot| slot.replace(Some(Arc::clone(&self.0))));
        LoopScope { previous }
    }

    /// Runs one externally driven frame under this session's identity.
    ///
    /// Use this for callbacks that outlive the call to `Platform::run`, such as a browser
    /// animation-frame callback. An old callback cannot dispatch a newer session's work.
    pub fn with_frame<T>(&self, frame: impl FnOnce() -> T) -> T {
        let _scope = self.enter();
        frame()
    }

    /// Whether this token still identifies the active session.
    pub fn is_current(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Ends this particular session if the flag still belongs to it.
    pub fn end(&self, running: &AtomicBool) -> bool {
        finish_session(running, Some(self))
    }
}

/// A blocking loop's session; dropping it finishes the session and restores the thread identity.
///
/// The guard is deliberately not `Send`: it restores thread-local state on the thread that
/// started the loop. For an asynchronous loop use [`SessionGuard::detach`] and
/// [`SessionToken::with_frame`], then call [`end_session`] when the loop accepts a stop.
pub struct SessionGuard<'a> {
    running: &'a AtomicBool,
    token: SessionToken,
    scope: Option<LoopScope>,
    finish: bool,
    not_send: PhantomData<Rc<()>>,
}

impl SessionGuard<'_> {
    /// Whether this loop still belongs to the active session.
    pub fn is_current(&self) -> bool {
        self.token.is_current()
    }

    /// Returns an identity for callbacks that belong to this session.
    pub fn token(&self) -> SessionToken {
        self.token.clone()
    }

    /// Keeps the session alive after `run` returns and returns its frame-callback identity.
    ///
    /// The registered flag must remain at the same address until [`end_session`] or
    /// [`SessionToken::end`] is called; an `Arc<AtomicBool>` supplies a stable address.
    pub fn detach(mut self) -> SessionToken {
        self.finish = false;
        self.token.clone()
    }
}

#[cfg(any(
    feature = "harmony",
    target_env = "ohos",
    all(unix_desktop, feature = "wayland-native")
))]
pub(crate) fn loop_is_current() -> bool {
    LOOP_GENERATION.with(|slot| {
        slot.borrow().as_ref().is_none_or(|generation| generation.load(Ordering::SeqCst))
    })
}

impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        if self.finish {
            finish_session(self.running, Some(&self.token));
        }
        drop(self.scope.take());
    }
}

/// Starts a loop session and sets its `running` flag while holding the queue lock.
///
/// Returns `None` if the same flag is already registered; the backend must report that error
/// rather than starting a second loop with the same flag. Direct custom `Platform` implementations
/// must pair this with [`end_session`] when they accept a stop.
pub fn begin_session(running: &AtomicBool) -> Option<SessionGuard<'_>> {
    let queue = QUEUE.get_or_init(|| Mutex::new(Queue::new()));
    let token = {
        let mut guard = lock(queue);
        let key = running as *const AtomicBool as usize;
        if guard.sessions.iter().any(|session| session.running == key) {
            return None;
        }
        guard.active = true;
        guard.started = true;
        guard.generation.store(true, Ordering::SeqCst);
        running.store(true, Ordering::SeqCst);
        let token = SessionToken(Arc::clone(&guard.generation));
        guard.sessions.push(SessionRecord { running: key, generation: Arc::clone(&token.0) });
        token
    };
    let scope = Some(token.enter());
    Some(SessionGuard { running, token, scope, finish: true, not_send: PhantomData })
}

fn finish_session(running: &AtomicBool, expected: Option<&SessionToken>) -> bool {
    let Some(queue) = QUEUE.get() else {
        return false;
    };
    let cancelled = {
        let mut guard = lock(queue);
        let key = running as *const AtomicBool as usize;
        let Some(index) = guard.sessions.iter().position(|session| {
            session.running == key
                && expected.is_none_or(|token| Arc::ptr_eq(&session.generation, &token.0))
        }) else {
            return false;
        };
        let session = guard.sessions.swap_remove(index);
        running.store(false, Ordering::SeqCst);
        if guard.active && Arc::ptr_eq(&guard.generation, &session.generation) {
            guard.active = false;
            guard.generation.store(false, Ordering::SeqCst);
            guard.generation = Arc::new(AtomicBool::new(false));
            crate::platform::stop::take();
            std::mem::take(&mut guard.items)
        } else {
            Vec::new()
        }
    };
    drop(cancelled);
    true
}

/// Marks an accepted stop, cancels unstarted work for that session, and clears `running`.
///
/// Returns `false` if this flag has no active registration. Repeated stops therefore cannot
/// cancel work queued for a later session. Call only after a backend can actually accept a stop.
pub fn end_session(running: &AtomicBool) -> bool {
    let expected = LOOP_GENERATION
        .with(|slot| slot.borrow().as_ref().map(|value| SessionToken(value.clone())));
    finish_session(running, expected.as_ref())
}

pub(crate) fn take_stop_for_current_loop() -> Option<Arc<AtomicBool>> {
    let queue = QUEUE.get_or_init(|| Mutex::new(Queue::new()));
    let guard = lock(queue);
    let stale = LOOP_GENERATION.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|generation| !guard.active || !Arc::ptr_eq(generation, &guard.generation))
    });
    if stale || !crate::platform::stop::take() {
        return None;
    }
    Some(Arc::clone(&guard.generation))
}

pub(crate) fn current_generation() -> Arc<AtomicBool> {
    let queue = QUEUE.get_or_init(|| Mutex::new(Queue::new()));
    Arc::clone(&lock(queue).generation)
}

pub(crate) fn clear_stop_if_idle_generation(expected: &Arc<AtomicBool>) {
    let Some(queue) = QUEUE.get() else {
        return;
    };
    let guard = lock(queue);
    if Arc::ptr_eq(&guard.generation, expected)
        && !guard.sessions.iter().any(|session| Arc::ptr_eq(&session.generation, expected))
    {
        crate::platform::stop::take();
    }
}

pub(crate) fn has_started_session() -> bool {
    QUEUE.get().is_some_and(|queue| lock(queue).started)
}

pub(crate) fn stop_generation() -> Option<Arc<AtomicBool>> {
    let queue = QUEUE.get_or_init(|| Mutex::new(Queue::new()));
    let guard = lock(queue);
    if guard.active
        && guard.sessions.iter().any(|session| Arc::ptr_eq(&session.generation, &guard.generation))
    {
        Some(Arc::clone(&guard.generation))
    } else {
        None
    }
}

pub(crate) fn request_stop(expected: Option<&Arc<AtomicBool>>) -> bool {
    let queue = QUEUE.get_or_init(|| Mutex::new(Queue::new()));
    {
        let guard = lock(queue);
        if expected
            .is_some_and(|generation| !guard.active || !Arc::ptr_eq(generation, &guard.generation))
        {
            return true;
        }
        crate::platform::stop::record();
    }
    crate::platform::frame_wait::wake();
    crate::platform::stop::loop_has_ticked()
}

pub(crate) fn clear_if_generation(expected: &Arc<AtomicBool>) {
    let Some(queue) = QUEUE.get() else {
        return;
    };
    let cancelled = {
        let mut guard = lock(queue);
        if !guard.active || !Arc::ptr_eq(&guard.generation, expected) {
            return;
        }
        guard.active = false;
        guard.generation.store(false, Ordering::SeqCst);
        guard.generation = Arc::new(AtomicBool::new(false));
        crate::platform::stop::take();
        std::mem::take(&mut guard.items)
    };
    drop(cancelled);
}

/// Locks a queue, recovering a poisoned one.
///
/// A callback panics with the due items already *out* of the queue, so the contents are still
/// consistent and the lock is safe to take back.
fn lock(queue: &Mutex<Queue>) -> std::sync::MutexGuard<'_, Queue> {
    match queue.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Appends `work` with its deadline.
///
/// Shared by [`schedule_in`] and the tests' own queues, so the queue's rule is exercised directly
/// rather than through the process-global instance — which two tests running in parallel would
/// otherwise race each other for.
fn append(queue: &Mutex<Queue>, after: Duration, work: Box<dyn FnOnce() + Send + 'static>) {
    lock(queue).items.push(Due { at: Instant::now() + after, work });
}

/// Runs the items in `queue` that have come due, leaving the rest.
///
/// # Why the due items are taken out before they run
///
/// A callback may schedule more work (the documented way to repeat), which takes the same lock.
/// Running callbacks while holding it would deadlock the loop on the first one that did, so the
/// due items are moved out under the lock and executed after it is released. Work queued *by* a
/// callback that is due immediately therefore runs on the **next** frame, not this one — a
/// one-frame delay rather than re-entrancy. Cancellation changes the generation under the same
/// lock used to start each callback, so extracted callbacks cannot start after cancellation.
fn run_due(queue: &Mutex<Queue>) {
    let now = Instant::now();
    let (due, generation) = {
        let mut guard = lock(queue);
        let wrong_session = LOOP_GENERATION.with(|slot| {
            slot.borrow().as_ref().is_some_and(|generation| {
                !guard.active || !Arc::ptr_eq(generation, &guard.generation)
            })
        });
        if wrong_session {
            return;
        }
        // The overwhelmingly common tick finds an empty queue (a still window's frame calls this
        // every 16 ms). Returning before the drain spares that tick the partition's two `Vec`s.
        if guard.items.is_empty() {
            return;
        }
        let (due, later): (Vec<Due>, Vec<Due>) =
            guard.items.drain(..).partition(|item| item.at <= now);
        guard.items = later;
        if due.is_empty() {
            return;
        }
        (due, Arc::clone(&guard.generation))
    };
    for item in due {
        // The generation check under the queue lock is the callback's start point.
        if !Arc::ptr_eq(&lock(queue).generation, &generation) {
            break;
        }
        (item.work)();
    }
}

/// Hands `work` to the loop's own thread, to run at or after `after` from now.
///
/// Returns whether a loop in this process is in a position to run it: `true` when a loop has
/// driven a frame, so it will reach the queue on its next one — the same fact
/// [`crate::platform::stop::loop_has_ticked`] reports, and the same reason
/// `crate::quit` reports it for a stop request. `false` means no loop has ticked
/// yet; **the work is still queued** and a loop started later runs it (after its deadline), which
/// is what makes "schedule the ending, then run the loop" work for a host that does both from one
/// thread.
///
/// # A panicking callback
///
/// A callback that panics propagates: it is host code running on the loop's thread, exactly as a
/// signal handler is, and swallowing the panic here would turn "your heartbeat is broken" into a
/// session that quietly stops beating. The queue itself survives a panic (the poisoned lock is
/// taken with `into_inner`), so a host that catches the unwind at its own boundary can keep going
/// with the remaining work intact.
pub fn schedule_in(after: Duration, work: impl FnOnce() + Send + 'static) -> bool {
    let queued = QUEUE.get_or_init(|| Mutex::new(Queue::new()));
    // The poison recovery lives in `lock`; a previous callback panicked with the items already
    // *out* of the queue, so its contents are still consistent.
    append(queued, after, Box::new(work));
    // The loop may be blocked between frames; the scheduled work is a reason to look again.
    crate::platform::frame_wait::wake();
    crate::platform::stop::loop_has_ticked()
}

/// Runs everything that has come due on the process-global queue. Called by the frame tick, on
/// the loop's own thread. See [`run_due`] for the rule it applies.
pub(crate) fn run_due_on_loop_thread() {
    let Some(queued) = QUEUE.get() else {
        // Nothing was ever scheduled in this process: no allocation, no lock, no branch taken
        // beyond this one.
        return;
    };
    run_due(queued);
}

/// Drops every queued item, returning how many were dropped.
///
/// Called on the loop thread when a quit is honoured. `QUEUE` is process-wide, so without this a
/// work item scheduled for a session that is ending ran in the **next** loop in the same process —
/// a host that restarts its loop saw the previous session's heartbeat fire against the new one
/// (T3-49). The mid-session rule is therefore: a quit empties the queue; work queued after the
/// quit (before the next loop starts) is still honoured by that loop.
#[cfg(test)]
pub(crate) fn clear_on_loop_thread() -> usize {
    let Some(queued) = QUEUE.get() else {
        return 0;
    };
    let cancelled = {
        let mut guard = lock(queued);
        guard.generation.store(false, Ordering::SeqCst);
        guard.generation = Arc::new(AtomicBool::new(guard.active));
        std::mem::take(&mut guard.items)
    };
    let dropped = cancelled.len();
    drop(cancelled);
    dropped
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn stopping_during_a_callback_cancels_the_remaining_due_work() {
        let _serial = crate::platform::stop::TEST_SEAM_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_on_loop_thread();
        let old_ran = Arc::new(AtomicBool::new(false));
        schedule_in(Duration::ZERO, || {
            clear_on_loop_thread();
        });
        let old_flag = old_ran.clone();
        schedule_in(Duration::ZERO, move || old_flag.store(true, Ordering::SeqCst));
        run_due_on_loop_thread();
        assert!(!old_ran.load(Ordering::SeqCst), "unstarted work survived session cancellation");
        clear_on_loop_thread();
    }

    #[test]
    fn cross_thread_cancellation_keeps_work_scheduled_after_the_boundary() {
        let _serial = crate::platform::stop::TEST_SEAM_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_on_loop_thread();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        schedule_in(Duration::ZERO, move || {
            started_tx.send(()).expect("test thread is waiting");
            resume_rx.recv_timeout(Duration::from_secs(5)).expect("test thread must resume");
        });
        let old_ran = Arc::new(AtomicBool::new(false));
        let old_flag = old_ran.clone();
        schedule_in(Duration::ZERO, move || old_flag.store(true, Ordering::SeqCst));
        let loop_thread = std::thread::spawn(run_due_on_loop_thread);
        started_rx.recv_timeout(Duration::from_secs(5)).expect("callback must start");

        clear_on_loop_thread();
        let new_ran = Arc::new(AtomicBool::new(false));
        let new_flag = new_ran.clone();
        schedule_in(Duration::ZERO, move || new_flag.store(true, Ordering::SeqCst));
        resume_tx.send(()).expect("callback is waiting");
        loop_thread.join().expect("loop thread must not panic");

        assert!(!old_ran.load(Ordering::SeqCst), "unstarted old work must be cancelled");
        assert!(!new_ran.load(Ordering::SeqCst), "new work must wait for another tick");
        run_due_on_loop_thread();
        assert!(new_ran.load(Ordering::SeqCst), "new session work must be retained");
        clear_on_loop_thread();
    }

    #[test]
    fn direct_backend_quit_preserves_the_next_session_across_restart() {
        use crate::platform::Platform;

        let _serial = crate::platform::stop::TEST_SEAM_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_on_loop_thread();
        crate::platform::stop::take();

        let backend = Arc::new(crate::platform::android::AndroidPlatform::new());
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        schedule_in(Duration::ZERO, move || {
            entered_tx.send(()).expect("test thread is waiting");
            resume_rx.recv_timeout(Duration::from_secs(5)).expect("test thread must resume");
        });
        let old_backend = Arc::clone(&backend);
        let old_loop = std::thread::spawn(move || old_backend.run());
        entered_rx.recv_timeout(Duration::from_secs(5)).expect("old loop must start");

        let old_ran = Arc::new(AtomicBool::new(false));
        let old_flag = Arc::clone(&old_ran);
        schedule_in(Duration::from_secs(60), move || old_flag.store(true, Ordering::SeqCst));
        assert!(backend.quit());
        let (new_tx, new_rx) = std::sync::mpsc::channel();
        let (resume_new_tx, resume_new_rx) = std::sync::mpsc::channel();
        schedule_in(Duration::ZERO, move || {
            new_tx.send(std::thread::current().id()).expect("test thread is waiting");
            resume_new_rx.recv_timeout(Duration::from_secs(5)).expect("test thread must resume");
        });
        assert!(backend.quit(), "a repeated quit must not cancel new work");

        let new_backend = Arc::clone(&backend);
        let new_loop = std::thread::spawn(move || {
            let id = std::thread::current().id();
            new_backend.run();
            id
        });
        let executor = new_rx.recv_timeout(Duration::from_secs(5)).expect("new work must run");
        let new_ran = Arc::new(AtomicBool::new(false));
        let new_flag = Arc::clone(&new_ran);
        schedule_in(Duration::ZERO, move || new_flag.store(true, Ordering::SeqCst));
        resume_tx.send(()).expect("old callback is waiting");
        old_loop.join().expect("old loop must finish");
        assert!(!new_ran.load(Ordering::SeqCst), "the old loop must not run next-session work");

        let (still_running_tx, still_running_rx) = std::sync::mpsc::channel();
        schedule_in(Duration::ZERO, move || still_running_tx.send(()).expect("test is waiting"));
        resume_new_tx.send(()).expect("new callback is waiting");
        still_running_rx.recv_timeout(Duration::from_secs(5)).expect("new loop must stay alive");
        assert!(new_ran.load(Ordering::SeqCst), "the new loop must run its own work");
        assert!(backend.quit());
        assert_eq!(new_loop.join().expect("new loop must finish"), executor);
        assert!(!old_ran.load(Ordering::SeqCst), "old delayed work must not run");
        clear_on_loop_thread();
    }

    #[test]
    fn state_backends_cancel_only_their_ending_session() {
        use crate::platform::Platform;

        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let _serial = crate::platform::stop::TEST_SEAM_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_on_loop_thread();
        crate::platform::stop::take();
        let backends: Vec<(&str, Arc<dyn Platform>)> = vec![
            ("android", Arc::new(crate::platform::android::AndroidPlatform::new())),
            ("ios", Arc::new(crate::platform::ios::IosMobilePlatform::new())),
            #[cfg(feature = "harmony")]
            ("harmony", Arc::new(crate::platform::harmony::HarmonyPlatform::new())),
            #[cfg(feature = "wasm")]
            ("wasm-host", Arc::new(crate::platform::wasm::WasmPlatform::new())),
            #[cfg(feature = "mobile-api")]
            ("mobile", Arc::new(crate::platform::mobile::AndroidMobilePlatform::new())),
        ];

        for (name, backend) in backends {
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            schedule_in(Duration::ZERO, move || ready_tx.send(()).expect("test is waiting"));
            let worker = Arc::clone(&backend);
            let loop_thread = std::thread::spawn(move || worker.run());
            ready_rx.recv_timeout(Duration::from_secs(5)).expect("backend loop must start");

            let dropped = Arc::new(AtomicBool::new(false));
            let mark = DropFlag(Arc::clone(&dropped));
            schedule_in(Duration::from_secs(60), move || drop(mark));
            assert!(backend.quit(), "{name} must accept its stop");
            assert!(dropped.load(Ordering::SeqCst), "{name} must cancel old work");
            let (next_tx, next_rx) = std::sync::mpsc::channel();
            schedule_in(Duration::ZERO, move || next_tx.send(()).expect("test is waiting"));
            assert!(backend.quit(), "{name} must tolerate a repeated stop");
            loop_thread.join().expect("old loop must finish");

            let worker = Arc::clone(&backend);
            let next_loop = std::thread::spawn(move || worker.run());
            next_rx.recv_timeout(Duration::from_secs(5)).expect("new session must run new work");
            assert!(backend.quit(), "{name} must stop the new loop");
            next_loop.join().expect("new loop must finish");
        }
        clear_on_loop_thread();
    }

    #[test]
    fn detached_session_cannot_dispatch_after_a_restart() {
        let _serial = crate::platform::stop::TEST_SEAM_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_on_loop_thread();
        let running = AtomicBool::new(false);
        let old = begin_session(&running).expect("first session must start").detach();
        assert!(old.is_current(), "returning from run must not finish an async session");
        assert!(old.end(&running));

        let new_ran = Arc::new(AtomicBool::new(false));
        let new_flag = Arc::clone(&new_ran);
        schedule_in(Duration::ZERO, move || new_flag.store(true, Ordering::SeqCst));
        old.with_frame(run_due_on_loop_thread);
        assert!(!new_ran.load(Ordering::SeqCst), "an old callback cannot run next-session work");

        let new = begin_session(&running).expect("next session must start");
        assert!(!old.end(&running), "a stale token cannot stop the new session");
        old.with_frame(run_due_on_loop_thread);
        assert!(!new_ran.load(Ordering::SeqCst), "an old callback stays stale after restart");
        new.token().with_frame(run_due_on_loop_thread);
        assert!(new_ran.load(Ordering::SeqCst), "the new session must run its own work");
        drop(new);
        clear_on_loop_thread();
    }

    #[test]
    fn cancellation_drop_can_enqueue_for_the_next_session_without_a_second_clear() {
        let _serial = crate::platform::stop::TEST_SEAM_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_on_loop_thread();
        let running = AtomicBool::new(false);
        let old = begin_session(&running).expect("first session must start");
        let old_generation = Arc::clone(&old.token.0);
        let ran = Arc::new(AtomicBool::new(false));
        struct Requeue(Arc<AtomicBool>);
        impl Drop for Requeue {
            fn drop(&mut self) {
                let flag = Arc::clone(&self.0);
                schedule_in(Duration::ZERO, move || flag.store(true, Ordering::SeqCst));
            }
        }
        let requeue = Requeue(Arc::clone(&ran));
        schedule_in(Duration::from_secs(60), move || drop(requeue));
        assert!(end_session(&running));
        clear_if_generation(&old_generation);
        assert!(!end_session(&running), "a repeated stop must not clear the new task");
        let new = begin_session(&running).expect("next session must start");
        run_due_on_loop_thread();
        assert!(ran.load(Ordering::SeqCst), "drop-scheduled work belongs to the new session");
        drop(new);
        drop(old);
        clear_on_loop_thread();
    }

    #[test]
    fn stale_loop_does_not_consume_a_new_sessions_stop_request() {
        let _serial = crate::platform::stop::TEST_SEAM_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_on_loop_thread();
        crate::platform::stop::take();
        let running = AtomicBool::new(false);
        let old = begin_session(&running).expect("first session must start").detach();
        assert!(old.end(&running));
        let new = begin_session(&running).expect("next session must start");
        crate::platform::stop::request();

        static PLATFORM: OnceLock<crate::platform::stub::StubPlatform> = OnceLock::new();
        let platform = PLATFORM.get_or_init(|| {
            crate::platform::stub::StubPlatform::new(
                "stale-loop-stop-test",
                crate::core::PlatformFamily::Desktop,
            )
        });
        crate::platform::with_platform(platform, || {
            old.with_frame(crate::platform::stop::honour_request_on_loop_thread);
        });
        assert!(crate::platform::stop::is_requested(), "the new request must remain pending");
        assert!(running.load(Ordering::SeqCst), "the new loop must remain active");
        crate::platform::stop::take();
        drop(new);
        clear_on_loop_thread();
    }

    #[test]
    fn cancelled_work_is_dropped_without_holding_the_queue_lock() {
        let _serial = crate::platform::stop::TEST_SEAM_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_on_loop_thread();
        let unlocked = Arc::new(AtomicBool::new(false));
        struct CheckDrop(Arc<AtomicBool>);
        impl Drop for CheckDrop {
            fn drop(&mut self) {
                let queue = QUEUE.get().expect("queue was initialized");
                if let Ok(guard) = queue.try_lock() {
                    drop(guard);
                    self.0.store(true, Ordering::SeqCst);
                    schedule_in(Duration::ZERO, || {});
                }
            }
        }
        let check = CheckDrop(unlocked.clone());
        schedule_in(Duration::from_secs(60), move || drop(check));
        assert_eq!(clear_on_loop_thread(), 1);
        assert!(unlocked.load(Ordering::SeqCst), "cancelled work was dropped under the queue lock");
        assert_eq!(clear_on_loop_thread(), 1, "drop can enqueue work for the next session");
    }

    #[test]
    fn cross_thread_stop_cancels_pending_work_but_not_new_session_work() {
        let _serial = crate::platform::stop::TEST_SEAM_SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_on_loop_thread();
        crate::platform::stop::take();
        let running = AtomicBool::new(false);
        let session = begin_session(&running).expect("session must start");
        let old_ran = Arc::new(AtomicBool::new(false));
        let old_flag = old_ran.clone();
        std::thread::spawn(move || {
            schedule_in(Duration::from_secs(60), move || old_flag.store(true, Ordering::SeqCst));
            crate::platform::stop::request();
        })
        .join()
        .expect("requesting thread must not panic");

        static PLATFORM: OnceLock<crate::platform::stub::StubPlatform> = OnceLock::new();
        let platform = PLATFORM.get_or_init(|| {
            crate::platform::stub::StubPlatform::new(
                "queue-stop-test",
                crate::core::PlatformFamily::Desktop,
            )
        });
        crate::platform::with_platform(
            platform,
            crate::platform::stop::honour_request_on_loop_thread,
        );
        assert!(!crate::platform::stop::is_requested());
        assert!(!old_ran.load(Ordering::SeqCst));
        assert_eq!(clear_on_loop_thread(), 0, "the old session queue must be empty");
        drop(session);

        let new_ran = Arc::new(AtomicBool::new(false));
        let new_flag = new_ran.clone();
        schedule_in(Duration::ZERO, move || new_flag.store(true, Ordering::SeqCst));
        let _new_session = begin_session(&running).expect("new session must start");
        run_due_on_loop_thread();
        assert!(new_ran.load(Ordering::SeqCst));
        assert!(!old_ran.load(Ordering::SeqCst));
    }

    /// Work must not run before its deadline, and must run when the tick reaches it.
    ///
    /// Driven by calling the drain directly on a queue this test owns, without a platform loop
    /// or interference from another test.
    #[test]
    fn work_runs_on_the_tick_that_reaches_its_deadline() {
        let tick_queue = Mutex::new(Queue::new());
        let ran = Arc::new(AtomicBool::new(false));
        let flag = ran.clone();
        let asking_thread = std::thread::current().id();
        append(
            &tick_queue,
            Duration::from_millis(40),
            Box::new(move || {
                // The drain runs this on the thread that drove it, so a direct call from this test
                // thread must see it here; the flag records that it ran at all.
                assert_eq!(std::thread::current().id(), asking_thread);
                flag.store(true, Ordering::SeqCst);
            }),
        );

        // Before the deadline the tick must leave it alone.
        run_due(&tick_queue);
        assert!(!ran.load(Ordering::SeqCst), "work ran before its deadline");

        // After it, the next tick must run it.
        std::thread::sleep(Duration::from_millis(60));
        run_due(&tick_queue);
        assert!(ran.load(Ordering::SeqCst), "the tick never ran work that was due");

        // ... and the queue does not keep it: a second tick must find nothing, so work runs once
        // rather than once per frame for the rest of the session.
        assert_eq!(lock(&tick_queue).items.len(), 0, "a consumed item must leave the queue");
    }

    /// A callback that schedules more work must not deadlock the tick.
    ///
    /// On a queue this test owns, so no other test can take the item out from under it.
    #[test]
    fn work_scheduled_by_a_callback_does_not_deadlock_the_tick() {
        let callback_queue = Arc::new(Mutex::new(Queue::new()));
        let reschedule_queue = Arc::clone(&callback_queue);
        let ran = Arc::new(AtomicBool::new(false));
        let flag = ran.clone();
        append(
            &callback_queue,
            Duration::from_millis(1),
            Box::new(move || {
                // Repeating work is exactly this: the callback reschedules itself.
                append(
                    &reschedule_queue,
                    Duration::from_millis(0),
                    Box::new(move || flag.store(true, Ordering::SeqCst)),
                );
            }),
        );
        std::thread::sleep(Duration::from_millis(5));
        // The first item is due; running it queues the second, which the *same* drain must not run
        // (it was taken out under the lock before the callback ran) ...
        run_due(&callback_queue);
        // ... so the next tick is what runs it. A single drain would leave it unfired, which is
        // the stall the callback-reschedules-itself shape used to risk.
        run_due(&callback_queue);
        assert!(ran.load(Ordering::SeqCst), "the rescheduled work never ran");
        assert_eq!(
            lock(&callback_queue).items.len(),
            0,
            "the rescheduled item must not be left behind"
        );
    }
}
