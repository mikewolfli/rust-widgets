// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The Linux/GTK system clipboard, over GDK.
//!
//! # What this closes
//!
//! Both halves of the clipboard were wrong in the same direction:
//!
//! * `set_clipboard_text` published to the GDK clipboard but `get_clipboard_text` read the
//!   in-process `BackendState` record, so what a copy put on the display could not be read back —
//!   the read answered from a mirror that only this process writes.
//! * `clipboard_backend()` was never overridden, so `platform_clipboard()` answered `None` on
//!   Linux even in a `gtk-native` build, and a host could not tell "no clipboard here" from "no
//!   rich clipboard here".
//!
//! This module is the rich half: one GDK-backed [`RichClipboardBackend`], plus the plain-text
//! read/write the backend and the `Platform` methods share, so there is exactly one path to the
//! display clipboard.
//!
//! # Why GDK and not the X11/XWayland selection protocol
//!
//! GDK is already linked in this build (`gtk-native`), it speaks both X11 and XWayland selections,
//! and its `wait_for_*` family runs the nested main loop the asynchronous protocol needs. Writing
//! the protocol by hand would mean reimplementing `TARGETS`/`SELECTION_REQUEST` ownership for no
//! gain, and the owner-callback lifetime problem it brings is the same one GDK already solves.
//!
//! # The main-thread rule
//!
//! Every entry point checks `gtk::is_initialized_main_thread()` first, the same rule the rest of
//! this backend follows (see the ownership rules in `linux/native.rs`): GTK objects may only be touched
//! from the thread that called `gtk::init`. A call from anywhere else answers `None`/`false`
//! rather than touching GTK, which is what lets the caller fall back to its own record.
//!
//! [`RichClipboardBackend`]: crate::platform::clipboard::RichClipboardBackend

#[cfg(alloc_frugal)]
use crate::compat::ToString;
use crate::compat::{String, Vec};
use crate::platform::clipboard::{ClipboardContent, RichClipboardBackend};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

/// How long a clipboard read may wait for the selection's owner.
///
/// GDK's `wait_for_text`/`wait_for_contents` run a nested main loop with no bound: a wedged
/// selection owner freezes the caller for as long as it stays wedged (G-602). A paste is a user
/// action, so this backend waits the same short budget the Wayland backend uses and then answers
/// honestly rather than blocking the UI thread.
const CLIPBOARD_WAIT: Duration = Duration::from_millis(16);

/// Runs the default GLib context until `slot` is filled or [`CLIPBOARD_WAIT`] expires.
///
/// This is the bounded form of the nested loop `wait_for_*` runs: the request is queued with
/// `request_*`, and only the events that can carry its answer are pumped here. A callback that
/// arrives after the deadline still runs later against its own `Rc`, so nothing is left dangling;
/// the answer is simply not observed by this call.
fn wait_for<T>(slot: &Rc<RefCell<Option<T>>>) -> Option<T> {
    let context = gtk::glib::MainContext::default();
    // A one-shot source at the deadline is what ends the wait. The loop below blocks in a single
    // `context.iteration(true)` instead of pumping with a 1 ms sleep: the previous form spun the
    // GTK main thread at 1 ms granularity for the whole budget and re-dispatched unrelated GTK
    // events every millisecond (PL-08).
    let finished = Rc::new(std::cell::Cell::new(false));
    let finished_in_source = Rc::clone(&finished);
    let source_id = gtk::glib::timeout_add_local(CLIPBOARD_WAIT, move || {
        finished_in_source.set(true);
        gtk::glib::ControlFlow::Break
    });
    while !finished.get() {
        if let Some(value) = slot.borrow_mut().take() {
            source_id.remove();
            return Some(value);
        }
        // Blocks until an event arrives or the deadline source above fires.
        let _ = context.iteration(true);
    }
    // The deadline expired: the answer may still have landed in the same iteration.
    let value = slot.borrow_mut().take();
    if value.is_none() {
        log::warn!("[linux clipboard] request timed out after {CLIPBOARD_WAIT:?}");
    }
    value
}

/// The MIME type a plain-text payload is published under.
const PLAIN_TEXT: &str = "text/plain";
/// The MIME type an HTML payload is published under.
const HTML: &str = "text/html";
const RTF: &str = "text/rtf";
const RTF_APPLICATION: &str = "application/rtf";
/// The `TargetEntry::info` value that selects the HTML arm of the owner callback.
const HTML_INFO: u32 = 1;
/// The `TargetEntry::info` value that selects the plain-text arm of the owner callback.
const PLAIN_INFO: u32 = 2;

