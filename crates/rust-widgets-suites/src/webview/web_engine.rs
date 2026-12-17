// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Simulated web-engine view widget (self-drawn chrome).
//!
//! `WebEngineView` draws a browser-style chrome (URL bar, content hint) and
//! models navigation state (loading/back/forward). It does **not** contain a
//! DOM layout or network stack, so page content itself is never rendered.
//!
//! JavaScript evaluation is real: with the `js-engine` feature the widget
//! evaluates scripts in a genuine embedded engine (boa_engine via
//! `crate::webview::SimpleJsEngine`) and returns the actual result or error.
//! Without that feature, evaluation reports `Err` instead of faking success.
//!
//! # Cookie expiry units
//!
//! This crate holds two cookie types with *different* expiry units, and nothing converts
//! between them implicitly:
//!
//! * [`Cookie`] (this module) stores [`Cookie::expires_ms`] as Unix **milliseconds**.
//! * `crate::webview::privacy::Cookie` stores `expires` as Unix **seconds**.
//!
//! A host moving data from the privacy jar to this store must multiply seconds by 1000
//! (and divide back when moving the other way); [`Cookie::is_expired`] reads only the
//! millisecond field.

use std::time::{SystemTime, UNIX_EPOCH};

use rust_widgets::compat::{lock, Arc, Mutex, RefCell, VecDeque};
use rust_widgets::core::{Color, Font, HorizontalAlignment, ObjectId, Point, Rect};
use rust_widgets::event::{key_codes, Event, EventHandler};
use rust_widgets::impl_draw_bridge;
use rust_widgets::signal::Signal1;
use rust_widgets::widget::capability::coercion::expect_string;
use rust_widgets::widget::capability::properties_trait::{base_property_get, base_property_set};
use rust_widgets::widget::capability::types::{CapabilityAccessError, CapabilityValue};
use rust_widgets::widget::capability::WidgetProperties;
use rust_widgets::widget::metrics::{dimensions, role_font, ControlMetrics};
use rust_widgets::widget::{BaseWidget, Widget, WidgetKind};
use rust_widgets::{impl_widget_property_hooks, property_names_of};

/// First page id [`WebEngineView::create_page`] issues.
///
/// Deliberately not `0`: that is the "no widget" sentinel the runtime and the C ABI
/// use, so issuing it as a page id would make an absent page indistinguishable from
/// a real one.
pub const FIRST_PAGE_ID: ObjectId = 1;

/// User agent used when the host has not set one.
///
/// The view performs no network I/O, so this string is reported to the host rather than sent
/// anywhere; it exists so a settings consumer always has a concrete value to display and pass on.
pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (compatible; rust-widgets WebEngineView) AppleWebKit/605.1.15";

/// Upper bound on this view's back/forward history entries.
///
/// Matches the `BrowserHistory` default in this crate (100) so both history stores share one
/// policy. Each entry owns the page URL and title, so an unbounded history grows for the
/// lifetime of a long browsing session.
pub const MAX_WEB_HISTORY_ENTRIES: usize = 100;

/// Upper bound on stored cookies.
///
/// Replacement of an existing `(name, domain, path)` entry is always allowed; the cap only
/// decides whether a *new* entry displaces the oldest one. Without a cap every visited site's
/// cookies accumulate for the lifetime of the view.
pub const MAX_WEB_COOKIE_ENTRIES: usize = 256;

/// A find action a companion queued for the view (MW-014).
///
/// A widget cannot hold a borrow of another, so a `WebFindBar` writes into the view's shared
/// queue instead of calling the find API directly. [`WebEngineView::poll_find_requests`] applies
/// the queue through the same methods the manual API uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebFindRequest {
    /// Run `needle` with the given case sensitivity.
    Search {
        /// The text to find.
        needle: String,
        /// Whether the match is case sensitive.
        case_sensitive: bool,
    },
    /// Select the next match.
    Next,
    /// Select the previous match.
    Previous,
    /// Clear the active find.
    Clear,
}

/// The `SameSite` policy a cookie was stored with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CookieSameSite {
    /// The host declared no policy.
    #[default]
    Unspecified,
    /// Sent on same-site requests and top-level navigations.
    Lax,
    /// Sent on same-site requests only.
    Strict,
    /// Sent on every request; legal only with `Secure`.
    None,
}

/// A cookie with the fields a browser store needs.
///
/// The store is in memory; persistence is the host's file I/O. [`WebEngineView::persist_cookies`]
/// serialises the list to JSON and [`WebEngineView::load_cookies`] restores it, so a host that
/// wants disk persistence writes and reads that document itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cookie {
    /// Cookie name.
    pub name: String,
    /// Cookie value.
    pub value: String,
    /// Domain the cookie belongs to.
    pub domain: String,
    /// Path scope; defaults to `/`.
    pub path: String,
    /// Expiry in Unix milliseconds, or `None` for a session cookie.
    pub expires_ms: Option<i64>,
    /// Whether the cookie is HTTPS-only.
    pub secure: bool,
    /// Whether script can read the cookie.
    pub http_only: bool,
    /// Cross-site policy.
    pub same_site: CookieSameSite,
}

impl Cookie {
    /// A session cookie with the historical `(name, value, domain)` defaults.
    pub fn new(
        name: impl Into<String>,
        value: impl Into<String>,
        domain: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            domain: domain.into(),
            path: "/".to_string(),
            expires_ms: None,
            secure: false,
            http_only: false,
            same_site: CookieSameSite::Unspecified,
        }
    }

    /// Reports whether the cookie is past its expiry instant.
    ///
    /// [`Self::expires_ms`] is compared against the wall clock in the same unit — Unix
    /// milliseconds — so a caller that read a `crate::webview::privacy::Cookie` expiry (**seconds**)
    /// must convert before storing it here. A session cookie (`None`) never expires, and a
    /// clock that reads before the epoch falls back to `0` rather than panicking.
    pub fn is_expired(&self) -> bool {
        let Some(expires_ms) = self.expires_ms else {
            return false;
        };
        let now_ms =
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64;
        now_ms >= expires_ms
    }
}

/// One history entry, with the state a back/forward navigation restores.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    /// The page URL.
    pub url: String,
    /// The title the page reported when it was current.
    pub title: String,
    /// The content scroll position in logical pixels.
    pub scroll_pos: f32,
}

/// Every non-overlapping occurrence of `needle` in `haystack`, found in linear time.
///
/// The KMP prefix table makes the scan O(haystack + needle); the previous byte-by-byte
/// `haystack[offset..offset + needle.len()]` comparison was O(haystack × needle) in the worst case
/// (a long run of a repeated prefix). Case folding is ASCII-only, matching the published rule.
fn find_all_offsets(haystack: &[u8], needle: &[u8], case_sensitive: bool) -> Vec<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    let fold = |byte: u8| if case_sensitive { byte } else { byte.to_ascii_lowercase() };
    let mut prefix = vec![0usize; needle.len()];
    let mut matched = 0usize;
    for index in 1..needle.len() {
        while matched > 0 && fold(needle[index]) != fold(needle[matched]) {
            matched = prefix[matched - 1];
        }
        if fold(needle[index]) == fold(needle[matched]) {
            matched += 1;
        }
        prefix[index] = matched;
    }

    let mut matches = Vec::new();
    matched = 0;
    for (index, byte) in haystack.iter().enumerate() {
        let byte = fold(*byte);
        while matched > 0 && byte != fold(needle[matched]) {
            matched = prefix[matched - 1];
        }
        if byte == fold(needle[matched]) {
            matched += 1;
        }
        if matched == needle.len() {
            matches.push(index + 1 - needle.len());
            // Non-overlapping matches: restart the scan at the next byte.
            matched = 0;
        }
    }
    matches
}

/// Whether the byte may appear inside a word for whole-word find.
///
/// Non-ASCII bytes count as word bytes so a multi-byte character's continuation bytes are never
/// mistaken for a boundary.
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// Whether `haystack[start..start + len]` sits on whole-word boundaries.
fn is_whole_word_match(haystack: &[u8], start: usize, len: usize) -> bool {
    if len == 0 || start + len > haystack.len() {
        return false;
    }
    if !is_word_byte(haystack[start]) || !is_word_byte(haystack[start + len - 1]) {
        return false;
    }
    let before = start.checked_sub(1).and_then(|index| haystack.get(index));
    let after = haystack.get(start + len);
    !before.is_some_and(|byte| is_word_byte(*byte))
        && !after.is_some_and(|byte| is_word_byte(*byte))
}

/// Lifecycle state of the most recent download the host has reported.
///
/// The view performs no network I/O; the host supplies progress through
/// [`WebEngineView::report_download_progress`], and this enum records what that
/// reporting implies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebEngineDownloadState {
    /// No download has been requested or reported.
    Idle,
    /// A download was requested, but no progress has been reported yet.
    Requested,
    /// Progress has been reported and the transfer has not reached its total.
    InProgress,
    /// The host reported a received byte count that reached the known total.
    Completed,
}

/// One rendered block of the lightweight HTML page painter.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HtmlBlock {
    text: String,
    kind: HtmlBlockKind,
}

/// How a parsed block is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HtmlBlockKind {
    Text,
    Heading,
    Link,
    Image,
}

/// The wrapped line ranges of one page layout, one entry per [`HtmlBlock`].
///
/// Image blocks have no text, so their entry is empty; keeping one entry per block is what lets
/// the paint path zip the blocks and the layout without a second classification pass.
struct PageLayoutCache {
    revision: u64,
    width: u32,
    zoom_bits: u32,
    line_height: u32,
    lines: Vec<Vec<(usize, usize)>>,
}

/// The page and heading faces for one style font and zoom factor.
///
/// `role_font` re-derives a font from the style on every call, so the paint path resolved both
/// faces on every frame even when neither its font nor its zoom had moved. Caching the pair by
/// those two inputs keeps a steady-state frame free of font construction.
struct PageFontCache {
    style_font: Option<Font>,
    zoom_bits: u32,
    page: Font,
    heading: Font,
}

/// Splits an HTML document into paintable text blocks.
///
/// This is deliberately a *reader*, not a browser engine: it strips tags, keeps the text of
/// block-level elements as one block each, marks anchors and headings, and turns `<img>` into a
/// placeholder. That is enough for a web view to show document content instead of a blank
/// surface, which is the MW-10 gap this closes without claiming a DOM implementation.
fn parse_html_blocks(html: &str) -> Vec<HtmlBlock> {
    let mut blocks = Vec::new();
    let mut text = String::new();
    let mut kind = HtmlBlockKind::Text;
    let mut in_anchor = false;
    let bytes = html.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'<' {
            let Some(end) = html[index..].find('>').map(|offset| index + offset) else {
                break;
            };
            let tag = html[index + 1..end].trim().to_ascii_lowercase();
            let closing = tag.starts_with('/');
            let name = tag.trim_start_matches('/').split_whitespace().next().unwrap_or("");
            match name {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    if closing && !text.is_empty() {
                        blocks.push(HtmlBlock {
                            text: text.trim().to_string(),
                            kind: HtmlBlockKind::Heading,
                        });
                        text.clear();
                    }
                }
                "a" => {
                    if closing {
                        if !text.trim().is_empty() {
                            blocks.push(HtmlBlock {
                                text: text.trim().to_string(),
                                kind: HtmlBlockKind::Link,
                            });
                            text.clear();
                        }
                        in_anchor = false;
                    } else {
                        // Text accumulated before the opening tag is not part of the link.
                        // Without this flush the run merged into the anchor's text (and was
                        // painted in the link colour) because the closing tag pushed whatever
                        // had been collected since the previous block boundary.
                        if !text.trim().is_empty() {
                            blocks.push(HtmlBlock { text: text.trim().to_string(), kind });
                            text.clear();
                        }
                        in_anchor = true;
                    }
                }
                "img" => {
                    let alt = tag
                        .split("alt=\"")
                        .nth(1)
                        .and_then(|rest| rest.split('"').next())
                        .unwrap_or("[image]")
                        .to_string();
                    blocks.push(HtmlBlock { text: alt, kind: HtmlBlockKind::Image });
                }
                "p" | "div" | "li" | "br" | "tr" | "section" | "article" | "header" | "footer" => {
                    if !text.trim().is_empty() {
                        blocks.push(HtmlBlock {
                            text: text.trim().to_string(),
                            kind: if in_anchor { HtmlBlockKind::Link } else { kind },
                        });
                        text.clear();
                    }
                    kind = HtmlBlockKind::Text;
                }
                _ => {}
            }
            index = end + 1;
            continue;
        }
        let ch = html[index..].chars().next().unwrap_or(' ');
        text.push(ch);
        index += ch.len_utf8();
    }
    if !text.trim().is_empty() {
        blocks.push(HtmlBlock {
            text: text.trim().to_string(),
            kind: if in_anchor { HtmlBlockKind::Link } else { kind },
        });
    }
    blocks
}

