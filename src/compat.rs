// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! BLUE13 Phase 3: Alloc bridge — unified imports for std and no_std.
//!
//! All crate files should import common types from here instead of `std`
//! when those types are not available in `core`/`alloc`. This keeps the
//! codebase ready for `#![cfg_attr(feature = "mini", no_std)]` without
//! `#[cfg]` in 200+ files. The attribute is enabled for mini, but hosted
//! builds still explicitly link `std` and bare-metal builds do not yet compile.
//!
//! # The rule
//!
//! Inside this crate, a name that exists in `core` or `alloc` must be imported
//! as `crate::compat::Name`, never as `std::Name`. The re-exports below resolve
//! to the same types in hosted builds. Some code still directly depends on
//! `std`; this module does not by itself make that code usable on bare metal.
//!
//! # What this module is *not*
//!
//! Switching `mini` to `no_std` is **not** simply a matter of enabling the
//! attribute. Its hosted clock still uses `std`; its channel is single-threaded
//! and its condition variable cannot wait. Spin-based locks and atomic fallback
//! also do not establish interrupt-safe RTOS synchronization. The aliases alone
//! do not establish bare-metal support.
//!
//! # Reachability
//!
//! **State:** Production callers: `src/widget/base.rs:142` (`crate::compat::MiniVec<ObjectId>`), `src/widget/base.rs:152` (`crate::compat::MiniString`). 63 files reference the `alloc`/`std` boundary through this module.

// ── core re-exports (exported unconditionally, always available) ──
pub use core::any::Any;
pub use core::cell::{Cell, RefCell};
pub use core::fmt;
pub use core::hash::{Hash, Hasher};
/// Atomics preserve their native width on constrained targets.
pub mod atomic {
    pub use core::sync::atomic::*;
    #[cfg(all(alloc_frugal, not(target_has_atomic = "64")))]
    pub use portable_atomic::AtomicU64;
}
pub use core::time::Duration;
#[cfg(all(alloc_frugal, bare_metal))]
pub use siphasher::sip::SipHasher13 as DefaultHasher;
#[cfg(not(all(alloc_frugal, bare_metal)))]
pub use std::collections::hash_map::DefaultHasher;

// ── RwLock (thread-safe in both profiles) ──
/// Reader/writer lock used across the crate.
#[cfg(alloc_frugal)]
pub use spin::RwLock;
/// Read guard returned by [`RwLock::read`].
#[cfg(alloc_frugal)]
pub use spin::RwLockReadGuard;
/// Write guard returned by [`RwLock::write`].
#[cfg(alloc_frugal)]
pub use spin::RwLockWriteGuard;
#[cfg(not(alloc_frugal))]
pub use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

// ── alloc re-exports (available in both std and no_std) ──
pub use alloc::borrow::Cow;
pub use alloc::boxed::Box;
pub use alloc::collections::BTreeMap;
pub use alloc::collections::BTreeSet;
pub use alloc::collections::VecDeque;
pub use alloc::format;
pub use alloc::rc::Rc;
pub use alloc::string::{String, ToString};
pub use alloc::sync::Arc;
// The no-std prelude does not carry `ToString`, so under `alloc_frugal` every
// `to_string()` call site — including on `&str`, which needs this trait rather
// than an inherent method — stops compiling unless it names the trait itself.
// Re-exporting it from `compat` is what lets those call sites stay
// profile-agnostic: they import the trait from the same module that already
// sorts out the profile's `String`/`Vec`/`Mutex`.
//
// Named `MiniToString` rather than re-exported as `ToString` so that a call site
// can import both names into one list — `use crate::compat::{MiniToString,
// String, ToString}` — without `E0252`. That is only a convenience on desktop,
// where `ToString` also resolves through the prelude, but it keeps a line an
// author writes once working in both profiles. (The trait is not renameable the
// other way: the call is `s.to_string()`, so the *trait* has to be in scope; the
// alias only decides how the import is spelled.)
pub use alloc::string::ToString as MiniToString;
pub use alloc::vec;
pub use alloc::vec::Vec;

// ── heapless/MiniVec for compile-time fixed-size collections (BLUE13 R5.3-R5.4) ──
// Under mini, Vec and String are replaced with fixed-capacity alternatives.
// Under desktop/full, they remain dynamic (alloc::vec::Vec, alloc::string::String).

/// Fixed-capacity vector for mini builds. Falls back to `Vec<T>` on desktop.
///
/// Under `alloc_frugal` this is `heapless::Vec<T, 64>`: **pushing beyond 64
/// elements fails** rather than reallocating. Under desktop builds it is an
/// ordinary growable `alloc::vec::Vec<T>`, so code must not rely on the
/// capacity limit being enforced.
///
/// The capacity is exposed as [`MINI_VEC_CAPACITY`] so a caller can check before
/// pushing rather than discovering the refusal afterwards.
#[cfg(alloc_frugal)]
pub type MiniVec<T> = heapless::Vec<T, MINI_VEC_CAPACITY>;
/// Growable vector alias used on desktop builds; see the `alloc_frugal`
/// definition for the capacity-limited variant.
#[cfg(not(alloc_frugal))]
pub type MiniVec<T> = alloc::vec::Vec<T>;

/// Element capacity of [`MiniVec`] under `alloc_frugal`.
///
/// Named so call sites do not repeat the literal and so the value can be quoted in a doc
/// comment without drifting from the type. Meaningless on desktop builds, where `MiniVec` is
/// unbounded.
pub const MINI_VEC_CAPACITY: usize = 64;

