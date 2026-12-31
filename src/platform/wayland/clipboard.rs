// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Wayland clipboard over `wl_data_device` (BLUE28 B28.04 / B28.11).
//!
//! # What this replaces
//!
//! The backend used to keep the clipboard as an in-process `String` on
//! [`BackendState`](crate::platform::state::BackendState). That made the call sites look
//! implemented while nothing reached another application: a copy in one process could never be
//! pasted in another, and [`Platform::capabilities`](crate::platform::Platform::capabilities)
//! therefore reported `clipboard: false`.
//!
//! This module binds the one protocol Wayland defines for it:
//!
//! * `wl_data_device_manager` creates a `wl_data_device` for the session's `wl_seat`;
//! * a write creates a `wl_data_source` that offers the MIME types of the content and calls
//!   `wl_data_device.set_selection`;
//! * a read receives the current `wl_data_offer` into a pipe and drains it, on the thread that
//!   owns the event queue.
//!
//! # Serial numbers
//!
//! `set_selection` takes the serial of the input event that triggered the copy. A compositor uses
//! it to reject a selection change from a client that does not currently have focus. This backend
//! does not own input delivery (the host feeds the widget layer), so a copy made before any seat
//! event has a serial of `0`. In that state the content is stored locally and **published on the
//! first seat event that carries a serial** ([`WaylandClipboard::note_serial`]). That keeps a
//! toolbar Copy button working without inventing a serial the compositor would reject, and still
//! lets a real copy reach the compositor as soon as the user has interacted.
//!
//! # Failure is not success
//!
//! While an external offer exists, missing formats and failed transfers do not fall back to the
//! previously recorded local selection. Image content is not offered as PNG:
//! [`ClipboardContent::Image`] carries RGBA, so doing so would mislabel the bytes.
//! HTML and RTF are retained as rich content when offered alongside plain text; for RTF, the
//! plain-text accessor uses the separately offered text. A failed rich transfer is not reported
//! as a successful plain-text read.
#![cfg(all(feature = "wayland-native", unix_desktop))]

use super::platform_impl::WaylandSessionState;
use crate::compat::{lock, Arc, Mutex, String, ToString, Vec};
use crate::platform::clipboard::{ClipboardContent, RichClipboardBackend};
use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use wayland_client::protocol::wl_data_device::WlDataDevice;
use wayland_client::protocol::wl_data_device_manager::WlDataDeviceManager;
use wayland_client::protocol::wl_data_offer::WlDataOffer;
use wayland_client::protocol::wl_data_source::WlDataSource;
use wayland_client::{Connection, Proxy, QueueHandle};

/// The text MIME types, most specific first.
const TEXT_MIMES: [&str; 4] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING"];
/// How long a read waits for the source application before reporting failure.
const READ_TIMEOUT_MS: i32 = 500;
/// How long the caller waits for a typed clipboard read before giving up for this call.
///
/// The actual pipe read still uses [`READ_TIMEOUT_MS`] on a worker thread; this is the UI-facing
/// bound. A source app that is slow to serve the MIME type must not freeze the frame loop.
const TYPED_READ_WAIT_MS: u64 = 16;

/// The clipboard state shared by the platform and the session's protocol dispatch.
#[derive(Clone)]
pub(crate) struct WaylandClipboard {
    inner: Arc<Mutex<Inner>>,
}

/// One `wl_data_offer` and the MIME types it advertised.
struct Offer {
    proxy: WlDataOffer,
    mimes: Vec<String>,
}

/// The live protocol channel, present only once a `wl_data_device` was created.
struct Channel {
    #[allow(dead_code)]
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    qh: QueueHandle<WaylandSessionState>,
    conn: Connection,
}

struct Inner {
    channel: Option<Channel>,
    offer: Option<Offer>,
    pending_offers: HashMap<wayland_client::backend::ObjectId, Offer>,
    drag_offer: Option<WlDataOffer>,
    selection_cleared: bool,
    /// The content this process wrote, also served from `send` events.
    local: Option<ClipboardContent>,
    /// A local write still waiting for a channel and a usable input serial.
    pending_publication: bool,
    /// Kept alive while the compositor owns the selection.
    source: Option<WlDataSource>,
    /// Each source serves the contents it advertised until the compositor cancels it.
    sources: HashMap<wayland_client::backend::ObjectId, (WlDataSource, ClipboardContent)>,
    /// Serial of the most recent seat event.
    last_serial: u32,
    /// Bumped whenever the selection changes or we write, for `clipboard_generation`.
    generation: u64,
    /// The last successful remote read.
    ///
    /// A read no longer blocks the caller: the `receive` request is queued on the caller's
    /// thread (proxies are thread-affine) and the pipe is drained on a worker. This is the value
    /// that worker publishes, so a second read observes the result without another transfer.
    remote: Option<ClipboardContent>,
    /// Plain-text representation offered alongside richer remote content.
    remote_text: Option<String>,
    /// Set while a worker is draining a receive pipe, so repeated reads do not start a thread
    /// each and flood the source application with requests.
    fetching: bool,
}