/// Web engine view widget for web content rendering.
pub struct WebEngineView {
    base: BaseWidget,
    url: String,
    loading: bool,
    pending_load: bool,
    title: String,
    can_go_back: bool,
    can_go_forward: bool,
    javascript_enabled: bool,
    plugins_enabled: bool,
    private_browsing: bool,
    /// In-memory cookie store.
    cookies: Vec<Cookie>,
    /// Whether a host may persist cookies; the store itself never touches the filesystem.
    cookie_persistence_enabled: bool,
    /// Bytes received for the most recent host-reported download.
    download_received: u64,
    /// Total bytes for that download when the host knows it.
    download_total: Option<u64>,
    /// Lifecycle state of that download.
    download_state: WebEngineDownloadState,
    /// The URL [`Self::request_download`] was called with.
    ///
    /// The progress readout names the file from this URL, not from the page URL: a download of
    /// `…/file.zip` started from a page named `…/index.html` was reported under the page's last
    /// segment, so the name the host was writing and the name the readout showed disagreed.
    download_url: Option<String>,
    /// The `(can_go_back, can_go_forward)` pair last published.
    ///
    /// `navigation_state_changed` is an edge, so a navigation that leaves both flags where they
    /// were must not publish them again.
    published_navigation_state: (bool, bool),
    /// Visited pages, oldest first.
    history: Vec<HistoryEntry>,
    /// Index of the current entry in [`Self::history`].
    history_index: usize,
    /// Last reported load progress, `0..=100`.
    load_progress: u32,
    /// Registered web-channel names.
    channels: Vec<String>,
    /// Page zoom factor, `1.0` being 100%.
    zoom_factor: f32,
    /// Emitted when the page starts loading.
    pub loading_started: Signal1<String>,
    /// Emitted when the page finishes loading.
    pub loading_finished: Signal1<String>,
    /// Emitted when the title changes.
    pub title_changed: Signal1<String>,
    /// Emitted when the URL changes.
    pub url_changed: Signal1<String>,
    /// Emitted when an error occurs.
    pub error_occurred: Signal1<String>,
    /// Emitted when the navigation state changes.
    pub navigation_state_changed: Signal1<(bool, bool)>,
    /// Emitted when a certificate error occurs.
    pub certificate_error: Signal1<String>,
    /// Emitted when a JavaScript console message is received.
    pub console_message: Signal1<(String, u32, String)>,
    /// Emitted when a download is requested.
    pub download_requested: Signal1<String>,
    /// Emitted when the page is created.
    pub page_created: Signal1<ObjectId>,
    /// Emitted when the page is destroyed.
    pub page_destroyed: Signal1<ObjectId>,
    /// Emitted with the load percentage, `0..=100`.
    pub load_progress_changed: Signal1<u32>,
    /// Emitted with `(channel, payload)` when the page posts to a web channel.
    pub channel_message: Signal1<(String, String)>,
    /// Emitted with the target URL when the pointer enters a link, and with an empty string when
    /// it leaves (the standard wiring point for a status-bar URL readout).
    pub link_hovered: Signal1<String>,
    /// Emitted with the URL of an activated link that navigates in this view.
    pub link_activated: Signal1<String>,
    /// Emitted with the URL when a page asks for a new window (`target="_blank"`).
    ///
    /// The view cannot create a platform window, so the request is reported and the host decides
    /// whether to call [`Self::create_page`] or refuse it (WEB-001).
    pub window_requested: Signal1<String>,
    /// Emitted with a host-supplied reason when the render process exits abnormally.
    pub render_process_crashed: Signal1<String>,
    /// Emitted when a deferred JavaScript evaluation finishes, with `(ok, payload)`.
    pub js_evaluated: Signal1<(bool, String)>,
    /// The user agent the host declared, or [`DEFAULT_USER_AGENT`].
    user_agent: String,
    /// Whether the blank page surface is painted at all.
    background_transparent: bool,
    /// HTML source the current find was computed over; a new document invalidates the matches.
    find_needle: String,
    /// Whether the active find is case sensitive.
    /// Byte offsets of the current matches in [`Self::html_content`].
    find_matches: Vec<usize>,
    /// Index into [`Self::find_matches`] of the match a find-next/previous action selected.
    find_current: Option<usize>,
    /// Script queued by [`Self::evaluate_javascript_async`], drained on the next tick.
    pending_javascript: Option<String>,
    /// Most recently loaded HTML source (kept for inspection; no DOM layout).
    html_content: String,
    /// The paintable blocks parsed from [`Self::html_content`].
    html_blocks: Vec<HtmlBlock>,
    /// Monotonic revision of [`Self::html_content`] and [`Self::html_blocks`].
    html_revision: u64,
    /// The wrapped line ranges from the last page layout, keyed by the inputs that shape them.
    ///
    /// Wrapping a block calls the text measurer once per candidate break, and doing that for the
    /// whole document on every paint was the page's largest per-frame cost (MW-011). The layout is
    /// recomputed only when the document revision, the content width, the zoom or the line height
    /// changes.
    page_layout: Option<PageLayoutCache>,
    /// The zoomed page and heading faces, keyed by the style font and zoom factor.
    page_fonts: RefCell<Option<PageFontCache>>,
    /// The default UI face shared by the address bar, load hint and find highlight.
    ///
    /// Built once with the view rather than cloned from the shared descriptor at three paint
    /// sites on every frame.
    ui_font: Font,
    /// The in-progress address-bar edit, when the bar is being edited (MW-012).
    url_edit: Option<String>,
    /// Byte offset of the edit caret inside [`Self::url_edit`].
    url_edit_caret: usize,
    /// The address bar's rectangle from the last paint, so a press can focus it.
    url_bar_rect: Option<Rect>,
    /// The last find used whole-word matching; the default keeps the historical substring match.
    find_whole_word: bool,
    /// The case sensitivity of the last find, so a word-toggle can re-run it unchanged.
    find_case_sensitive: bool,
    /// Find actions a companion bar queued for the next tick (MW-014).
    find_requests: Arc<Mutex<VecDeque<WebFindRequest>>>,
    /// Where the last find result is published for an attached bar (MW-014).
    ///
    /// A view cannot call back into the bar that queued the request (a widget holds no borrow of
    /// another), so the bar owns the read end of this cell and drains it on its own paint/event
    /// path. Without it the bar's counter kept painting `0/0` while the view's find state moved.
    find_progress_sink: Option<Arc<Mutex<Option<(usize, usize)>>>>,
    /// Vertical page scroll offset in logical pixels (MW-10).
    scroll_offset: i32,
    /// The page's painted content height, measured by the last draw.
    page_content_height: i32,
    /// Where a host stores downloads, when it declared a directory.
    download_dir: Option<String>,
    /// Emitted as `(file name, fraction)` as a download progresses.
    pub download_progress_changed: Signal1<(String, f32)>,
    /// The zoom-out button's rectangle from the last paint.
    zoom_out_rect: Option<Rect>,
    /// The zoom-in button's rectangle from the last paint.
    zoom_in_rect: Option<Rect>,
    /// Next id [`WebEngineView::create_page`] will issue.
    ///
    /// Starts at [`FIRST_PAGE_ID`] so a page id is never `0`: `0` is the "no widget"
    /// sentinel the C ABI and the runtime use, and handing one out as a page id
    /// would make an absent page indistinguishable from a real one.
    next_page_id: ObjectId,
    /// Embedded real JavaScript engine (boa_engine) for script evaluation.
    #[cfg(feature = "js-engine")]
    js_engine: Option<crate::webview::BoaJsEngine>,
}
// Newtype structs for render pipeline symbol imports, wrapping WebEngineView.
/// placeholder facade: forwards WebEngineView only, no independent semantics.
///
/// The render pipeline resolves the "page" symbol name to a type; this wrapper
/// exists for that registration and carries no page model of its own.
#[doc(hidden)]
pub struct WebEnginePage(pub WebEngineView);
impl WebEnginePage {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
}
/// Symbol-name facade for the render pipeline's "engine" name.
///
/// Forwards [`WebEngineView`] only; it has no independent semantics.
pub struct WebEngine(pub WebEngineView);
impl WebEngine {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
}
/// Settings facade that exposes the wrapped view's real feature flags.
///
/// The wrapped [`WebEngineView`] owns `javascript_enabled`, `plugins_enabled`
/// and `private_browsing`; this type forwards their getters and setters so the
/// settings symbol name addresses those flags rather than a second copy.
pub struct WebEngineSettings(pub WebEngineView);
impl WebEngineSettings {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
    /// Enables or disables JavaScript evaluation for the wrapped view.
    pub fn set_javascript_enabled(&mut self, enabled: bool) {
        self.0.set_javascript_enabled(enabled);
    }
    /// The user agent the wrapped view reports.
    pub fn user_agent(&self) -> &str {
        self.0.user_agent()
    }
    /// Sets the user agent the wrapped view reports.
    pub fn set_user_agent(&mut self, user_agent: impl Into<String>) {
        self.0.set_user_agent(user_agent);
    }
    /// Whether the wrapped view paints a page surface.
    pub fn background_transparent(&self) -> bool {
        self.0.background_transparent()
    }
    /// Skips the page surface fill for the wrapped view.
    pub fn set_background_transparent(&mut self, transparent: bool) {
        self.0.set_background_transparent(transparent);
    }
    /// Returns whether JavaScript evaluation is enabled for the wrapped view.
    pub fn is_javascript_enabled(&self) -> bool {
        self.0.is_javascript_enabled()
    }
    /// Records whether plugin content is permitted for the wrapped view.
    pub fn set_plugins_enabled(&mut self, enabled: bool) {
        self.0.set_plugins_enabled(enabled);
    }
    /// Returns whether plugin content is enabled for the wrapped view.
    pub fn is_plugins_enabled(&self) -> bool {
        self.0.is_plugins_enabled()
    }
    /// Records whether private browsing is in effect for the wrapped view.
    pub fn set_private_browsing(&mut self, enabled: bool) {
        self.0.set_private_browsing(enabled);
    }
    /// Returns whether the wrapped view is in private browsing mode.
    pub fn is_private_browsing(&self) -> bool {
        self.0.is_private_browsing()
    }
}
/// Download-item facade over the wrapped view's host-reported download state.
///
/// This widget performs no network I/O. The host reports byte progress with
/// [`WebEngineDownloadItem::report_progress`], and the item tracks whether that
/// progress has completed.
pub struct WebEngineDownloadItem(pub WebEngineView);
impl WebEngineDownloadItem {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
    /// Reports download progress supplied by the host.
    ///
    /// `total` is `None` while the host does not know the final size. Reporting a
    /// `received` count that reaches a known positive `total` moves the state to
    /// [`WebEngineDownloadState::Completed`].
    pub fn report_progress(&mut self, received: u64, total: Option<u64>) {
        self.0.report_download_progress(received, total);
    }
    /// The last reported progress as `(received, total)`.
    pub fn progress(&self) -> (u64, Option<u64>) {
        self.0.download_progress()
    }
    /// The lifecycle state of the most recent download.
    pub fn state(&self) -> WebEngineDownloadState {
        self.0.download_state()
    }
}
/// Cookie-store facade over the wrapped view's in-memory cookie list.
///
/// Cookies are [`Cookie`] values held only in memory and discarded with the view. While the
/// wrapped view is in private browsing, [`WebEngineCookieStore::set_cookie`] refuses to store
/// anything. Persistence is the host's file I/O: [`WebEngineCookieStore::persist_cookies`] and
/// [`WebEngineCookieStore::load_cookies`] convert the jar to and from the JSON a host saves.
pub struct WebEngineCookieStore(pub WebEngineView);
impl WebEngineCookieStore {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
    /// Stores a cookie, returning `false` when private browsing refused it.
    pub fn set_cookie(
        &mut self,
        name: impl Into<String>,
        value: impl Into<String>,
        domain: impl Into<String>,
    ) -> bool {
        self.0.set_cookie(name, value, domain)
    }
    /// Returns the cookie stored under `name`, if any.
    pub fn get_cookie(&self, name: &str) -> Option<&Cookie> {
        self.0.get_cookie(name)
    }
    /// Alias for [`Self::get_cookie`].
    pub fn get(&self, name: &str) -> Option<&Cookie> {
        self.get_cookie(name)
    }
    /// Stores a fully specified cookie.
    pub fn set_cookie_entry(&mut self, cookie: &Cookie) -> bool {
        self.0.set_cookie_entry(cookie)
    }
    /// Returns every stored cookie.
    pub fn cookies(&self) -> &[Cookie] {
        self.0.cookies()
    }
    /// Serialises the jar to JSON (empty while persistence is disabled).
    pub fn persist_cookies(&self) -> String {
        self.0.persist_cookies()
    }
    /// Restores a jar from JSON.
    pub fn load_cookies(&mut self, json: &str) -> Result<(), String> {
        self.0.load_cookies(json)
    }
    /// Removes every stored cookie.
    pub fn clear_cookies(&mut self) {
        self.0.clear_cookies();
    }
    /// Alias for [`Self::clear_cookies`].
    pub fn clear(&mut self) {
        self.clear_cookies();
    }
}
/// placeholder facade: forwards WebEngineView only, no independent semantics.
///
/// The render pipeline resolves the "web channel" symbol name to a type; this
/// wrapper exists for that registration and carries no channel model.
#[doc(hidden)]
pub struct WebEngineWebChannel(pub WebEngineView);
impl WebEngineWebChannel {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
}
/// Find-text facade that searches the wrapped view's retained HTML source.
///
/// [`WebEngineFindTextResult::find_text`] counts matches in
/// [`WebEngineView::html_source`]; there is no DOM or rendered text to search.
pub struct WebEngineFindTextResult(pub WebEngineView);
impl WebEngineFindTextResult {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
    /// Counts `needle` in the retained HTML source.
    ///
    /// Returns `(match_count, selected_offset)`, where `backwards` selects the
    /// last match's offset instead of the first. See
    /// [`WebEngineView::find_text`] for the exact matching rules.
    pub fn find_text(
        &mut self,
        needle: &str,
        case_sensitive: bool,
        backwards: bool,
    ) -> (usize, usize) {
        self.0.find_text(needle, case_sensitive, backwards)
    }
}
/// placeholder facade: forwards WebEngineView only, no independent semantics.
///
/// The render pipeline resolves the "notification" symbol name to a type; this
/// wrapper exists for that registration and carries no notification model.
#[doc(hidden)]
pub struct WebEngineNotification(pub WebEngineView);
impl WebEngineNotification {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
}
/// placeholder facade: forwards WebEngineView only, no independent semantics.
///
/// The render pipeline resolves the "script dialog" symbol name to a type; this
/// wrapper exists for that registration and carries no dialog model.
#[doc(hidden)]
pub struct WebEngineScriptDialog(pub WebEngineView);
impl WebEngineScriptDialog {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
}
/// placeholder facade: forwards WebEngineView only, no independent semantics.
///
/// The render pipeline resolves the "context menu request" symbol name to a type;
/// this wrapper exists for that registration and carries no menu model.
#[doc(hidden)]
pub struct WebEngineContextMenuRequest(pub WebEngineView);
impl WebEngineContextMenuRequest {
    /// Wraps a fresh view occupying `geometry` (in logical pixels).
    pub fn new(geometry: Rect) -> Self {
        Self(WebEngineView::new(geometry))
    }
    /// Borrows the wrapped view.
    pub fn inner(&self) -> &WebEngineView {
        &self.0
    }
    /// Mutably borrows the wrapped view.
    pub fn inner_mut(&mut self) -> &mut WebEngineView {
        &mut self.0
    }
}

macro_rules! impl_web_engine_wrapper_traits {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl Widget for $ty {
                fn base(&self) -> &BaseWidget {
                    self.0.base()
                }
    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }

                fn base_mut(&mut self) -> &mut BaseWidget {
                    self.0.base_mut()
                }

                /// Forwards to the wrapped view.
                ///
                /// All ten wrappers report `WebEngineView` as their kind (see
                /// `WidgetKind::WebEngineView`), so the capability lookup resolves them to
                /// `web_engine_view` and its nineteen published names. Without this forward each
                /// name was accepted by `connect_event` and wired to nothing: the wrapper
                /// delegates its behaviour, so it must delegate its signal resolution too, or the
 /// forwarding promise stops at the event side.
                fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
                    self.0.event_signal_dyn(name)
                }
            }

            impl EventHandler for $ty {
                fn handle_event(&mut self, event: &Event) {
                    self.0.handle_event(event);
                }
            }

            impl Draw for $ty {
                fn draw(&mut self, ctx: &mut RenderContext) {
                    self.0.draw(ctx);
                }

                fn uses_custom_drawing(&self) -> bool {
                    self.0.uses_custom_drawing()
                }
            }
        )+
    };
}

impl_web_engine_wrapper_traits!(
    WebEnginePage,
    WebEngine,
    WebEngineSettings,
    WebEngineDownloadItem,
    WebEngineCookieStore,
    WebEngineWebChannel,
    WebEngineFindTextResult,
    WebEngineNotification,
    WebEngineScriptDialog,
    WebEngineContextMenuRequest,
);

impl WebEngineView {
    const LOAD_TIMER_ID: u32 = 1;

    /// Creates a view with empty URL, title and HTML source, not loading, with
    /// JavaScript enabled and plugins, private browsing and navigation history
    /// all off.
    pub fn new(geometry: Rect) -> Self {
        Self {
            base: BaseWidget::new(WidgetKind::WebEngineView, geometry, "WebEngineView"),
            url: "".to_string(),
            loading: false,
            pending_load: false,
            title: "".to_string(),
            can_go_back: false,
            can_go_forward: false,
            javascript_enabled: true,
            plugins_enabled: false,
            private_browsing: false,
            cookies: Vec::new(),
            download_received: 0,
            download_total: None,
            download_state: WebEngineDownloadState::Idle,
            download_url: None,
            published_navigation_state: (false, false),
            history: Vec::new(),
            history_index: 0,
            load_progress: 0,
            channels: Vec::new(),
            zoom_factor: 1.0,
            loading_started: Signal1::new(),
            loading_finished: Signal1::new(),
            title_changed: Signal1::new(),
            url_changed: Signal1::new(),
            error_occurred: Signal1::new(),
            navigation_state_changed: Signal1::new(),
            certificate_error: Signal1::new(),
            console_message: Signal1::new(),
            download_requested: Signal1::new(),
            page_created: Signal1::new(),
            page_destroyed: Signal1::new(),
            load_progress_changed: Signal1::new(),
            channel_message: Signal1::new(),
            link_hovered: Signal1::new(),
            link_activated: Signal1::new(),
            window_requested: Signal1::new(),
            render_process_crashed: Signal1::new(),
            js_evaluated: Signal1::new(),
            user_agent: DEFAULT_USER_AGENT.to_string(),
            background_transparent: false,
            find_needle: String::new(),
            find_matches: Vec::new(),
            find_current: None,
            pending_javascript: None,
            cookie_persistence_enabled: false,
            html_content: String::new(),
            html_blocks: Vec::new(),
            html_revision: 0,
            page_layout: None,
            page_fonts: RefCell::new(None),
            ui_font: Font::default_ui(),
            url_edit: None,
            url_edit_caret: 0,
            url_bar_rect: None,
            find_whole_word: false,
            find_case_sensitive: false,
            find_requests: Arc::new(Mutex::new(VecDeque::new())),
            find_progress_sink: None,
            scroll_offset: 0,
            page_content_height: 0,
            download_dir: None,
            download_progress_changed: Signal1::new(),
            zoom_out_rect: None,
            zoom_in_rect: None,
            next_page_id: FIRST_PAGE_ID,
            #[cfg(feature = "js-engine")]
            js_engine: None,
        }
    }
    /// Returns the current URL, or an empty string when nothing has been loaded.
    pub fn url(&self) -> &str {
        &self.url
    }
    /// Returns whether a load is in progress. Because a load completes only when
    /// the load timer tick arrives, this can remain `true` until then.
    pub fn is_loading(&self) -> bool {
        self.loading
    }
    /// Returns the page title, or an empty string when none has been set.
    pub fn title(&self) -> &str {
        &self.title
    }
    /// Sets the page title, emitting [`WebEngineView::title_changed`] and
    /// requesting a redraw only when the value actually differs.
    pub fn set_title(&mut self, title: String) {
        if self.title != title {
            self.title = title.clone();
            // The current history entry restores the title the page had; keeping it in step here is
            // what makes back/forward restore a title rather than a stale one.
            if let Some(entry) = self.history.get_mut(self.history_index) {
                entry.title = title.clone();
            }
            self.title_changed.emit(title);
            self.base.request_redraw();
        }
    }
    /// Returns whether going back is currently available.
    ///
    /// Derived from the recorded history: `history_index > 0`, so it answers the same fact
    /// [`Self::go_back`] acts on rather than a flag maintained beside it.
    pub fn can_go_back(&self) -> bool {
        self.can_go_back
    }
    /// Returns whether going forward is currently available.
    pub fn can_go_forward(&self) -> bool {
        self.can_go_forward
    }
    /// Returns whether JavaScript evaluation is permitted for this view.
    pub fn is_javascript_enabled(&self) -> bool {
        self.javascript_enabled
    }
    /// Returns whether plugin content is enabled for this view.
    pub fn is_plugins_enabled(&self) -> bool {
        self.plugins_enabled
    }
    /// Returns whether the view is in private browsing mode.
    pub fn is_private_browsing(&self) -> bool {
        self.private_browsing
    }

    /// Returns the timer id the widget registers to complete a pending load;
    /// callers driving the event loop treat that timer's tick as the signal to
    /// finish loading.
    pub fn load_timer_id() -> u32 {
        Self::LOAD_TIMER_ID
    }

    fn begin_loading(&mut self) {
        // The reset is a change in the published percentage. Assigning the field announced
        // nothing, so a host mirroring `load_progress` kept the previous page's 100% until the
        // next host report (or forever, for a load that finished without one).
        let had_progress = self.load_progress != 0;
        self.loading = true;
        self.pending_load = true;
        self.load_progress = 0;
        self.loading_started.emit(self.url.clone());
        if had_progress {
            self.load_progress_changed.emit(0);
        }
        self.base.request_redraw();
    }

    fn finish_loading(&mut self) {
        if self.loading {
            self.loading = false;
            self.pending_load = false;
            self.report_load_progress(100);
            self.loading_finished.emit(self.url.clone());
            self.base.request_redraw();
        }
    }

    /// Replaces the URL and starts a simulated load, emitting
    /// [`WebEngineView::url_changed`] then [`WebEngineView::loading_started`] and
    /// refreshing the navigation flags. Does nothing if `url` is already current.
    pub fn set_url(&mut self, url: String) {
        if self.url != url {
            self.url = url.clone();
            self.push_history(&url);
            self.sync_history_flags();
            self.url_changed.emit(url.clone());
            self.begin_loading();
            self.update_navigation_state();
            self.base.request_redraw();
        }
    }

    /// Whether the address bar is currently being edited (MW-012).
    pub fn is_editing_url(&self) -> bool {
        self.url_edit.is_some()
    }

    /// Opens the address bar for editing, seeding the buffer with the current URL.
    ///
    /// The bar used to be a read-only label. Editing is opt-in state on the view rather than a
    /// second child widget, so its buffer, caret and commit rule are owned here (MW-012).
    pub fn begin_url_edit(&mut self) {
        if self.url_edit.is_some() {
            return;
        }
        self.url_edit = Some(self.url.clone());
        self.url_edit_caret = self.url.len();
        self.base.request_redraw();
    }

    /// The in-progress address text, or `None` when the bar is not being edited.
    pub fn url_edit_text(&self) -> Option<&str> {
        self.url_edit.as_deref()
    }

    /// Replaces the in-progress address text and places the caret at its end.
    pub fn set_url_edit_text(&mut self, text: impl Into<String>) {
        if let Some(buffer) = self.url_edit.as_mut() {
            *buffer = text.into();
            self.url_edit_caret = buffer.len();
            self.base.request_redraw();
        }
    }