/// Byte capacity of [`MiniString`] under `alloc_frugal`.
///
/// The counterpart of [`MINI_VEC_CAPACITY`] for the fixed-capacity string. Compare
/// `s.len()` against this to detect the truncation [`into_mini`] performs.
pub const MINI_STRING_CAPACITY: usize = 256;

/// Fixed-capacity string for mini builds. Falls back to `String` on desktop.
///
/// Under `alloc_frugal` this is `heapless::String<256>`, so at most 256 bytes
/// of UTF-8 are retained; see [`into_mini`], which truncates to the longest
/// whole-`char` prefix that fits. Under desktop builds it is an unbounded
/// `alloc::string::String`.
#[cfg(alloc_frugal)]
pub type MiniString = heapless::String<MINI_STRING_CAPACITY>;
/// Growable string alias used on desktop builds; see the `alloc_frugal`
/// definition for the capacity-limited variant.
#[cfg(not(alloc_frugal))]
pub type MiniString = alloc::string::String;

/// Convert a `&str` to `MiniString`. Under mini, copies into fixed buffer.
/// Under desktop, creates an owned `String`.
///
/// # Truncation
///
/// Under `alloc_frugal` the result is the **longest whole-`char` prefix of `s` that fits** in
/// the buffer, with no error reported. A caller that must know the text survived intact has to
/// compare lengths.
///
/// This used to claim the same thing and do the opposite: it called `push_str` once, and
/// `heapless`'s `push_str` delegates to `Vec::extend_from_slice`, whose contract is "won't fit
/// in the `Vec`; **don't modify anything** and return an error". A 500-byte tooltip therefore
/// became an **empty** string — the whole value silently lost, not a truncated prefix of it,
/// which is strictly worse than the documented behaviour and indistinguishable from "no
/// tooltip was set". The per-`char` loop below is what makes the documented prefix real.
pub fn into_mini(s: &str) -> MiniString {
    #[cfg(alloc_frugal)]
    {
        let mut ms = MiniString::new();
        for ch in s.chars() {
            // Stop at the first character that does not fit rather than dropping everything:
            // `heapless::String::push` fails atomically per character, so the buffer always
            // holds a valid UTF-8 prefix.
            if ms.push(ch).is_err() {
                break;
            }
        }
        ms
    }
    #[cfg(not(alloc_frugal))]
    {
        MiniString::from(s)
    }
}

/// Convert a `String` to `MiniString` (consumes the String).
/// Under mini, copies into fixed buffer. Under desktop, zero-cost.
///
/// Under `alloc_frugal` the original heap `String` is dropped after being copied
/// into the fixed buffer, so this is not a move — the allocation is released and
/// the same silent 256-byte truncation as [`into_mini`] applies. Under desktop
/// it is a genuine no-op move.
pub fn mini_string_from(s: String) -> MiniString {
    #[cfg(alloc_frugal)]
    {
        into_mini(&s)
    }
    #[cfg(not(alloc_frugal))]
    {
        s
    }
}

// ── std→alloc bridge (conditional: BTreeMap stands in for HashMap under mini) ──
/// Map type used across the crate, so call sites do not name a concrete map.
///
/// Resolves to `std::collections::HashMap` on desktop builds and to
/// `alloc::collections::BTreeMap` under `alloc_frugal`. The two are only
/// interchangeable through this alias: they do not share an implementation, and
/// the difference is observable in iteration order (hashed vs sorted by key) and
/// in the key requirements — `BTreeMap` needs `Ord` where `HashMap` needs `Hash`.
/// Code that relies on either property through this alias will not compile, or
/// will silently change behaviour, on the other profile; treat it as an
/// unordered map.
#[cfg(alloc_frugal)]
pub use alloc::collections::BTreeMap as HashMap;
#[cfg(not(alloc_frugal))]
pub use std::collections::HashMap;

// ── Mutex (thread-safe in both profiles) ──
// Under `alloc_frugal` (mini) the crate is no_std, so the `std::sync` locks are
// unavailable and `spin`'s stand in. Both provide the same contract; the
// difference is that `spin` has no poison state, which is what [`lock`],
// [`read_lock`] and [`write_lock`] below normalise so call sites need no `#[cfg]`.
// A RefCell-backed "Mutex" was rejected: it panics on re-entrant/concurrent
// access — not a real mutual-exclusion primitive.
/// Mutual-exclusion lock used across the crate.
#[cfg(alloc_frugal)]
pub use spin::Mutex;
/// Guard returned by [`Mutex::lock`]. Its lifetime ties the guard to the lock, so
/// it cannot outlive the mutex it came from.
#[cfg(alloc_frugal)]
pub use spin::MutexGuard;
#[cfg(not(alloc_frugal))]
pub use std::sync::Mutex;
#[cfg(not(alloc_frugal))]
pub use std::sync::MutexGuard;

/// Acquire a [`Mutex`], recovering from poisoning if there is any.
///
/// The two profiles disagree about what `lock()` returns: `std::sync::Mutex`
/// returns `LockResult<MutexGuard<T>>` (poisoning is a real state), while
/// `spin::Mutex` returns a bare `MutexGuard<T>` (a spin lock has no poison
/// state to report). Normalising that difference here is what lets call sites
/// be identical in both profiles instead of carrying a `#[cfg]` each.
///
/// Poison recovery is the same policy the crate already applied by hand:
/// `unwrap_or_else(|e| e.into_inner())` takes the guard rather than propagating
/// a panic, because a poisoned lock still holds usable data.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    #[cfg(not(alloc_frugal))]
    {
        mutex.lock().unwrap_or_else(|e| e.into_inner())
    }
    #[cfg(alloc_frugal)]
    {
        mutex.lock()
    }
}

