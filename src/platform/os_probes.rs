// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Linux-kernel system probes shared by every `/proc`- and `/sys`-based backend.
//!
//! # Why this module exists
//!
//! Android, HarmonyOS, Linux/GTK, Wayland and the generic mobile backend all sit
//! on a Linux kernel, so all five answered `Platform::total_memory_mb`,
//! `is_on_battery`, `process_memory_utilization` and `process_cpu_utilization`
//! by parsing the *same* `/proc/meminfo`, `/sys/class/power_supply` and
//! `/proc/self/status` files with byte-identical bodies. Five copies of one
//! parser is five places for a parsing bug to survive in, and it made the
//! per-backend files harder to read than the two facts they actually own (their
//! name and family).
//!
//! A backend now forwards to the function here and states in one line why the
//! answer is what it is. Backends that genuinely differ — macOS and Windows use
//! native APIs, iOS and wasm expose nothing — keep their own implementations.
//!
//! # Cost
//!
//! Every function reads a small virtual file. That is the same cost the five
//! inline copies had. `process_memory_utilization` adds a short (1 s) TTL cache
//! because a performance monitor may sample it per frame, and a hard guarantee
//! here is preferable to asking every caller to throttle. The TTL is short enough
//! that a displayed figure still tracks reality.

#[cfg(unix)]
use crate::compat::Vec;
use crate::compat::{fmt, format, String, ToString};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long a sampled memory ratio stays valid.
const MEMORY_SAMPLE_TTL: Duration = Duration::from_secs(1);

/// Reads `MemTotal` from `/proc/meminfo`, in mebibytes.
///
/// Returns `None` when the file is unreadable or the field is missing, which is
/// the honest answer inside a container that hides `/proc`.
///
/// The answer is fixed for the life of the process (the kernel does not rewrite
/// `MemTotal` without a reboot or a memory hotplug a running host cannot hide
/// from us), so it is read once and memoised. A performance monitor sampling it
/// per frame otherwise re-reads the file forever for a value that cannot change.
pub fn total_memory_mb() -> Option<u64> {
    static CACHE: OnceLock<Option<u64>> = OnceLock::new();
    *CACHE.get_or_init(|| {
        let content = std::fs::read_to_string("/proc/meminfo").ok()?;
        for line in content.lines() {
            let Some(rest) = line.strip_prefix("MemTotal:") else {
                continue;
            };
            let kb = rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok()?;
            return Some(kb / 1024);
        }
        None
    })
}

/// How long a battery-poll answer stays valid.
const BATTERY_SAMPLE_TTL: Duration = Duration::from_secs(1);

/// Reports whether any battery in `/sys/class/power_supply` is discharging.
///
/// A machine with no battery (a desktop or a VM) reports `false`, which is the
/// same answer as a charged one and is what the caller wants to know: it is not
/// running down.
///
/// The answer is sampled behind the same 1 s TTL `process_memory_utilization`
/// uses: a monitor may poll it per frame, and re-walking `/sys/class/power_supply`
/// per frame buys nothing over a figure that is at most one second stale.
pub fn is_on_battery() -> bool {
    static CACHE: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((sampled_at, value)) = *guard {
            if sampled_at.elapsed() < BATTERY_SAMPLE_TTL {
                return value;
            }
        }
    }

    let value = is_on_battery_uncached();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), value));
    }
    value
}

/// The uncached `/sys/class/power_supply` walk, kept separate so the caching
/// wrapper above stays the single reading point.
fn is_on_battery_uncached() -> bool {
    let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else {
        return false;
    };
    for entry in entries.flatten() {
        let status_path = entry.path().join("status");
        if let Ok(status) = std::fs::read_to_string(&status_path) {
            if status.trim() == "Discharging" {
                return true;
            }
        }
    }
    false
}

/// Samples RSS over VmSize for this process from `/proc/self/status`.
///
/// The ratio is a cheap proxy for how much of the mapped address space is
/// resident. `VmSize` is the denominator, so a process that has mapped a large
/// file reports a low figure — that is the intended reading, and why this is a
/// *utilization* rather than a "memory pressure" metric.
///
/// A failed read is cached for the same [`MEMORY_SAMPLE_TTL`] as a measured one: a
/// host without `/proc` would otherwise re-open the file on every call, and the
/// answer cannot change within the window. The negative result therefore costs one
/// file read per second, not one per call.
pub fn process_memory_utilization() -> Option<f32> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Option<f32>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    cached_memory_utilization(cache, read_memory_utilization)
}