    /// The caret's byte offset in the in-progress address, when editing.
    pub fn url_edit_caret(&self) -> Option<usize> {
        self.url_edit.as_ref().map(|_| self.url_edit_caret)
    }

    /// Abandons the edit without navigating.
    pub fn cancel_url_edit(&mut self) {
        if self.url_edit.take().is_some() {
            self.base.request_redraw();
        }
    }

    /// Commits the edit: navigates to the trimmed address and closes the editor.
    ///
    /// Returns whether a new URL was loaded. An empty address is a cancel, and an unchanged
    /// address closes the editor without a spurious load.
    pub fn commit_url_edit(&mut self) -> bool {
        let Some(buffer) = self.url_edit.take() else {
            return false;
        };
        self.base.request_redraw();
        let url = buffer.trim().to_string();
        if url.is_empty() || url == self.url {
            return false;
        }
        self.set_url(url);
        true
    }

    /// Inserts `text` at the caret.
    fn url_edit_insert(&mut self, text: &str) {
        if let Some(buffer) = self.url_edit.as_mut() {
            let caret = self.url_edit_caret.min(buffer.len());
            buffer.insert_str(caret, text);
            self.url_edit_caret = caret + text.len();
            self.base.request_redraw();
        }
    }

    /// Removes the character before the caret.
    fn url_edit_backspace(&mut self) {
        if let Some(buffer) = self.url_edit.as_mut() {
            let caret = self.url_edit_caret.min(buffer.len());
            if caret > 0 {
                let mut start = caret - 1;
                while start > 0 && !buffer.is_char_boundary(start) {
                    start -= 1;
                }
                buffer.replace_range(start..caret, "");
                self.url_edit_caret = start;
                self.base.request_redraw();
            }
        }
    }

    /// Removes the character after the caret.
    fn url_edit_delete(&mut self) {
        if let Some(buffer) = self.url_edit.as_mut() {
            let caret = self.url_edit_caret.min(buffer.len());
            if caret < buffer.len() {
                let mut end = caret + 1;
                while end < buffer.len() && !buffer.is_char_boundary(end) {
                    end += 1;
                }
                buffer.replace_range(caret..end, "");
                self.base.request_redraw();
            }
        }
    }

    /// Moves the caret by one character in `direction`.
    fn url_edit_move(&mut self, direction: i32) {
        if let Some(buffer) = self.url_edit.as_ref() {
            let caret = self.url_edit_caret.min(buffer.len());
            let next = if direction < 0 {
                let mut start = caret.saturating_sub(1);
                while start > 0 && !buffer.is_char_boundary(start) {
                    start -= 1;
                }
                start
            } else if caret < buffer.len() {
                let mut end = caret + 1;
                while end < buffer.len() && !buffer.is_char_boundary(end) {
                    end += 1;
                }
                end
            } else {
                caret
            };
            self.url_edit_caret = next;
            self.base.request_redraw();
        }
    }

    /// Returns the load progress reported so far, `0..=100`.
    pub fn load_progress(&self) -> u32 {
        self.load_progress
    }

    /// Reports host-supplied load progress, in percent.
    ///
    /// The view performs no network I/O, so the host owns the measurement. Values above 100 are
    /// clamped; a change is announced through [`Self::load_progress_changed`].
    pub fn report_load_progress(&mut self, percent: u32) {
        let percent = percent.min(100);
        if self.load_progress == percent {
            return;
        }
        self.load_progress = percent;
        self.load_progress_changed.emit(percent);
        self.base.request_redraw();
    }

    /// Appends a URL to the history, discarding any forward entries.
    ///
    /// The list is capped at [`MAX_WEB_HISTORY_ENTRIES`]: once it is full the oldest entry is
    /// dropped and the current index shifts down with it, keeping back/forward semantics valid.
    /// A private session records nothing — the flag already refuses cookies and cookie restoration,
    /// and history is the other thing it promises not to keep.
    fn push_history(&mut self, url: &str) {
        if self.private_browsing {
            return;
        }
        self.history.truncate(self.history_index + 1);
        self.history.push(HistoryEntry {
            url: url.to_string(),
            title: self.title.clone(),
            scroll_pos: 0.0,
        });
        if self.history.len() > MAX_WEB_HISTORY_ENTRIES {
            self.history.remove(0);
            self.history_index = self.history_index.saturating_sub(1);
        }
        self.history_index = self.history.len() - 1;
    }

    /// Returns the visited URL list, oldest first.
    pub fn history(&self) -> Vec<String> {
        self.history.iter().map(|entry| entry.url.clone()).collect()
    }

    /// Returns the full history entries, including the title and scroll position each restores.
    pub fn history_entries(&self) -> &[HistoryEntry] {
        &self.history
    }

    /// Records the current page's scroll position on its history entry.
    ///
    /// A host about to navigate calls this so going back restores where the reader was, not just
    /// which document was open. The view does not record it on its own: `scroll_offset` belongs
    /// to the page being left only until the next document resets it, and a host that has already
    /// decided the entry's position must not have it overwritten.
    pub fn set_history_scroll(&mut self, scroll_pos: f32) {
        if !scroll_pos.is_finite() {
            return;
        }
        if let Some(entry) = self.history.get_mut(self.history_index) {
            entry.scroll_pos = scroll_pos.max(0.0);
        }
    }

    /// Returns the index of the current history entry.
    pub fn history_index(&self) -> usize {
        self.history_index
    }

    /// Registers a web-channel name the page may post to.
    pub fn register_channel(&mut self, name: impl Into<String>) {
        let name = name.into();
        if !self.channels.iter().any(|existing| existing == &name) {
            self.channels.push(name);
        }
    }

    /// Posts a payload to a registered channel.
    ///
    /// Returns `false` when the channel is not registered. The message is delivered through
    /// [`Self::channel_message`] because this widget owns no DOM for the host's script to read.
    pub fn send_to_web_channel(&mut self, channel: &str, payload: &str) -> bool {
        if !self.channels.iter().any(|name| name == channel) {
            return false;
        }
        self.channel_message.emit((channel.to_string(), payload.to_string()));
        true
    }

    /// Reports a payload posted by the page, echoing it to [`Self::channel_message`].
    pub fn post_from_web_channel(&mut self, channel: &str, payload: &str) {
        self.channel_message.emit((channel.to_string(), payload.to_string()));
    }

    /// Returns the registered web-channel names.
    pub fn channels(&self) -> &[String] {
        &self.channels
    }

    /// Returns the page zoom factor (`1.0` is 100%).
    pub fn zoom_factor(&self) -> f32 {
        self.zoom_factor
    }

    /// The page's vertical scroll offset in logical pixels.
    pub fn scroll_offset(&self) -> i32 {
        self.scroll_offset
    }

    /// The page and heading faces for the current style font and zoom factor.
    ///
    /// Keyed on the two inputs `role_font` reads (the style's font and the zoom factor), so a
    /// repaint that changes neither reuses the cached descriptors instead of re-deriving them.
    fn resolved_page_fonts(&self) -> (Font, Font) {
        let zoom_bits = self.zoom_factor.to_bits();
        let style = self.base.style();
        if let Some(cache) = self.page_fonts.borrow().as_ref() {
            if cache.style_font.as_ref() == style.font.as_ref() && cache.zoom_bits == zoom_bits {
                return (cache.page.clone(), cache.heading.clone());
            }
        }
        let page = role_font(style, 14.0 * self.zoom_factor);
        let heading = role_font(style, 18.0 * self.zoom_factor).with_bold(true);
        *self.page_fonts.borrow_mut() = Some(PageFontCache {
            style_font: style.font.clone(),
            zoom_bits,
            page: page.clone(),
            heading: heading.clone(),
        });
        (page, heading)
    }

    /// The address bar's rectangle from the last paint, when the view has painted once.
    ///
    /// A companion anchored to the browser chrome — the history drop-down, for one — reads this
    /// rather than re-deriving the band from the view's geometry. `None` means the view has not
    /// painted yet; the caller can then fall back to the same derivation the view itself uses in
    /// [`ControlMetrics::top_band`] over [`Widget::geometry`].
    pub fn url_bar_rect(&self) -> Option<Rect> {
        self.url_bar_rect
    }

    /// The page area below the URL bar, the same band [`Self::draw`] paints into.
    fn content_viewport(&self) -> Rect {
        ControlMetrics::content_below_top_band(self.geometry(), dimensions::WEB_URL_BAR_HEIGHT)
    }

    /// The largest offset that keeps the measured page inside [`Self::content_viewport`].
    ///
    /// Both the scrollbar in `draw` and [`Self::set_scroll_offset`] use this, so a wheel
    /// notch cannot move the page past the end the scrollbar reports.
    fn max_scroll_offset(&self) -> i32 {
        (self.page_content_height - self.content_viewport().height as i32).max(0)
    }

    /// Scrolls the page, clamped to the content the last frame measured.
    pub fn set_scroll_offset(&mut self, offset: i32) {
        let clamped = offset.clamp(0, self.max_scroll_offset());
        if clamped == self.scroll_offset {
            return;
        }
        self.scroll_offset = clamped;
        self.base.request_redraw();
    }

    /// The directory the host stores downloads in, when one was declared.
    pub fn download_dir(&self) -> Option<&str> {
        self.download_dir.as_deref()
    }

    /// Declares where downloads are written.
    ///
    /// The view itself performs no file I/O; the directory is carried so the host's download
    /// handler and the progress readout name the same destination (MW-10).
    pub fn set_download_dir(&mut self, dir: impl Into<String>) {
        let dir = dir.into();
        if self.download_dir.as_deref() == Some(dir.as_str()) {
            return;
        }
        self.download_dir = if dir.is_empty() { None } else { Some(dir) };
        self.base.request_redraw();
    }

    /// Sets the page zoom factor, clamped to `0.25..=5.0`.
    pub fn set_zoom_factor(&mut self, factor: f32) {
        if !factor.is_finite() {
            return;
        }
        let factor = factor.clamp(0.25, 5.0);
        if self.zoom_factor == factor {
            return;
        }
        self.zoom_factor = factor;
        self.base.request_redraw();
    }
    /// "Loads" the supplied HTML synchronously: stores the source for
    /// [`WebEngineView::html_source`], sets the URL to `data:text/html` and the
    /// title to `HTML Content`, then emits the load, title, URL and navigation
    /// signals in that order. No DOM is built and none of the HTML is rendered.
    pub fn load_html(&mut self, html: &str) {
        // Navigation and loading state are simulated (no DOM layout), but the
        // HTML source is retained so script evaluation and introspection work.
        self.html_content = html.to_string();
        self.html_blocks = parse_html_blocks(html);
        self.html_revision = self.html_revision.wrapping_add(1);
        self.page_layout = None;
        self.scroll_offset = 0;
        // The old document's measured height is not this document's height; leaving it in
        // place let a scroll request between the load and the next paint use a stale bound.
        self.page_content_height = 0;
        self.clear_find();
        self.url = "data:text/html".to_string();
        self.push_history(&self.url.clone());
        self.sync_history_flags();
        self.begin_loading();
        self.finish_loading();
        // Route the title through `set_title` so the history entry pushed above records it;
        // assigning the field directly left the new entry holding the previous page's title.
        self.set_title("HTML Content".to_string());
        self.url_changed.emit(self.url.clone());
        self.update_navigation_state();
        self.base.request_redraw();
    }
    /// Return the most recently loaded HTML source.
    pub fn html_source(&self) -> &str {
        &self.html_content
    }
    /// Loads an in-memory payload, storing `data` decoded as lossy UTF-8, then
    /// setting the URL to `base_url` and the title to `Data Content`.
    ///
    /// The MIME type and encoding arguments are currently ignored because no
    /// decoding or layout is performed. Emits the same signals as `load_html`.
    pub fn load_data(&mut self, data: &[u8], _mime_type: &str, _encoding: &str, base_url: &str) {
        // Data payloads are retained for introspection; no binary media decode
        // or layout happens in this simulated view.
        self.html_content = String::from_utf8_lossy(data).into_owned();
        self.html_blocks = parse_html_blocks(&self.html_content);
        self.html_revision = self.html_revision.wrapping_add(1);
        self.page_layout = None;
        self.scroll_offset = 0;
        self.page_content_height = 0;
        self.clear_find();
        self.url = base_url.to_string();
        self.push_history(&self.url.clone());
        self.sync_history_flags();
        self.begin_loading();
        self.finish_loading();
        // See `load_html`: the title must be recorded on the history entry it belongs to.
        self.set_title("Data Content".to_string());
        self.url_changed.emit(self.url.clone());
        self.update_navigation_state();
        self.base.request_redraw();
    }
    /// Navigates back one history entry, restoring its URL, title and document.
    ///
    /// The history stack *is* kept: this steps `history_index` back and reinstates the recorded
    /// entry, then re-derives the two availability flags from the new position. A no-op when
    /// going back is unavailable.
    pub fn go_back(&mut self) {
        if self.history_index > 0 {
            self.history_index -= 1;
            let entry = self.history[self.history_index].clone();
            self.restore_history_entry(entry);
            self.sync_history_flags();
            self.url_changed.emit(self.url.clone());
            self.begin_loading();
            self.update_navigation_state();
        }
    }
    /// Moves forward through the recorded history, restoring that entry's URL.
    pub fn go_forward(&mut self) {
        if self.history_index + 1 < self.history.len() {
            self.history_index += 1;
            let entry = self.history[self.history_index].clone();
            self.restore_history_entry(entry);
            self.sync_history_flags();
            self.url_changed.emit(self.url.clone());
            self.begin_loading();
            self.update_navigation_state();
        }
    }

    /// Restores the URL and scroll position an entry records, emitting `title_changed` when the
    /// title differs.
    fn restore_history_entry(&mut self, entry: HistoryEntry) {
        self.url = entry.url;
        // `set_history_scroll` records where the reader was when the page was left; applying it
        // here is the other half of that contract, and the entry otherwise carried a value no
        // navigation ever read.
        self.scroll_offset = entry.scroll_pos.max(0.0).round() as i32;
        if self.title != entry.title {
            self.title = entry.title.clone();
            self.title_changed.emit(entry.title);
        }
        self.base.request_redraw();
    }

    /// Re-derives the back/forward flags from the history index.
    fn sync_history_flags(&mut self) {
        self.can_go_back = self.history_index > 0;
        self.can_go_forward = self.history_index + 1 < self.history.len();
        self.base.request_redraw();
    }
    /// Restarts the load for the current URL without fetching anything.
    ///
    /// Emits [`WebEngineView::loading_started`] again and marks a load pending, so
    /// `is_loading()` becomes `true`. It is completed the same way any other load is:
    /// the timer returned by [`WebEngineView::load_timer_id`] must be delivered, which
    /// emits [`WebEngineView::loading_finished`] and clears the flag. Call
    /// [`WebEngineView::stop`] to finish early.
    ///
    /// Nothing is fetched either way — this widget models the load lifecycle rather
    /// than performing network I/O.
    ///
    /// No-op when the URL is empty, because there is nothing to reload.
    pub fn reload(&mut self) {
        if !self.url.is_empty() {
            self.begin_loading();
        }
    }
    /// Completes the load in progress, emitting [`WebEngineView::loading_finished`].
    /// No-op when nothing is loading.
    pub fn stop(&mut self) {
        self.finish_loading();
    }
    /// Evaluates `script` and returns its result rendered as a string.
    ///
    /// **Refused while JavaScript is disabled.** When
    /// [`WebEngineView::is_javascript_enabled`] is `false` this returns an `Err`
    /// without touching the engine, so the flag is enforced rather than advisory.
    /// Previously the flag was stored and never consulted, which meant a host that
    /// turned scripting off still executed any script it was handed — a security
    /// setting that silently did nothing.
    ///
    /// With the `js-engine` feature the script runs in a real embedded engine, created
    /// lazily on first use, and the engine's error text is returned on failure.
    /// Without that feature it always returns `Err`.
    pub fn evaluate_javascript(&mut self, script: &str) -> Result<String, String> {
        if !self.javascript_enabled {
            // Return before the engine is even created: a disabled page must not
            // have script of any kind evaluated for it.
            return Err("JavaScript is disabled for this view; call set_javascript_enabled(true) \
                 to permit evaluation"
                .to_string());
        }

        #[cfg(feature = "js-engine")]
        {
            let engine = self.js_engine.get_or_insert_with(crate::webview::BoaJsEngine::new);
            engine.evaluate_to_string(script)
        }
        #[cfg(not(feature = "js-engine"))]
        {
            let _ = script;
            Err("JavaScript evaluation requires the `js-engine` feature".to_string())
        }
    }
    /// Sets whether JavaScript may be evaluated for this view.
    ///
    /// Enforced by [`WebEngineView::evaluate_javascript`], which refuses to run
    /// anything while this is `false`. Defaults to `true` at construction. It gates
    /// only this widget's own evaluation entry point; it is not a substitute for a
    /// sandbox in whatever engine the host may run elsewhere.
    pub fn set_javascript_enabled(&mut self, enabled: bool) {
        self.javascript_enabled = enabled;
    }

    /// Queues a script for evaluation and returns immediately.
    ///
    /// The script is drained by [`Self::poll_async_javascript`] (which [`Widget::tick`] calls), and
    /// the result is announced through [`Self::js_evaluated`] as `(ok, payload)`. This is the
    /// asynchronous variant of [`Self::evaluate_javascript`]: a host that drives a frame loop does
    /// not block the caller while the document runs. The work is deferred, not moved to another
    /// thread — this crate has no scheduler to hand it to.
    pub fn evaluate_javascript_async(&mut self, script: &str) {
        self.pending_javascript = Some(script.to_string());
        self.base.request_redraw();
    }

    /// Runs the queued script, if any; returns whether one was waiting.
    pub fn poll_async_javascript(&mut self) -> bool {
        let Some(script) = self.pending_javascript.take() else {
            return false;
        };
        match self.evaluate_javascript(&script) {
            Ok(value) => self.js_evaluated.emit((true, value)),
            Err(error) => {
                self.js_evaluated.emit((false, error.clone()));
                self.error_occurred.emit(error);
            }
        }
        true
    }

    /// Whether a script is waiting for the next tick.
    pub fn has_pending_javascript(&self) -> bool {
        self.pending_javascript.is_some()
    }
    /// Records whether plugin content is permitted. This is a state flag only and
    /// gates no rendering.
    pub fn set_plugins_enabled(&mut self, enabled: bool) {
        self.plugins_enabled = enabled;
    }
    /// Records whether private browsing is in effect. While enabled,
    /// [`Self::set_cookie`] refuses to store cookies, so a private session leaves
    /// no cookie state behind. Existing cookies are not cleared by the flag; use
    /// [`Self::clear_cookies`] for that.
    pub fn set_private_browsing(&mut self, enabled: bool) {
        self.private_browsing = enabled;
    }