/// A `static`-constructible mutex, for a lock that has to live for the process without a
/// profile-specific initialiser.
///
/// # Why this exists rather than a bare `static Mutex`
///
/// `std::sync::Mutex::new` is `const`, but `spin::Mutex::new` under `alloc_frugal` is not usable in
/// a `static` initialiser in the same way, and `OnceLock` itself differs between the profiles. A
/// caller that needs "one lock for the whole crate, built on first use" would otherwise carry a
/// `#[cfg]` -- which is exactly the thing [`crate::compat`] exists to remove. This is the same
/// contract [`OnceLock`] gives, narrowed to the one use.
#[derive(Default)]
pub struct LazyMutex {
    cell: OnceLock<Mutex<()>>,
}

impl LazyMutex {
    /// Creates an uninitialised cell. `const`, so it can initialise a `static` directly.
    pub const fn new() -> Self {
        Self { cell: OnceLock::new() }
    }

    /// Acquires the lock, initialising it on first use.
    ///
    /// Poison recovery matches [`lock`]'s: a poisoned lock still holds usable data, so the guard is
    /// taken rather than the panic propagated.
    pub fn lock(&'static self) -> MutexGuard<'static, ()> {
        let mutex = self.cell.get_or_init(|| Mutex::new(()));
        lock(mutex)
    }
}

/// Try to acquire a [`Mutex`], propagating poisoning instead of recovering.
///
/// The fallible counterpart of [`lock`], for call sites that already return
/// `Option`/`Result` and want a poisoned lock to short-circuit rather than hand
/// back a guard over data a panicking thread may have left inconsistent.
///
/// Semantics on the two profiles: under `std` a poisoned lock yields `None`;
/// under `spin` a lock cannot be poisoned, so it always yields `Some`. That
/// asymmetry is inherent to the profile, not a behaviour difference callers can
/// observe through this API — which is the point of routing both through one name.
pub fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    #[cfg(not(alloc_frugal))]
    {
        mutex.lock().ok()
    }
    #[cfg(alloc_frugal)]
    {
        Some(mutex.lock())
    }
}

/// Non-blocking acquire that distinguishes "busy" from "poisoned".
///
/// Returns `Some(guard)` when the lock was free (recovering from poisoning, like [`lock`]), and
/// `None` when it is genuinely held by another thread. This is the shape a caller needs when the two
/// cases demand different handling — e.g. a signal slot that runs the callback when free and *defers*
/// when busy, but must still run after a previous callback panicked and poisoned the mutex.
///
/// Under `alloc_frugal` (`spin`) a `try_lock` failure is always "busy": a spin lock has no poison
/// state.
pub fn try_lock_recover<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    #[cfg(not(alloc_frugal))]
    {
        match mutex.try_lock() {
            Ok(guard) => Some(guard),
            // A poisoned lock still holds usable data (see [`lock`]); recover it.
            Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }
    #[cfg(alloc_frugal)]
    {
        mutex.try_lock()
    }
}

/// Acquire a [`RwLock`] for reading, recovering from poisoning if there is any.
///
/// The counterpart of [`lock`] for the reader side: same profile split (`std`
/// returns `LockResult`, `spin` returns the guard directly), same policy of
/// taking the guard rather than propagating the poison.
pub fn read_lock<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    #[cfg(not(alloc_frugal))]
    {
        lock.read().unwrap_or_else(|e| e.into_inner())
    }
    #[cfg(alloc_frugal)]
    {
        lock.read()
    }
}

/// Acquire a [`RwLock`] for writing, recovering from poisoning if there is any.
///
/// The write-side counterpart of [`read_lock`].
pub fn write_lock<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    #[cfg(not(alloc_frugal))]
    {
        lock.write().unwrap_or_else(|e| e.into_inner())
    }
    #[cfg(alloc_frugal)]
    {
        lock.write()
    }
}

// ── OnceLock compat (thread-safe static init for both std and no_std) ──

/// Thread-safe once-cell for static initialization.
/// Under mini (no_std), backed by a spin mutex and an atomic publication flag.
/// Under desktop, re-exports `std::sync::OnceLock`.
///
/// # Why not `std::sync::OnceLock`
///
/// `std`'s version is the default whenever the symlink below resolves to it; this
/// type exists for the `alloc_frugal` arm, where the cell has to be constructible
/// in a `static` (`const fn new`) and usable without the std runtime.
///
/// # Thread safety
///
/// Sharing a cell requires a value that can be sent and shared between threads.
///
/// ```compile_fail
/// use core::cell::Cell;
/// use rust_widgets::compat::OnceLock;
/// static CELL: OnceLock<Cell<u8>> = OnceLock::new();
/// ```
///
/// ```compile_fail
/// use rust_widgets::compat::OnceLock;
/// use std::rc::Rc;
/// let cell = OnceLock::new();
/// let _ = cell.set(Rc::new(()));
/// std::thread::spawn(move || drop(cell));
/// ```
#[cfg(alloc_frugal)]
pub struct OnceLock<T> {
    initializing: spin::Mutex<()>,
    initialized: core::sync::atomic::AtomicBool,
    data: core::cell::UnsafeCell<core::mem::MaybeUninit<T>>,
}