/// The body of [`process_memory_utilization`], with the probe source as a parameter.
///
/// Splitting the read out lets a test count how often the source is consulted; production
/// always passes [`read_memory_utilization`], so there is still one reading point.
fn cached_memory_utilization(
    cache: &Mutex<Option<(Instant, Option<f32>)>>,
    read: impl Fn() -> Option<f32>,
) -> Option<f32> {
    if let Ok(guard) = cache.lock() {
        if let Some((sampled_at, value)) = *guard {
            if sampled_at.elapsed() < MEMORY_SAMPLE_TTL {
                return value;
            }
        }
    }

    let value = read();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), value));
    }
    value
}

/// Reads and parses `/proc/self/status` into an RSS/VmSize ratio.
///
/// `None` means the file could not be read, or it had no usable `VmSize` — both are
/// facts about the host, not a transient error, so the caller caches the answer.
fn read_memory_utilization() -> Option<f32> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let mut vmrss_kb: u64 = 0;
    let mut vmsize_kb: u64 = 0;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            vmrss_kb = rest.trim().trim_end_matches("kB").trim().parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("VmSize:") {
            vmsize_kb = rest.trim().trim_end_matches("kB").trim().parse().unwrap_or(0);
        }
    }
    if vmsize_kb == 0 {
        return None;
    }
    Some((vmrss_kb as f32 / vmsize_kb as f32).clamp(0.0, 1.0))
}

/// CPU utilization is **not** reliably measurable from a one-shot `/proc/self/status` read, so this
/// reports `None`.
///
/// # Why the thread count is not a CPU measurement
///
/// The previous body returned `Threads / (available_cores * 2)`, which is a **thread budget ratio**,
/// not CPU utilization: it read no CPU time and took no time delta, so a process with many blocked
/// threads scored identically to one with the same number of busy threads. The platform trait and
/// its consumers nonetheless interpret a `Some` value as CPU utilization, so that number was fed
/// into the adaptive quality monitor as if it measured load — reporting pressure for idle threads
/// and missing real load from a single busy one. It also defaulted the core count to `4.0` when it
/// could not be read, turning an unknown into a concrete figure (rules #37/#38).
///
/// A trustworthy utilization needs two CPU-time samples separated in time; a single probe cannot
/// take them without blocking, so the honest answer here is `None`. The thread budget remains
/// available under its own name — see [`thread_budget_ratio`] — for a caller that actually wants
/// that fact.
pub fn process_cpu_utilization() -> Option<f32> {
    None
}

/// The process's live thread count over twice the available cores, clamped to `[0.0, 1.0]`.
///
/// # This is a thread budget, not CPU utilization
///
/// Kept under an unambiguous name so the two facts cannot be confused again: this says "how much of
/// the thread budget is in use", which is useful for diagnosis, but it does **not** say how busy
/// those threads are and must never be handed to `crate::Platform::process_cpu_utilization` or to
/// any pressure threshold that expects CPU load (rule #37).
///
/// Returns `None` when `/proc/self/status` is unreadable or has no `Threads:` line. Unlike the old
/// body it does **not** substitute `4.0` for an unreadable core count: if the count cannot be read,
/// the answer is unknown, so this reports `None` rather than a fabricated ratio over an invented
/// core budget.
pub fn thread_budget_ratio() -> Option<f32> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let threads = status
        .lines()
        .find_map(|line| line.strip_prefix("Threads:"))?
        .trim()
        .parse::<f32>()
        .ok()?;
    let cores = std::thread::available_parallelism().ok()?.get() as f32;
    if cores <= 0.0 {
        return None;
    }
    Some((threads / (cores * 2.0)).clamp(0.0, 1.0))
}