impl WaylandClipboard {
    /// Creates an empty clipboard with no protocol channel.
    pub(crate) fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                channel: None,
                offer: None,
                pending_offers: HashMap::new(),
                drag_offer: None,
                selection_cleared: false,
                local: None,
                pending_publication: false,
                source: None,
                sources: HashMap::new(),
                last_serial: 0,
                generation: 0,
                remote: None,
                remote_text: None,
                fetching: false,
            })),
        }
    }

    /// Drops the protocol channel before a new session is built.
    ///
    /// Proxies from a dead connection would otherwise look live to `has_channel` and a write
    /// would queue a request no compositor reads.
    pub(crate) fn clear_channel(&self) {
        let mut inner = lock(&self.inner);
        inner.clear_channel();
    }

    /// Records the `wl_data_device` and the queue it belongs to; called once per session.
    pub(crate) fn attach_channel(
        &self,
        manager: WlDataDeviceManager,
        device: WlDataDevice,
        qh: QueueHandle<WaylandSessionState>,
        conn: Connection,
    ) {
        let mut inner = lock(&self.inner);
        inner.clear_channel();
        inner.channel = Some(Channel { manager, device, qh, conn });
        if inner.pending_publication {
            inner.publish();
        }
    }

    /// Whether a `wl_data_device` exists on a connection without a detected error.
    pub(crate) fn has_channel(&self) -> bool {
        lock(&self.inner)
            .channel
            .as_ref()
            .is_some_and(|channel| channel.conn.backend().last_error().is_none())
    }

    /// A revision bumped by selection changes and local writes.
    pub(crate) fn generation(&self) -> u64 {
        lock(&self.inner).generation
    }

    /// Records the serial of a seat event and publishes content waiting for one.
    pub(crate) fn note_serial(&self, serial: u32) {
        if serial == 0 {
            return;
        }
        let mut inner = lock(&self.inner);
        inner.last_serial = serial;
        if inner.pending_publication {
            inner.publish();
        }
    }

    pub(crate) fn clear_input_serial(&self) {
        lock(&self.inner).last_serial = 0;
    }

    /// A `data_device.data_offer` arrived.
    pub(crate) fn note_offer(&self, proxy: WlDataOffer) {
        let mut inner = lock(&self.inner);
        inner.pending_offers.insert(proxy.id(), Offer { proxy, mimes: Vec::new() });
    }

    /// One `wl_data_offer.offer` arrived for the current offer.
    pub(crate) fn note_mime(&self, proxy: &WlDataOffer, mime: &str) {
        let mut inner = lock(&self.inner);
        let id = proxy.id();
        let offer = if let Some(offer) = inner.pending_offers.get_mut(&id) {
            offer
        } else if let Some(offer) = inner.offer.as_mut().filter(|offer| offer.proxy.id() == id) {
            offer
        } else {
            log::warn!("[wayland] clipboard: MIME offered for an unknown data offer");
            return;
        };
        if !offer.mimes.iter().any(|existing| existing == mime) {
            offer.mimes.push(mime.to_string());
        }
    }

    pub(crate) fn note_drag_enter(&self, proxy: Option<WlDataOffer>) {
        let mut inner = lock(&self.inner);
        if let Some(previous) = inner.drag_offer.take() {
            if previous.is_alive() {
                previous.destroy();
            }
        }
        if let Some(proxy) = proxy {
            inner.pending_offers.remove(&proxy.id());
            inner.drag_offer = Some(proxy);
        }
    }

    pub(crate) fn note_drag_leave(&self) {
        let mut inner = lock(&self.inner);
        if let Some(offer) = inner.drag_offer.take() {
            if offer.is_alive() {
                offer.destroy();
            }
        }
    }

    /// A `data_device.selection` arrived. `None` means the selection was cleared.
    pub(crate) fn note_selection(&self, proxy: Option<WlDataOffer>) {
        let mut inner = lock(&self.inner);
        let selected = proxy.map(|proxy| {
            inner.pending_offers.remove(&proxy.id()).unwrap_or_else(|| {
                log::warn!("[wayland] clipboard: selected offer was not announced");
                Offer { proxy, mimes: Vec::new() }
            })
        });
        if let Some(previous) = inner.offer.take() {
            if selected.as_ref().is_none_or(|offer| offer.proxy.id() != previous.proxy.id())
                && previous.proxy.is_alive()
            {
                previous.proxy.destroy();
            }
        }
        inner.selection_cleared = selected.is_none();
        inner.offer = selected;
        inner.pending_publication = false;
        // The new selection invalidates the cached read from the old one.
        inner.remote = None;
        inner.remote_text = None;
        inner.fetching = false;
        inner.generation = inner.generation.wrapping_add(1);
    }

    /// A `wl_data_source.send` arrived: write the requested representation into `fd`.
    pub(crate) fn serve(&self, source: &WlDataSource, mime: &str, fd: OwnedFd) {
        let bytes = {
            let inner = lock(&self.inner);
            inner.sources.get(&source.id()).and_then(|(_, content)| bytes_for(content, mime))
        };
        let Some(bytes) = bytes else {
            log::warn!("[wayland] clipboard: no representation for '{mime}'");
            return;
        };
        // Dropping the `File` closes our end, which is the EOF the receiver waits for.
        let mut file = std::fs::File::from(fd);
        use std::io::Write;
        if let Err(e) = file.write_all(&bytes) {
            log::warn!("[wayland] clipboard: writing '{mime}' failed: {e}");
        }
    }

    pub(crate) fn cancel_source(&self, source: &WlDataSource) {
        let mut inner = lock(&self.inner);
        if let Some((source, _)) = inner.sources.remove(&source.id()) {
            if inner.source.as_ref().is_some_and(|current| current.id() == source.id()) {
                inner.source = None;
            }
            if source.is_alive() {
                source.destroy();
            }
        } else {
            log::debug!("[wayland] clipboard: cancellation for an unknown source");
        }
    }

    /// The plain-text clipboard contents, or `None` when the clipboard holds no text.
    pub(crate) fn text(&self) -> Option<String> {
        let has_offer = lock(&self.inner).offer.is_some();
        if has_offer {
            // The first read queues a worker that drains the source pipe. Returning `None`
            // immediately made the **first** paste after an external copy look empty even though
            // the data was on its way. Paste is a user action, not a frame path, so wait for the
            // worker for a bounded interval (the same 16 ms budget as the typed read) and then
            // answer honestly.
            //
            // The wait itself does not step through 1 ms sleeps when it can block: the read
            // worker signals the frame-wait channel *after* it has stored the result (see the
            // worker in `read_contents`), so a wake here means the data is already cached. Other
            // threads' wakes only cost one extra poll, still inside the same 16 ms budget. The
            // `alloc_frugal` profile has no wake channel and keeps the old 1 ms poll.
            for _ in 0..16 {
                let _ = self.read_contents();
                let inner = lock(&self.inner);
                if let Some(content) = inner.remote.as_ref() {
                    return match content {
                        ClipboardContent::Text(text) => Some(text.clone()),
                        ClipboardContent::Html { .. } | ClipboardContent::Rtf(_) => {
                            inner.remote_text.clone()
                        }
                        _ => None,
                    };
                }
                if !inner.fetching {
                    break;
                }
                drop(inner);
                #[cfg(alloc_frugal)]
                std::thread::sleep(std::time::Duration::from_millis(1));
                #[cfg(not(alloc_frugal))]
                {
                    let observed = crate::platform::frame_wait::generation();
                    // Re-check after taking the generation: the worker may have finished (and
                    // woken) between the check above and now, and `wait_after` would then sleep
                    // a full slice for data that is already there.
                    if !lock(&self.inner).fetching {
                        break;
                    }
                    crate::platform::frame_wait::wait_after(
                        observed,
                        std::time::Duration::from_millis(1),
                    );
                }
            }
            return None;
        }
        let inner = lock(&self.inner);
        if inner.selection_cleared || inner.offer.is_some() {
            return None;
        }
        inner.local.as_ref().and_then(|content| match content {
            ClipboardContent::Text(text) => Some(text.clone()),
            ClipboardContent::Html { plain, .. } => Some(plain.clone()),
            _ => None,
        })
    }

    /// Reads the current selection as rich content.
    ///
    /// Returns the cached remote read immediately and, when there is no cache, queues the
    /// `receive` requests and drains their pipes on a worker thread. The caller therefore never
    /// waits for the source application: a slow or wedged source can no longer freeze the UI for
    /// `READ_TIMEOUT_MS`.
    fn read_contents(&self) -> Option<ClipboardContent> {
        let (offer, mimes, conn, cached, fetching, local, generation, selection_cleared) = {
            let inner = lock(&self.inner);
            (
                inner.offer.as_ref().map(|offer| offer.proxy.clone()),
                inner.offer.as_ref().map(|offer| offer.mimes.clone()).unwrap_or_default(),
                inner.channel.as_ref().map(|channel| channel.conn.clone()),
                inner.remote.clone(),
                inner.fetching,
                inner.local.clone(),
                inner.generation,
                inner.selection_cleared,
            )
        };
        let Some(offer) = offer else {
            return if selection_cleared { None } else { local };
        };
        let conn = conn?;
        if cached.is_none() && !fetching {
            // Queue the receives on *this* thread: `WlDataOffer` is a protocol proxy bound to the
            // session's connection. Only the pipe descriptors cross to the worker.
            let plan = read_plan(&mimes);
            let html_has_plain =
                plan.first() == Some(&"text/html") && plan.iter().any(|mime| is_text_mime(mime));
            let mut requests: Vec<(String, OwnedFd)> = Vec::with_capacity(plan.len());
            for mime in plan {
                if let Some(read_end) = receive_to_pipe(&offer, &conn, mime) {
                    requests.push((mime.to_string(), read_end));
                } else if requests.is_empty() {
                    return None;
                }
            }
            if !requests.is_empty() {
                let primary = requests[0].0.clone();
                {
                    let mut guard = lock(&self.inner);
                    if guard.generation != generation || guard.fetching {
                        return None;
                    }
                    guard.fetching = true;
                }
                let inner = self.inner.clone();
                let spawned = std::thread::Builder::new()
                    .name("wayland-clipboard-read".to_string())
                    .spawn(move || {
                        let reads: Vec<(String, Vec<u8>)> = requests
                            .into_iter()
                            .filter_map(|(mime, read_end)| {
                                finish_read(read_end).map(|bytes| (mime, bytes))
                            })
                            .collect();
                        let text = reads
                            .iter()
                            .find(|(mime, _)| is_text_mime(mime))
                            .and_then(|(_, bytes)| decode(bytes.clone()));
                        let content = content_from_reads(&primary, html_has_plain, reads);
                        let mut guard = lock(&inner);
                        guard.finish_remote_read(generation, content, text);
                        drop(guard);
                        // A host that renders clipboard state can now observe the result.
                        crate::platform::frame_wait::wake();
                    });
                if let Err(error) = spawned {
                    log::error!("[wayland] clipboard: failed to start read worker: {error}");
                    lock(&self.inner).finish_remote_read(generation, None, None);
                }
            }
        }
        cached
    }
}