#[cfg(alloc_frugal)]
impl<T> OnceLock<T> {
    /// Creates an empty cell. `const`, so it can initialise a `static` directly.
    pub const fn new() -> Self {
        Self {
            initializing: spin::Mutex::new(()),
            initialized: core::sync::atomic::AtomicBool::new(false),
            data: core::cell::UnsafeCell::new(core::mem::MaybeUninit::uninit()),
        }
    }

    /// Returns the cell's value, initialising it with `f` if this is the first
    /// call.
    ///
    /// Concurrent initializers are serialized. If `f` panics, another call may
    /// retry initialization.
    pub fn get_or_init<F: FnOnce() -> T>(&self, f: F) -> &T {
        if !self.initialized.load(core::sync::atomic::Ordering::Acquire) {
            let _guard = self.initializing.lock();
            if !self.initialized.load(core::sync::atomic::Ordering::Acquire) {
                let val = f();
                // SAFETY: The mutex excludes all other initializers, and the value is
                // published only after this write.
                unsafe {
                    (*self.data.get()).write(val);
                }
                self.initialized.store(true, core::sync::atomic::Ordering::Release);
            }
        }
        // SAFETY: Once `initialized` is true, the data has been written and will not
        // be mutated again. The Acquire ordering ensures we see the write above.
        unsafe { (*self.data.get()).assume_init_ref() }
    }

    /// Returns the value if it has been set, without initialising it.
    ///
    /// Returns `None` for a never-initialised cell. There is no way to tell a cell
    /// whose `f` has not run from one whose `f` has not been *provided* — this
    /// method never takes one — so it is only useful after some other code has
    /// populated the cell.
    pub fn get(&self) -> Option<&T> {
        if self.initialized.load(core::sync::atomic::Ordering::Acquire) {
            // SAFETY: Same as get_or_init — once initialized, data is immutable.
            Some(unsafe { (*self.data.get()).assume_init_ref() })
        } else {
            None
        }
    }

    /// Stores a value, mirroring `std::sync::OnceLock::set`.
    ///
    /// Returns `Ok(())` on first initialization, or `Err(value)` with the
    /// rejected value if the cell was already set.
    ///
    pub fn set(&self, value: T) -> Result<(), T> {
        if self.initialized.load(core::sync::atomic::Ordering::Acquire) {
            return Err(value);
        }
        let _guard = self.initializing.lock();
        if self.initialized.load(core::sync::atomic::Ordering::Acquire) {
            return Err(value);
        }
        // SAFETY: The mutex excludes all other initializers, and readers cannot
        // observe the value before the release store.
        unsafe {
            (*self.data.get()).write(value);
        }
        self.initialized.store(true, core::sync::atomic::Ordering::Release);
        Ok(())
    }
}

#[cfg(alloc_frugal)]
impl<T> Drop for OnceLock<T> {
    fn drop(&mut self) {
        if *self.initialized.get_mut() {
            // SAFETY: Exclusive access prevents concurrent readers, and an initialized
            // value is written exactly once before the flag is set.
            unsafe {
                self.data.get_mut().assume_init_drop();
            }
        }
    }
}

#[cfg(alloc_frugal)]
impl<T> Default for OnceLock<T> {
    /// An empty cell, same as [`OnceLock::new`].
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(alloc_frugal)]
// SAFETY: Initialization is serialized, publication uses release/acquire ordering,
// and sharing a stored value requires both Send and Sync.
unsafe impl<T: Send + Sync> Sync for OnceLock<T> {}
#[cfg(alloc_frugal)]
// SAFETY: Moving the cell between threads moves its stored value at most once.
unsafe impl<T: Send> Send for OnceLock<T> {}

#[cfg(not(alloc_frugal))]
pub use std::sync::OnceLock;

// ── Instant (real clock in both profiles) ──
// Every arm must be a *real* monotonic clock. A zero-valued stub was rejected:
// it would silently break every timing-based subsystem (timers, FPS counters,
// animation frames) rather than fail visibly.
//
// Three arms, one type:
//
// * a plain host build re-exports `std::time::Instant`;
// * `alloc_frugal` cannot reach `std` from a call site (`spin`, the profile's lock
//   crate, carries no clock, and `core::time` only provides `Duration`), so it goes
//   through the wrapper below, whose hosted readings are `std`'s. Hosted `mini`
//   links `std` and uses its monotonic clock. A bare-metal clock provider is not
//   implemented yet, so that target does not currently compile;
// * a browser `wasm32` build has no `std` clock at all — `Instant::now()` aborts
//   with "time not implemented on this platform" — so the same wrapper stores a
//   `Duration` read from the browser's `performance.now()`. One wrapper, one set of
//   operations, two clock backends.

/// Monotonic clock reading used across the crate.
///
/// This is `std`'s own type wherever `std` has a clock. A browser `wasm32` build is
/// the exception: `std::time::Instant::now()` aborts there with "time not
/// implemented on this platform", so [`browser_clock`](self) builds read the
/// browser's `performance.now()` through the wrapper below instead.
#[cfg(not(any(alloc_frugal, browser_clock)))]
pub use std::time::Instant;

/// The reading a browser target stores: milliseconds from page start.
#[cfg(browser_clock)]
type ClockReading = Duration;

/// The reading an `alloc_frugal` host build stores.
#[cfg(all(alloc_frugal, not(browser_clock)))]
type ClockReading = std::time::Instant;