/// Submits `job_file` to the CUPS/`lpr` print spooler on a unix desktop.
///
/// Tries `lpr` first (present on macOS and most BSD-derived hosts) and falls back
/// to `lp` (the System V spelling used by Linux distributions without the
/// BSD-compat layer). Returns the failure of the *last* attempt, so a caller sees
/// the `lp` error when both are missing rather than a generic "no spooler".
///
/// # Why this waits for the spooler
///
/// The job file is a temporary file owned by the caller, which deletes it as soon
/// as this returns. `spawn` alone therefore *reports* success while the spooler is
/// still opening the file — `lpr` then fails with "cannot access …: No such file
/// or directory" and the document is silently never printed. The child is reaped
/// here so that the caller only ever deletes a file the spooler has finished with,
/// and so that a spooler which rejects the job is reported instead of looking like
/// a successful submission.
///
/// The wait is **bounded** so a spooler that never exits cannot block the calling
/// thread forever (principle #58). The bound is generous — `lpr` talking to a slow
/// CUPS server can take seconds — but it exists, and a timeout is reported as a
/// failure rather than as a successful submission so the caller never deletes the
/// job file while the spooler might still read it.
///
/// Windows uses the PowerShell spooler instead and does not call this.
pub fn spawn_print_job(job_file: &std::path::Path) -> Result<(), String> {
    let attempts: [&str; 2] = ["lpr", "lp"];
    let mut last_error = String::from("no print spooler found");
    let mut attempted = false;
    for program in attempts {
        match run_spooler(program, job_file) {
            Ok(()) => return Ok(()),
            Err(error) => {
                // Distinguish "this program is not installed" from "this program
                // rejected the job": only the former leaves `attempted` false.
                if error.is_rejection() {
                    attempted = true;
                }
                last_error = error.to_string();
            }
        }
    }
    if attempted {
        Err(last_error)
    } else {
        Err(format!("no print spooler found: none of the known spooler commands could be spawned ({last_error}); provide CUPS (`cups-client`) or a compatible `lpr` to print"))
    }
}

/// How long a single spooler attempt may run before it is treated as hung.
///
/// Chosen to be far above any realistic `lpr`/`lp` round-trip (which is normally well
/// under a second) while still being finite, so a wedged spooler cannot pin the caller.
const SPOOLER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// How often the bounded wait polls the child for completion.
const SPOOLER_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(20);

/// Why a single spooler attempt did not produce a printed job.
#[derive(Debug)]
enum SpoolerFailure {
    /// The program could not be started — it is not installed (or not executable).
    Unavailable(String),
    /// The program ran and refused the job; the message is its own diagnostics.
    Rejected(String),
}

impl SpoolerFailure {
    fn is_rejection(&self) -> bool {
        matches!(self, Self::Rejected(_))
    }
}

impl fmt::Display for SpoolerFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(message) | Self::Rejected(message) => f.write_str(message),
        }
    }
}

/// Runs one spooler program to completion and reports whether it accepted the job.
///
/// Split from [`spawn_print_job`] so the waiting behaviour can be tested against a
/// stand-in program without mutating the process-global `PATH`.
///
/// # Why this does not use `Command::output()`
///
/// `output()` waits without a bound, so a spooler that never exits blocks the calling
/// thread forever — and this runs on the UI path of a print request. The child is
/// spawned with piped stdio, then polled against [`SPOOLER_TIMEOUT`]; a child that
/// outlives the timeout has its whole process group ended ([`super::child_process`]),
/// so a spooler that forked helpers cannot leave them running against a job file the
/// caller is about to delete.
fn run_spooler(program: &str, job_file: &std::path::Path) -> Result<(), SpoolerFailure> {
    run_spooler_with_timeout(program, job_file, SPOOLER_TIMEOUT)
}

/// The body of [`run_spooler`] with its bound as a parameter.
///
/// # Why the bound is a parameter
///
/// The production bound is 30 s (a real spooler talking to a CUPS server), so a test could never
/// wait for it; what the timeout path *does* — end the process group so nothing outlives the job
/// file — would then stay unverified, which is exactly how the descendants were left behind
/// before. Parameterising it lets a test drive the timeout in 300 ms and assert on the process
/// tree; production passes the constant below, so there is still one bound in the shipped code.
fn run_spooler_with_timeout(
    program: &str,
    job_file: &std::path::Path,
    timeout: std::time::Duration,
) -> Result<(), SpoolerFailure> {
    let mut command = std::process::Command::new(program);
    command
        .arg(job_file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // Its own group, so the host's session cleanup cannot reach a job it did not start — and so
    // the timeout below can end everything the spooler forked, not just the spooler itself.
    super::child_process::in_own_group(&mut command);
    let child = command.spawn().map_err(|error| {
        SpoolerFailure::Unavailable(format!(
            "spooler command '{program}' could not be spawned: {error} (check that it is \
             installed and on PATH)"
        ))
    })?;

    wait_for_spooler(child, program, timeout)
}

fn spooler_timeout(program: &str, timeout: std::time::Duration) -> SpoolerFailure {
    SpoolerFailure::Rejected(format!(
        "{program}: timed out after {timeout:?} without completing; the spooler must finish \
         before the job can be confirmed as submitted"
    ))
}

#[cfg(unix)]
fn spawn_pipe_reader<R: std::io::Read + Send + 'static>(
    mut pipe: R,
    name: &'static str,
    capture_output: bool,
) -> std::io::Result<std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new().name(name.into()).spawn(move || {
        let mut output = Vec::new();
        let result = if capture_output {
            std::io::Read::read_to_end(&mut pipe, &mut output).map(|_| output)
        } else {
            std::io::copy(&mut pipe, &mut std::io::sink()).map(|_| output)
        };
        let _ = sender.send(result);
    })?;
    Ok(receiver)
}