    /// Returns the cookies currently held in this view's in-memory store.
    ///
    /// Each entry is a [`Cookie`] with its path, expiry, security flags and SameSite policy, not
    /// the old `(name, value, domain)` triple. Nothing is persisted to disk automatically: the list
    /// lives with the view, and [`Self::persist_cookies`] is the serialisation a host writes itself.
    ///
    /// Expired cookies are never admitted: [`Self::set_cookie_entry`] drops them and also prunes
    /// expired residents, and [`Self::load_cookies`] does the same on restore. [`Self::get_cookie`]
    /// and [`Self::persist_cookies`] additionally skip an entry whose expiry has passed since it
    /// was written.
    pub fn cookies(&self) -> &[Cookie] {
        &self.cookies
    }

    /// Stores a cookie, replacing the value of an existing `(name, domain)` pair.
    ///
    /// Returns `false` and stores nothing while [`Self::is_private_browsing`] is
    /// true: a private session must not leave cookie state behind. This convenience form creates
    /// a session cookie at path `/`; use [`Self::set_cookie_entry`] for the full field set.
    pub fn set_cookie(
        &mut self,
        name: impl Into<String>,
        value: impl Into<String>,
        domain: impl Into<String>,
    ) -> bool {
        self.set_cookie_entry(&Cookie::new(name, value, domain))
    }

    /// Stores a fully specified cookie.
    ///
    /// Replacement is by `(name, domain, path)`, which is the identity a browser's cookie jar uses:
    /// two cookies with the same name on different paths are distinct.
    ///
    /// An already-expired cookie is not stored and the call returns `false`; any stored entry it
    /// would have replaced is removed, which is the deletion the HTTP expiry semantics imply.
    /// A new entry past [`MAX_WEB_COOKIE_ENTRIES`] evicts the oldest one (insertion order), after
    /// dropping expired residents first so a live cookie never displaces one that is already dead.
    pub fn set_cookie_entry(&mut self, cookie: &Cookie) -> bool {
        if self.private_browsing {
            return false;
        }
        if cookie.is_expired() {
            self.cookies.retain(|stored| {
                !stored.is_expired()
                    && !(stored.name == cookie.name
                        && stored.domain == cookie.domain
                        && stored.path == cookie.path)
            });
            return false;
        }
        let existing = self.cookies.iter().position(|stored| {
            stored.name == cookie.name
                && stored.domain == cookie.domain
                && stored.path == cookie.path
        });
        if let Some(index) = existing {
            self.cookies[index] = cookie.clone();
            // A successful store also prunes residents that have expired since they were
            // written. The replacement branch used to skip the sweep the new-entry branch
            // performs, so a replaced cookie kept its dead neighbours alive in `cookies()`.
            self.cookies.retain(|stored| !stored.is_expired());
        } else {
            self.cookies.retain(|stored| !stored.is_expired());
            if self.cookies.len() >= MAX_WEB_COOKIE_ENTRIES {
                self.cookies.remove(0);
            }
            self.cookies.push(cookie.clone());
        }
        true
    }

    /// Returns the live cookie stored under `name`, if any.
    ///
    /// A stored cookie whose expiry has passed since it was written is skipped rather than
    /// returned, so a lookup never hands out a retired cookie.
    pub fn get_cookie(&self, name: &str) -> Option<&Cookie> {
        self.cookies.iter().find(|cookie| cookie.name == name && !cookie.is_expired())
    }

    /// Alias for [`Self::get_cookie`].
    pub fn get(&self, name: &str) -> Option<&Cookie> {
        self.get_cookie(name)
    }

    /// Removes every cookie from the in-memory store.
    pub fn clear_cookies(&mut self) {
        self.cookies.clear();
    }

    /// Alias for [`Self::clear_cookies`].
    pub fn clear(&mut self) {
        self.clear_cookies();
    }

    /// Whether the host may persist cookies. The control never writes a file itself.
    pub fn cookie_persistence_enabled(&self) -> bool {
        self.cookie_persistence_enabled
    }

    /// Enables or disables cookie persistence for this view.
    pub fn set_cookie_persistence_enabled(&mut self, enabled: bool) {
        self.cookie_persistence_enabled = enabled;
    }

    /// Serialises the cookie jar to JSON, so a host can write it to its own storage.
    ///
    /// Returns an empty string while [`Self::cookie_persistence_enabled`] is false: a view told not
    /// to persist must not hand out a document a host could save.
    pub fn persist_cookies(&self) -> String {
        if !self.cookie_persistence_enabled {
            return String::new();
        }
        let entries: Vec<serde_json::Value> = self
            .cookies
            .iter()
            // A persisted document must not resurrect a cookie this view would refuse to serve.
            .filter(|cookie| !cookie.is_expired())
            .map(|cookie| {
                serde_json::json!({
                    "name": cookie.name,
                    "value": cookie.value,
                    "domain": cookie.domain,
                    "path": cookie.path,
                    "expires_ms": cookie.expires_ms,
                    "secure": cookie.secure,
                    "http_only": cookie.http_only,
                    "same_site": match cookie.same_site {
                        CookieSameSite::Unspecified => "unspecified",
                        CookieSameSite::Lax => "lax",
                        CookieSameSite::Strict => "strict",
                        CookieSameSite::None => "none",
                    },
                })
            })
            .collect();
        serde_json::Value::Array(entries).to_string()
    }

    /// Restores a cookie jar from the JSON written by [`Self::persist_cookies`].
    ///
    /// The whole document is validated before the store is replaced, so a malformed entry cannot
    /// leave the jar half-loaded.
    pub fn load_cookies(&mut self, json: &str) -> Result<(), String> {
        if self.private_browsing {
            return Err("private browsing refuses to restore cookies".to_string());
        }
        let parsed: serde_json::Value =
            serde_json::from_str(json).map_err(|error| format!("invalid cookie JSON: {error}"))?;
        let entries = parsed
            .as_array()
            .ok_or_else(|| "cookie JSON must be an array of objects".to_string())?;
        let mut restored = Vec::with_capacity(entries.len());
        for entry in entries {
            let name = entry
                .get("name")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "a cookie needs a name".to_string())?;
            let value = entry
                .get("value")
                .and_then(|value| value.as_str())
                .ok_or_else(|| format!("cookie {name} needs a value"))?;
            let domain = entry
                .get("domain")
                .and_then(|value| value.as_str())
                .ok_or_else(|| format!("cookie {name} needs a domain"))?;
            restored.push(Cookie {
                name: name.to_string(),
                value: value.to_string(),
                domain: domain.to_string(),
                path: entry.get("path").and_then(|value| value.as_str()).unwrap_or("/").to_string(),
                expires_ms: entry.get("expires_ms").and_then(|value| value.as_i64()),
                secure: entry.get("secure").and_then(|value| value.as_bool()).unwrap_or(false),
                http_only: entry
                    .get("http_only")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
                same_site: match entry.get("same_site").and_then(|value| value.as_str()) {
                    Some("lax") => CookieSameSite::Lax,
                    Some("strict") => CookieSameSite::Strict,
                    Some("none") => CookieSameSite::None,
                    _ => CookieSameSite::Unspecified,
                },
            });
        }
        // Restore is a write path: expired entries and anything past the total cap are dropped
        // here, so a saved document cannot reintroduce state the live jar would not accept.
        restored.retain(|cookie| !cookie.is_expired());
        if restored.len() > MAX_WEB_COOKIE_ENTRIES {
            restored.drain(..restored.len() - MAX_WEB_COOKIE_ENTRIES);
        }
        self.cookies = restored;
        Ok(())
    }

    /// The user agent the host declared, or [`DEFAULT_USER_AGENT`].
    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    /// Sets the user agent a host would send. An empty string restores the default.
    pub fn set_user_agent(&mut self, user_agent: impl Into<String>) {
        let user_agent = user_agent.into();
        self.user_agent =
            if user_agent.is_empty() { DEFAULT_USER_AGENT.to_string() } else { user_agent };
    }

    /// Whether the blank page surface is painted.
    pub fn background_transparent(&self) -> bool {
        self.background_transparent
    }

    /// Skips the page surface fill, so a rounded container or layered window shows through.
    pub fn set_background_transparent(&mut self, transparent: bool) {
        if self.background_transparent == transparent {
            return;
        }
        self.background_transparent = transparent;
        self.base.request_redraw();
    }

    /// Counts occurrences of `needle` in the retained HTML source and returns
    /// `(match_count, selected_offset)`.
    ///
    /// The search covers [`Self::html_source`] only — this widget has no DOM, so
    /// there is no rendered text to search. Matches are non-overlapping and found with a linear
    /// two-way (KMP) scan, so the worst case is O(haystack + needle) rather than the old
    /// O(haystack × needle) byte-by-byte comparison.
    /// `case_sensitive` false folds ASCII case; the returned offset is always a byte offset into
    /// the original source. `backwards` selects the last match instead of the first. An empty
    /// needle, or no match, returns `(0, 0)`. The match list is retained for
    /// [`Self::find_next`] / [`Self::find_previous`].
    pub fn find_text(
        &mut self,
        needle: &str,
        case_sensitive: bool,
        backwards: bool,
    ) -> (usize, usize) {
        // The method keeps its historical signature and honours the option set through
        // `set_find_whole_word`, whose default is the substring match it always performed.
        let whole_word = self.find_whole_word;
        self.find_text_with_options(needle, case_sensitive, whole_word, backwards)
    }

    /// Counts occurrences with explicit find options, returning `(match_count, selected_offset)`.
    ///
    /// `whole_word` requires the match to begin and end on word characters and to be bounded by
    /// non-word bytes, so `cat` no longer matches the middle of `category` (MW-013). The option
    /// mirrors the other find surfaces' word toggle (I-025); the default find keeps substring
    /// matching.
    pub fn find_text_with_options(
        &mut self,
        needle: &str,
        case_sensitive: bool,
        whole_word: bool,
        backwards: bool,
    ) -> (usize, usize) {
        self.find_needle = needle.to_string();
        self.find_case_sensitive = case_sensitive;
        self.find_whole_word = whole_word;
        if needle.is_empty() {
            self.find_matches.clear();
            self.find_current = None;
            // Clearing the query removes the painted highlight, so the view is owed a repaint.
            // Returning before the redraw below left the previous match highlighted on screen.
            self.base.request_redraw();
            return (0, 0);
        }
        let mut matches =
            find_all_offsets(self.html_content.as_bytes(), needle.as_bytes(), case_sensitive);
        if whole_word {
            matches.retain(|start| {
                is_whole_word_match(self.html_content.as_bytes(), *start, needle.len())
            });
        }
        self.find_matches = matches;
        let selected_index = if self.find_matches.is_empty() {
            None
        } else if backwards {
            Some(self.find_matches.len() - 1)
        } else {
            Some(0)
        };
        self.find_current = selected_index;
        let selected = selected_index.map(|index| self.find_matches[index]).unwrap_or(0);
        self.base.request_redraw();
        (self.find_matches.len(), selected)
    }

    /// Whether find requires whole-word boundaries.
    pub fn find_whole_word(&self) -> bool {
        self.find_whole_word
    }

    /// Turns whole-word matching on or off, re-running the active query like the case toggle.
    pub fn set_find_whole_word(&mut self, whole_word: bool) {
        if self.find_whole_word == whole_word {
            return;
        }
        self.find_whole_word = whole_word;
        if !self.find_needle.is_empty() {
            let needle = self.find_needle.clone();
            let case_sensitive = self.find_case_sensitive;
            let _ = self.find_text_with_options(&needle, case_sensitive, whole_word, false);
        }
        self.base.request_redraw();
    }

    /// Selects the next match, wrapping to the first at the end.
    ///
    /// Returns the selected `(index, total)` (zero-based index), or `None` when there is no active
    /// find. The view repaints so the highlight moves with the selection.
    pub fn find_next(&mut self) -> Option<(usize, usize)> {
        if self.find_matches.is_empty() {
            return None;
        }
        let next = match self.find_current {
            Some(current) => (current + 1) % self.find_matches.len(),
            None => 0,
        };
        self.find_current = Some(next);
        self.base.request_redraw();
        Some((next, self.find_matches.len()))
    }

    /// Selects the previous match, wrapping to the last at the start.
    pub fn find_previous(&mut self) -> Option<(usize, usize)> {
        if self.find_matches.is_empty() {
            return None;
        }
        let previous = match self.find_current {
            Some(0) | None => self.find_matches.len() - 1,
            Some(current) => current - 1,
        };
        self.find_current = Some(previous);
        self.base.request_redraw();
        Some((previous, self.find_matches.len()))
    }

    /// Clears the active find, including every stored match offset.
    pub fn clear_find(&mut self) {
        if self.find_matches.is_empty() && self.find_needle.is_empty() {
            return;
        }
        self.find_needle.clear();
        self.find_matches.clear();
        self.find_current = None;
        self.base.request_redraw();
    }

    /// The `(one-based current, total)` find progress, or `(0, 0)` when nothing is selected.
    pub fn find_progress(&self) -> (usize, usize) {
        match self.find_current {
            Some(current) if !self.find_matches.is_empty() => {
                (current + 1, self.find_matches.len())
            }
            _ => (0, 0),
        }
    }

    /// The queue a [`WebFindRequest`] producer writes into (MW-014).
    ///
    /// Returned as a shared handle because `WebFindBar` cannot hold a borrow of this view. The
    /// view drains the queue from `tick` and `draw`, and [`Self::poll_find_requests`] exposes the
    /// same drain to a host that drives its own frame loop.
    pub fn find_request_queue(&self) -> Arc<Mutex<VecDeque<WebFindRequest>>> {
        Arc::clone(&self.find_requests)
    }

    /// Publishes each drained find result into `sink`, for an attached find bar.
    ///
    /// The bar drains the cell on its own paint/event path; see [`Self::poll_find_requests`].
    /// Attaching replaces any previous sink, so re-attaching a bar does not leave two readers.
    pub fn accept_find_progress(&mut self, sink: Arc<Mutex<Option<(usize, usize)>>>) {
        self.find_progress_sink = Some(sink);
    }

    /// Applies every queued find request, returning the latest progress.
    ///
    /// Returns `None` when the queue was empty. Each request goes through the same public find
    /// methods the manual API uses, so a companion and a direct caller cannot disagree about what
    /// searching means.
    pub fn poll_find_requests(&mut self) -> Option<(usize, usize)> {
        let requests: Vec<WebFindRequest> = {
            let mut queue = lock(&self.find_requests);
            queue.drain(..).collect()
        };
        if requests.is_empty() {
            return None;
        }
        let mut latest = None;
        for request in requests {
            match request {
                WebFindRequest::Search { needle, case_sensitive } => {
                    if needle.is_empty() {
                        self.clear_find();
                    } else {
                        // The view's own whole-word option is authoritative, exactly as the
                        // manual `find_text` path treats it.
                        let whole_word = self.find_whole_word;
                        let _ =
                            self.find_text_with_options(&needle, case_sensitive, whole_word, false);
                    }
                }
                WebFindRequest::Next => {
                    let _ = self.find_next();
                }
                WebFindRequest::Previous => {
                    let _ = self.find_previous();
                }
                WebFindRequest::Clear => self.clear_find(),
            }
            latest = Some(self.find_progress());
        }
        if let (Some(sink), Some(progress)) = (self.find_progress_sink.as_ref(), latest) {
            *lock(sink) = Some(progress);
        }
        latest
    }

    /// The byte range of the currently selected match in the HTML source.
    pub fn current_match_range(&self) -> Option<(usize, usize)> {
        let index = self.find_current?;
        let start = *self.find_matches.get(index)?;
        Some((start, start + self.find_needle.len()))
    }

    /// Reports host-supplied progress for the most recent download.
    ///
    /// The host owns the network I/O, so the byte counts are reported rather than
    /// observed here. A known positive total that `received` has reached moves
    /// the state to [`WebEngineDownloadState::Completed`]; otherwise it is
    /// [`WebEngineDownloadState::InProgress`].
    pub fn report_download_progress(&mut self, received: u64, total: Option<u64>) {
        self.download_received = received;
        self.download_total = total;
        self.download_state = match total {
            Some(total) if total > 0 && received >= total => WebEngineDownloadState::Completed,
            _ => WebEngineDownloadState::InProgress,
        };
        // The progress readout names the file the host is writing. The download's own URL is
        // the only name this control has; the page URL is a fallback for a host that started
        // the download itself and never told this view about it.
        let name = self
            .download_url
            .as_deref()
            .unwrap_or(&self.url)
            .rsplit('/')
            .find(|segment| !segment.is_empty())
            .unwrap_or("download")
            .to_string();
        let fraction = match total {
            Some(total) if total > 0 => (received as f32 / total as f32).clamp(0.0, 1.0),
            _ => 0.0,
        };
        self.download_progress_changed.emit((name, fraction));
        self.base.request_redraw();
    }

    /// The last host-reported download progress as `(received, total)`.
    pub fn download_progress(&self) -> (u64, Option<u64>) {
        (self.download_received, self.download_total)
    }

    /// The lifecycle state of the most recent download.
    pub fn download_state(&self) -> WebEngineDownloadState {
        self.download_state
    }
    fn update_navigation_state(&mut self) {
        let current = (self.can_go_back, self.can_go_forward);
        if self.published_navigation_state == current {
            return;
        }
        self.published_navigation_state = current;
        self.navigation_state_changed.emit(current);
    }

    /// Reports a load failure, emitting [`WebEngineView::error_occurred`] and ending
    /// any load in progress.
    ///
    /// This widget performs no network I/O, so the failure is supplied by the host
    /// rather than discovered here. That is deliberate: a control that invented its
    /// own errors would report them at times unrelated to what the host actually
    /// observed. The load is ended first so a caller that reacts by retrying sees
    /// `loading == false` rather than a view that claims to still be loading.
    pub fn report_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        if self.loading {
            self.loading = false;
            self.pending_load = false;
        }
        self.base.request_redraw();
        self.error_occurred.emit(message);
    }

    /// Reports a TLS certificate problem, emitting
    /// [`WebEngineView::certificate_error`].
    ///
    /// Kept distinct from [`Self::report_error`] because the two call for different
    /// responses: a certificate failure is something a user may be asked to override
    /// once, while a load error is not.
    pub fn report_certificate_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.base.request_redraw();
        self.certificate_error.emit(message);
    }

    /// Records a JavaScript console message, emitting
    /// [`WebEngineView::console_message`] with `(message, line, source)`.
    pub fn report_console_message(
        &mut self,
        message: impl Into<String>,
        line: u32,
        source: impl Into<String>,
    ) {
        self.console_message.emit((message.into(), line, source.into()));
    }

    /// Reports a download request, emitting [`WebEngineView::download_requested`]
    /// with the URL.
    ///
    /// No file is fetched or written: the signal tells the host that a download was
    /// requested so it can decide what to do, which is the only part this widget can
    /// honestly do without an I/O stack.
    pub fn request_download(&mut self, url: impl Into<String>) {
        let url = url.into();
        self.download_url = Some(url.clone());
        self.download_received = 0;
        self.download_total = None;
        self.download_state = WebEngineDownloadState::Requested;
        self.download_requested.emit(url);
    }

    /// Records that a child page was created, emitting
    /// [`WebEngineView::page_created`] with its id.
    ///
    /// The returned id is issued here rather than by the platform, because this
    /// widget models pages as bookkeeping and has no platform page objects to ask.
    pub fn create_page(&mut self) -> ObjectId {
        let id = self.next_page_id;
        self.next_page_id = self.next_page_id.saturating_add(1);
        self.page_created.emit(id);
        id
    }

    /// Records that the page `id` was destroyed, emitting
    /// [`WebEngineView::page_destroyed`].
    ///
    /// Returns `false` for an id this view never issued, so a host cannot make the
    /// view announce the destruction of a page it does not own.
    pub fn destroy_page(&mut self, id: ObjectId) -> bool {
        if id < FIRST_PAGE_ID || id >= self.next_page_id {
            return false;
        }
        self.page_destroyed.emit(id);
        true
    }

    /// Reloads the page `id`, returning `false` for an id this view never issued.
    ///
    /// A page id is validated against the same range `destroy_page` uses, so a host cannot ask a
    /// view to reload a page it does not own.
    pub fn reload_page(&mut self, id: ObjectId) -> bool {
        if id < FIRST_PAGE_ID || id >= self.next_page_id {
            return false;
        }
        self.reload();
        true
    }

    /// Reports the URL under the pointer, or an empty string when it leaves a link.
    ///
    /// This widget cannot hit-test a DOM, so the hover is host-reported; the signal is the
    /// standard wiring point for a status bar's URL readout.
    pub fn report_link_hover(&mut self, url: impl Into<String>) {
        self.link_hovered.emit(url.into());
    }

    /// Reports that a link asked for a new window (`target="_blank"`).
    ///
    /// This is the signal half of the request: the view has no platform window to open, so the
    /// host decides whether to call [`Self::create_page`] or refuse it (WEB-001).
    pub fn request_new_window(&mut self, url: impl Into<String>) {
        self.window_requested.emit(url.into());
    }

    /// Resolves a link activation against its `target` attribute.
    ///
    /// `target` is the raw attribute value. `_blank` is reported through
    /// [`Self::window_requested`]; any other target is an ordinary navigation and is reported
    /// through [`Self::link_activated`] for the host to perform.
    pub fn activate_link(&mut self, url: impl Into<String>, target: Option<&str>) {
        let url = url.into();
        if target == Some("_blank") {
            self.window_requested.emit(url);
        } else {
            self.link_activated.emit(url);
        }
    }

    /// Reports that the render process exited abnormally, emitting
    /// [`Self::render_process_crashed`].
    ///
    /// A crash is kept distinct from a load error: a host shows a "page died" recovery UI and may
    /// call [`Self::reload_page`], whereas a load error is retried or reported inline.
    pub fn report_render_process_crash(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.loading = false;
        self.pending_load = false;
        self.base.request_redraw();
        self.render_process_crashed.emit(reason);
    }
}
impl Widget for WebEngineView {
    fn base(&self) -> &BaseWidget {
        &self.base
    }
    fn capability_name(&self) -> Option<&'static str> {
        Some("web_engine_view")
    }
    fn set_state_theme_hook(&mut self) {
        rust_widgets::style::reapply_active_theme_state(self);
    }
    fn base_mut(&mut self) -> &mut BaseWidget {
        &mut self.base
    }

    fn size_hint(&self) -> rust_widgets::core::Size {
        rust_widgets::core::Size::new(400, 300)
    }

    /// Applies a script queued by [`Self::evaluate_javascript_async`] and any queued find request.
    fn tick(&mut self, _delta_ms: u32) -> bool {
        let find_applied = self.poll_find_requests().is_some();
        find_applied | self.poll_async_javascript()
    }

    /// A queued script or find request is owed work, so the frame bus keeps ticking until it is
    /// drained.
    fn is_animating(&self) -> bool {
        self.has_pending_javascript() || !lock(&self.find_requests).is_empty()
    }

    /// Resolves a published event name to this view's own signal.
    ///
    /// `web_engine_view` publishes nineteen names and the view emits all nineteen, so the mapping is
    /// one-to-one. Without an arm each name was accepted by `connect_event` and never reached: the
    /// load pipeline emitted `loading_started`, the hub held a slot nobody called.
    ///
    /// The payload spellings follow the same rule as the rest of the crate — a string travels as
    /// `String`, an identifier as `Int`, and the two composite payloads (`navigation_state_changed`,
    /// `console_message`) as their debug spelling, which is the honest lossy form for a value the
    /// hub cannot carry field by field.
    fn event_signal_dyn(&self, name: &str) -> Option<rust_widgets::signal::EventSignalRef> {
        use rust_widgets::signal::EventSignalRef;
        match name {
            "loading_started" => {
                Some(EventSignalRef::mapped("loading_started", &self.loading_started, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String(v.clone())
                }))
            }
            "loading_finished" => {
                Some(EventSignalRef::mapped("loading_finished", &self.loading_finished, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String(v.clone())
                }))
            }
            "title_changed" => {
                Some(EventSignalRef::mapped("title_changed", &self.title_changed, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String(v.clone())
                }))
            }
            "url_changed" => Some(EventSignalRef::mapped("url_changed", &self.url_changed, |v| {
                rust_widgets::widget::capability::CapabilityValue::String(v.clone())
            })),
            "error_occurred" => {
                Some(EventSignalRef::mapped("error_occurred", &self.error_occurred, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String(v.clone())
                }))
            }
            "navigation_state_changed" => Some(EventSignalRef::mapped(
                "navigation_state_changed",
                &self.navigation_state_changed,
                // The declared shape is `Tuple2` of `Bool`, so the payload arrives as the
                // (can_go_back, can_go_forward) pair rather than its `Debug` spelling.
                |v| {
                    rust_widgets::widget::capability::CapabilityValue::Tuple(
                        rust_widgets::compat::Vec::from([
                            rust_widgets::widget::capability::CapabilityValue::Bool(v.0),
                            rust_widgets::widget::capability::CapabilityValue::Bool(v.1),
                        ]),
                    )
                },
            )),
            "page_created" => {
                Some(EventSignalRef::mapped("page_created", &self.page_created, |v| {
                    rust_widgets::widget::capability::CapabilityValue::UInt(*v)
                }))
            }
            "page_destroyed" => {
                Some(EventSignalRef::mapped("page_destroyed", &self.page_destroyed, |v| {
                    rust_widgets::widget::capability::CapabilityValue::UInt(*v)
                }))
            }
            "console_message" => {
                Some(EventSignalRef::mapped("console_message", &self.console_message, |v| {
                    // The declared shape is `Mixed`, so the payload arrives as the
                    // (message, line, source) triple: the message and source are strings and the
                    // line is an unsigned count, rather than a `Debug` dump a subscriber cannot
                    // split back apart.
                    rust_widgets::widget::capability::CapabilityValue::Tuple(
                        rust_widgets::compat::Vec::from([
                            rust_widgets::widget::capability::CapabilityValue::String(v.0.clone()),
                            rust_widgets::widget::capability::CapabilityValue::UInt(v.1 as u64),
                            rust_widgets::widget::capability::CapabilityValue::String(v.2.clone()),
                        ]),
                    )
                }))
            }
            "download_requested" => {
                Some(EventSignalRef::mapped("download_requested", &self.download_requested, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String(v.clone())
                }))
            }
            "certificate_error" => {
                Some(EventSignalRef::mapped("certificate_error", &self.certificate_error, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String(v.clone())
                }))
            }
            "channel_message" => {
                Some(EventSignalRef::mapped("channel_message", &self.channel_message, |v| {
                    rust_widgets::widget::capability::CapabilityValue::Tuple(
                        rust_widgets::compat::Vec::from([
                            rust_widgets::widget::capability::CapabilityValue::String(v.0.clone()),
                            rust_widgets::widget::capability::CapabilityValue::String(v.1.clone()),
                        ]),
                    )
                }))
            }
            "load_progress_changed" => Some(EventSignalRef::mapped(
                "load_progress_changed",
                &self.load_progress_changed,
                |v| rust_widgets::widget::capability::CapabilityValue::UInt(*v as u64),
            )),
            "link_hovered" => {
                Some(EventSignalRef::mapped("link_hovered", &self.link_hovered, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String((*v).clone())
                }))
            }
            "link_activated" => {
                Some(EventSignalRef::mapped("link_activated", &self.link_activated, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String((*v).clone())
                }))
            }
            "window_requested" => {
                Some(EventSignalRef::mapped("window_requested", &self.window_requested, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String((*v).clone())
                }))
            }
            // Legacy spelling (DX-10): the name published before the `on_` prefix was removed.
            "on_window_requested" => {
                Some(EventSignalRef::mapped("on_window_requested", &self.window_requested, |v| {
                    rust_widgets::widget::capability::CapabilityValue::String((*v).clone())
                }))
            }
            "render_process_crashed" => Some(EventSignalRef::mapped(
                "render_process_crashed",
                &self.render_process_crashed,
                |v| rust_widgets::widget::capability::CapabilityValue::String((*v).clone()),
            )),
            "js_evaluated" => {
                Some(EventSignalRef::mapped("js_evaluated", &self.js_evaluated, |v| {
                    rust_widgets::widget::capability::CapabilityValue::Tuple(
                        rust_widgets::compat::Vec::from([
                            rust_widgets::widget::capability::CapabilityValue::Bool(v.0),
                            rust_widgets::widget::capability::CapabilityValue::String(v.1.clone()),
                        ]),
                    )
                }))
            }
            "download_progress_changed" => Some(EventSignalRef::mapped(
                "download_progress_changed",
                &self.download_progress_changed,
                // `(download id, fraction)` — text and a float, so the declared shape is `Mixed`.
                |v| {
                    rust_widgets::widget::capability::CapabilityValue::Tuple(
                        rust_widgets::compat::Vec::from([
                            rust_widgets::widget::capability::CapabilityValue::String(v.0.clone()),
                            rust_widgets::widget::capability::CapabilityValue::Float(f64::from(
                                v.1,
                            )),
                        ]),
                    )
                },
            )),
            _ => None,
        }
    }

    impl_draw_bridge!();
    impl_widget_property_hooks!();
}