/// Runs `body` with the display's clipboard, or `None` when this thread has no usable one.
fn with_clipboard<R>(body: impl FnOnce(&gtk::Clipboard) -> R) -> Option<R> {
    if !gtk::is_initialized_main_thread() {
        return None;
    }
    let display = gtk::gdk::Display::default()?;
    display.default_seat()?;
    let clipboard = gtk::Clipboard::default(&display)?;
    Some(body(&clipboard))
}

/// `true` when this build can reach a display clipboard at all.
///
/// The GTK main thread, a display, a seat and a clipboard must all be available. In particular,
/// GDK's Wayland clipboard cannot publish a selection without a seat.
pub(crate) fn available() -> bool {
    with_clipboard(|_| ()).is_some()
}

/// A revision bumped by every `owner-change` signal the display clipboard emits.
///
/// # Why a counter rather than a callback (P-202)
///
/// [`Platform::clipboard_generation`](crate::platform::Platform::clipboard_generation) is a
/// polled revision by contract: a clipboard-manager host compares consecutive readings and
/// re-reads the clipboard when they differ, because the library cannot push an event onto a host
/// loop it does not own. GDK publishes exactly the underlying fact — `owner-change` fires whenever
/// the selection's owner changes, including when this process takes it by writing — so the
/// counter is a real measurement, not a derived guess.
static GENERATION: AtomicU64 = AtomicU64::new(0);
static WATCH_ACTIVE: AtomicBool = AtomicBool::new(false);

std::thread_local! {
    static WATCHED_CLIPBOARD: RefCell<Option<(gtk::glib::WeakRef<gtk::Clipboard>, gtk::glib::SignalHandlerId)>> =
        const { RefCell::new(None) };
}

/// Attaches the `owner-change` handler to `clipboard`, once per clipboard object.
fn watch_owner_change(clipboard: &gtk::Clipboard) {
    use gtk::glib::prelude::ObjectExt as _;
    WATCHED_CLIPBOARD.with(|watched| {
        let mut watched = watched.borrow_mut();
        if watched.as_ref().and_then(|(old, _)| old.upgrade()).as_ref() == Some(clipboard) {
            return;
        }
        if let Some((old, handler)) = watched.take() {
            if let Some(old) = old.upgrade() {
                old.disconnect(handler);
            }
        }
        let handler = clipboard.connect_local("owner-change", false, |_| {
            GENERATION.fetch_add(1, Ordering::SeqCst);
            None
        });
        let weak = gtk::glib::WeakRef::new();
        weak.set(Some(clipboard));
        *watched = Some((weak, handler));
        // A newly watched clipboard may already contain a different selection.
        GENERATION.fetch_add(1, Ordering::SeqCst);
        WATCH_ACTIVE.store(true, Ordering::SeqCst);
    });
}

/// A revision that changes whenever the display clipboard's owner changes.
///
/// `0` until a handler is attached or after a GTK-thread poll detects that the clipboard is
/// unavailable. Other threads observe the most recent GTK-thread poll.
pub(crate) fn generation() -> u64 {
    if gtk::is_initialized_main_thread() && with_clipboard(watch_owner_change).is_none() {
        use gtk::glib::prelude::ObjectExt as _;
        WATCHED_CLIPBOARD.with(|watched| {
            if let Some((old, handler)) = watched.borrow_mut().take() {
                if let Some(old) = old.upgrade() {
                    old.disconnect(handler);
                }
            }
        });
        WATCH_ACTIVE.store(false, Ordering::SeqCst);
    }
    if WATCH_ACTIVE.load(Ordering::SeqCst) {
        GENERATION.load(Ordering::SeqCst)
    } else {
        0
    }
}