/// The clock operations [`Instant`] needs, so one wrapper serves both backends.
///
/// Splitting these out is what keeps the wrapper's arithmetic in one place: only
/// "read the clock" and "move a reading" differ between `std`'s type and the
/// browser's millisecond `Duration`.
#[cfg(any(alloc_frugal, browser_clock))]
trait ClockReadingOps: Copy {
    /// Reads the clock.
    fn read() -> Self;
    /// Elapsed time since `earlier`, saturating at zero.
    fn elapsed_since(self, earlier: Self) -> Duration;
    /// Elapsed time since `earlier`, or `None` when `earlier` is the later reading.
    fn checked_elapsed_since(self, earlier: Self) -> Option<Duration>;
    /// A reading `by` earlier, saturating at the clock's floor.
    fn shifted_back(self, by: Duration) -> Self;
    /// A reading `by` later.
    fn shifted_forward(self, by: Duration) -> Self;
}

#[cfg(all(alloc_frugal, not(browser_clock)))]
impl ClockReadingOps for std::time::Instant {
    fn read() -> Self {
        std::time::Instant::now()
    }

    fn elapsed_since(self, earlier: Self) -> Duration {
        self.saturating_duration_since(earlier)
    }

    fn checked_elapsed_since(self, earlier: Self) -> Option<Duration> {
        self.checked_duration_since(earlier)
    }

    fn shifted_back(self, by: Duration) -> Self {
        // `checked_sub` yields `None` only when the result would precede the clock's
        // epoch. Stepping back from "now" by everything it has elapsed lands on that
        // floor without naming a platform-specific minimum.
        self.checked_sub(by).unwrap_or_else(|| {
            let base = std::time::Instant::now();
            base - base.elapsed()
        })
    }

    fn shifted_forward(self, by: Duration) -> Self {
        self + by
    }
}

#[cfg(browser_clock)]
impl ClockReadingOps for Duration {
    fn read() -> Self {
        // `performance.now()` is monotonic from page start, in milliseconds.
        let millis = web_sys::window()
            .and_then(|page| page.performance())
            .map(|performance| performance.now())
            .unwrap_or(0.0);
        if millis.is_finite() && millis > 0.0 {
            Duration::from_secs_f64(millis / 1000.0)
        } else {
            Duration::ZERO
        }
    }

    fn elapsed_since(self, earlier: Self) -> Duration {
        self.saturating_sub(earlier)
    }

    fn checked_elapsed_since(self, earlier: Self) -> Option<Duration> {
        self.checked_sub(earlier)
    }

    fn shifted_back(self, by: Duration) -> Self {
        self.saturating_sub(by)
    }

    fn shifted_forward(self, by: Duration) -> Self {
        self + by
    }
}

/// Monotonic clock reading used across the crate.
///
/// The `alloc_frugal` spelling of `std::time::Instant`. It is the same clock with
/// the same semantics — `now`, `duration_since`, `elapsed` and the `Sub`/`Add`
/// arithmetic — so timing code behaves identically in both profiles. The wrapper
/// exists so that `compat`, not each call site, answers which `std` items this
/// profile is allowed to name.
#[cfg(any(alloc_frugal, browser_clock))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(ClockReading);

#[cfg(any(alloc_frugal, browser_clock))]
impl Instant {
    /// Reads the monotonic clock.
    pub fn now() -> Self {
        Self(ClockReading::read())
    }

    /// Time elapsed since `earlier`, saturating at zero.
    ///
    /// Saturating rather than panicking keeps a caller that fed the readings in
    /// the wrong order to a defined answer (`Duration::ZERO`) instead of
    /// aborting — the same reasoning as the desktop arm, where a `Instant`
    /// comparison, not `duration_since`, is normally what guards this.
    pub fn duration_since(&self, earlier: Instant) -> Duration {
        self.0.elapsed_since(earlier.0)
    }

    /// Time elapsed since `earlier`, or `None` when `earlier` is the later of the
    /// two readings — the same contract as `std::time::Instant`'s method.
    pub fn checked_duration_since(&self, earlier: Instant) -> Option<Duration> {
        self.0.checked_elapsed_since(earlier.0)
    }

    /// Alias of [`Instant::duration_since`], spelled as callers of the newer
    /// `std` API write it.
    pub fn saturating_duration_since(&self, earlier: Instant) -> Duration {
        self.0.elapsed_since(earlier.0)
    }

    /// Time elapsed since this reading was taken.
    pub fn elapsed(&self) -> Duration {
        ClockReading::read().elapsed_since(self.0)
    }

    /// This reading moved later by `by`, or `None` when the clock cannot represent
    /// it.
    pub fn checked_add(&self, by: Duration) -> Option<Instant> {
        self.0.checked_add(by).map(Instant)
    }
}

#[cfg(any(alloc_frugal, browser_clock))]
impl core::ops::Sub for Instant {
    type Output = Duration;

    /// Both operands are `Copy`, so the subtraction borrows nothing and can be
    /// spelled `a - b` as it is on desktop. `duration_since` is the correct
    /// choice over `self.0 - other.0`: the two readings may be in either order,
    /// and a negative result has to clamp rather than panic.
    fn sub(self, rhs: Instant) -> Duration {
        self.duration_since(rhs)
    }
}

#[cfg(any(alloc_frugal, browser_clock))]
impl core::ops::Sub<Duration> for Instant {
    type Output = Instant;