impl Inner {
    fn clear_channel(&mut self) {
        self.source = None;
        for (_, (source, _)) in self.sources.drain() {
            if source.is_alive() {
                source.destroy();
            }
        }
        if let Some(offer) = self.offer.take() {
            if offer.proxy.is_alive() {
                offer.proxy.destroy();
            }
        }
        for (_, offer) in self.pending_offers.drain() {
            if offer.proxy.is_alive() {
                offer.proxy.destroy();
            }
        }
        if let Some(offer) = self.drag_offer.take() {
            if offer.is_alive() {
                offer.destroy();
            }
        }
        self.channel = None;
        self.last_serial = 0;
        self.selection_cleared = false;
        self.remote = None;
        self.remote_text = None;
        self.fetching = false;
        self.generation = self.generation.wrapping_add(1);
    }

    fn finish_remote_read(
        &mut self,
        generation: u64,
        content: Option<ClipboardContent>,
        text: Option<String>,
    ) {
        if self.generation != generation {
            return;
        }
        self.fetching = false;
        if let Some(content) = content {
            self.remote = Some(content);
            self.remote_text = text;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Offers the local content to the compositor.
    ///
    fn publish(&mut self) {
        if self.last_serial == 0 {
            return;
        }
        let Some(channel) = self.channel.as_ref() else { return };
        let Some(content) = self.local.as_ref().cloned() else { return };
        let mimes = offered_mimes(&content);
        if mimes.is_empty() {
            log::warn!(
                "[wayland] clipboard: '{}' has no Wayland representation and was not offered",
                content.content_type()
            );
            self.pending_publication = false;
            return;
        }
        let source = channel.manager.create_data_source(&channel.qh, ());
        for mime in mimes {
            source.offer(mime.to_string());
        }
        self.sources.insert(source.id(), (source.clone(), content));
        self.source = Some(source.clone());
        self.pending_publication = false;
        channel.device.set_selection(Some(&source), self.last_serial);
        if let Err(e) = channel.conn.flush() {
            log::warn!("[wayland] clipboard: flush failed: {e}");
        }
    }
}

impl RichClipboardBackend for WaylandClipboard {
    fn set_contents(&self, content: ClipboardContent) -> bool {
        let mut inner = lock(&self.inner);
        inner.local = Some(content);
        inner.pending_publication = true;
        inner.selection_cleared = false;
        inner.remote = None;
        inner.remote_text = None;
        inner.fetching = false;
        inner.generation = inner.generation.wrapping_add(1);
        inner.publish();
        true
    }

    fn get_contents(&self) -> Option<ClipboardContent> {
        self.read_contents()
    }

    fn has_format(&self, content_type: &str) -> bool {
        let inner = lock(&self.inner);
        if let Some(offer) = inner.offer.as_ref() {
            return offer.mimes.iter().any(|mime| mime == content_type);
        }
        if inner.selection_cleared {
            return false;
        }
        inner.local.as_ref().is_some_and(|content| {
            content.content_type() == content_type || offered_mimes(content).contains(&content_type)
        })
    }

    fn set_contents_with_type(&self, content_type: &str, data: &[u8]) -> bool {
        self.set_contents(ClipboardContent::Custom {
            content_type: content_type.to_string(),
            data: data.to_vec(),
        })
    }

    fn get_contents_for_type(&self, content_type: &str) -> Option<Vec<u8>> {
        let (offer, mimes, conn, local, generation, selection_cleared) = {
            let inner = lock(&self.inner);
            (
                inner.offer.as_ref().map(|offer| offer.proxy.clone()),
                inner.offer.as_ref().map(|offer| offer.mimes.clone()).unwrap_or_default(),
                inner.channel.as_ref().map(|channel| channel.conn.clone()),
                inner.local.clone(),
                inner.generation,
                inner.selection_cleared,
            )
        };
        if let Some(offer) = offer {
            let conn = conn?;
            if mimes.iter().any(|mime| mime == content_type) {
                // The pipe read can wait up to `READ_TIMEOUT_MS` for the source app. Run it on
                // a short-lived worker and bound the caller's wait, so a wedged source cannot
                // stall the UI thread. A timeout is reported as no typed payload.
                let mime = content_type.to_string();
                let worker_offer = offer.clone();
                let worker_conn = conn.clone();
                let (sender, receiver) = std::sync::mpsc::sync_channel(1);
                let spawned = std::thread::Builder::new()
                    .name("rw-clipboard-typed".to_string())
                    .spawn(move || {
                        let _ = sender.send(read_mime(&worker_offer, &worker_conn, &mime));
                    });
                let read = match spawned {
                    Ok(_) => receiver
                        .recv_timeout(std::time::Duration::from_millis(TYPED_READ_WAIT_MS))
                        .ok()
                        .flatten(),
                    // Thread creation can fail only on resource exhaustion; the synchronous
                    // read is then the honest fallback rather than losing the paste.
                    Err(error) => {
                        log::debug!(
                            "[wayland] typed clipboard worker could not start ({error}); reading inline"
                        );
                        read_mime(&offer, &conn, content_type)
                    }
                };
                return if lock(&self.inner).generation == generation { read } else { None };
            }
            return None;
        }
        if selection_cleared {
            return None;
        }
        local.and_then(|content| {
            offered_mimes(&content)
                .contains(&content_type)
                .then(|| bytes_for(&content, content_type))
                .flatten()
        })
    }
}

/// The MIME types a content can be served as.
fn offered_mimes(content: &ClipboardContent) -> Vec<&str> {
    match content {
        ClipboardContent::Text(_) => TEXT_MIMES.to_vec(),
        ClipboardContent::Html { .. } => {
            let mut mimes = Vec::with_capacity(3);
            mimes.push("text/html");
            mimes.extend_from_slice(&TEXT_MIMES[..2]);
            mimes
        }
        ClipboardContent::Rtf(_) => Vec::from(["text/rtf", "application/rtf"]),
        // RGBA bytes are not a PNG, and `text/uri-list` needs a URI spelling this crate does not
        // impose, so neither is offered rather than mislabelled.
        ClipboardContent::Image { .. } => Vec::new(),
        #[cfg(not(alloc_frugal))]
        ClipboardContent::Files(_) => Vec::new(),
        ClipboardContent::Custom { content_type, .. } => Vec::from([content_type.as_str()]),
    }
}

/// The bytes `content` answers for `mime`, or `None` when it has no such representation.
fn bytes_for(content: &ClipboardContent, mime: &str) -> Option<Vec<u8>> {
    match content {
        ClipboardContent::Text(text) if is_text_mime(mime) => Some(text.as_bytes().to_vec()),
        ClipboardContent::Html { html, plain } => {
            if mime == "text/html" {
                Some(html.as_bytes().to_vec())
            } else if is_text_mime(mime) {
                Some(plain.as_bytes().to_vec())
            } else {
                None
            }
        }
        ClipboardContent::Rtf(bytes) if mime == "text/rtf" || mime == "application/rtf" => {
            Some(bytes.clone())
        }
        ClipboardContent::Custom { content_type, data } if content_type == mime => {
            Some(data.clone())
        }
        _ => None,
    }
}

fn is_text_mime(mime: &str) -> bool {
    TEXT_MIMES.contains(&mime)
}

fn decode(bytes: Vec<u8>) -> Option<String> {
    String::from_utf8(bytes).ok()
}

/// The MIME types to request for a plain/rich paste, in priority order.
///
/// One decision shared by the caller and the worker: the caller needs it to queue the
/// `receive` requests, and the worker needs the same order to interpret the bytes.
fn read_plan(mimes: &[String]) -> Vec<&str> {
    let has = |mime: &str| mimes.iter().any(|offered| offered == mime);
    if has("text/html") {
        let mut plan = vec!["text/html"];
        if let Some(plain) = TEXT_MIMES.iter().find(|mime| has(mime)) {
            plan.push(*plain);
        }
        return plan;
    }
    if let Some(rtf) = ["text/rtf", "application/rtf"].into_iter().find(|mime| has(mime)) {
        let mut plan = vec![rtf];
        if let Some(plain) = TEXT_MIMES.iter().find(|mime| has(mime)) {
            plan.push(*plain);
        }
        return plan;
    }
    if let Some(text) = TEXT_MIMES.iter().find(|mime| has(mime)) {
        return vec![*text];
    }
    // A single non-text type (an application-defined type) round-trips by name.
    mimes
        .iter()
        .find(|mime| !TEXT_MIMES.contains(&mime.as_str()) && mime.as_str() != "text/html")
        .map(|mime| vec![mime.as_str()])
        .unwrap_or_default()
}

/// Queues `receive` for `mime` and returns the pipe's read end.
///
/// Only this half runs on the caller's thread: `WlDataOffer` is a proxy bound to the session's
/// connection, while the descriptor is free to cross to a worker. The wait for the source
/// application happens in [`finish_read`], not here.
fn receive_to_pipe(offer: &WlDataOffer, conn: &Connection, mime: &str) -> Option<OwnedFd> {
    let mut fds = [0i32; 2];
    // SAFETY: `fds` is a valid two-element array; `pipe2` either fills both entries or fails
    // without changing them, and the owned ends below are only constructed on success.
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    if rc != 0 {
        log::warn!("[wayland] clipboard: pipe2 failed");
        return None;
    }
    // SAFETY: `fds[1]` is a fresh descriptor this function owns and has not wrapped elsewhere.
    let write_end = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    offer.receive(mime.to_string(), write_end.as_fd());
    // Dropping our write end is what lets the receiver observe EOF after the compositor's copy.
    drop(write_end);
    if let Err(e) = conn.flush() {
        log::warn!("[wayland] clipboard: receive flush failed: {e}");
        // SAFETY: `fds[0]` is fresh and owned here; closing it once is required.
        unsafe { libc::close(fds[0]) };
        return None;
    }
    // SAFETY: `fds[0]` is a fresh descriptor this function owns and has not wrapped elsewhere.
    Some(unsafe { OwnedFd::from_raw_fd(fds[0]) })
}

/// Waits for the source application to write and drains the pipe.
///
/// FFI/safety: `read_end` is owned by this call, so it is closed exactly once — by the `File`
/// wrapper on the read path, or by dropping the `OwnedFd` on the timeout path.
fn finish_read(read_end: OwnedFd) -> Option<Vec<u8>> {
    let mut file = std::fs::File::from(read_end);
    let mut bytes = Vec::new();
    use std::io::Read;
    let deadline = std::time::Instant::now() + READ_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            log::warn!("[wayland] clipboard: transfer timed out");
            return None;
        }
        let timeout = remaining.as_millis().saturating_add(1).min(i32::MAX as u128) as i32;
        let mut pollfd = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: `pollfd` is a valid array of one entry for the duration of the call.
        let ready = unsafe { libc::poll(&mut pollfd, 1, timeout) };
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            log::warn!("[wayland] clipboard: poll failed: {error}");
            return None;
        }
        if ready == 0 {
            log::warn!("[wayland] clipboard: transfer timed out");
            return None;
        }
        let mut chunk = [0u8; 8192];
        match file.read(&mut chunk) {
            Ok(0) => return Some(bytes),
            Ok(count) => bytes.extend_from_slice(&chunk[..count]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                log::warn!("[wayland] clipboard: reading the transfer failed: {error}");
                return None;
            }
        }
    }
}