/// Puts `text` on the display clipboard as plain text.
///
/// `gtk_clipboard_set_text` returns nothing, so the write is reported as **accepted**: GDK holds
/// the selection after the call, and `store()` hands it to the clipboard manager. The former
/// confirmation was a synchronous `wait_for_text()`, a nested main loop with no bound that could
/// freeze the caller on a wedged selection owner (G-602); that read-back is gone. A caller that
/// wants the value reads it through [`text`], which waits at most [`CLIPBOARD_WAIT`].
///
/// # Empty string
///
/// The write is accepted even when `text` is empty. GTK's Quartz backend was observed to return
/// `None` for an empty selection; that result does not establish the behavior of X11 or Wayland.
/// On an isolated X11 display the empty write advertises the text targets and answers them with
/// zero bytes, so [`text`] reports `Some("")` and a cleared clipboard reports `None`. GDK Wayland
/// was not measured here.
pub(crate) fn set_text(text: &str) -> bool {
    with_clipboard(|clipboard| {
        clipboard.set_text(text);
        // `store()` asks the clipboard manager to keep the value after this process exits.
        // Without it the text vanishes on exit, which is not what a user who pressed Ctrl+C
        // expects — and on a session with no manager it is a no-op, not a failure.
        clipboard.store();
        // # Why the write is no longer confirmed by a read-back
        //
        // `gtk_clipboard_set_text` returns nothing, so the old evidence was a synchronous
        // `wait_for_text()` — a nested main loop that can wait forever on a wedged selection
        // owner (G-602). The write is now reported as accepted (the selection was offered) and
        // the caller can read it back through [`text`], which is bounded. Reporting `false` on a
        // timeout would claim a failure that did not happen; reporting `true` for an offered
        // selection is the same contract the Wayland backend publishes.
        true
    })
    .unwrap_or(false)
}

/// The UTF-8 text targets read in preference order before GDK's legacy conversion.
const TEXT_TARGETS: [&str; 3] = ["UTF8_STRING", "text/plain;charset=utf-8", PLAIN_TEXT];

/// Reads `atom` as UTF-8, distinguishing a served empty text from an absent or failed reply.
fn text_target(atom: &gtk::gdk::Atom) -> Option<String> {
    with_clipboard(|clipboard| {
        let slot = Rc::new(RefCell::new(None));
        let answer = Rc::clone(&slot);
        clipboard.request_contents(atom, move |_clipboard, selection| {
            let value = match selection.length() {
                n if n < 0 => None,
                0 => Some(String::new()),
                _ => match String::from_utf8(selection.data()) {
                    Ok(text) => Some(text),
                    Err(error) => {
                        log::warn!("[linux clipboard] invalid UTF-8 text: {error}");
                        None
                    }
                },
            };
            *answer.borrow_mut() = Some(value);
        });
        wait_for(&slot).flatten()
    })
    .flatten()
}

/// The display clipboard's plain text, or `None` when it holds none.
///
/// An empty selection and a cleared clipboard are different facts: the first answers `Some("")`
/// because the owner supplied zero bytes for a text target, the second answers `None` because no
/// owner answered. `request_text` alone collapses both into `None` on X11, so the offered UTF-8
/// targets are read directly and GDK's conversion stays as the fallback for legacy target sets.
pub(crate) fn text() -> Option<String> {
    if !gtk::is_initialized_main_thread() {
        return None;
    }
    for target in TEXT_TARGETS {
        let atom = gtk::gdk::Atom::intern(target);
        if let Some(text) = text_target(&atom) {
            return Some(text);
        }
    }
    with_clipboard(|clipboard| {
        let slot = Rc::new(RefCell::new(None));
        let answer = Rc::clone(&slot);
        clipboard.request_text(move |_clipboard, text| {
            *answer.borrow_mut() = Some(text.map(|text| text.to_string()));
        });
        wait_for(&slot).flatten()
    })
    .flatten()
}