    /// Moves a reading backwards in time: `Instant::now() - Duration::from_secs(300)`
    /// seeds a derived field with a reading that has already elapsed. This is the
    /// spelling the desktop arm inherits from `std`, and `compat` exists so that the
    /// same expression compiles in both profiles.
    ///
    /// Arithmetic on this type cannot produce a reading earlier than the epoch of the
    /// wrapped clock, so the subtraction saturates there instead of panicking. That
    /// is the pessimistic end of the range: a saturated value only makes a
    /// derived cooldown look *staler* than requested, which lets the owning check
    /// run rather than holding it back.
    fn sub(self, rhs: Duration) -> Instant {
        Instant(self.0.shifted_back(rhs))
    }
}

#[cfg(any(alloc_frugal, browser_clock))]
impl core::ops::SubAssign<Duration> for Instant {
    /// The in-place spelling of `SubAssign`, matching the `a -= interval` form the
    /// desktop arm inherits from `std`.
    ///
    /// Written as a code span rather than a link: these impls only exist under
    /// `alloc_frugal`, so on a `mini` doc build the traits are not in the resolved
    /// scope and `rustdoc` reported `unresolved link to `Sub``.
    fn sub_assign(&mut self, rhs: Duration) {
        *self = *self - rhs;
    }
}

#[cfg(any(alloc_frugal, browser_clock))]
impl core::ops::Add<Duration> for Instant {
    type Output = Instant;

    /// Deadlines are written `Instant::now() + interval` throughout the crate,
    /// which is why this arm exists rather than a named `advance` method: the
    /// timer and animation call sites are shared with the desktop arm, and
    /// carrying a `#[cfg]` at each of them is exactly what `compat` is for.
    fn add(self, rhs: Duration) -> Instant {
        Instant(self.0.shifted_forward(rhs))
    }
}

#[cfg(any(alloc_frugal, browser_clock))]
impl core::ops::AddAssign<Duration> for Instant {
    /// Provides the `a += interval` spelling used by the animation clock, which
    /// is the same deadline arithmetic as the `Add` impl written in place. Spelled
    /// as a code span because `Add` does not resolve in every doc profile.
    fn add_assign(&mut self, rhs: Duration) {
        *self = *self + rhs;
    }
}

// ── mpsc compat (single-threaded channel for mini builds) ──

/// Single-threaded channel for mini (no_std) builds.
/// Wraps a `VecDeque` behind `RefCell` + `Arc`.
///
/// # Not a real channel
///
/// `std::sync::mpsc` blocks in `Receiver::recv`; this one **cannot**, because
/// this channel cannot be sent to a second thread to wake it. `recv` is a non-blocking poll
/// that reports `Err(())` — the same shape an empty `try_recv` has — so waiters
/// written for the std API must poll instead. `mini`'s event loop does exactly
/// that: it drains with `dequeue()` rather than `dequeue_blocking()`. A caller
/// that reaches for `recv` expecting it to wait will spin or give up early, not
/// block.
///
/// A side effect of the std-shaped surface is that the exact failure reason is
/// lost: there is no `TryRecvError` here, so "empty" and "disconnected" are both
/// `Err(())`. Sharing the queue through `Arc<RefCell<..>>` also means a re-entrant
/// `send` from inside a `recv` would panic on the borrow, and the pair is `!Send`
/// and `!Sync` — deliberately, since it is single-threaded by construction.
#[cfg(alloc_frugal)]
pub mod mpsc {
    use alloc::collections::VecDeque;
    use alloc::sync::{Arc, Weak};
    use core::cell::RefCell;

    /// Sending half of the channel; cloning shares the same queue.
    pub struct Sender<T> {
        inner: Weak<RefCell<VecDeque<T>>>,
    }

    impl<T> Clone for Sender<T> {
        /// Shares the queue rather than duplicating it, so every clone delivers to
        /// the same receiver.
        fn clone(&self) -> Self {
            Self { inner: self.inner.clone() }
        }
    }

    impl<T> Sender<T> {
        /// Appends `value` to the queue.
        ///
        /// Returns `Err(())` when the receiver has been dropped.
        // `Result<(), ()>` mirrors the `std::sync::mpsc` API shape.
        #[allow(clippy::result_unit_err)]
        pub fn send(&self, value: T) -> Result<(), ()> {
            let inner = self.inner.upgrade().ok_or(())?;
            inner.borrow_mut().push_back(value);
            Ok(())
        }
    }

    /// Receiving half of the channel.
    pub struct Receiver<T> {
        inner: Arc<RefCell<VecDeque<T>>>,
    }

    impl<T> Receiver<T> {
        /// Removes and returns the oldest queued value, or `Err(())` when empty.
        ///
        /// The `Err` carries no reason: see [`Sender`] for why "empty" and
        /// "disconnected" are indistinguishable here.
        #[allow(clippy::result_unit_err)]
        pub fn try_recv(&self) -> Result<T, ()> {
            self.inner.borrow_mut().pop_front().ok_or(())
        }
        /// Removes and returns the oldest queued value, or `Err(())` when empty.
        ///
        /// **Does not block**, unlike `std::sync::mpsc::Receiver::recv` whose name it
        /// takes. This channel cannot receive from another thread, so an empty
        /// queue is reported immediately; a caller that must wait has to poll.
        ///
        /// This is kept only so that the profile-independent call sites compile
        /// unchanged; it is an alias for [`Self::try_recv`]. Callers that could block
        /// are gated `not(alloc_frugal)` instead of relying on this method's name —
        /// see [`crate::event::queue`].
        #[allow(clippy::result_unit_err)]
        pub fn recv(&self) -> Result<T, ()> {
            self.inner.borrow_mut().pop_front().ok_or(())
        }
    }