/// `WebEngineView`'s property contract.
///
/// `WebEngineView` is a concrete type, not an alias: `WebView` is the alias
/// (`web_widgets/web_view.rs` re-exports `WebEngineView as WebView`), so this one
/// impl answers for the `WebEngineView` and `WebView` kinds alike.
///
/// Read/write semantics are carried over unchanged from the centralised
/// `access_read_other.in.rs` / `access_write_other.in.rs` dispatch: `url`, `loading`
/// and `title` are readable, and none of them is writable through this contract.
/// (The old `WidgetKind::WebEngineView` write arm downcast to `MediaPlayer`, which
/// is why it answered `source` / `playing` / `position_ms`; those names belong to
/// `MediaPlayer` and are answered there.)
impl WidgetProperties for WebEngineView {
    fn get(&self, name: &str) -> Result<CapabilityValue, CapabilityAccessError> {
        match name {
            "url" => Ok(CapabilityValue::String(self.url().to_string())),
            "loading" => Ok(CapabilityValue::Bool(self.is_loading())),
            "title" => Ok(CapabilityValue::String(self.title().to_string())),
            // WV-03: the view holds the navigation state these rows publish. Without these two
            // arms the names resolved to `base_property_get` and a read answered `UnknownProperty`
            // even though `can_go_back()` / `can_go_forward()` were right there.
            "can_go_back" => Ok(CapabilityValue::Bool(self.can_go_back())),
            "can_go_forward" => Ok(CapabilityValue::Bool(self.can_go_forward())),
            "user_agent" => Ok(CapabilityValue::String(self.user_agent().to_string())),
            "background_transparent" => Ok(CapabilityValue::Bool(self.background_transparent())),
            "cookie_persistence_enabled" => {
                Ok(CapabilityValue::Bool(self.cookie_persistence_enabled()))
            }
            "zoom_factor" => Ok(CapabilityValue::Float(f64::from(self.zoom_factor()))),
            _ => base_property_get(self, name),
        }
    }