#[cfg(unix)]
enum PipeReadFailure {
    TimedOut,
    Read(std::io::Error),
    ReaderStopped,
}

#[cfg(unix)]
fn receive_pipe(
    receiver: &std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    deadline: std::time::Instant,
) -> Result<Vec<u8>, PipeReadFailure> {
    match receiver.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(error)) => Err(PipeReadFailure::Read(error)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(PipeReadFailure::TimedOut),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(PipeReadFailure::ReaderStopped),
    }
}

#[cfg(unix)]
fn wait_for_spooler(
    mut child: std::process::Child,
    program: &str,
    timeout: std::time::Duration,
) -> Result<(), SpoolerFailure> {
    let stdout = child.stdout.take().ok_or_else(|| {
        super::child_process::kill_whole_group(&mut child);
        SpoolerFailure::Rejected(format!("{program}: stdout pipe was not created"))
    })?;
    let stdout = spawn_pipe_reader(stdout, "rw-spool-stdout", false).map_err(|error| {
        super::child_process::kill_whole_group(&mut child);
        SpoolerFailure::Rejected(format!("{program}: could not start stdout reader: {error}"))
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        super::child_process::kill_whole_group(&mut child);
        SpoolerFailure::Rejected(format!("{program}: stderr pipe was not created"))
    })?;
    let stderr = spawn_pipe_reader(stderr, "rw-spool-stderr", true).map_err(|error| {
        super::child_process::kill_whole_group(&mut child);
        SpoolerFailure::Rejected(format!("{program}: could not start stderr reader: {error}"))
    })?;

    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    super::child_process::kill_whole_group(&mut child);
                    return Err(spooler_timeout(program, timeout));
                }
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                std::thread::sleep(SPOOLER_POLL_INTERVAL.min(remaining));
            }
            Err(error) => {
                super::child_process::kill_whole_group(&mut child);
                return Err(SpoolerFailure::Rejected(format!("{program}: could not wait for the spooler: {error}; check that the process is still running")));
            }
        }
    };

    match receive_pipe(&stdout, deadline) {
        Ok(_) => {}
        Err(failure) => {
            super::child_process::kill_process_group(child.id());
            return Err(pipe_failure(program, "stdout", failure, timeout));
        }
    };
    let stderr = match receive_pipe(&stderr, deadline) {
        Ok(output) => output,
        Err(failure) => {
            super::child_process::kill_process_group(child.id());
            return Err(pipe_failure(program, "stderr", failure, timeout));
        }
    };

    if status.success() {
        return Ok(());
    }

    // Surface the spooler's own diagnosis. An empty stderr still has to name the
    // program and its exit status, otherwise the caller learns nothing.
    let stderr = String::from_utf8_lossy(&stderr);
    let stderr = stderr.trim();
    let message = if stderr.is_empty() {
        format!("{program}: exited with {status}")
    } else {
        format!("{program}: failed: {stderr}")
    };
    Err(SpoolerFailure::Rejected(message))
}

#[cfg(unix)]
fn pipe_failure(
    program: &str,
    stream: &str,
    failure: PipeReadFailure,
    timeout: std::time::Duration,
) -> SpoolerFailure {
    match failure {
        PipeReadFailure::TimedOut => spooler_timeout(program, timeout),
        PipeReadFailure::Read(error) => {
            SpoolerFailure::Rejected(format!("{program}: could not read spooler {stream}: {error}"))
        }
        PipeReadFailure::ReaderStopped => {
            SpoolerFailure::Rejected(format!("{program}: {stream} reader stopped unexpectedly"))
        }
    }
}