    /// Creates a connected sender/receiver pair over one shared queue.
    ///
    /// The queue starts empty and grows without bound; its capacity is bounded
    /// only by the values the caller posts. The pair is `!Send`, so it cannot be
    /// moved to another thread — see the module-level note. Dropping the receiver
    /// releases the queue even while senders remain.
    pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
        let inner = Arc::new(RefCell::new(VecDeque::new()));
        (Sender { inner: Arc::downgrade(&inner) }, Receiver { inner })
    }
}

#[cfg(not(alloc_frugal))]
pub use std::sync::mpsc;

// ── Condvar compat (no_std stub for mini builds) ──

/// A condition variable for thread synchronization.
/// Under mini, all operations are no-ops (single-threaded).
/// Under desktop, re-exports `std::sync::Condvar`.
///
/// # This one is a genuine stub
///
/// The `alloc_frugal` version below is **not** a usable condition variable: it has
/// no `wait` and no `wait_timeout`, so it cannot park a caller, and both notify
/// methods do nothing. Code that needs to wait cannot be written against this
/// type at all — which is why the crate's waiting queues are gated the other way
/// around (see [`crate::event::queue`], whose blocking paths are
/// `not(alloc_frugal)`). The desktop alias is the real thing.
#[cfg(alloc_frugal)]
pub struct Condvar;

#[cfg(alloc_frugal)]
impl Condvar {
    /// Creates the stub. `const`-compatible, and carries no state.
    pub fn new() -> Self {
        Self
    }
    /// Does nothing: there is no waiter to wake.
    pub fn notify_all(&self) {}
    /// Does nothing: there is no waiter to wake.
    pub fn notify_one(&self) {}
}

#[cfg(alloc_frugal)]
crate::impl_default_via_new!(Condvar);

#[cfg(not(alloc_frugal))]
/// A condition variable for thread synchronization.
///
/// The real `std::sync::Condvar`, re-exported so call sites need no profile
/// branch. Unlike the `alloc_frugal` stub it has `wait` / `wait_timeout`, which is
/// what makes the blocking paths of `crate::event::queue` possible on this
/// profile.
pub use std::sync::Condvar;

#[cfg(all(test, alloc_frugal))]
mod mini_hash_tests {
    use core::hash::{Hash, Hasher};

    #[test]
    fn no_std_hasher_matches_host_for_cache_inputs() {
        for len in 0..128 {
            let bytes: alloc::vec::Vec<u8> = (0..len).map(|value| value as u8).collect();
            let mut host = std::collections::hash_map::DefaultHasher::new();
            let mut bare = siphasher::sip::SipHasher13::new();
            len.hash(&mut host);
            len.hash(&mut bare);
            bytes.hash(&mut host);
            bytes.hash(&mut bare);
            (u32::MAX, -123_i32, true).hash(&mut host);
            (u32::MAX, -123_i32, true).hash(&mut bare);
            assert_eq!(host.finish(), bare.finish(), "input length {len}");
        }
    }
}

#[cfg(all(test, alloc_frugal))]
mod mini_channel_tests {
    use super::{mpsc, Cell, Rc};