    fn set(&mut self, name: &str, value: CapabilityValue) -> Result<(), CapabilityAccessError> {
        match name {
            "url" => {
                self.set_url(expect_string(value)?);
                Ok(())
            }
            // Loading is a state the load pipeline drives, not a value a caller
            // assigns; navigation is the way to change it (`set_url` / `reload`).
            "loading" => Err(CapabilityAccessError::ReadOnlyProperty),
            // Navigation state is derived from the back/forward stacks, so it has no writer.
            "can_go_back" | "can_go_forward" => Err(CapabilityAccessError::ReadOnlyProperty),
            "title" => {
                self.set_title(expect_string(value)?);
                Ok(())
            }
            "user_agent" => {
                self.set_user_agent(expect_string(value)?);
                Ok(())
            }
            "background_transparent" => {
                let transparent = match value {
                    CapabilityValue::Bool(value) => value,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_background_transparent(transparent);
                Ok(())
            }
            "cookie_persistence_enabled" => {
                let enabled = match value {
                    CapabilityValue::Bool(value) => value,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_cookie_persistence_enabled(enabled);
                Ok(())
            }
            "zoom_factor" => {
                let factor = match value {
                    CapabilityValue::Float(value) => value as f32,
                    _ => return Err(CapabilityAccessError::TypeMismatch),
                };
                self.set_zoom_factor(factor);
                Ok(())
            }
            _ => base_property_set(self, name, value),
        }
    }

    fn property_names(&self) -> &'static [&'static str] {
        property_names_of![
            "url",
            "loading",
            "title",
            "can_go_back",
            "can_go_forward",
            "user_agent",
            "background_transparent",
            "cookie_persistence_enabled",
            "zoom_factor",
            BASE_PROPERTY_NAMES
        ]
    }

    /// Runs one of the commands `web_engine_view` publishes.
    ///
    /// `reload`, `go_back`, `go_forward` and `stop` are the browser's own
    /// payload-free navigation controls — the same four a toolbar's buttons drive —
    /// so a bare invocation performs them. Each is already guarded by the view's own
    /// state: going back with no history is a no-op, stopping when nothing is loading
    /// is a no-op, and reloading a view with no URL does nothing. Those are the right
    /// outcomes for a control and not errors, so they answer `Ok(())`: the command
    /// *ran*, it simply had nothing to change. Refusing them instead would make the
    /// four buttons a toolbar is built from unusable through the command layer on a
    /// freshly mounted view, which is the one state a toolbar always starts in.
    /// `load_url` needs the URL to load, which is the one thing the command name
    /// cannot supply, and `set_url` is the same write under its property name.
    fn command(&mut self, name: &str) -> Result<(), CapabilityAccessError> {
        match name {
            "reload" => {
                self.reload();
                Ok(())
            }
            "go_back" => {
                self.go_back();
                Ok(())
            }
            "go_forward" => {
                self.go_forward();
                Ok(())
            }
            "stop" => {
                self.stop();
                Ok(())
            }
            "load_url" => Err(CapabilityAccessError::OutOfRange),
            _ => self.default_command(name),
        }
    }
}

use rust_widgets::render::RenderContext;
use rust_widgets::widget::Draw;

impl WebEngineView {
    /// Resolves a primary press at `pos` against the address bar, zoom controls and page.
    fn press_at(&mut self, pos: Point) {
        if !self.geometry().contains_point(pos) {
            return;
        }
        // The address bar is editable: a press on it takes focus, and a press elsewhere
        // while editing commits the pending address first (MW-012).
        let bar = self.url_bar_rect.unwrap_or_else(|| {
            ControlMetrics::top_band(self.geometry(), dimensions::WEB_URL_BAR_HEIGHT)
        });
        if self.url_edit.is_some() {
            if !bar.contains_point(pos) {
                self.commit_url_edit();
            }
            return;
        }
        if bar.contains_point(pos) {
            self.begin_url_edit();
            return;
        }
        // The zoom controls are part of the page chrome, so they take the click before
        // it is reported as a page activation (MW-10).
        if self.zoom_in_rect.is_some_and(|rect| rect.contains_point(pos)) {
            self.set_zoom_factor(self.zoom_factor + 0.1);
            return;
        }
        if self.zoom_out_rect.is_some_and(|rect| rect.contains_point(pos)) {
            self.set_zoom_factor(self.zoom_factor - 0.1);
            return;
        }
        self.base.clicked.emit();
    }
}

impl EventHandler for WebEngineView {
    fn handle_event(&mut self, event: &Event) {
        self.base.handle_event(event);
        if let Event::Timer { id } = event {
            if *id == Self::LOAD_TIMER_ID && self.pending_load {
                self.finish_loading();
            }
        }
        if !self.base.is_enabled() {
            return;
        }
        match event {
            // A press on the view is reported through the shared `clicked` signal; the
            // host decides what it navigates to. Two defects were stacked here: the
            // position was discarded (so any click anywhere in the window navigated),
            // and the URL was the hard-coded literal `https://example.com/12345`,
            // identical on every press. A control cannot know which link was clicked
            // without a DOM hit-test, so inventing a URL was the wrong answer in both
            // respects — it is removed, and the click is reported instead.
            Event::MousePress { pos, button, .. }
                if *button == 1 && self.geometry().contains_point(*pos) =>
            {
                self.press_at(*pos);
            }
            #[cfg(feature = "touch")]
            Event::Tap { pos } => self.press_at(*pos),
            Event::Wheel { delta, modifiers } => {
                let ctrl = rust_widgets::shortcut::Modifiers::from_event_bits(*modifiers)
                    .contains(rust_widgets::shortcut::Modifiers::CTRL);
                if ctrl {
                    // Ctrl+wheel zooms the page instead of scrolling it, matching the chrome's
                    // own zoom buttons. A wheel along the other axis is not a zoom gesture.
                    if delta.y < 0 {
                        self.set_zoom_factor(self.zoom_factor + 0.1);
                    } else if delta.y > 0 {
                        self.set_zoom_factor(self.zoom_factor - 0.1);
                    }
                    return;
                }
                // One notch scrolls roughly three text lines; the page clamps the offset to
                // the height its last frame measured. Both operations saturate because `delta`
                // is event-supplied and a huge synthetic notch must not overflow before the
                // clamp sees it.
                self.set_scroll_offset(
                    self.scroll_offset.saturating_sub(delta.y.saturating_mul(48)),
                );
            }
            Event::KeyPress { key, modifiers } => {
                if self.url_edit.is_some() {
                    // While the address bar has focus it owns the editing keys; the browser
                    // shortcuts below are suspended for the duration of the edit (MW-012).
                    match *key {
                        key_codes::ENTER => {
                            self.commit_url_edit();
                        }
                        key_codes::ESCAPE => {
                            self.cancel_url_edit();
                        }
                        key_codes::BACKSPACE => self.url_edit_backspace(),
                        key_codes::DELETE => self.url_edit_delete(),
                        key_codes::LEFT => self.url_edit_move(-1),
                        key_codes::RIGHT => self.url_edit_move(1),
                        key_codes::HOME => {
                            self.url_edit_caret = 0;
                            self.base.request_redraw();
                        }
                        key_codes::END => {
                            self.url_edit_caret =
                                self.url_edit.as_ref().map(|buffer| buffer.len()).unwrap_or(0);
                            self.base.request_redraw();
                        }
                        _ => {}
                    }
                    return;
                }
                let ctrl = rust_widgets::shortcut::Modifiers::from_event_bits(*modifiers)
                    .contains(rust_widgets::shortcut::Modifiers::CTRL);
                match *key {
                    // Ctrl+= / Ctrl+- zoom the page, accepting both the ASCII and the
                    // platform/keypad codes the event layer delivers for those keys.
                    187 | 107 | 61 | 43 if ctrl => {
                        self.set_zoom_factor(self.zoom_factor + 0.1);
                    }
                    189 | 109 | 45 if ctrl => {
                        self.set_zoom_factor(self.zoom_factor - 0.1);
                    }
                    key_codes::LEFT => {
                        // Left arrow — go back
                        self.go_back();
                    }
                    key_codes::RIGHT => {
                        // Right arrow — go forward
                        self.go_forward();
                    }
                    key_codes::F5 => {
                        // F5 -- reload. The framework maps function keys to 1120..=1131
                        // (`key_codes::F1..=F12`); 116 is lowercase `t` under that convention, so
                        // the old literal never matched on a normalised backend.
                        self.reload();
                    }
                    82
                        // Ctrl+R — reload. `Modifiers::CTRL` is event bit 1 (value 2); comparing
                        // the mask to `1` tested Shift, so Shift+R reloaded and Ctrl+R did not.
                        if rust_widgets::shortcut::Modifiers::from_event_bits(*modifiers)
                            .contains(rust_widgets::shortcut::Modifiers::CTRL) => {
                            self.reload();
                        }
                    _ => { /* Other keys are not relevant */ }
                }
            }
            Event::TextInput { text } if self.url_edit.is_some() => {
                self.url_edit_insert(text);
            }
            _ => { /* Other events are not relevant */ }
        }
    }
}

impl Draw for WebEngineView {
    fn draw(&mut self, ctx: &mut RenderContext) {
        // A find request queued since the previous frame is applied before the page is painted,
        // so the highlight a companion asked for is in the same frame as the request (MW-014).
        self.poll_find_requests();
        let g = self.geometry();

        // The view's chrome and its blank page surface resolve the explicit style first, then the
        // theme's resolved style for this control, and only then a literal. The page area used to be
        // a fixed white and the URL bar a fixed grey, so a light/dark switch left the whole view —
        // including its dominant colour — unchanged and the rendering census reported the control
        // as theme-blind. Once a real document is loaded its own pixels replace this surface.
        //
        // The theme read is a separate manager lock, taken and released inside
        // `resolved_theme_style`, so it is not held across the draw — the global manager's mutex
        // is not re-entrant.
        let style = self.base.style();
        let theme = rust_widgets::style::resolved_theme_style_shared("web_engine_view");
        // Read from the shared palette snapshot (the revision-cached accessor), which returns the
        // same draw-time `Colors` without taking the global manager lock.
        let (window_fill, foreground, secondary, accent) = {
            match rust_widgets::style::palette_shared() {
                Some(active) => {
                    (active.background, active.foreground, active.secondary, active.primary)
                }
                None => (
                    Color::rgb(240, 240, 240),
                    Color::BLACK,
                    Color::rgb(158, 158, 158),
                    Color::rgb(33, 150, 243),
                ),
            }
        };
        let ink = style
            .text_color
            .or_else(|| theme.as_ref().and_then(|t| t.text_color))
            .unwrap_or(foreground);
        // `web_engine_view` is absent from `WidgetRole::for_kind_name`'s table, so it classifies as
        // `Surface` and the active theme writes the window fill into `style.background_color`. The
        // blank page is the window fill eased toward the text colour, so it reads as a distinct
        // document on a light theme and on a dark one; a colour the caller set still wins.
        let page = match style.background_color {
            Some(resolved) if resolved != window_fill => resolved,
            _ => window_fill.blend(&ink, 0.12),
        };
        let border = style
            .border_color
            .or_else(|| theme.as_ref().and_then(|t| t.border_color))
            .filter(|resolved| *resolved != page)
            .unwrap_or_else(|| page.blend(&secondary, 0.45));

        // A transparent-background view is a layered surface over whatever its container paints, so
        // it still draws its URL bar and border but leaves the page area un-filled.
        if !self.background_transparent {
            ctx.fill_rect(g, page);
        }
        ctx.draw_rect(g, border);
        // Draw URL bar. The label is centred inside the bar's own height: the origin is the
        // glyph's **top** edge, so `+ 20` in a 28 px bar left a 14 px URL spanning 20..34 —
        // six pixels past the bar and over the content it frames.
        //
        // The bar's height is `dimensions::WEB_URL_BAR_HEIGHT` rather than the literal `28`,
        // so the strip the browser chrome occupies and the height a layout would be told
        // cannot disagree. The bar can also be taller than the view is: `top_band` clamps it,
        // which is what stops a 20 px view from painting a 28 px bar over its own content.
        let bar = ControlMetrics::top_band(g, dimensions::WEB_URL_BAR_HEIGHT);
        self.url_bar_rect = Some(bar);
        ctx.fill_rect(bar, page.blend(&ink, 0.10));
        let ui_font = &self.ui_font;
        let url_h = ctx.measure_text("M", ui_font).height;
        // An editing bar shows its buffer and a caret; otherwise it is the read-only label it has
        // always been (MW-012).
        let editing = self.url_edit.is_some();
        let url_text: &str = match self.url_edit.as_deref() {
            Some(buffer) => buffer,
            None => self.url(),
        };
        // An empty URL is *nothing to say*, not an empty text element: `draw_text_fitted` on an
        // empty string emitted `<text x="7" y="7" ...></text>` into `web_engine_view.svg` — a
        // zero-content element that a downstream bounds reader still has to handle. The guard
        // is the same one every other labelled control in the crate uses.
        if editing || !url_text.is_empty() {
            let line = Rect::new(
                bar.x + 4,
                bar.y + (bar.height as i32 - url_h as i32) / 2,
                bar.width.saturating_sub(8),
                url_h,
            );
            ctx.draw_text_fitted_ellipsis(
                line,
                url_text,
                ui_font,
                ink.blend(&page, 0.35),
                HorizontalAlignment::Left,
            );
            if editing {
                let mut caret = self.url_edit_caret.min(url_text.len());
                while caret > 0 && !url_text.is_char_boundary(caret) {
                    caret -= 1;
                }
                let prefix = url_text.get(..caret).unwrap_or("");
                let caret_x = (bar.x + 4 + ctx.measure_text(prefix, ui_font).width as i32)
                    .min(bar.right() - 4);
                ctx.draw_line(
                    Point::new(caret_x, bar.y + 5),
                    Point::new(caret_x, bar.bottom() - 5),
                    ink,
                );
            }
        }
        // A load in progress paints a quiet hint at the top of the page area; it never hides the
        // content already parsed.
        if self.is_loading() {
            let hint_h = ctx.measure_text("M", ui_font).height;
            let content = ControlMetrics::content_below_top_band(g, dimensions::WEB_URL_BAR_HEIGHT);
            if content.height > 0 {
                ctx.draw_text_fitted_ellipsis(
                    Rect::new(
                        content.x + 4,
                        content.y + (content.height as i32 - hint_h as i32) / 2,
                        content.width.saturating_sub(8),
                        hint_h,
                    ),
                    "Loading...",
                    ui_font,
                    secondary,
                    HorizontalAlignment::Left,
                );
            }
        }

        // ── Page content ──
        //
        // A lightweight block renderer: headings, paragraphs, links and image placeholders at
        // the page zoom factor, scrolled by `scroll_offset`. It is not a DOM layout engine, but
        // it makes the loaded document visible, which is what a web view is for (MW-10).
        let content = ControlMetrics::content_below_top_band(g, dimensions::WEB_URL_BAR_HEIGHT);
        if content.height > 0 && !self.html_blocks.is_empty() {
            let (page_font, heading_font) = self.resolved_page_fonts();
            let line_h = ctx.measure_text("M", &page_font).height.max(1) as i32 + 2;
            let text_width = content.width.saturating_sub(24);
            // Wrapping the whole page every frame re-measured every block (MW-011). The layout is
            // keyed by the document revision and the three inputs that change a line break: the
            // content width, the zoom factor and the measured line height. A frame whose page has
            // not changed reuses the ranges and only paints them.
            let layout_stale = match &self.page_layout {
                Some(cache) => {
                    cache.revision != self.html_revision
                        || cache.width != text_width
                        || cache.zoom_bits != self.zoom_factor.to_bits()
                        || cache.line_height != line_h as u32
                }
                None => true,
            };
            if layout_stale {
                let mut lines = Vec::with_capacity(self.html_blocks.len());
                for block in &self.html_blocks {
                    if block.kind == HtmlBlockKind::Image {
                        lines.push(Vec::new());
                        continue;
                    }
                    let font = if block.kind == HtmlBlockKind::Heading {
                        &heading_font
                    } else {
                        &page_font
                    };
                    let ranges = rust_widgets::widget::text_utils::wrap_to_width(
                        &block.text,
                        text_width,
                        &mut |text: &str| ctx.measure_text(text, font).width,
                    );
                    lines.push(ranges.into_iter().map(|range| (range.start, range.end)).collect());
                }
                self.page_layout = Some(PageLayoutCache {
                    revision: self.html_revision,
                    width: text_width,
                    zoom_bits: self.zoom_factor.to_bits(),
                    line_height: line_h as u32,
                    lines,
                });
            }
            let layout = self.page_layout.as_ref().expect("the layout was filled above");
            // Measure the whole document before painting so the offset is clamped against the
            // height this frame actually draws. Deriving the height from the paint cursor left
            // the setter and the scrollbar using different maxima, so a wheel notch could
            // scroll past the end into blank space.
            let total_height = self
                .html_blocks
                .iter()
                .zip(layout.lines.iter())
                .map(|(block, ranges)| {
                    if block.kind == HtmlBlockKind::Image {
                        line_h * 3 + 6
                    } else {
                        ranges.len() as i32 * line_h + 6
                    }
                })
                .sum::<i32>()
                + 12;
            self.page_content_height = total_height.max(0);
            let max_scroll = self.max_scroll_offset();
            if self.scroll_offset > max_scroll {
                // A zoom change or shorter document can leave the offset past the end; clamp it
                // before painting so the frame the scrollbar describes is the frame shown.
                self.scroll_offset = max_scroll;
            }
            let mut y = content.y + 6 - self.scroll_offset;
            ctx.push_clip(content.x, content.y, content.width, content.height);
            for (block, ranges) in self.html_blocks.iter().zip(layout.lines.iter()) {
                if block.kind == HtmlBlockKind::Image {
                    let image_rect =
                        Rect::new(content.x + 8, y, text_width.min(180), (line_h * 3) as u32);
                    ctx.fill_rect(image_rect, secondary.with_alpha(40));
                    ctx.draw_rect_stroke(image_rect, secondary.with_alpha(120), 1);
                    ctx.draw_text_fitted_ellipsis(
                        image_rect,
                        &block.text,
                        &page_font,
                        ink.blend(&page, 0.45),
                        HorizontalAlignment::Center,
                    );
                    y += line_h * 3 + 6;
                    continue;
                }
                let font =
                    if block.kind == HtmlBlockKind::Heading { &heading_font } else { &page_font };
                let color = match block.kind {
                    HtmlBlockKind::Link => accent,
                    HtmlBlockKind::Heading => ink,
                    _ => ink.blend(&page, 0.25),
                };
                for (start, end) in ranges {
                    if y + line_h >= content.y && y < content.y + content.height as i32 {
                        if let Some(text) = block.text.get(*start..*end) {
                            ctx.draw_text_fitted_ellipsis(
                                Rect::new(content.x + 8, y, text_width, line_h as u32),
                                text,
                                font,
                                color,
                                HorizontalAlignment::Left,
                            );
                        }
                    }
                    y += line_h;
                }
                y += 6;
            }
            ctx.pop_clip();

            // Vertical scrollbar, drawn only when the page overflows.
            if max_scroll > 0 {
                let track = Rect::new(content.right() - 8, content.y, 8, content.height);
                ctx.fill_rect(track, secondary.with_alpha(50));
                let visible = content.height as i64;
                let total = self.page_content_height.max(1) as i64;
                let thumb_h = ((visible * visible / total) as u32).max(24).min(content.height);
                let travel = content.height.saturating_sub(thumb_h) as i32;
                let thumb_y = content.y
                    + (travel as i64 * self.scroll_offset as i64 / max_scroll.max(1) as i64) as i32;
                ctx.fill_rounded_rect(
                    Rect::new(track.x + 1, thumb_y, 6, thumb_h),
                    3,
                    secondary.with_alpha(160),
                );
            }

            // Zoom controls in the content's trailing bottom corner.
            let button = 18u32;
            let button_y = content.y + content.height as i32 - button as i32 - 6;
            let zoom_out =
                Rect::new(content.right() - 2 * button as i32 - 8, button_y, button, button);
            let zoom_in = Rect::new(content.right() - button as i32 - 4, button_y, button, button);
            self.zoom_out_rect = Some(zoom_out);
            self.zoom_in_rect = Some(zoom_in);
            for (rect, plus) in [(zoom_out, false), (zoom_in, true)] {
                ctx.fill_rounded_rect(rect, 4, page.blend(&ink, 0.18));
                let center = rect.center();
                ctx.draw_line(
                    Point::new(center.x - 4, center.y),
                    Point::new(center.x + 4, center.y),
                    ink,
                );
                if plus {
                    ctx.draw_line(
                        Point::new(center.x, center.y - 4),
                        Point::new(center.x, center.y + 4),
                        ink,
                    );
                }
            }

            // Download progress, along the page's bottom edge.
            if self.download_state == WebEngineDownloadState::InProgress {
                if let Some(total) = self.download_total.filter(|total| *total > 0) {
                    let fraction = (self.download_received as f32 / total as f32).clamp(0.0, 1.0);
                    let bar = Rect::new(content.x, content.bottom() - 4, content.width, 4);
                    ctx.fill_rect(bar, secondary.with_alpha(60));
                    let filled = (content.width as f32 * fraction) as u32;
                    if filled > 0 {
                        ctx.fill_rect(Rect::new(bar.x, bar.y, filled, bar.height), accent);
                    }
                }
            }
        } else {
            // No document (or no room to paint one): the measured height and the zoom
            // controls' hit rectangles belong to the previous document. Clearing them keeps a
            // click from landing on a control this frame did not paint.
            self.page_content_height = 0;
            self.zoom_out_rect = None;
            self.zoom_in_rect = None;
            if self.scroll_offset != 0 {
                self.scroll_offset = 0;
            }
        }

        // ── Find highlight ──
        //
        // There is no DOM layout, so the match has no painted glyph box to outline. The band is
        // placed at the match's *proportional* position in the source instead: it moves as
        // find-next advances and is honest about being an indicator of where in the document the
        // match sits, rather than pretending to be a text selection.
        if let Some((start, _)) = self.current_match_range() {
            let content = ControlMetrics::content_below_top_band(g, dimensions::WEB_URL_BAR_HEIGHT);
            if content.height > 0 && !self.html_content.is_empty() {
                let line_h = ctx.measure_text("M", ui_font).height.max(1);
                let fraction = (start as f32 / self.html_content.len() as f32).clamp(0.0, 1.0);
                let travel = content.height.saturating_sub(line_h);
                let top = content.y + (travel as f32 * fraction) as i32;
                let highlight = Rect::new(
                    content.x + 2,
                    top,
                    content.width.saturating_sub(4).clamp(8, 160),
                    line_h,
                );
                ctx.fill_rect(highlight, accent.with_alpha(90));
            }
        }
        // Tab focus must be visible on the view as on every other control (W5-38).
        self.base.draw_focus_ring(ctx, g, 0);
        crate::veil_if_disabled(&self.base, ctx);
    }
    fn uses_custom_drawing(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::core::Rect;
    use rust_widgets::widget::WidgetKind;
    use std::sync::{Arc, Mutex};

    #[test]
    fn web_engine_view_draw_produces_svg() {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
        let svg = rust_widgets::widget::svg::render_to_svg(&mut wv);
        assert!(svg.starts_with("<svg"));
    }

    /// Clearing the query drops the painted highlight, so the view is owed a repaint.
    ///
    /// The empty-needle branch returned before the redraw at the end of the method, leaving the
    /// previous match highlighted on screen after a host cleared the find bar.
    #[test]
    fn clearing_the_find_query_repaints_the_view() {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
        wv.load_html("<p>hello hello</p>");
        assert_eq!(wv.find_text("hello", false, false), (2, 3), "the offset is a byte index");

        let redraws = Arc::new(Mutex::new(0usize));
        let sink = redraws.clone();
        wv.base.redraw_requested.connect(move || {
            if let Ok(mut count) = sink.lock() {
                *count += 1;
            }
        });

        assert_eq!(wv.find_text("", false, false), (0, 0));
        assert_eq!(*redraws.lock().expect("redraw lock poisoned"), 1, "the clear owes a repaint");
    }

    #[test]
    fn web_engine_view_url_and_title() {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
        assert!(wv.url().is_empty());
        assert!(wv.title().is_empty());
        wv.set_url("https://example.com".to_string());
        assert_eq!(wv.url(), "https://example.com");
    }

    /// A private session records no history, so it also leaves no back entry behind.
    #[test]
    fn private_browsing_records_no_history() {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
        wv.set_url("https://seen.example/".to_string());
        assert_eq!(wv.history().len(), 1, "an ordinary visit is recorded");

        wv.set_private_browsing(true);
        wv.set_url("https://private.example/".to_string());
        assert_eq!(wv.history().len(), 1, "the private visit is not recorded");
        assert_eq!(wv.url(), "https://private.example/");
        assert!(!wv.can_go_back(), "and the earlier page is not reachable back");
    }

    #[test]
    fn web_engine_set_url_starts_then_finishes_on_timer() {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
        let started = Arc::new(Mutex::new(0usize));
        let finished = Arc::new(Mutex::new(0usize));

        let started_sink = started.clone();
        wv.loading_started.connect(move |_| {
            if let Ok(mut count) = started_sink.lock() {
                *count += 1;
            }
        });

        let finished_sink = finished.clone();
        wv.loading_finished.connect(move |_| {
            if let Ok(mut count) = finished_sink.lock() {
                *count += 1;
            }
        });

        wv.set_url("https://example.com".to_string());
        assert!(wv.is_loading());
        assert_eq!(*started.lock().expect("started lock poisoned"), 1);
        assert_eq!(*finished.lock().expect("finished lock poisoned"), 0);

        wv.handle_event(&Event::timer(WebEngineView::load_timer_id()));
        assert!(!wv.is_loading());
        assert_eq!(*finished.lock().expect("finished lock poisoned"), 1);
    }

    #[test]
    fn web_engine_stop_finishes_pending_load() {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
        wv.set_url("https://rust-lang.org".to_string());
        assert!(wv.is_loading());

        wv.stop();
        assert!(!wv.is_loading());
    }

    /// Script evaluation must be refused while the flag is off.
    ///
    /// The defect this pins: `set_javascript_enabled(false)` stored a flag that
    /// `evaluate_javascript` never read, so a host that turned scripting off still
    /// executed whatever script it was handed — a security setting that silently did
    /// nothing. The assertion is on the refusal, which holds with or without the
    /// `js-engine` feature, so the test is meaningful in every build.
    #[test]
    fn evaluate_javascript_is_refused_while_disabled() {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
        assert!(wv.is_javascript_enabled(), "scripting is on by default");

        wv.set_javascript_enabled(false);
        let error =
            wv.evaluate_javascript("1 + 1").expect_err("a disabled view must not evaluate script");
        assert!(error.contains("disabled"), "the refusal must say why, got: {error:?}");

        // Re-enabling restores evaluation. With `js-engine` on it actually returns a
        // result; without it the failure must be the missing-feature one, never the
        // policy check — hence the two branches rather than an assumption.
        wv.set_javascript_enabled(true);
        match wv.evaluate_javascript("1 + 1") {
            Ok(value) => assert_eq!(value, "2", "the script must actually run once enabled"),
            Err(error) => assert!(
                error.contains("js-engine"),
                "without the feature the failure must name it, got: {error:?}"
            ),
        }
    }

    /// The engine must not even be created while scripting is disabled.
    ///
    /// `evaluate_javascript` returns before `get_or_insert_with`, so a disabled view
    /// never allocates an engine. Checked through behaviour rather than by reaching
    /// into the field: with the flag off, a script that would trap the engine is
    /// still refused by policy.
    #[test]
    fn a_disabled_view_refuses_script_before_looking_at_it() {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
        wv.set_javascript_enabled(false);

        // Malformed script: if the policy check were reached *after* evaluation, the
        // error would be a parse error instead of the policy refusal.
        let error = wv.evaluate_javascript("this is not valid javascript(((").expect_err("refused");
        assert!(error.contains("disabled"), "the policy check must run first, got: {error:?}");
    }

    /// `reload()` must go through the normal load lifecycle, not wedge the widget.
    ///
    /// It marks a load pending, so `is_loading()` is true until the load timer (or
    /// `stop`) completes it — the same contract `set_url` follows. The doc previously
    /// implied the load was never finished, which read as a stuck state.
    #[test]
    fn reload_runs_the_normal_load_lifecycle() {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));