/// Publishes `html` (with `plain` as the fallback representation) on the display clipboard.
///
/// HTML has no `gtk_clipboard_set_*` helper: markup travels as an **owner-provided** target, which
/// is the `gtk_clipboard_set_with_data` shape. The callback below is what the display calls when
/// another application asks for the selection, and it must answer for the target it was asked
/// about — the `info` field of the [`gtk::TargetEntry`] is how the request says which one.
///
/// # The two channels, and what "success" means
///
/// `text/html` and a plain-text representation are published together, and the write is reported
/// as successful when **either** landed — the same rule the macOS (`setString:forType:` twice) and
/// iOS backends apply. A receiver without markup support reads the plain channel, and that is a
/// real delivery of what the caller asked for.
///
/// # The verified boundary
///
/// The write is reported by `set_with_data`, which answers whether the selection was offered.
/// The old read-back that tried to prove delivery ran a nested main loop with no bound, so it is
/// gone (G-602); a caller that needs the bytes reads them through the bounded [`html`].
///
/// The **markup** channel's delivery is still unverified on a live X11 host: on the one host where
/// GDK could be run against a live display during an earlier round (GTK 3 on macOS, whose quartz
/// backend maps selections onto `NSPasteboard`), a `SelectionData::set` for a non-text target came
/// back empty on the reading side, because that backend serves only UTF8_STRING from
/// owner-provided data. `SelectionData::set` with format 8 and the requested target is the
/// documented mechanism on X11 and XWayland, which is what this backend targets.
pub(crate) fn set_html(html: &str, plain: &str) -> bool {
    let html_owned: String = html.into();
    let plain_owned: String = plain.into();
    let owned = with_clipboard(|clipboard| {
        // The atom is interned **inside** the guard, not before it: `gdk_atom_intern` asserts
        // main-thread initialisation, so interning first turned a worker-thread call into a panic
        // instead of the `false` the guard exists to return.
        let html_atom = gtk::gdk::Atom::intern(HTML);
        let targets = [
            gtk::TargetEntry::new(HTML, gtk::TargetFlags::empty(), HTML_INFO),
            gtk::TargetEntry::new("UTF8_STRING", gtk::TargetFlags::empty(), PLAIN_INFO),
            gtk::TargetEntry::new(PLAIN_TEXT, gtk::TargetFlags::empty(), PLAIN_INFO),
        ];
        let offered = clipboard.set_with_data(&targets, move |_clipboard, selection, info| {
            // `selection.set_text` claims UTF8_STRING/TEXT; the HTML arm has no helper, so the
            // bytes go through the generic `set` with format 8 (`guchar`, the only format GDK
            // supports for `GtkSelectionData`).
            match info {
                HTML_INFO => selection.set(&html_atom, 8, html_owned.as_bytes()),
                PLAIN_INFO => {
                    selection.set_text(&plain_owned);
                }
                _ => {}
            }
        });
        if offered {
            // `store()` hands the selection to the clipboard manager so the value survives this
            // process; without it the payload disappears on exit.
            clipboard.store();
        }
        offered
    })
    .unwrap_or(false);

    // `set_with_data` reports whether the selection was offered; the read-back that used to
    // confirm it ran a nested main loop with no bound (G-602), so the offered selection is the
    // answer here and a caller that needs the bytes reads them through the bounded [`html`].
    owned
}

/// The display clipboard's HTML, or `None` when it holds none.
pub(crate) fn html() -> Option<String> {
    with_clipboard(|clipboard| {
        // Interned inside the guard for the reason given in `set_html`.
        let atom = gtk::gdk::Atom::intern(HTML);
        let slot = Rc::new(RefCell::new(None));
        let answer = Rc::clone(&slot);
        clipboard.request_contents(&atom, move |_clipboard, selection| {
            let value = match selection.length() {
                n if n < 0 => None,
                0 => Some(String::new()),
                _ => match String::from_utf8(selection.data()) {
                    Ok(html) => Some(html),
                    Err(error) => {
                        log::warn!("[linux clipboard] invalid UTF-8 HTML: {error}");
                        None
                    }
                },
            };
            *answer.borrow_mut() = Some(value);
        });
        wait_for(&slot).flatten()
    })
    .flatten()
}

/// Whether the display clipboard holds data of `content_type` (a MIME type).
pub(crate) fn has_format(content_type: &str) -> bool {
    match content_type {
        PLAIN_TEXT => text().is_some(),
        HTML => holds_target(HTML),
        // Every other MIME type — an application-defined one, or a fixed kind this backend does
        // not carry (`image/png`, `text/uri-list`) — is answered by asking the
        // selection for that target directly. This is what makes `has_format` truthful for a
        // custom type instead of only for the two the backend writes itself.
        other => holds_target(other),
    }
}

/// Whether the display clipboard offers `content_type` as a selection target.
///
/// The `TARGETS` reply reports the offered formats without transferring their payloads.
fn holds_target(content_type: &str) -> bool {
    if !gtk::is_initialized_main_thread() {
        return false;
    }
    let atom = gtk::gdk::Atom::intern(content_type);
    targets().is_some_and(|offered| offered.contains(&atom))
}