    #[test]
    fn dropping_receiver_releases_queued_values_and_rejects_sends() {
        struct CountDrop(Rc<Cell<usize>>);
        impl Drop for CountDrop {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        let count = Rc::new(Cell::new(0));
        let (sender, receiver) = mpsc::channel();
        assert!(sender.send(CountDrop(Rc::clone(&count))).is_ok());
        drop(receiver);
        assert_eq!(count.get(), 1);
        assert!(sender.send(CountDrop(Rc::clone(&count))).is_err());
        assert_eq!(count.get(), 2);
    }
}

#[cfg(all(test, alloc_frugal))]
mod mini_once_lock_tests {
    use super::OnceLock;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn concurrent_initializers_do_not_run_together() {
        let cell = OnceLock::new();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let (second_tx, second_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        std::thread::scope(|scope| {
            let cell_ref = &cell;
            let first = scope.spawn(move || {
                cell_ref.get_or_init(|| {
                    entered_tx.send(()).unwrap();
                    resume_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    1
                });
            });
            entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(cell.get().is_none());
            let second = scope.spawn(|| {
                started_tx.send(()).unwrap();
                cell.get_or_init(|| {
                    second_tx.send(()).unwrap();
                    2
                });
            });
            started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let second_entered = second_rx.recv_timeout(Duration::from_millis(250)).is_ok();
            if second_entered {
                second.join().unwrap();
                resume_tx.send(()).unwrap();
            } else {
                resume_tx.send(()).unwrap();
                second.join().unwrap();
            }
            first.join().unwrap();
            assert!(!second_entered, "a second initializer ran while the first was pending");
        });
        assert_eq!(cell.get(), Some(&1));
    }

    #[test]
    fn setting_during_initialization_does_not_replace_the_value() {
        let cell = OnceLock::new();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let (set_tx, set_rx) = mpsc::channel();
        let (started_tx, started_rx) = mpsc::channel();
        std::thread::scope(|scope| {
            let cell_ref = &cell;
            let first = scope.spawn(move || {
                cell_ref.get_or_init(|| {
                    entered_tx.send(()).unwrap();
                    resume_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                    1
                });
            });
            entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let second = scope.spawn(|| {
                started_tx.send(()).unwrap();
                set_tx.send(cell.set(2)).unwrap();
            });
            started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let early_result = set_rx.recv_timeout(Duration::from_millis(250));
            let result = if let Ok(result) = early_result {
                second.join().unwrap();
                resume_tx.send(()).unwrap();
                result
            } else {
                resume_tx.send(()).unwrap();
                let result = set_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                second.join().unwrap();
                result
            };
            first.join().unwrap();
            assert_eq!(result, Err(2));
        });
        assert_eq!(cell.get(), Some(&1));
    }

    #[test]
    fn initialization_can_retry_after_panic() {
        let cell = OnceLock::new();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            cell.get_or_init(|| -> u32 { panic!("injected initializer failure") });
        }));
        assert!(result.is_err());
        assert!(cell.get().is_none());
        assert_eq!(*cell.get_or_init(|| 7), 7);
    }

    #[test]
    fn concurrent_setters_have_exactly_one_winner() {
        let cell = OnceLock::new();
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            let threads = (0..8)
                .map(|value| {
                    let cell = &cell;
                    let barrier = &barrier;
                    scope.spawn(move || {
                        barrier.wait();
                        (value, cell.set(value))
                    })
                })
                .collect::<std::vec::Vec<_>>();
            let results = threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect::<std::vec::Vec<_>>();
            let winners = results.iter().filter(|(_, result)| result.is_ok()).count();
            assert_eq!(winners, 1);
            assert!(results
                .iter()
                .any(|(value, result)| result.is_ok() && cell.get() == Some(value)));
            assert!(results.iter().all(|(value, result)| result.is_ok() || *result == Err(*value)));
        });
    }

    #[test]
    fn dropping_the_cell_drops_its_initialized_value_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        struct CountDrop<'a>(&'a AtomicUsize);
        impl Drop for CountDrop<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let drops = AtomicUsize::new(0);
        {
            let cell = OnceLock::new();
            cell.get_or_init(|| CountDrop(&drops));
            assert_eq!(drops.load(Ordering::SeqCst), 0);
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}

#[cfg(test)]
mod mini_capacity_tests {
    use super::*;

    /// `into_mini` keeps the longest whole-`char` prefix that fits.
    ///
    /// The doc always said this; the code did not do it. `push_str` delegates to
    /// `heapless::Vec::extend_from_slice`, whose contract is "won't fit in the `Vec`; don't
    /// modify anything and return an error" — so a 500-byte input produced an **empty** string,
    /// losing the whole value rather than truncating it. An empty tooltip is indistinguishable
    /// from "none was set", which is why the difference matters.
    #[test]
    fn into_mini_truncates_instead_of_discarding_everything() {
        #[cfg(alloc_frugal)]
        {
            // Fits exactly: retained in full.
            let exact = "x".repeat(MINI_STRING_CAPACITY);
            assert_eq!(into_mini(&exact).len(), MINI_STRING_CAPACITY);

            // One byte over: truncated to the capacity, not dropped.
            let over = "x".repeat(MINI_STRING_CAPACITY + 1);
            assert_eq!(
                into_mini(&over).len(),
                MINI_STRING_CAPACITY,
                "an over-long string must keep a full-capacity prefix, not become empty"
            );

            // Far over: still a full-capacity prefix.
            let far = "x".repeat(MINI_STRING_CAPACITY * 4);
            assert_eq!(into_mini(&far).len(), MINI_STRING_CAPACITY);
            assert!(!into_mini(&far).is_empty(), "the value must not be lost entirely");
        }
        #[cfg(not(alloc_frugal))]
        {
            let long = "x".repeat(5000);
            let got = into_mini(&long);
            assert_eq!(got.len(), long.len(), "desktop MiniString is unbounded");
        }
    }

    /// Truncation never splits a `char`, so the result is always valid UTF-8.
    #[test]
    fn into_mini_truncates_on_a_char_boundary() {
        #[cfg(alloc_frugal)]
        {
            // Three bytes per character, so `MINI_STRING_CAPACITY` (256) is not a char
            // boundary — a byte-wise copy would leave a lone continuation byte.
            let cjk = "\u{4f60}".repeat(MINI_STRING_CAPACITY);
            let got = into_mini(&cjk);
            assert!(
                core::str::from_utf8(got.as_bytes()).is_ok(),
                "truncation must not split a char"
            );
            assert_eq!(got.len(), 255, "the last whole char starts at byte 255");
        }
        #[cfg(not(alloc_frugal))]
        {
            let cjk = "\u{4f60}".repeat(10);
            assert_eq!(into_mini(&cjk), cjk);
        }
    }

    /// The exported capacities agree with the types they describe.
    #[test]
    fn exported_capacities_match_their_types() {
        #[cfg(alloc_frugal)]
        {
            let v: MiniVec<u8> = MiniVec::new();
            assert_eq!(v.capacity(), MINI_VEC_CAPACITY);
            let s: MiniString = MiniString::new();
            assert_eq!(s.capacity(), MINI_STRING_CAPACITY);
        }
        #[cfg(not(alloc_frugal))]
        {
            // The constants are still defined (they are profile-independent), but they do not
            // constrain the desktop aliases. This branch documents that.
            assert_eq!(MINI_VEC_CAPACITY, 64);
            assert_eq!(MINI_STRING_CAPACITY, 256);
        }
    }
}