        // Nothing to reload before a URL exists.
        wv.reload();
        assert!(!wv.is_loading(), "reload with no URL is a no-op");

        wv.set_url("https://example.com/".to_string());
        wv.handle_event(&Event::timer(WebEngineView::load_timer_id()));
        assert!(!wv.is_loading());

        wv.reload();
        assert!(wv.is_loading(), "reload starts a load again");
        wv.handle_event(&Event::timer(WebEngineView::load_timer_id()));
        assert!(!wv.is_loading(), "the load timer completes a reloaded page");
    }

    #[test]
    fn web_engine_wrappers_delegate_widget_draw_and_event_handler() {
        // Holds the crate-wide theme guard: this test renders, and a concurrent
        // test that switches the appearance would otherwise change a later frame.
        let _theme_guard = rust_widgets::style::theme_test_guard();
        fn assert_wrapper_behaves(mut wrapper: impl Widget + Draw) {
            assert_eq!(wrapper.base().kind(), WidgetKind::WebEngineView);
            let svg = rust_widgets::widget::svg::render_to_svg(&mut wrapper);
            assert!(svg.starts_with("<svg"));
            wrapper.handle_event(&Event::timer(WebEngineView::load_timer_id()));
        }

        let geometry = Rect::new(0, 0, 240, 140);
        assert_wrapper_behaves(WebEnginePage::new(geometry));
        assert_wrapper_behaves(WebEngine::new(geometry));
        assert_wrapper_behaves(WebEngineSettings::new(geometry));
        assert_wrapper_behaves(WebEngineDownloadItem::new(geometry));
        assert_wrapper_behaves(WebEngineCookieStore::new(geometry));
        assert_wrapper_behaves(WebEngineWebChannel::new(geometry));
        assert_wrapper_behaves(WebEngineFindTextResult::new(geometry));
        assert_wrapper_behaves(WebEngineNotification::new(geometry));
        assert_wrapper_behaves(WebEngineScriptDialog::new(geometry));
        assert_wrapper_behaves(WebEngineContextMenuRequest::new(geometry));
    }

    #[test]
    fn web_engine_wrappers_forward_timer_completion() {
        let mut wrapper = WebEnginePage::new(Rect::new(0, 0, 320, 200));
        wrapper.inner_mut().set_url("https://example.com/path".to_string());
        assert!(wrapper.inner().is_loading());

        wrapper.handle_event(&Event::timer(WebEngineView::load_timer_id()));
        assert!(!wrapper.inner().is_loading());
    }

    /// `find_text` counts matches in the HTML source the host loaded.
    #[test]
    fn find_text_counts_matches_in_the_loaded_html() {
        let mut result = WebEngineFindTextResult::new(Rect::new(0, 0, 300, 200));
        result.inner_mut().load_html("<p>Rust rust</p>");

        let (insensitive_count, first) = result.find_text("rust", false, false);
        assert_eq!(insensitive_count, 2, "case-insensitive matching finds both spellings");

        let (sensitive_count, _) = result.find_text("rust", true, false);
        assert_eq!(sensitive_count, 1, "case-sensitive matching finds only the lowercase one");

        let (_, last) = result.find_text("rust", false, true);
        assert!(last > first, "backwards selects the last match's offset");

        assert_eq!(result.find_text("missing", false, false), (0, 0));
        assert_eq!(result.find_text("", false, false), (0, 0), "an empty needle matches nothing");
    }

    /// Private browsing refuses every cookie, so the store stays empty.
    #[test]
    fn private_browsing_refuses_to_store_cookies() {
        let mut store = WebEngineCookieStore::new(Rect::new(0, 0, 300, 200));
        store.inner_mut().set_private_browsing(true);

        assert!(!store.set_cookie("session", "abc", "example.com"));
        assert!(store.cookies().is_empty(), "private browsing must not persist a cookie");
        assert!(store.get_cookie("session").is_none());
    }

    /// The cookie store really stores, replaces and clears entries.
    #[test]
    fn cookies_round_trip_and_clear() {
        let mut store = WebEngineCookieStore::new(Rect::new(0, 0, 300, 200));
        assert!(store.set_cookie("session", "abc", "example.com"));

        let cookie = store.get_cookie("session").expect("the cookie was stored");
        assert_eq!(cookie.name, "session");
        assert_eq!(cookie.value, "abc");
        assert_eq!(cookie.domain, "example.com");
        assert_eq!(cookie.path, "/", "the convenience setter stores a root-path session cookie");

        assert!(store.set_cookie("session", "def", "example.com"));
        assert_eq!(store.cookies().len(), 1, "the same name and domain replaces the value");
        assert_eq!(store.get_cookie("session").expect("still stored").value, "def");

        store.clear_cookies();
        assert!(store.cookies().is_empty());
    }

    /// A full cookie survives a JSON round trip, and persistence is opt-in.
    #[test]
    fn cookies_persist_only_when_enabled_and_keep_every_field() {
        let mut store = WebEngineCookieStore::new(Rect::new(0, 0, 300, 200));
        let mut cookie = Cookie::new("token", "abc", "example.com");
        cookie.path = "/app".to_string();
        // A future instant: the store refuses an already-expired cookie (MX-X02), and the fixed
        // 2023 timestamp this test used had since become past.
        cookie.expires_ms = Some(4_102_444_800_000);
        cookie.secure = true;
        cookie.http_only = true;
        cookie.same_site = CookieSameSite::Strict;
        assert!(store.set_cookie_entry(&cookie));
        assert_eq!(store.persist_cookies(), "", "persistence must be opt-in");

        store.inner_mut().set_cookie_persistence_enabled(true);
        let json = store.persist_cookies();
        let mut restored = WebEngineCookieStore::new(Rect::new(0, 0, 300, 200));
        restored.inner_mut().set_cookie_persistence_enabled(true);
        restored.load_cookies(&json).expect("the persisted jar must load");
        assert_eq!(restored.cookies(), &[cookie]);
    }