/// Turns the completed reads into the rich-content shape the read plan asked for.
fn content_from_reads(
    primary: &str,
    html_has_plain: bool,
    mut reads: Vec<(String, Vec<u8>)>,
) -> Option<ClipboardContent> {
    if !reads.iter().any(|(mime, _)| mime == primary) {
        log::warn!("[wayland] clipboard: reading primary representation '{primary}' failed");
        return None;
    }
    if let Some(position) = reads.iter().position(|(mime, _)| mime == "text/html") {
        let (_, html_bytes) = reads.remove(position);
        let html = decode(html_bytes)?;
        let plain = if html_has_plain {
            match reads
                .iter()
                .find(|(mime, _)| is_text_mime(mime))
                .and_then(|(_, bytes)| decode(bytes.clone()))
            {
                Some(plain) => plain,
                None => {
                    log::warn!("[wayland] clipboard: advertised plain text could not be read");
                    return None;
                }
            }
        } else {
            String::new()
        };
        return Some(ClipboardContent::Html { html, plain });
    }
    if let Some(position) =
        reads.iter().position(|(mime, _)| mime == "text/rtf" || mime == "application/rtf")
    {
        return Some(ClipboardContent::Rtf(reads.remove(position).1));
    }
    if let Some((_, bytes)) = reads.iter().find(|(mime, _)| is_text_mime(mime)) {
        return decode(bytes.clone()).map(ClipboardContent::Text);
    }
    let (content_type, data) = reads.into_iter().next()?;
    Some(ClipboardContent::Custom { content_type, data })
}