/// Publishes `data` under the application-defined `content_type` and reports whether it was stored.
///
/// This is the generic form of [`set_html`]: the type is interned as its own selection target and
/// served from an owner callback, which is the documented X11/XWayland mechanism for any MIME type.
/// `set_with_data` reports whether the selection was offered; the former read-back ran an
/// unbounded nested loop and is gone (G-602). A caller that needs the bytes reads them through
/// the bounded [`typed`].
///
/// # The verified boundary
///
/// The same one `set_html`'s markup arm records: the owner-provided-target mechanism is what X11
/// and XWayland specify, and this crate has no X11 host in its gate suite, so a custom target is
/// reported as *verified where a display serves it* (the `MockClipboard` round-trip) and otherwise
/// as *unverified on this host* rather than claimed.
pub(crate) fn set_typed(content_type: &str, data: &[u8]) -> bool {
    set_typed_targets(&[content_type], data)
}

fn set_typed_targets(content_types: &[&str], data: &[u8]) -> bool {
    let data_owned = data.to_vec();
    let offered = with_clipboard(|clipboard| {
        let targets: Vec<_> = content_types
            .iter()
            .map(|content_type| gtk::TargetEntry::new(content_type, gtk::TargetFlags::empty(), 1))
            .collect();
        let offered = clipboard.set_with_data(&targets, move |_clipboard, selection, _info| {
            selection.set(&selection.target(), 8, &data_owned);
        });
        if offered {
            // `store()` hands the selection to the clipboard manager so the payload survives this
            // process; on a session with no manager it is a no-op, not a failure.
            clipboard.store();
        }
        offered
    })
    .unwrap_or(false);

    // See `set_html`: the offered selection is the answer, and the former read-back ran an
    // unbounded nested loop (G-602).
    offered
}

fn targets() -> Option<Vec<gtk::gdk::Atom>> {
    with_clipboard(|clipboard| {
        let atom = gtk::gdk::Atom::intern("TARGETS");
        let slot = Rc::new(RefCell::new(None));
        let answer = Rc::clone(&slot);
        clipboard.request_contents(&atom, move |_clipboard, selection| {
            *answer.borrow_mut() =
                Some(if selection.length() >= 0 { selection.targets() } else { None });
        });
        wait_for(&slot).flatten()
    })
    .flatten()
}

/// The bytes the display clipboard holds under `content_type`, or `None` when it holds none.
pub(crate) fn typed(content_type: &str) -> Option<Vec<u8>> {
    with_clipboard(|clipboard| {
        // Interned inside the guard for the reason `set_html` records.
        let atom = gtk::gdk::Atom::intern(content_type);
        let slot = Rc::new(RefCell::new(None));
        let answer = Rc::clone(&slot);
        clipboard.request_contents(&atom, move |_clipboard, selection| {
            let value = match selection.length() {
                n if n < 0 => None,
                0 => Some(Vec::new()),
                _ => Some(selection.data()),
            };
            *answer.borrow_mut() = Some(value);
        });
        wait_for(&slot).flatten()
    })
    .flatten()
}

/// The Linux/GTK host clipboard.
///
/// # What it carries, and what it does not
///
/// Text, HTML, RTF, and any application-defined MIME type (an X11/Wayland selection target).
/// RTF and custom types use the same owner-provided-target mechanism as HTML.
///
/// The remaining *structured* kinds are refused (`false` / `None`) rather than silently dropped:
///
/// * an image would have to become a `gdk_pixbuf::Pixbuf`, and the RGBA buffer this crate carries
///   is `&[u8]` with no guaranteed lifetime for a zero-copy wrapper — a copy would double the
///   allocation for a payload whose only consumer is another application;
/// * a file list would have to become `text/uri-list`, and a URI list is a set of *URIs*, not
///   paths, so a `PathBuf` cannot be published without a claim about how it should be encoded.
///
/// An application that wants to move any of those payloads by name can still do so through
/// [`RichClipboardBackend::set_contents_with_type`], which publishes the bytes under its own type.
///
/// # State
///
/// None. GDK is the state: the clipboard is looked up per call, which is also what keeps this type
/// `Send + Sync` (the trait requires it) even though `gtk::Clipboard` is neither.
pub struct GdkClipboard;

impl GdkClipboard {
    /// Creates the backend.
    pub fn new() -> Self {
        Self
    }
}