    /// Find-next/previous walk the stored matches, and the highlight range follows.
    #[test]
    fn find_navigation_reports_one_based_progress_and_a_match_range() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.load_html("<p>Rust rust rust</p>");
        assert_eq!(view.find_text("rust", false, false), (3, 3));
        assert_eq!(view.find_progress(), (1, 3));
        assert_eq!(view.find_next(), Some((1, 3)));
        assert_eq!(view.find_progress(), (2, 3));
        assert_eq!(view.find_previous(), Some((0, 3)));
        assert_eq!(view.find_previous(), Some((2, 3)), "previous wraps to the last match");
        let (start, end) = view.current_match_range().expect("a match is selected");
        assert_eq!(end - start, 4);
        view.clear_find();
        assert_eq!(view.find_progress(), (0, 0));
        assert!(view.current_match_range().is_none());
    }

    /// The async evaluation variant queued a script and announced the result on tick.
    #[test]
    fn deferred_javascript_reports_its_result() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        let s = seen.clone();
        view.js_evaluated.connect(move |value: std::sync::Arc<(bool, String)>| {
            *s.lock().unwrap() = Some((*value).clone());
        });
        view.evaluate_javascript_async("1 + 1");
        assert!(view.has_pending_javascript());
        assert!(view.tick(16), "draining a queued script is a frame-worthy event");
        assert!(!view.has_pending_javascript());
        let (ok, payload) = seen.lock().unwrap().clone().expect("a result was announced");
        #[cfg(feature = "js-engine")]
        assert!(ok && payload == "2", "a real engine returns the value: {payload}");
        #[cfg(not(feature = "js-engine"))]
        assert!(!ok, "without an engine the honest answer is an error, got {payload:?}");
    }

    /// History entries restore a title, and the crash/hover signals resolve.
    #[test]
    fn history_titles_links_crashes_and_user_agent_are_reported() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        let titles = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let t = titles.clone();
        view.title_changed.connect(move |value: std::sync::Arc<String>| {
            t.lock().unwrap().push((*value).clone());
        });
        view.set_url("https://example.com/a".to_string());
        view.set_title("A".to_string());
        view.set_url("https://example.com/b".to_string());
        view.set_title("B".to_string());
        view.go_back();
        assert_eq!(view.title(), "A", "back restores the title, not just the URL");
        assert!(titles.lock().unwrap().iter().any(|title| title == "A"));
        assert_eq!(view.history_entries()[1].title, "B");

        let hovered = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let h = hovered.clone();
        view.link_hovered.connect(move |value: std::sync::Arc<String>| {
            *h.lock().unwrap() = (*value).clone();
        });
        view.report_link_hover("https://example.com/link");
        assert_eq!(*hovered.lock().unwrap(), "https://example.com/link");
        view.report_link_hover("");
        assert_eq!(*hovered.lock().unwrap(), "", "leaving a link reports an empty target");

        let crashed = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let c = crashed.clone();
        view.render_process_crashed.connect(move |value: std::sync::Arc<String>| {
            *c.lock().unwrap() = (*value).clone();
        });
        view.report_render_process_crash("SIGSEGV");
        assert_eq!(*crashed.lock().unwrap(), "SIGSEGV");
        for name in ["link_hovered", "render_process_crashed", "js_evaluated"] {
            assert!(view.event_signal_dyn(name).is_some(), "{name} must resolve");
        }

        assert_eq!(view.user_agent(), DEFAULT_USER_AGENT);
        view.set_user_agent("custom/1.0");
        assert_eq!(view.user_agent(), "custom/1.0");
        view.set_user_agent("");
        assert_eq!(view.user_agent(), DEFAULT_USER_AGENT, "empty restores the default");
    }

    /// The settings facade forwards the view's real feature flags.
    #[test]
    fn settings_forward_the_views_feature_flags() {
        let mut settings = WebEngineSettings::new(Rect::new(0, 0, 300, 200));
        assert!(settings.is_javascript_enabled(), "scripting is on by default");

        settings.set_javascript_enabled(false);
        assert!(!settings.is_javascript_enabled());
        assert!(!settings.inner().is_javascript_enabled(), "the flag lives on the wrapped view");

        settings.set_plugins_enabled(true);
        assert!(settings.is_plugins_enabled());
        settings.set_private_browsing(true);
        assert!(settings.is_private_browsing());
    }

    /// Download progress is host-reported and drives a real state machine.
    #[test]
    fn download_item_tracks_host_reported_progress() {
        let mut item = WebEngineDownloadItem::new(Rect::new(0, 0, 300, 200));
        assert_eq!(item.state(), WebEngineDownloadState::Idle);

        item.inner_mut().request_download("https://example.com/file.zip");
        assert_eq!(item.state(), WebEngineDownloadState::Requested);

        item.report_progress(40, Some(100));
        assert_eq!(item.progress(), (40, Some(100)));
        assert_eq!(item.state(), WebEngineDownloadState::InProgress);

        item.report_progress(100, Some(100));
        assert_eq!(item.state(), WebEngineDownloadState::Completed);
    }

    /// Every semantic-free wrapper must declare that it is only a facade.
    #[test]
    fn placeholder_facades_declare_no_independent_semantics() {
        let source = include_str!("web_engine.rs").to_ascii_lowercase();
        let declaration =
            "placeholder facade: forwards webengineview only, no independent semantics";
        for name in [
            "WebEnginePage",
            "WebEngineWebChannel",
            "WebEngineNotification",
            "WebEngineScriptDialog",
            "WebEngineContextMenuRequest",
        ] {
            let marker = format!("pub struct {name}(").to_ascii_lowercase();
            let start =
                source.find(&marker).unwrap_or_else(|| panic!("{name} must still be defined"));
            let doc = &source[start.saturating_sub(400)..start];
            assert!(
                doc.contains(declaration),
                "{name} must document that it is a placeholder facade, got:\n{doc}"
            );
        }
    }

    /// Whole-word matching excludes substrings and the option survives both find entry points
    /// (MW-013).
    #[test]
    fn whole_word_find_excludes_substrings_and_toggles_the_active_query() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.load_html("<p>cat category cat</p>");
        assert_eq!(view.find_text("cat", false, false), (3, 3));
        let (count, selected) = view.find_text_with_options("cat", false, true, false);
        assert_eq!((count, selected), (2, 3));
        // Setting the option re-runs the active query and the simple entry point honours it.
        view.set_find_whole_word(true);
        assert_eq!(view.find_text("cat", false, false), (2, 3));
        view.set_find_whole_word(false);
        assert_eq!(view.find_text("cat", false, false), (3, 3));
        // A query that is not composed of word characters has no whole-word form.
        assert_eq!(view.find_text_with_options(" ", false, true, false), (0, 0));
    }

    /// The address bar accepts an edit and navigates on Enter (MW-012).
    #[test]
    fn the_url_bar_is_editable_and_commits_on_enter() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.load_html("<p>page</p>");
        let _ = rust_widgets::widget::svg::render_to_svg(&mut view);
        let bar = view.url_bar_rect.expect("the bar was painted");
        view.handle_event(&Event::MousePress { pos: bar.center(), button: 1, modifiers: 0 });
        assert!(view.is_editing_url());
        assert_eq!(view.url_edit_text(), Some("data:text/html"));

        // Editing keys replace the buffer; Escape abandons it.
        view.handle_event(&Event::KeyPress { key: 8, modifiers: 0 });
        view.handle_event(&Event::TextInput { text: "/next".to_string() });
        assert_eq!(view.url_edit_text(), Some("data:text/htm/next"));
        view.handle_event(&Event::KeyPress { key: 27, modifiers: 0 });
        assert!(!view.is_editing_url());
        assert_eq!(view.url(), "data:text/html");

        // A committed address navigates.
        view.begin_url_edit();
        view.set_url_edit_text("https://example.com/next");
        assert!(view.commit_url_edit());
        assert!(!view.is_editing_url());
        assert_eq!(view.url(), "https://example.com/next");
    }

    /// A tap on the address bar opens the editor, matching a mouse press.
    #[cfg(feature = "touch")]
    #[test]
    fn a_tap_on_the_url_bar_begins_editing() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.load_html("<p>page</p>");
        let _ = rust_widgets::widget::svg::render_to_svg(&mut view);
        let bar = view.url_bar_rect.expect("the bar was painted");
        view.handle_event(&Event::Tap { pos: bar.center() });
        assert!(view.is_editing_url());
        assert_eq!(view.url_edit_text(), Some("data:text/html"));
    }

    /// Text accumulated before an opening anchor is not part of the link.
    ///
    /// The parser only flushed the buffer at a block boundary, so `<p>See <a>here</a></p>`
    /// produced one link block reading "See here" and painted the prose in the link colour.
    #[test]
    fn text_before_a_link_stays_plain_text() {
        let blocks = parse_html_blocks("<p>See <a href=\"/x\">here</a> now</p>");
        let rendered: Vec<(&str, HtmlBlockKind)> =
            blocks.iter().map(|block| (block.text.as_str(), block.kind)).collect();
        assert_eq!(
            rendered,
            [
                ("See", HtmlBlockKind::Text),
                ("here", HtmlBlockKind::Link),
                ("now", HtmlBlockKind::Text),
            ]
        );
    }

    /// Scrolling is bounded by the page height and the visible page area, not by the bar height.
    ///
    /// `set_scroll_offset` subtracted the URL-bar height from the document height and compared
    /// that with the scroll offset, while `draw` subtracted the whole viewport. The setter
    /// therefore accepted offsets the page did not have, scrolling a short document into blank
    /// space.
    #[test]
    fn scrolling_is_clamped_to_the_measured_page_height() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.load_html("<p>short</p>");
        let _ = rust_widgets::widget::svg::render_to_svg(&mut view);
        view.set_scroll_offset(10_000);
        assert_eq!(view.scroll_offset(), 0, "a page that fits must not scroll at all");

        let tall: String = (0..100).map(|index| format!("<p>line {index}</p>")).collect();
        view.load_html(&tall);
        let _ = rust_widgets::widget::svg::render_to_svg(&mut view);
        let viewport = 200 - rust_widgets::widget::metrics::dimensions::WEB_URL_BAR_HEIGHT as i32;
        let max = view.page_content_height - viewport;
        assert!(max > 0, "the tall document overflows the viewport");
        view.set_scroll_offset(10_000);
        assert_eq!(
            view.scroll_offset(),
            max,
            "the offset stops where the measured page ends, not at the bar height"
        );
    }

    /// An empty document leaves no zoom hit targets behind.
    ///
    /// The zoom rectangles were only assigned when a document had blocks, so loading an empty
    /// document afterwards kept the previous frame's rectangles and a click in that (now blank)
    /// corner still changed the zoom.
    #[test]
    fn an_empty_document_clears_the_zoom_controls() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.load_html("<p>content</p>");
        let _ = rust_widgets::widget::svg::render_to_svg(&mut view);
        let stale = view.zoom_in_rect.expect("a document paints the zoom controls");

        view.load_html("");
        let _ = rust_widgets::widget::svg::render_to_svg(&mut view);
        assert!(view.zoom_in_rect.is_none(), "no document paints no zoom control");

        view.handle_event(&Event::MousePress { pos: stale.center(), button: 1, modifiers: 0 });
        assert_eq!(view.zoom_factor(), 1.0, "the cleared target must not react");
    }

    /// Back restores the scroll position recorded against the entry.
    ///
    /// `set_history_scroll` documented that going back restores where the reader was, but
    /// `restore_history_entry` only copied the URL and title.
    #[test]
    fn back_restores_the_recorded_scroll_position() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.set_url("https://example.com/a".to_string());
        view.set_history_scroll(64.0);
        view.set_url("https://example.com/b".to_string());
        assert_eq!(view.scroll_offset(), 0);

        view.go_back();
        assert_eq!(view.scroll_offset(), 64, "the entry's scroll position is restored");
    }

    /// A synchronously loaded document records its own title in history.
    ///
    /// Both loaders assigned `title` directly, after the history entry had been pushed, so the
    /// entry kept the previous page's title and `go_back` would restore that stale value.
    #[test]
    fn synchronous_loads_record_their_own_history_title() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.load_html("<p>hello</p>");
        assert_eq!(
            view.history_entries().last().map(|entry| entry.title.as_str()),
            Some("HTML Content")
        );

        view.load_data(b"payload", "text/plain", "UTF-8", "data:text/plain");
        assert_eq!(
            view.history_entries().last().map(|entry| entry.title.as_str()),
            Some("Data Content")
        );
    }

    /// The wrapped page layout is reused until a document, width or zoom input changes (MW-011).
    #[test]
    fn the_page_layout_is_reused_until_a_layout_input_changes() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.load_html("<p>alpha beta gamma delta</p><p>second block</p>");
        let _ = rust_widgets::widget::svg::render_to_svg(&mut view);
        let layout = view.page_layout.as_ref().expect("the page was laid out");
        assert_eq!(layout.revision, view.html_revision);
        let lines = layout.lines.as_ptr();
        let _ = rust_widgets::widget::svg::render_to_svg(&mut view);
        assert_eq!(
            view.page_layout.as_ref().unwrap().lines.as_ptr(),
            lines,
            "a frame with an unchanged page must reuse its layout"
        );
        view.set_zoom_factor(2.0);
        let _ = rust_widgets::widget::svg::render_to_svg(&mut view);
        assert_eq!(
            view.page_layout.as_ref().unwrap().zoom_bits,
            2.0f32.to_bits(),
            "a zoom change re-lays the page"
        );
        view.load_html("<p>new</p>");
        assert!(view.page_layout.is_none(), "a new document invalidates the layout");
    }

    /// A new load announces the progress reset, not only the field's new value.
    ///
    /// Regression: `begin_loading` assigned `load_progress = 0` directly, so a host mirroring
    /// the percentage kept the previous page's 100% until the next host report.
    #[test]
    fn a_new_load_announces_the_progress_reset() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.set_url("https://example.com/a".to_string());
        view.report_load_progress(60);

        let seen = Arc::new(Mutex::new(Vec::<u32>::new()));
        let sink = Arc::clone(&seen);
        view.load_progress_changed.connect(move |value: Arc<u32>| {
            sink.lock().unwrap().push(*value);
        });
        view.set_url("https://example.com/b".to_string());
        assert_eq!(view.load_progress(), 0);
        assert_eq!(*seen.lock().unwrap(), vec![0], "the reset is a published change");
    }

    /// `navigation_state_changed` is an edge: an unchanged pair is not republished.
    #[test]
    fn navigation_state_is_published_only_on_a_change() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        let seen = Arc::new(Mutex::new(Vec::<(bool, bool)>::new()));
        let sink = Arc::clone(&seen);
        view.navigation_state_changed.connect(move |pair: Arc<(bool, bool)>| {
            sink.lock().unwrap().push(*pair);
        });

        view.set_url("https://example.com/a".to_string());
        assert!(seen.lock().unwrap().is_empty(), "the first page leaves both flags false");
        view.set_url("https://example.com/b".to_string());
        assert_eq!(*seen.lock().unwrap(), vec![(true, false)], "back becomes available");
        view.set_url("https://example.com/c".to_string());
        assert_eq!(seen.lock().unwrap().len(), 1, "an unchanged pair is not republished");

        view.go_back();
        assert_eq!(
            *seen.lock().unwrap(),
            vec![(true, false), (true, true)],
            "going back makes forward available"
        );
    }

    /// The download readout names the download's file, not the page's last segment.
    #[test]
    fn download_progress_names_the_downloads_file() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        view.set_url("https://example.com/docs/index.html".to_string());
        let seen = Arc::new(Mutex::new(Vec::<(String, f32)>::new()));
        let sink = Arc::clone(&seen);
        view.download_progress_changed.connect(move |pair: Arc<(String, f32)>| {
            sink.lock().unwrap().push(pair.as_ref().clone());
        });

        view.request_download("https://example.com/files/report.zip");
        view.report_download_progress(50, Some(100));
        assert_eq!(
            seen.lock().unwrap().first().map(|(name, _)| name.as_str()),
            Some("report.zip"),
            "the readout names the requested download"
        );
    }

    /// A replacement cookie sweeps expired residents like a new one does.
    #[test]
    fn replacing_a_cookie_prunes_expired_residents() {
        let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
        assert!(view.set_cookie("live", "1", "example.com"));
        let mut dead = Cookie::new("dead", "x", "example.com");
        dead.expires_ms = Some(0);
        view.cookies.push(dead);

        assert!(view.set_cookie("live", "2", "example.com"), "the second write replaces");
        assert!(
            view.cookies().iter().all(|cookie| cookie.name != "dead"),
            "the expired resident must not survive a replacement"
        );
    }
}

#[test]
fn web_engine_evaluate_javascript_is_real_when_feature_enabled() {
    // Holds the crate-wide theme guard: this test renders, and a concurrent
    // test that switches the appearance would otherwise change a later frame.
    let _theme_guard = rust_widgets::style::theme_test_guard();
    let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
    #[cfg(feature = "js-engine")]
    {
        // Real boa_engine evaluation: arithmetic and string results.
        assert_eq!(wv.evaluate_javascript("1 + 2 * 3").as_deref(), Ok("7"));
        assert_eq!(wv.evaluate_javascript("'a' + 'b'").as_deref(), Ok("ab"));
        // Syntax/runtime errors surface instead of a fake success value.
        assert!(wv.evaluate_javascript("this is not valid js {{").is_err());
    }
    #[cfg(not(feature = "js-engine"))]
    {
        // Honest failure instead of a placeholder "Result".
        assert!(wv.evaluate_javascript("1").is_err());
    }
}

#[test]
fn web_engine_load_html_retains_source() {
    let mut wv = WebEngineView::new(Rect::new(0, 0, 300, 200));
    wv.load_html("<html><body>Hello</body></html>");
    assert_eq!(wv.html_source(), "<html><body>Hello</body></html>");
    assert_eq!(wv.url(), "data:text/html");
}

/// An unloaded view emits no text element for its empty URL.
///
/// The defect this pins: `draw` passed the (empty) URL straight to `draw_text_fitted`, so
/// `web_engine_view.svg` carried `<text x="7" y="7" ...></text>` — a zero-content element
/// that a bounds reader still has to handle and that says nothing to a user. Empty text is
/// nothing to say, not something to draw.
#[test]
fn an_empty_url_paints_no_text_element() {
    let mut wv = WebEngineView::new(Rect::new(0, 0, 240, 120));
    assert!(wv.url().is_empty(), "a fresh view has no URL");
    let svg = rust_widgets::widget::svg::render_to_svg(&mut wv);
    assert!(
        !svg.contains("></text>"),
        "an empty URL must not emit an empty text element, got:\n{svg}"
    );
}

/// The URL bar is a fixed strip, whatever height the view has.
///
/// The defect this pins: the bar was a literal `28` tall while the view's own chrome spanned
/// the whole rectangle, so the strip and the size the control reports were two unrelated
/// numbers.
#[test]
fn the_url_bar_keeps_its_own_height() {
    use rust_widgets::widget::metrics::{dimensions, ControlMetrics};
    for height in [28u32, 60, 120, 400] {
        let mut wv = WebEngineView::new(Rect::new(0, 0, 240, height));
        let svg = rust_widgets::widget::svg::render_to_svg(&mut wv);
        let bar =
            ControlMetrics::top_band(Rect::new(0, 0, 240, height), dimensions::WEB_URL_BAR_HEIGHT);
        let fill = format!("x=\"0\" y=\"0\" width=\"240\" height=\"{}\"", bar.height);
        assert!(svg.contains(&fill), "at view height {height} the bar is {bar:?}:\n{svg}");
    }
}

/// Back and forward move through a real URL history rather than flipping two flags.
#[test]
fn back_and_forward_restore_the_previous_url() {
    let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
    view.set_url("https://example.com/a".to_string());
    view.set_url("https://example.com/b".to_string());
    assert!(view.can_go_back());
    view.go_back();
    assert_eq!(view.url(), "https://example.com/a");
    assert!(view.can_go_forward());
    view.go_forward();
    assert_eq!(view.url(), "https://example.com/b");
}

/// The load percentage is host-reported and announced on every change.
#[test]
fn reported_load_progress_is_clamped_and_announced() {
    let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let s = seen.clone();
    view.load_progress_changed.connect(move |value: std::sync::Arc<u32>| {
        s.store(*value, std::sync::atomic::Ordering::SeqCst);
    });
    view.report_load_progress(250);
    assert_eq!(view.load_progress(), 100);
    assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 100);
}

/// A channel payload reaches the host only through a registered channel.
#[test]
fn a_web_channel_echoes_only_registered_names() {
    let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
    assert!(!view.send_to_web_channel("bridge", "ping"));
    view.register_channel("bridge");
    assert!(view.send_to_web_channel("bridge", "ping"));
    assert_eq!(view.zoom_factor(), 1.0);
    view.set_zoom_factor(2.0);
    assert_eq!(view.zoom_factor(), 2.0);
}

/// The history list is bounded: the oldest entry is dropped once the cap is reached (MX-X01).
#[test]
fn history_drops_the_oldest_entry_past_the_cap() {
    let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
    for index in 0..=MAX_WEB_HISTORY_ENTRIES {
        view.set_url(format!("https://example.com/{index}"));
    }
    assert_eq!(view.history_entries().len(), MAX_WEB_HISTORY_ENTRIES);
    assert_eq!(
        view.history_entries()[0].url,
        "https://example.com/1",
        "the first navigation was dropped, not the newest"
    );
    assert_eq!(view.history_index(), MAX_WEB_HISTORY_ENTRIES - 1);
    assert_eq!(view.url(), format!("https://example.com/{MAX_WEB_HISTORY_ENTRIES}"));
    assert!(view.can_go_back());
    view.go_back();
    assert_eq!(view.url(), format!("https://example.com/{}", MAX_WEB_HISTORY_ENTRIES - 1));
}

/// An expired cookie is not stored, is not returned, and is not persisted (MX-X02).
#[test]
fn expired_cookies_are_refused_and_never_returned() {
    let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
    let mut expired = Cookie::new("stale", "x", "example.com");
    expired.expires_ms = Some(1);
    assert!(expired.is_expired());
    assert!(!view.set_cookie_entry(&expired), "an expired cookie is not stored");
    assert!(view.cookies().is_empty());
    assert!(view.get_cookie("stale").is_none());

    // Re-setting an identity with an expired value removes the live entry.
    assert!(view.set_cookie("stale", "live", "example.com"));
    assert!(view.get_cookie("stale").is_some());
    assert!(!view.set_cookie_entry(&expired));
    assert!(view.cookies().is_empty(), "the expired replacement deletes the live entry");

    // A session cookie (no expiry) is never considered expired.
    assert!(Cookie::new("session", "v", "example.com").expires_ms.is_none());
    assert!(!Cookie::new("session", "v", "example.com").is_expired());
}

/// The cookie jar is capped; replacement does not consume a slot (MX-X02).
#[test]
fn the_cookie_jar_is_capped_and_replacement_keeps_the_entry() {
    let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
    for index in 0..MAX_WEB_COOKIE_ENTRIES {
        assert!(view.set_cookie(format!("c{index}"), "v", "example.com"));
    }
    assert_eq!(view.cookies().len(), MAX_WEB_COOKIE_ENTRIES);
    assert!(view.cookies().iter().all(|cookie| !cookie.is_expired()));

    // Replacing an existing identity does not evict anything.
    assert!(view.set_cookie("c0", "updated", "example.com"));
    assert_eq!(view.cookies().len(), MAX_WEB_COOKIE_ENTRIES);
    assert_eq!(view.get_cookie("c0").map(|cookie| cookie.value.as_str()), Some("updated"));

    // A new identity at the cap evicts the oldest entry.
    assert!(view.set_cookie("newest", "v", "example.com"));
    assert_eq!(view.cookies().len(), MAX_WEB_COOKIE_ENTRIES);
    assert!(view.get_cookie("newest").is_some());
}

/// Restoring a persisted jar drops an entry whose expiry has already passed (MX-X02).
#[test]
fn loading_cookies_drops_expired_entries() {
    let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
    let json = r#"[
        {"name":"live","value":"a","domain":"example.com","path":"/"},
        {"name":"dead","value":"b","domain":"example.com","path":"/","expires_ms":1}
    ]"#;
    view.load_cookies(json).expect("the document is well formed");
    assert_eq!(view.cookies().len(), 1);
    assert_eq!(view.cookies()[0].name, "live");
    assert!(view.get_cookie("dead").is_none());
}

/// Ctrl+wheel zooms and leaves the page's scroll offset alone; a plain wheel still scrolls.
#[test]
fn ctrl_wheel_zooms_instead_of_scrolling() {
    let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
    let tall: String = (0..100).map(|index| format!("<p>line {index}</p>")).collect();
    view.load_html(&tall);
    let _ = rust_widgets::widget::svg::render_to_svg(&mut view);

    // Event bit 2 is Control (`Modifiers::CTRL`).
    view.handle_event(&Event::wheel(0, -1, 2));
    assert!((view.zoom_factor() - 1.1).abs() < 1e-4, "wheel up zooms in by one step");
    assert_eq!(view.scroll_offset(), 0, "a zoom gesture must not scroll the page");

    view.handle_event(&Event::wheel(0, -1, 0));
    assert!(view.scroll_offset() > 0, "a plain wheel still scrolls");

    view.handle_event(&Event::wheel(0, 1, 2));
    assert!((view.zoom_factor() - 1.0).abs() < 1e-4, "wheel down zooms back out");
}

/// Ctrl+= and Ctrl+- zoom the page while the address bar is not editing.
#[test]
fn keyboard_ctrl_equals_and_minus_zoom_the_page() {
    let mut view = WebEngineView::new(Rect::new(0, 0, 300, 200));
    view.handle_event(&Event::KeyPress { key: 187, modifiers: 2 });
    assert!((view.zoom_factor() - 1.1).abs() < 1e-4, "Ctrl+= zooms in");
    view.handle_event(&Event::KeyPress { key: 189, modifiers: 2 });
    assert!((view.zoom_factor() - 1.0).abs() < 1e-4, "Ctrl+- zooms out");
    view.handle_event(&Event::KeyPress { key: 187, modifiers: 0 });
    assert!((view.zoom_factor() - 1.0).abs() < 1e-4, "the zoom keys need Control");
}