/// Reads one MIME type from an offer through the same bounded pipe path as rich reads.
fn read_mime(offer: &WlDataOffer, conn: &Connection, mime: &str) -> Option<Vec<u8>> {
    receive_to_pipe(offer, conn, mime).and_then(finish_read)
}

const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(READ_TIMEOUT_MS as u64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_without_a_channel_still_round_trips_locally() {
        let clipboard = WaylandClipboard::new();
        assert!(!clipboard.has_channel());
        assert!(clipboard.set_contents(ClipboardContent::Text("local".into())));
        assert_eq!(clipboard.text().as_deref(), Some("local"));
        assert_eq!(clipboard.get_contents_for_type("text/plain"), Some(b"local".to_vec()));
        assert!(clipboard.has_format("text/plain"));
    }

    #[test]
    fn plain_text_does_not_substitute_markup_or_stale_content() {
        use wayland_client::Proxy;

        let clipboard = WaylandClipboard::new();
        assert!(clipboard.set_contents(ClipboardContent::Html {
            html: "<b>markup</b>".into(),
            plain: "".into(),
        }));
        assert_eq!(clipboard.text().as_deref(), Some(""));

        let (client, _server) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let connection = Connection::from_socket(client).expect("Wayland client connection");
        let proxy = WlDataOffer::inert(connection.backend().downgrade());
        {
            let mut inner = lock(&clipboard.inner);
            inner.offer = Some(Offer { proxy, mimes: vec!["text/html".into()] });
            inner.remote =
                Some(ClipboardContent::Html { html: "<b>remote</b>".into(), plain: "".into() });
            inner.remote_text = None;
        }
        assert_eq!(clipboard.text(), None);
        lock(&clipboard.inner).remote_text = Some("".into());
        assert_eq!(clipboard.text().as_deref(), Some(""));
        {
            let mut inner = lock(&clipboard.inner);
            inner.remote = Some(ClipboardContent::Rtf(b"{\\rtf1}".to_vec()));
            inner.remote_text = None;
        }
        assert_eq!(clipboard.text(), None);
    }

    #[test]
    fn a_remote_offer_never_exposes_the_previous_local_selection() {
        use wayland_client::Proxy;

        let clipboard = WaylandClipboard::new();
        let old_type = "application/vnd.rust-widgets-old";
        let new_type = "application/vnd.rust-widgets-new";
        assert!(clipboard.set_contents_with_type(old_type, b"old"));
        let (client, _server) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let connection = Connection::from_socket(client).expect("Wayland client connection");
        let proxy = WlDataOffer::inert(connection.backend().downgrade());
        lock(&clipboard.inner).offer = Some(Offer { proxy, mimes: vec![new_type.into()] });

        assert!(clipboard.has_format(new_type));
        assert!(!clipboard.has_format(old_type));
        assert_eq!(clipboard.get_contents_for_type(old_type), None);
        assert_eq!(clipboard.get_contents(), None);
    }

    #[test]
    fn an_unselected_offer_does_not_replace_the_clipboard() {
        use wayland_client::Proxy;

        let clipboard = WaylandClipboard::new();
        assert!(clipboard.set_contents(ClipboardContent::Text("current".into())));
        let (client, _server) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let connection = Connection::from_socket(client).expect("Wayland client connection");
        let proxy = WlDataOffer::inert(connection.backend().downgrade());

        clipboard.note_offer(proxy.clone());
        clipboard.note_mime(&proxy, "application/vnd.rust-widgets-drag");

        assert_eq!(clipboard.get_contents(), Some(ClipboardContent::Text("current".into())));
        assert!(clipboard.has_format("text/plain"));
        assert!(!clipboard.has_format("application/vnd.rust-widgets-drag"));
    }

    #[test]
    fn a_new_external_selection_cancels_an_older_unpublished_write() {
        let clipboard = WaylandClipboard::new();
        assert!(clipboard.set_contents(ClipboardContent::Text("old".into())));
        assert!(lock(&clipboard.inner).pending_publication);
        let (client, _server) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let connection = Connection::from_socket(client).expect("Wayland client connection");
        let proxy = WlDataOffer::inert(connection.backend().downgrade());

        clipboard.note_offer(proxy.clone());
        clipboard.note_selection(Some(proxy));
        clipboard.note_serial(7);
        assert!(!lock(&clipboard.inner).pending_publication);

        assert!(clipboard.set_contents(ClipboardContent::Text("new".into())));
        assert!(lock(&clipboard.inner).pending_publication);
    }

    #[test]
    fn disconnect_discards_the_old_input_serial() {
        let clipboard = WaylandClipboard::new();
        clipboard.note_serial(7);
        clipboard.clear_channel();
        assert_eq!(lock(&clipboard.inner).last_serial, 0);
    }

    #[test]
    fn losing_all_seat_input_discards_the_old_input_serial() {
        use wayland_client::protocol::wl_seat::{Capability, Event, WlSeat};
        use wayland_client::{Dispatch, WEnum};

        let (client, _server) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let conn = Connection::from_socket(client).expect("Wayland client connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 7, &qh, ());
        let clipboard = WaylandClipboard::new();
        let mut state =
            WaylandSessionState::new(clipboard.clone(), super::super::ime::WaylandIme::new());
        state.seat = Some(seat.clone());
        clipboard.note_serial(7);
        <WaylandSessionState as Dispatch<WlSeat, ()>>::event(
            &mut state,
            &seat,
            Event::Capabilities { capabilities: WEnum::Value(Capability::empty()) },
            &(),
            &conn,
            &qh,
        );
        assert_eq!(lock(&clipboard.inner).last_serial, 0);
    }

    #[test]
    fn replacing_a_channel_releases_the_source_and_requires_a_new_serial() {
        use wayland_client::protocol::wl_seat::WlSeat;

        let (client, _server) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let conn = Connection::from_socket(client).expect("Wayland client connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<WlDataDeviceManager, _, _>(2, 3, &qh, ());
        let device = manager.get_data_device(&seat, &qh, ());
        let clipboard = WaylandClipboard::new();
        clipboard.attach_channel(manager.clone(), device.clone(), qh.clone(), conn.clone());
        clipboard.note_serial(7);
        assert!(clipboard.set_contents(ClipboardContent::Text("old".into())));
        let source = lock(&clipboard.inner).source.clone().expect("published source");
        assert!(source.is_alive());

        clipboard.attach_channel(manager, device, qh, conn);
        assert!(!source.is_alive());
        assert!(clipboard.set_contents(ClipboardContent::Text("new".into())));
        assert!(lock(&clipboard.inner).source.is_none());
        clipboard.note_serial(8);
        assert!(lock(&clipboard.inner).source.is_some());
    }

    #[test]
    fn an_older_source_serves_its_original_selection() {
        use std::cell::RefCell;
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use wayland_client::protocol::wl_seat::WlSeat;
        use wayland_client::Dispatch;

        let (client, _server) = UnixStream::pair().expect("socket pair");
        let conn = Connection::from_socket(client).expect("Wayland client connection");
        let queue = conn.new_event_queue::<WaylandSessionState>();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let seat = registry.bind::<WlSeat, _, _>(1, 1, &qh, ());
        let manager = registry.bind::<WlDataDeviceManager, _, _>(2, 3, &qh, ());
        let device = manager.get_data_device(&seat, &qh, ());
        let clipboard = WaylandClipboard::new();
        clipboard.attach_channel(manager, device, qh.clone(), conn.clone());
        clipboard.note_serial(7);
        assert!(clipboard.set_contents(ClipboardContent::Text("old".into())));
        let old_source = lock(&clipboard.inner).source.clone().expect("old source");
        assert!(clipboard.set_contents(ClipboardContent::Text("new".into())));
        let new_source = lock(&clipboard.inner).source.clone().expect("new source");
        assert_ne!(old_source.id(), new_source.id());
        assert!(old_source.is_alive());

        let state = RefCell::new(WaylandSessionState::new(
            clipboard.clone(),
            super::super::ime::WaylandIme::new(),
        ));
        let read_source = |source: &WlDataSource| {
            let (mut reader, writer) = UnixStream::pair().expect("transfer socket");
            <WaylandSessionState as Dispatch<WlDataSource, ()>>::event(
                &mut state.borrow_mut(),
                source,
                wayland_client::protocol::wl_data_source::Event::Send {
                    mime_type: "text/plain".to_string(),
                    fd: writer.into(),
                },
                &(),
                &conn,
                &qh,
            );
            let mut contents = String::new();
            reader.read_to_string(&mut contents).expect("read source");
            contents
        };
        assert_eq!(read_source(&old_source), "old");
        assert_eq!(read_source(&new_source), "new");
        <WaylandSessionState as Dispatch<WlDataSource, ()>>::event(
            &mut state.borrow_mut(),
            &old_source,
            wayland_client::protocol::wl_data_source::Event::Cancelled,
            &(),
            &conn,
            &qh,
        );
        assert!(!old_source.is_alive());
        assert_eq!(read_source(&old_source), "");
        assert_eq!(read_source(&new_source), "new");
        clipboard.clear_channel();
        assert!(!new_source.is_alive());
        assert_eq!(read_source(&new_source), "");
    }

    #[test]
    fn a_cleared_external_selection_does_not_restore_old_local_content() {
        use wayland_client::Proxy;

        let clipboard = WaylandClipboard::new();
        assert!(clipboard.set_contents(ClipboardContent::Text("old".into())));
        let (client, _server) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        let connection = Connection::from_socket(client).expect("Wayland client connection");
        let proxy = WlDataOffer::inert(connection.backend().downgrade());
        clipboard.note_offer(proxy.clone());
        clipboard.note_selection(Some(proxy));
        clipboard.note_selection(None);

        assert!(!clipboard.has_format("text/plain"));
        assert_eq!(clipboard.get_contents(), None);
        assert_eq!(clipboard.get_contents_for_type("text/plain"), None);
        assert_eq!(clipboard.text(), None);
        assert!(clipboard.set_contents(ClipboardContent::Text("new".into())));
        assert_eq!(clipboard.get_contents(), Some(ClipboardContent::Text("new".into())));
    }

    #[test]
    fn a_completed_old_read_cannot_replace_the_new_selection() {
        let clipboard = WaylandClipboard::new();
        let mut inner = lock(&clipboard.inner);
        let old_generation = inner.generation;
        inner.generation = inner.generation.wrapping_add(1);
        inner.fetching = true;
        inner.remote = Some(ClipboardContent::Text("new".into()));

        inner.finish_remote_read(old_generation, Some(ClipboardContent::Text("old".into())), None);

        assert_eq!(inner.remote, Some(ClipboardContent::Text("new".into())));
        assert!(inner.fetching, "the newer read must remain in progress");
    }

    #[test]
    fn html_offers_markup_plus_a_plain_fallback() {
        let content = ClipboardContent::Html { html: "<b>x</b>".into(), plain: "x".into() };
        let mimes = offered_mimes(&content);
        assert_eq!(mimes, vec!["text/html", "text/plain;charset=utf-8", "text/plain"]);
        assert_eq!(bytes_for(&content, "text/html"), Some(b"<b>x</b>".to_vec()));
        assert_eq!(bytes_for(&content, "text/plain;charset=utf-8"), Some(b"x".to_vec()));
        assert_eq!(
            content_from_reads(
                "text/html",
                true,
                vec![
                    ("text/html".into(), b"<b>x</b>".to_vec()),
                    ("text/plain".into(), b"x".to_vec()),
                ],
            ),
            Some(content)
        );
        assert_eq!(
            content_from_reads("text/html", true, vec![("text/plain".into(), b"x".to_vec())]),
            None
        );
        assert_eq!(
            content_from_reads("text/html", true, vec![("text/html".into(), b"<b>x</b>".to_vec())]),
            None
        );
        assert_eq!(
            content_from_reads(
                "text/html",
                true,
                vec![("text/html".into(), b"<b>x</b>".to_vec()), ("text/plain".into(), vec![0xff]),],
            ),
            None
        );
        assert_eq!(
            content_from_reads(
                "text/html",
                false,
                vec![("text/html".into(), b"<b>x</b>".to_vec())],
            ),
            Some(ClipboardContent::Html { html: "<b>x</b>".into(), plain: "".into() })
        );
        assert_eq!(
            content_from_reads(
                "text/html",
                true,
                vec![("text/html".into(), b"<b>x</b>".to_vec()), ("text/plain".into(), vec![])],
            ),
            Some(ClipboardContent::Html { html: "<b>x</b>".into(), plain: "".into() })
        );
    }

    #[test]
    fn an_image_is_not_offered_as_png() {
        let image = ClipboardContent::Image { width: 1, height: 1, data: vec![0, 0, 0, 255] };
        assert!(offered_mimes(&image).is_empty());
        assert_eq!(bytes_for(&image, "image/png"), None);
    }

    #[test]
    fn a_custom_type_is_offered_and_served_by_name() {
        let custom = ClipboardContent::Custom {
            content_type: "application/vnd.example+json".into(),
            data: b"{}".to_vec(),
        };
        assert_eq!(offered_mimes(&custom), vec!["application/vnd.example+json"]);
        assert_eq!(bytes_for(&custom, "application/vnd.example+json"), Some(b"{}".to_vec()));
        assert_eq!(bytes_for(&custom, "text/plain"), None);
    }

    #[test]
    fn rtf_is_offered_under_both_spellings() {
        let rtf = ClipboardContent::Rtf(b"{\\rtf1}".to_vec());
        assert_eq!(offered_mimes(&rtf), vec!["text/rtf", "application/rtf"]);
        assert_eq!(bytes_for(&rtf, "application/rtf"), Some(b"{\\rtf1}".to_vec()));
    }

    #[test]
    fn local_typed_reads_match_the_offered_representations() {
        let clipboard = WaylandClipboard::new();
        assert!(clipboard.set_contents(ClipboardContent::Html {
            html: "<b>hello</b>".into(),
            plain: "hello".into(),
        }));
        assert!(clipboard.has_format("text/plain;charset=utf-8"));
        assert_eq!(
            clipboard.get_contents_for_type("text/plain;charset=utf-8"),
            Some(b"hello".to_vec())
        );
        assert!(!clipboard.has_format("UTF8_STRING"));
        assert_eq!(clipboard.get_contents_for_type("UTF8_STRING"), None);

        assert!(clipboard.set_contents(ClipboardContent::Rtf(b"{\\rtf1}".to_vec())));
        assert!(clipboard.has_format("application/rtf"));
        assert_eq!(clipboard.get_contents_for_type("application/rtf"), Some(b"{\\rtf1}".to_vec()));
    }

    #[test]
    fn remote_rtf_is_not_returned_as_custom_data() {
        for mime in ["text/rtf", "application/rtf"] {
            let mimes = vec![mime.into()];
            assert_eq!(read_plan(&mimes), vec![mime]);
            assert_eq!(
                content_from_reads(mime, false, vec![(mime.into(), b"{\\rtf1}".to_vec())]),
                Some(ClipboardContent::Rtf(b"{\\rtf1}".to_vec()))
            );
        }
        assert_eq!(
            read_plan(&["text/plain".into(), "text/rtf".into()]),
            vec!["text/rtf", "text/plain"]
        );
        assert_eq!(
            content_from_reads(
                "text/rtf",
                false,
                vec![
                    ("text/plain".into(), b"plain".to_vec()),
                    ("text/rtf".into(), b"{\\rtf1}".to_vec()),
                ]
            ),
            Some(ClipboardContent::Rtf(b"{\\rtf1}".to_vec()))
        );
        assert_eq!(
            content_from_reads("text/rtf", false, vec![("text/plain".into(), b"plain".to_vec())]),
            None
        );
    }

    #[test]
    fn the_read_timeout_is_bounded() {
        assert_eq!(READ_TIMEOUT, std::time::Duration::from_millis(500));
    }

    #[test]
    fn a_partial_transfer_cannot_hold_the_reader_past_the_deadline() {
        use std::io::Write;

        let (reader, mut writer) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        writer.write_all(b"partial").expect("write partial content");
        let writer = std::thread::spawn(move || {
            std::thread::sleep(READ_TIMEOUT + std::time::Duration::from_millis(500));
            drop(writer);
        });
        let result = finish_read(reader.into());
        writer.join().expect("writer thread");
        assert_eq!(result, None, "an incomplete transfer must not be returned as success");
    }

    #[test]
    fn a_complete_transfer_returns_all_bytes() {
        use std::io::Write;

        let (reader, mut writer) = std::os::unix::net::UnixStream::pair().expect("socket pair");
        writer.write_all(b"complete").expect("write content");
        drop(writer);
        assert_eq!(finish_read(reader.into()), Some(b"complete".to_vec()));
    }

    #[test]
    fn generation_changes_on_each_observation() {
        let clipboard = WaylandClipboard::new();
        let first = clipboard.generation();
        assert!(clipboard.set_contents(ClipboardContent::Text("a".into())));
        assert_ne!(clipboard.generation(), first);
    }
}