#[cfg(not(unix))]
fn wait_for_spooler(
    mut child: std::process::Child,
    program: &str,
    timeout: std::time::Duration,
) -> Result<(), SpoolerFailure> {
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    super::child_process::kill_whole_group(&mut child);
                    return Err(spooler_timeout(program, timeout));
                }
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                std::thread::sleep(SPOOLER_POLL_INTERVAL.min(remaining));
            }
            Err(error) => {
                super::child_process::kill_whole_group(&mut child);
                return Err(SpoolerFailure::Rejected(format!("{program}: could not wait for the spooler: {error}; check that the process is still running")));
            }
        }
    };
    let output = child.wait_with_output().map_err(|error| {
        SpoolerFailure::Rejected(format!("{program}: could not read spooler output: {error}; check the spooler stdout/stderr pipes"))
    })?;
    if status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    let message = if stderr.is_empty() {
        format!("{program}: exited with {status}")
    } else {
        format!("{program}: failed: {stderr}")
    };
    Err(SpoolerFailure::Rejected(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interpreter, script file name and script body of a stand-in spooler.
    ///
    /// A real spooler is invoked as `program <job file>` — one argument, no process
    /// globals touched (mutating `PATH` from a test would race every other test in
    /// the binary). Both interpreters below take the program to run as their single
    /// argument, so the fixture keeps that shape on every host: `sh spool.sh` on
    /// unix, `cscript spool.vbs` on Windows.
    ///
    /// The script pauses, then copies the job file it was given to `record`. A copy
    /// that fails (because the caller already deleted the job file) must leave
    /// `record` unwritten, which is what makes the wait observable.
    #[cfg(any(unix, windows))]
    fn stand_in_spooler(
        job: &std::path::Path,
        record: &std::path::Path,
    ) -> (&'static str, &'static str, String) {
        #[cfg(unix)]
        {
            let script = format!(
                "sleep 0.2\ncat \"{}\" > \"{}\" 2>/dev/null || exit 1\n",
                job.display(),
                record.display()
            );
            ("sh", "spool.sh", script)
        }
        #[cfg(windows)]
        {
            // VBScript via `cscript`: an unhandled runtime error (the missing job
            // file) aborts the script before the record is written — verified by
            // running it, not assumed. `wscript` is deliberately not used, as it
            // reports errors in a modal dialog instead of on stderr.
            let script = format!(
                "Dim fso, src, dst\n\
                 WScript.Sleep 200\n\
                 Set fso = CreateObject(\"Scripting.FileSystemObject\")\n\
                 Set src = fso.OpenTextFile(\"{}\", 1)\n\
                 Set dst = fso.CreateTextFile(\"{}\", True)\n\
                 dst.Write src.ReadAll\n\
                 dst.Close\n\
                 src.Close\n\
                 WScript.Quit 0\n",
                job.display(),
                record.display()
            );
            ("cscript", "spool.vbs", script)
        }
    }

    /// The probes read live system files. On a Linux host they must answer
    /// something sensible; on any other host they must answer `None`/`false`
    /// rather than panic, which is what the backends rely on.
    #[test]
    fn probes_are_total() {
        if let Some(mb) = total_memory_mb() {
            assert!(mb > 0, "a readable /proc/meminfo must report a positive size");
        }
        if let Some(ratio) = process_memory_utilization() {
            assert!((0.0..=1.0).contains(&ratio), "RSS/VmSize must be a fraction, got {ratio}");
        }
        // CPU utilization is deliberately unmeasurable from a one-shot probe, so this reports
        // `None` on every host and there is no range invariant to assert. The thread-budget probe
        // is the one with a range, and it must still clamp.
        assert_eq!(
            process_cpu_utilization(),
            None,
            "a one-shot probe must not fabricate CPU utilization"
        );
        if let Some(ratio) = thread_budget_ratio() {
            assert!((0.0..=1.0).contains(&ratio), "thread ratio must be clamped, got {ratio}");
        }
        // `is_on_battery` has no invariant to assert beyond not panicking.
        let _ = is_on_battery();
    }

    /// A failed read must be served from the cache, not retried, on the second call.
    ///
    /// A host without `/proc/self/status` used to re-open the file on every call because the
    /// failure returned before the cache write. The reader is injected so the test can count
    /// calls and does not depend on the host having `/proc`.
    #[test]
    fn a_failed_memory_sample_is_served_from_the_cache() {
        let cache: Mutex<Option<(Instant, Option<f32>)>> = Mutex::new(None);
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let read = || {
            reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            None
        };

        assert_eq!(cached_memory_utilization(&cache, read), None);
        assert_eq!(cached_memory_utilization(&cache, read), None);
        assert_eq!(
            reads.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "a cached failure must not re-read the probe source within the TTL"
        );
    }

    /// The spooler must have finished reading the job file before this returns.
    ///
    /// This is the guard for a silent data-loss bug: the caller deletes the job file
    /// as soon as this function returns, and the original implementation used
    /// `Command::spawn` without waiting. With a real spooler present that returns
    /// `Ok(())` while `lpr` is still opening the file — the spooler then prints
    /// nothing and the failure is only visible in its own stderr.
    ///
    /// A stand-in spooler is used so the race can be observed deterministically: it
    /// pauses, then copies the job file back out. The caller deletes the job file the
    /// moment this returns, so an empty record can only mean the copy happened after
    /// the deletion — i.e. that `run_spooler` did not wait.
    ///
    /// The stand-in runs on every host, not just unix: the interpreter is handed the
    /// program to run as its *only* argument, which is the shape `run_spooler` uses
    /// for a real spooler (`lpr <job>`). `sh`/`cscript` both satisfy it, so the check
    /// is not skipped on a Windows checkout — where the equivalent silent loss lives
    /// in a different submission mechanism and is therefore easy to leave unguarded.
    ///
    /// Gated on `any(unix, windows)` because it *is* the gate for
    /// [`stand_in_spooler`]: without it, a target that is neither (wasm, bare metal —
    /// where `run_spooler` and `stand_in_spooler` do not exist) failed to compile
    /// `--all-targets` with `cannot find function stand_in_spooler`. The property under
    /// test is a property of the spooler submission path, which only exists there, so
    /// skipping is honest rather than a lost assertion.
    #[cfg(any(unix, windows))]
    #[test]
    fn print_job_waits_for_the_spooler_before_reading_back() {
        use std::io::Write as _;

        let dir = std::env::temp_dir().join(format!("rw_spool_probe_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create stand-in spooler directory");
        let record = dir.join("read_back.txt");
        let _ = std::fs::remove_file(&record);

        let job = dir.join("job.txt");
        std::fs::write(&job, "page:1\n").expect("write stand-in job");

        // A stand-in spooler that only succeeds if the file is still there after a
        // pause long enough for a non-waiting caller to have deleted it.
        let (program, script_name, script) = stand_in_spooler(&job, &record);
        let fake = dir.join(script_name);
        std::fs::File::create(&fake)
            .and_then(|mut file| file.write_all(script.as_bytes()))
            .expect("write stand-in spooler");

        let result = run_spooler(program, &fake);
        // The caller's next action, verbatim from `print_to_printer`.
        let removed = std::fs::remove_file(&job);

        let read_back = std::fs::read_to_string(&record).expect("read spooler record");
        assert!(result.is_ok(), "the stand-in spooler must report success, got {result:?}");
        assert!(
            removed.is_ok(),
            "the caller must be able to delete the job file straight after submission: \
             {removed:?}"
        );
        assert_eq!(
            read_back.trim(),
            "page:1",
            "the spooler read the job file back as {read_back:?} — an empty value means \
             `run_spooler` returned before the spooler had finished reading, so the \
             caller deleted the file underneath it and nothing was printed"
        );
        std::fs::remove_file(&fake).expect("remove stand-in spooler");
        std::fs::remove_file(&record).expect("remove spooler record");
        std::fs::remove_dir(&dir).expect("remove stand-in spooler directory");
    }

    /// A program that never exits must be reported as a failure, not waited on forever.
    ///
    /// N-P-06: `run_spooler` used unbounded `Command::output()`, so a wedged spooler pinned
    /// the calling thread with no way out. The wait is now bounded, but the timeout is
    /// deliberately far larger than any real spooler round-trip, so waiting for it here
    /// would make the suite slow. This asserts the *contract* instead: a child that exits is
    /// reaped and reported, which is what the polling loop must still do on the happy path.
    #[cfg(any(unix, windows))]
    #[test]
    fn a_fast_spooler_is_still_reaped_and_reported() {
        use std::io::Write as _;
        #[cfg(unix)]
        let script = "exit 0\n";
        #[cfg(windows)]
        let script = "WScript.Quit 0\n";
        #[cfg(unix)]
        let (program, name) = ("sh", "fast_spool.sh");
        #[cfg(windows)]
        let (program, name) = ("cscript", "fast_spool.vbs");

        let dir = std::env::temp_dir().join(format!("rw_spool_fast_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create stand-in spooler directory");
        let fake = dir.join(name);
        std::fs::File::create(&fake)
            .and_then(|mut file| file.write_all(script.as_bytes()))
            .expect("write stand-in spooler");
        let job = dir.join("job.txt");
        std::fs::write(&job, "page:1\n").expect("write stand-in job");

        let result = run_spooler(program, &fake);
        std::fs::remove_file(&fake).expect("remove stand-in spooler");
        std::fs::remove_file(&job).expect("remove stand-in job");
        std::fs::remove_dir(&dir).expect("remove stand-in spooler directory");
        assert!(result.is_ok(), "a spooler that exits 0 must report success, got {result:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_nonzero_spooler_exit_preserves_its_diagnostic() {
        use std::io::Write as _;

        let dir = std::env::temp_dir().join(format!("rw_spool_nonzero_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create stand-in spooler directory");
        let fake = dir.join("rejecting_spool.sh");
        std::fs::File::create(&fake)
            .and_then(|mut file| file.write_all(b"echo printer rejected job >&2\nexit 7\n"))
            .expect("write rejecting spooler");

        let result = run_spooler("sh", &fake);
        let _ = std::fs::remove_file(&fake);
        std::fs::remove_dir(&dir).expect("remove stand-in spooler directory");

        match result {
            Err(SpoolerFailure::Rejected(message)) => {
                assert!(message.contains("printer rejected job"), "{message}");
            }
            other => panic!("a nonzero spooler exit must be rejected, got {other:?}"),
        }
    }

    /// A spooler that forked helpers must not leave them behind when it is timed out.
    ///
    /// # The defect this pins down
    ///
    /// `run_spooler` used to end a timed-out spooler with `child.kill()`, which addresses the
    /// **direct child only**. A real spooler is not one process (`lp` hands the job to a filter
    /// chain), so its helpers outlived the timeout: still running, still holding the job file the
    /// caller deletes on return, and recorded nowhere — the designer feedback's "库内自行启动的
    /// 进程不在宿主的会话归属范围内" (a host whose cleanup criterion is "the process groups this
    /// session created" cannot reach them).
    ///
    /// # How the survival is observed
    ///
    /// The stand-in spooler forks a descendant that writes a marker **after** the timeout has
    /// fired, then the spooler itself sleeps past the timeout. The timeout is 300 ms and the
    /// marker is due at 600 ms, so a marker means the descendant was still alive when the
    /// timeout was handled. The pid file is written before any sleeping, which is what proves the
    /// descendant existed at all — otherwise a script that failed to fork would pass this test by
    /// accident.
    ///
    /// Unix-only because process groups are: on Windows this crate creates no job object, and the
    /// boundary is written in [`super::child_process`] rather than implied by a skipped test.
    #[cfg(unix)]
    #[test]
    fn a_timed_out_spooler_takes_its_descendants_with_it() {
        use std::io::Write as _;
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("rw_spool_group_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create stand-in spooler directory");
        let marker = dir.join("descendant_alive.txt");
        let pid_file = dir.join("descendant.pid");
        let _ = std::fs::remove_file(&marker);
        let _ = std::fs::remove_file(&pid_file);

        // `$!` is the descendant's pid, written immediately; the marker is due well after the
        // spooler's own timeout, so it can only appear if the descendant survived the timeout.
        let script = format!(
            "( sleep 0.6; echo alive > \"{}\" ) &\necho $! > \"{}\"\nsleep 30\n",
            marker.display(),
            pid_file.display()
        );
        let fake = dir.join("forking_spool.sh");
        std::fs::File::create(&fake)
            .and_then(|mut file| file.write_all(script.as_bytes()))
            .expect("write stand-in spooler");
        let job = dir.join("job.txt");
        std::fs::write(&job, "page:1\n").expect("write stand-in job");

        let started = Instant::now();
        let result = run_spooler_with_timeout("sh", &fake, Duration::from_millis(300));

        // The descendant was forked (its pid file appeared), so the check below is about
        // survival rather than about a script that never ran.
        let forked = Instant::now();
        while !pid_file.exists() && forked.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let descendant_existed = pid_file.exists();
        // Wait until the descendant's marker would have been written had it lived (600 ms after
        // the fork, plus a margin), then look.
        while started.elapsed() < Duration::from_millis(1500) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let survived = marker.exists();

        let _ = std::fs::remove_file(&fake);
        let _ = std::fs::remove_file(&job);
        let _ = std::fs::remove_file(&marker);
        let _ = std::fs::remove_file(&pid_file);
        std::fs::remove_dir(&dir).expect("remove stand-in spooler directory");

        assert!(
            matches!(result, Err(SpoolerFailure::Rejected(_))),
            "a spooler that never exits must be reported as a rejected job, got {result:?}"
        );
        assert!(
            descendant_existed,
            "the stand-in spooler forked nothing (no pid file at {}), so this run proves nothing",
            pid_file.display()
        );
        assert!(
            !survived,
            "the timed-out spooler's descendant was still alive and wrote {} — the timeout ended \
             the direct child only, so a real spooler's filter chain would outlive the job it was \
             printing",
            marker.display()
        );
    }

    /// A successful direct child must not let descendants hold the output pipes past the bound.
    ///
    /// `wait_with_output` reads until EOF, and a forked helper inherits the child's stdout and
    /// stderr. If the direct child exits first, polling only that child and then calling
    /// `wait_with_output` can otherwise wait past the spooler's deadline.
    #[cfg(unix)]
    #[test]
    fn a_spooler_descendant_cannot_hold_output_pipes_past_the_timeout() {
        use std::io::Write as _;
        use std::time::{Duration, Instant};

        let dir =
            std::env::temp_dir().join(format!("rw_spool_pipe_timeout_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create stand-in spooler directory");
        let marker = dir.join("descendant_alive.txt");
        let _ = std::fs::remove_file(&marker);
        let fake = dir.join("forking_spool.sh");
        let script = format!("( sleep 0.6; echo alive > \"{}\" ) &\nexit 0\n", marker.display());
        std::fs::File::create(&fake)
            .and_then(|mut file| file.write_all(script.as_bytes()))
            .expect("write stand-in spooler");

        let started = Instant::now();
        let result = run_spooler_with_timeout("sh", &fake, Duration::from_millis(200));
        let elapsed = started.elapsed();
        let _ = std::fs::remove_file(&fake);
        while started.elapsed() < Duration::from_millis(900) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let descendant_survived = marker.exists();
        let _ = std::fs::remove_file(&marker);
        std::fs::remove_dir(&dir).expect("remove stand-in spooler directory");

        assert!(
            matches!(result, Err(SpoolerFailure::Rejected(_))),
            "a spooler whose descendant keeps the output pipes open must time out, got {result:?}"
        );
        assert!(
            elapsed < Duration::from_secs(1),
            "spooler output remained open for {elapsed:?}, past the configured timeout"
        );
        assert!(!descendant_survived, "timed-out descendant wrote its marker");
    }

    /// A program that is not installed must be reported as missing, not as a rejected
    /// job — the two lead to different caller-visible messages.
    #[test]
    fn an_absent_spooler_is_reported_as_unavailable() {
        let job = std::path::Path::new("/tmp/rw_probe_absent_job.txt");
        let result = run_spooler("rw_definitely_not_a_spooler", job);
        match result {
            Err(failure) => assert!(
                !failure.is_rejection(),
                "an uninstalled program must not be reported as rejecting the job: {failure}"
            ),
            Ok(()) => panic!("a non-existent spooler must not report success"),
        }
    }

    /// A file that does not exist must be reported as a failure when a spooler is
    /// present, and as "no spooler" when none is — never as a success.
    ///
    /// This test previously accepted **any** outcome (`let _ = result;`) on the
    /// reasoning that a real spooler rejects the file asynchronously. That leniency
    /// is what let a genuine race through: the caller deletes the job file as soon
    /// as this function returns, and `spawn` returned before the spooler had read
    /// it, so every print job on a host with `lpr` installed failed silently. The
    /// only acceptable answer now is an error.
    #[test]
    fn print_job_reports_failure_for_a_missing_spooler_or_file() {
        let missing = std::path::Path::new("/nonexistent/rust_widgets_probe_job.txt");
        let result = spawn_print_job(missing);
        assert!(
            result.is_err(),
            "submitting a non-existent job file must not report success, got {result:?}"
        );
    }
}