impl Default for GdkClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl RichClipboardBackend for GdkClipboard {
    fn set_contents(&self, content: ClipboardContent) -> bool {
        match &content {
            ClipboardContent::Text(text) => set_text(text),
            ClipboardContent::Html { html, plain } => set_html(html, plain),
            ClipboardContent::Rtf(data) => set_typed_targets(&[RTF, RTF_APPLICATION], data),
            // An application-defined type is published as its own selection target (see
            // `set_typed`); the structured `Custom` variant and the byte-level
            // `set_contents_with_type` entry therefore take the same path.
            ClipboardContent::Custom { content_type, data } => set_typed(content_type, data),
            other => {
                log::warn!(
                    "[linux clipboard] {} is not carried by this backend; the write is reported \
                     as refused rather than pretended",
                    other.content_type()
                );
                false
            }
        }
    }

    fn get_contents(&self) -> Option<ClipboardContent> {
        let offered = targets()?;
        if offered.contains(&gtk::gdk::Atom::intern(HTML)) {
            let html = html()?;
            let plain = if gtk::targets_include_text(&offered) {
                match text() {
                    Some(plain) => plain,
                    None => {
                        log::warn!("[linux clipboard] advertised plain text could not be read");
                        return None;
                    }
                }
            } else {
                String::new()
            };
            return Some(ClipboardContent::Html { html, plain });
        }
        for mime in [RTF, RTF_APPLICATION] {
            if offered.contains(&gtk::gdk::Atom::intern(mime)) {
                return typed(mime).map(ClipboardContent::Rtf);
            }
        }
        text().map(ClipboardContent::Text)
    }

    fn has_format(&self, content_type: &str) -> bool {
        has_format(content_type)
    }

    /// Reads by type directly from the display, rather than from [`Self::get_contents`].
    ///
    /// The structured accessor can only recognize the fixed kinds it knows; a custom type has to be
    /// asked for by name, which is what this native typed channel does. The fixed byte-oriented
    /// kinds are served too, so a caller that reads everything by type gets a uniform answer.
    fn get_contents_for_type(&self, content_type: &str) -> Option<Vec<u8>> {
        match content_type {
            PLAIN_TEXT => text().map(String::into_bytes),
            HTML => html().map(String::into_bytes),
            other => typed(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires exclusive use of the default GLib main context"]
    fn clipboard_wait_returns_ready_value_or_times_out() {
        let slot = Rc::new(RefCell::new(Some(7)));
        assert_eq!(wait_for(&slot), Some(7));
        assert_eq!(wait_for(&slot), None);
    }

    /// A thread that never called `gtk::init` must be answered `None`/`false`, not crashed into.
    ///
    /// This is the guard every entry point opens with, and the one that keeps a worker thread from
    /// touching GTK objects it does not own. It holds on any host: a non-main thread is a
    /// non-main thread whether or not a display exists.
    #[test]
    fn a_non_main_thread_is_answered_instead_of_touching_gtk() {
        let answer = std::thread::spawn(|| {
            let clipboard = GdkClipboard::new();
            (
                text(),
                html(),
                has_format(PLAIN_TEXT),
                set_text("x"),
                clipboard.has_format(RTF),
                clipboard.get_contents(),
                clipboard.set_contents(ClipboardContent::Rtf(Vec::from([1]))),
            )
        })
        .join()
        .expect("the probe thread must not panic");
        assert_eq!(answer, (None, None, false, false, false, None, false));
    }

    #[test]
    #[ignore = "requires an isolated initialized GTK display"]
    fn clipboard_watch_rebinds_when_the_object_changes() {
        gtk::init().expect("GTK display");
        let display = gtk::gdk::Display::default().expect("GTK display");
        let clipboard = gtk::Clipboard::default(&display).expect("display clipboard");
        let other = gtk::Clipboard::for_display(&display, &gtk::gdk::Atom::intern("RW_WATCH_TEST"));
        assert_ne!(clipboard, other);

        watch_owner_change(&clipboard);
        let first = GENERATION.load(Ordering::SeqCst);
        watch_owner_change(&clipboard);
        assert_eq!(GENERATION.load(Ordering::SeqCst), first);
        watch_owner_change(&other);
        let switched = GENERATION.load(Ordering::SeqCst);
        assert!(switched > first);
        assert!(generation() > switched, "a GTK-thread poll must restore the default clipboard");
    }
}
