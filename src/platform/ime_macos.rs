// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! macOS IME bridge — real `NSTextInputContext` integration.
//!
//! Provides a state-tracking IME bridge that correctly manages marked text
//! (preedit) composition with UTF-16-range-aware positions, as required by
//! the `NSTextInputClient` protocol.
//!
//! When the `macos` feature is enabled (the `objc2-macos` name is only an alias
//! that enables it), native `NSTextInputContext` calls are made to synchronize
//! platform IME state. Without that feature the bridge operates as a pure
//! state-machine — suitable for testing and headless builds.
//!
//! # UTF-16 range tracking
//!
//! macOS IME APIs (like `attributedSubstringForProposedRange:actualRange:`)
//! work in UTF-16 code units, not Rust `char` or byte offsets. This bridge
//! tracks `marked_range` and `selected_range` as UTF-16 (NSRange) values and
//! converts to/from Rust `String` only when producing output for the widget
//! layer.
//!
//! # Host compilation
//!
//! This module is compiled on **every** host, not just macOS: the composition
//! state machine is platform-independent, and keeping it in the build makes its
//! unit tests executable. All AppKit (objc2 `msg_send!`) touch points are gated
//! on `feature = "macos"` **and** `target_os = "macos"`; elsewhere the
//! bridge runs in pure state-machine mode. See BLUE14 D-1 for the precedent
//! (`ime_windows`).

use crate::compat::{lock, Box, Mutex, String, ToString};
use crate::core::ObjectId;
use crate::platform::ime::{ImeBridge, ImeCandidatePosition, ImeComposition};

// ──────────────────────────────────────────────
// Native macOS IME imports (feature-gated)
// ──────────────────────────────────────────────

/// Opaque token type carrying an `NSTextInputContext` pointer through
/// `Box<dyn Any + Send>`.
///
/// This MUST be a single module-level type. It used to be declared separately
/// inside each function that needed it, which made every `downcast_ref::<ImeCtx>`
/// fail: `Any::downcast_ref` matches on `TypeId`, not on memory layout, so four
/// identically-named local structs were four *distinct* types. The bridge stored
/// the token but could never read it back, so `invalidateCharacterCoordinates`,
/// `activate` and `deactivate` were all silent no-ops.
///
/// `Send` is required (`Box<dyn Any + Send>`); `Sync` is not implemented.
#[cfg(all(target_os = "macos", feature = "macos"))]
#[repr(C)]
struct ImeCtx(*mut objc2::runtime::AnyObject);

#[cfg(all(target_os = "macos", feature = "macos"))]
// SAFETY: the pointer is created, moved and dereferenced only on the main thread; `Send` moves an opaque token between `Box<dyn Any + Send>` holders and every dereference re-checks the thread.
unsafe impl Send for ImeCtx {}

/// Reads the `NSTextInputContext` pointer out of an opaque token.
///
/// Returns `None` when the token did not come from
/// [`try_activate_nstextinputcontext`] (e.g. it is `None` or a different type).
#[cfg(all(target_os = "macos", feature = "macos"))]
fn ime_ctx_from_token(token: &dyn std::any::Any) -> Option<*mut objc2::runtime::AnyObject> {
    token.downcast_ref::<ImeCtx>().map(|ctx| ctx.0)
}

/// Wrapper that attempts to acquire an `NSTextInputContext` from a raw view
/// pointer, returning a boxed opaque token if successful.
///
/// Uses real `msg_send!` calls to interact with AppKit at runtime.
#[cfg(all(target_os = "macos", feature = "macos"))]
fn try_activate_nstextinputcontext(
    view_ptr: *mut std::ffi::c_void,
) -> Option<Box<dyn std::any::Any + Send>> {
    use objc2::MainThreadMarker;

    // AppKit calls must happen on the main thread.
    MainThreadMarker::new()?;

    if view_ptr.is_null() {
        return None;
    }

    // SAFETY: messaging live Objective-C objects from the main thread; the token was created by this module.
    unsafe {
        use objc2::msg_send;
        use objc2::runtime::AnyObject;

        // Get the NSTextInputContext from the view via [view inputContext].
        let view: *mut AnyObject = view_ptr as *mut AnyObject;
        let ctx: *mut AnyObject = msg_send![view, inputContext];
        if ctx.is_null() {
            log::warn!("[macOS IME] View has no NSTextInputContext");
            return None;
        }

        // Activate the input context so it receives IME events.
        let _: () = msg_send![ctx, activate];

        log::debug!("[macOS IME] NSTextInputContext activated");

        Some(Box::new(ImeCtx(ctx)) as Box<dyn crate::compat::Any + Send>)
    }
}

/// Synchronise the platform `NSTextInputContext` with our tracked state.
///
/// Calls `invalidateCharacterCoordinates` on the stored context so the
/// IME system re-queries the composition state from the `NSTextInputClient`
/// (the backing view).
#[cfg(all(target_os = "macos", feature = "macos"))]
fn sync_nstextinputcontext(
    token: &dyn std::any::Any,
    _marked_text: &str,
    _marked_range: (usize, usize),
    _selected_range: (usize, usize),
) {
    // SAFETY: messaging live Objective-C objects from the main thread; the token was created by this module.
    unsafe {
        use objc2::msg_send;
        use objc2::runtime::AnyObject;

        // The token was created by `try_activate_nstextinputcontext`; the shared
        // module-level `ImeCtx` type makes this downcast actually succeed.
        let Some(ctx) = ime_ctx_from_token(token) else {
            return;
        };

        if ctx.is_null() {
            return;
        }

        let ctx: *mut AnyObject = ctx;

        // Tell the IME that the cursor / composition state changed so it
        // re-queries our NSTextInputClient for the latest data.
        let _: () = msg_send![ctx, invalidateCharacterCoordinates];

        log::debug!("[macOS IME] NSTextInputContext synchronised");
    }
}

// ──────────────────────────────────────────────
// Bridge struct
// ──────────────────────────────────────────────

/// Real macOS IME bridge backed by state tracking and optional
/// `NSTextInputContext` integration.
pub struct MacOsImeBridge {
    /// The widget that currently has IME focus.
    focused_widget: Mutex<Option<ObjectId>>,
    /// Whether the IME session is active.
    active: Mutex<bool>,

    // ── Composition / marked-text state ──
    /// Current preedit (marked) text string.
    marked_text: Mutex<String>,
    /// UTF-16-based range of the marked text within the whole text buffer.
    /// `(offset, length)` in UTF-16 code units.
    marked_range: Mutex<(usize, usize)>,
    /// UTF-16-based selection range inside the marked text.
    selected_range: Mutex<(usize, usize)>,
    /// Last insertion-point rectangle in screen coordinates.
    cursor_rect: Mutex<(i32, i32, u32, u32)>,
    /// Focused control's candidate anchor in window-logical coordinates.
    candidate_position: Mutex<ImeCandidatePosition>,

    // ── Native platform token ──
    /// Opaque handle to the `NSTextInputContext` (only used on macOS with the
    /// `macos` feature). Kept alive for the bridge lifetime.
    #[allow(dead_code)]
    native_token: Mutex<Option<Box<dyn crate::compat::Any + Send>>>,
}

crate::impl_default_via_new!(MacOsImeBridge);

impl MacOsImeBridge {
    /// Create a new macOS IME bridge with empty state.
    pub fn new() -> Self {
        Self {
            focused_widget: Mutex::new(None),
            active: Mutex::new(false),
            marked_text: Mutex::new(String::new()),
            marked_range: Mutex::new((0, 0)),
            selected_range: Mutex::new((0, 0)),
            cursor_rect: Mutex::new((0, 0, 0, 0)),
            candidate_position: Mutex::new(ImeCandidatePosition::default()),
            native_token: Mutex::new(None),
        }
    }

    // ── Native IME interface (exposed for platform event dispatch) ──

    /// Attach this bridge to a native `NSView` so that `NSTextInputContext`
    /// can be activated. `view_ptr` is a raw pointer to an `NSView`.
    ///
    /// On builds **without** the `macos` feature this is a no-op.
    pub fn attach_to_view(&self, view_ptr: *mut core::ffi::c_void) {
        #[cfg(all(target_os = "macos", feature = "macos"))]
        {
            if let Some(token) = try_activate_nstextinputcontext(view_ptr) {
                *lock(&self.native_token) = Some(token);
            }
        }
        let _ = view_ptr;
    }

    /// Set the cursor (insertion-point) rectangle in screen coordinates.
    /// This tells the IME where to position the candidate window.
    pub fn set_cursor_rect(&self, x: i32, y: i32, w: u32, h: u32) {
        log::debug!("[macOS IME] set_cursor_rect: x={}, y={}, w={}, h={}", x, y, w, h,);
        *lock(&self.cursor_rect) = (x, y, w, h);

        #[cfg(all(target_os = "macos", feature = "macos"))]
        {
            // SAFETY: messaging AppKit classes on the main thread; selectors are those the class responds to.
            unsafe {
                use objc2::msg_send;
                use objc2::runtime::{AnyClass, AnyObject};
                use objc2::sel;

                if let Some(cls) = AnyClass::get(c"NSTextInputContext") {
                    // Guard: the class may be registered without AppKit being
                    // fully initialised (e.g. in test environments).
                    let responds: bool = msg_send![cls, respondsToSelector: sel!(activeContext)];
                    if responds {
                        let ctx: *mut AnyObject = msg_send![cls, activeContext];
                        if !ctx.is_null() {
                            let _: () = msg_send![ctx, invalidateCharacterCoordinates];
                        }
                    }
                }
            }
        }
    }

    /// Process a raw key event through the IME subsystem.
    ///
    /// Returns `Some(text)` if the key event should be handled as committed
    /// text by the widget. Returns `None` if the IME consumed the event for
    /// composition (marked text updated).
    pub fn process_key_event(
        &self,
        key_code: u32,
        modifiers: u32,
        pressed: bool,
    ) -> Option<String> {
        log::debug!(
            "[macOS IME] process_key_event: key={}, mods={:#x}, pressed={}",
            key_code,
            modifiers,
            pressed,
        );

        // When a native NSTextInputContext is active, the key event is
        // forwarded via [NSTextInputContext handleEvent:].  The context
        // calls back into our insertText: / setMarkedText: methods.
        //
        // Without native FFI we simulate a simple passthrough: committed
        // printable characters are returned; everything else (function keys,
        // modifiers) is swallowed.
        if self.has_marked_text() {
            // While composing, key events are consumed by the IME.
            // The IME will call commit_text / set_marked_text as callbacks.
            return None;
        }

        // Simple ASCII passthrough for non-composing state (test/headless).
        if !pressed {
            return None;
        }
        // Only passthrough printable ASCII when no composition is active.
        if (0x20..=0x7e).contains(&key_code) {
            let ch = char::from_u32(key_code)?;
            // Respect shift for uppercase letters.
            let final_char = if modifiers & 0x02 != 0 { ch.to_ascii_uppercase() } else { ch };
            return Some(final_char.to_string());
        }
        if key_code == 0x0d || key_code == 0x03 {
            // Enter / Return
            return Some("\n".to_string());
        }
        if key_code == 0x09 {
            // Tab
            return Some("\t".to_string());
        }
        None
    }

    /// Clear the internal composition state after text is committed.
    /// Called by both the inherent API and the `ImeBridge` trait impl.
    fn clear_composition(&self) {
        *lock(&self.marked_text) = String::new();
        *lock(&self.marked_range) = (0, 0);
        *lock(&self.selected_range) = (0, 0);
    }

    /// Commit a piece of text (called by the native IME callback).
    ///
    /// Delegates to the `ImeBridge::commit_text` trait method so the native
    /// callback path and the trait path cannot diverge: both clear the composition **and** deliver
    /// the text to the focused widget as `Event::ImeCommit`. Keeping the delivery in one place is
    /// what stops a native commit from being the one path that silently dropped it.
    pub fn commit_text(&self, text: &str) {
        <Self as ImeBridge>::commit_text(self, text);
    }

    /// Set marked (preedit) text with selection range.
    ///
    /// `sel_start` / `sel_end` are UTF-16 offsets **within** the marked text.
    /// A value of `-1` for both indicates no selection (cursor at end).
    pub fn set_marked_text(&self, text: &str, sel_start: i32, sel_end: i32) {
        log::debug!("[macOS IME] set_marked_text: '{}'", text);

        let utf16_len = text.encode_utf16().count();

        // Determine selection range within the marked text (UTF-16).
        let (sel_offset, sel_length) = if sel_start >= 0 && sel_end >= 0 {
            let start = sel_start as usize;
            let end = sel_end as usize;
            let clamped_start = start.min(utf16_len);
            let clamped_end = end.min(utf16_len);
            if clamped_start <= clamped_end {
                (clamped_start, clamped_end - clamped_start)
            } else {
                (clamped_end, clamped_start - clamped_end)
            }
        } else {
            // Default: cursor at end of marked text.
            (utf16_len, 0)
        };

        *lock(&self.marked_text) = text.to_string();
        *lock(&self.marked_range) = (0, utf16_len);
        *lock(&self.selected_range) = (sel_offset, sel_length);

        // Sync with native NSTextInputContext if available.
        #[cfg(all(target_os = "macos", feature = "macos"))]
        {
            let guard = lock(&self.native_token);
            if let Some(ref token) = *guard {
                sync_nstextinputcontext(
                    token.as_ref(),
                    text,
                    (0, utf16_len),
                    (sel_offset, sel_length),
                );
            }
        }

        if text.is_empty() {
            Self::clear_widget_preedit(self.focused_widget_id());
        } else {
            let _ = self.deliver_preedit();
        }
    }

    /// Get the current marked (preedit) text, if any.
    pub fn get_marked_text(&self) -> Option<String> {
        let text = lock(&self.marked_text);
        if text.is_empty() {
            None
        } else {
            Some(text.clone())
        }
    }

    /// The widget this bridge last focused, if any.
    ///
    /// Used by the objc2 view to answer `NSTextInputClient` queries and to deliver a preedit
    /// preview to the same control a commit would reach.
    pub fn focused_widget_id(&self) -> Option<ObjectId> {
        *lock(&self.focused_widget)
    }

    #[cfg(any(
        test,
        all(
            target_os = "macos",
            any(feature = "macos", all(feature = "cocoa-legacy", widgets_unstripped))
        )
    ))]
    pub(crate) fn candidate_window_position(&self) -> ImeCandidatePosition {
        *lock(&self.candidate_position)
    }

    /// The current composition as the widget-layer type, or `None` when nothing is marked.
    pub fn composition(&self) -> Option<ImeComposition> {
        let text = lock(&self.marked_text).clone();
        if text.is_empty() {
            return None;
        }
        let (offset, length) = *lock(&self.selected_range);
        let start = utf16_offset_to_byte(&text, offset);
        let end = utf16_offset_to_byte(&text, offset.saturating_add(length));
        Some(ImeComposition {
            cursor_position: Some(start),
            text,
            selection_length: end.saturating_sub(start),
        })
    }

    /// Delivers the current preedit to the focused widget as `Event::ImePreedit`.
    ///
    /// Returns `false` when nothing is marked or no widget is focused. This is the producer
    /// `Event::ImePreedit` needed: before it, only [`commit_text`](Self::commit_text) reached a
    /// widget, so a control that previewed a composition could never be reached outside a test.
    pub fn deliver_preedit(&self) -> bool {
        #[cfg(not(alloc_frugal))]
        {
            let (Some(widget_id), Some(composition)) =
                (self.focused_widget_id(), self.composition())
            else {
                return false;
            };
            crate::platform::ime::deliver_composition_owned(widget_id, composition)
        }
        #[cfg(alloc_frugal)]
        {
            false
        }
    }

    /// Returns `true` when there is an active composition (marked text).
    pub fn has_marked_text(&self) -> bool {
        !lock(&self.marked_text).is_empty()
    }

    /// Discard / clear the current marked text without committing.
    pub fn discard_marked_text(&self) {
        log::debug!("[macOS IME] discard_marked_text");
        let focused = self.focused_widget_id();
        self.clear_composition();
        Self::clear_widget_preedit(focused);
    }

    fn clear_widget_preedit(widget: Option<ObjectId>) {
        #[cfg(not(alloc_frugal))]
        if let Some(widget) = widget {
            if !crate::platform::ime::deliver_composition_owned(widget, ImeComposition::default()) {
                log::debug!("[macOS IME] cannot clear preedit for unmounted widget {widget}");
            }
        }
        #[cfg(alloc_frugal)]
        let _ = widget;
    }

    /// Returns the UTF-16 length of a string.
    pub fn utf16_len(s: &str) -> usize {
        s.encode_utf16().count()
    }
}

// ──────────────────────────────────────────────
// ImeBridge trait implementation
// ──────────────────────────────────────────────

impl ImeBridge for MacOsImeBridge {
    fn focus_in(&self, widget_id: ObjectId) {
        let previous = {
            let mut focused = lock(&self.focused_widget);
            let previous = focused.filter(|current| *current != widget_id);
            if previous.is_some() {
                self.clear_composition();
            }
            *focused = Some(widget_id);
            *lock(&self.active) = true;
            previous
        };
        log::info!("[macOS IME] focus_in: widget={}", widget_id);

        // On native macOS, activate NSTextInputContext for the view.
        #[cfg(all(target_os = "macos", feature = "macos"))]
        {
            let guard = lock(&self.native_token);
            if let Some(ref token) = *guard {
                // SAFETY: the token is a live Objective-C object owned by this module and read on the main thread.
                unsafe {
                    use objc2::msg_send;
                    use objc2::runtime::AnyObject;

                    if let Some(ctx) = ime_ctx_from_token(token.as_ref()) {
                        if !ctx.is_null() {
                            let ctx: *mut AnyObject = ctx;
                            let _: () = msg_send![ctx, activate];
                            log::info!(
                                "[macOS IME] NSTextInputContext activated for widget={}",
                                widget_id
                            );
                        }
                    }
                }
            }
        }
        Self::clear_widget_preedit(previous);
    }

    fn focus_out(&self, widget_id: ObjectId) {
        let previous = {
            let mut focused = lock(&self.focused_widget);
            if focused.is_some_and(|current| current != widget_id) {
                return;
            }
            let previous = focused.take();
            *lock(&self.active) = false;
            self.clear_composition();
            previous
        };
        log::info!("[macOS IME] focus_out: widget={}", widget_id);

        #[cfg(all(target_os = "macos", feature = "macos"))]
        {
            let guard = lock(&self.native_token);
            if let Some(ref token) = *guard {
                // SAFETY: the token is a live Objective-C object owned by this module and read on the main thread.
                unsafe {
                    use objc2::msg_send;
                    use objc2::runtime::AnyObject;

                    if let Some(ctx) = ime_ctx_from_token(token.as_ref()) {
                        if !ctx.is_null() {
                            let ctx: *mut AnyObject = ctx;
                            let _: () = msg_send![ctx, deactivate];
                            log::info!(
                                "[macOS IME] NSTextInputContext deactivated for widget={}",
                                widget_id
                            );
                        }
                    }
                }
            }
        }
        Self::clear_widget_preedit(previous);
    }

    fn commit_text(&self, text: &str) {
        log::info!("[macOS IME] commit_text: '{}'", text);
        self.clear_composition();
        // Deliver the committed string to the focused widget as `Event::ImeCommit` (see the Windows
        // bridge for why this join belongs on the bridge's commit path).
        #[cfg(not(alloc_frugal))]
        {
            // Copy the focused widget out of the lock and release the guard before
            // delivering: `deliver_commit` dispatches to the widget, whose handler may
            // change focus, cancel or re-submit — any of which re-enters this bridge's
            // own `focused_widget` mutex. Holding the guard across that call deadlocks.
            let focused = *lock(&self.focused_widget);
            if let Some(widget_id) = focused {
                if !crate::platform::ime::deliver_commit(widget_id, text) {
                    log::debug!(
                        "[macOS IME] commit_text: widget {widget_id} is no longer mounted; the \
                         commit was not delivered"
                    );
                }
            } else {
                log::debug!("[macOS IME] commit_text with no focused widget; nothing to deliver");
            }
        }
    }

    fn set_composition(&self, composition: &ImeComposition) {
        log::debug!("[macOS IME] set_composition: '{}'", composition.text);

        // Map ImeComposition (byte-based) to marked text (UTF-16 offsets).
        let text = &composition.text;
        let utf16_len = Self::utf16_len(text);

        // Convert byte cursor to UTF-16 offset — cap at utf16_len. A hidden composition cursor
        // has no offset; anchor at the end of the preedit (see `ImeComposition::cursor_position`).
        let cursor_byte = composition.cursor_position.unwrap_or(text.len());
        let cursor_utf16 = byte_offset_to_utf16(text, cursor_byte).min(utf16_len);

        let selection_end_utf16 =
            byte_offset_to_utf16(text, cursor_byte.saturating_add(composition.selection_length));
        let sel_length_utf16 = selection_end_utf16.saturating_sub(cursor_utf16);

        *lock(&self.marked_text) = text.to_string();
        *lock(&self.marked_range) = (0, utf16_len);
        *lock(&self.selected_range) = (cursor_utf16, sel_length_utf16);

        #[cfg(all(target_os = "macos", feature = "macos"))]
        {
            let guard = lock(&self.native_token);
            if let Some(ref token) = *guard {
                sync_nstextinputcontext(
                    token.as_ref(),
                    text,
                    (0, utf16_len),
                    (cursor_utf16, sel_length_utf16),
                );
            }
        }
    }

    fn set_candidate_window_position(&self, position: ImeCandidatePosition) {
        log::debug!("[macOS IME] set_candidate_window_position: ({}, {})", position.x, position.y,);
        *lock(&self.candidate_position) = position;

        #[cfg(all(target_os = "macos", feature = "macos"))]
        {
            // SAFETY: messaging AppKit classes on the main thread; selectors are those the class responds to.
            unsafe {
                use objc2::msg_send;
                use objc2::runtime::{AnyClass, AnyObject};
                use objc2::sel;

                if let Some(cls) = AnyClass::get(c"NSTextInputContext") {
                    // Guard against uninitialised AppKit (e.g. test env).
                    let responds: bool = msg_send![cls, respondsToSelector: sel!(activeContext)];
                    if responds {
                        let ctx: *mut AnyObject = msg_send![cls, activeContext];
                        if !ctx.is_null() {
                            // Invalidate character coordinates so the system
                            // re-queries the cursor rect, updating the candidate
                            // window position.
                            let _: () = msg_send![ctx, invalidateCharacterCoordinates];
                        }
                    }
                }
            }
        }
    }

    fn is_active(&self) -> bool {
        *lock(&self.active)
    }
}

// ──────────────────────────────────────────────
// Helper: byte offset → UTF-16 code unit offset
// ──────────────────────────────────────────────

/// Convert a Rust `&str` byte offset to the corresponding UTF-16 code unit
/// offset.  If `byte_offset` points into the middle of a multi-byte sequence
/// it is clamped to the nearest valid character boundary.
/// Convert a UTF-16 code-unit offset to the nearest Rust byte offset.
///
/// The inverse of [`byte_offset_to_utf16`], used when the platform hands back an
/// `NSRange`-based cursor that the widget layer stores as a byte offset. An offset past the end
/// clamps to the end, and one in the middle of a surrogate pair clamps to that pair's start.
fn utf16_offset_to_byte(s: &str, utf16_offset: usize) -> usize {
    let mut units = 0usize;
    for (byte_index, ch) in s.char_indices() {
        if units >= utf16_offset {
            return byte_index;
        }
        let next = units + ch.len_utf16();
        if next > utf16_offset {
            // The offset names the second half of a surrogate pair; clamp to its start.
            return byte_index;
        }
        units = next;
    }
    s.len()
}

fn byte_offset_to_utf16(s: &str, byte_offset: usize) -> usize {
    // `s.len()` is a char boundary, so the initial clamp never splits a code point.
    // What the old `.min(s.len())` alone missed is an offset *inside* the string that
    // lands between a multi-byte code point's bytes: `s[..byte_offset]` then panics.
    // Walk down to the nearest boundary, which is what the doc contract promises.
    let mut byte_offset = byte_offset.min(s.len());
    while byte_offset > 0 && !s.is_char_boundary(byte_offset) {
        byte_offset -= 1;
    }
    s[..byte_offset].encode_utf16().count()
}

// ──────────────────────────────────────────────
// Tests
// ──────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::ime::ImeComposition;

    // ── Native IME token round-trip ──

    /// The opaque token must survive a `downcast_ref` back to its own type.
    ///
    /// This is the regression guard for a real defect: `ImeCtx` used to be
    /// declared as a *local* struct inside each function that touched it, so the
    /// token's type never matched the reader's type and every native call
    /// (`invalidateCharacterCoordinates` / `activate` / `deactivate`) silently
    /// returned early. `Any::downcast_ref` matches on `TypeId`, never on layout,
    /// so `#[repr(C)]` does not make distinct declarations interchangeable.
    #[cfg(all(target_os = "macos", feature = "macos"))]
    #[test]
    fn ime_token_downcasts_back_to_ime_ctx() {
        // A non-null sentinel pointer; never dereferenced by this test.
        let sentinel = 0x1234usize as *mut objc2::runtime::AnyObject;
        let token: Box<dyn std::any::Any + Send> = Box::new(ImeCtx(sentinel));

        let recovered = ime_ctx_from_token(token.as_ref())
            .expect("a token built from ImeCtx must downcast back to it");
        assert_eq!(recovered, sentinel, "the stored NSTextInputContext pointer must round-trip");
    }

    /// A token of an unrelated type must not be mistaken for an IME context.
    #[cfg(all(target_os = "macos", feature = "macos"))]
    #[test]
    fn ime_token_rejects_foreign_type() {
        let token: Box<dyn std::any::Any + Send> = Box::new(42u32);
        assert!(
            ime_ctx_from_token(token.as_ref()).is_none(),
            "an unrelated token must not resolve to an NSTextInputContext"
        );
    }

    // ── ImeBridge trait tests ──

    #[test]
    fn test_focus_in_out() {
        let bridge = MacOsImeBridge::new();
        assert!(!bridge.is_active());
        assert!(lock(&bridge.focused_widget).is_none());

        bridge.focus_in(42);
        assert!(bridge.is_active());
        assert_eq!(*lock(&bridge.focused_widget), Some(42));

        bridge.focus_out(42);
        assert!(!bridge.is_active());
        assert!(lock(&bridge.focused_widget).is_none());
    }

    #[test]
    fn test_commit_text_clears_composition() {
        let bridge = MacOsImeBridge::new();
        bridge.set_marked_text("hello", 5, 5);
        assert!(bridge.has_marked_text());

        bridge.commit_text("hello");
        assert!(!bridge.has_marked_text());
        assert_eq!(bridge.get_marked_text(), None);
    }

    #[test]
    fn test_commit_text_via_trait() {
        let bridge = MacOsImeBridge::new();
        bridge.set_marked_text("你好", 2, 2);
        assert!(bridge.has_marked_text());

        ImeBridge::commit_text(&bridge, "你好");
        assert!(!bridge.has_marked_text());
    }

    #[test]
    fn test_set_composition_trait() {
        let bridge = MacOsImeBridge::new();
        let comp = ImeComposition {
            text: "composing".to_string(),
            cursor_position: Some(5),
            selection_length: 0,
        };
        bridge.set_composition(&comp);
        assert!(bridge.has_marked_text());
        assert_eq!(bridge.get_marked_text(), Some("composing".to_string()));
    }

    #[test]
    fn composition_selection_round_trips_utf8_bytes_and_utf16_units() {
        let bridge = MacOsImeBridge::new();
        bridge.set_marked_text("A你🚀B", 1, 4);
        let composition = bridge.composition().unwrap();
        assert_eq!(composition.cursor_position, Some(1));
        assert_eq!(composition.selection_length, "你🚀".len());

        bridge.set_composition(&composition);
        assert_eq!(*lock(&bridge.selected_range), (1, 3));
        assert_eq!(bridge.composition(), Some(composition));
    }

    #[cfg(not(alloc_frugal))]
    fn assert_withdrawal_clears_widget_preedit(withdraw: impl FnOnce(&MacOsImeBridge, ObjectId)) {
        use crate::widget::input_widgets::LineEdit;

        let field = LineEdit::new(crate::core::Rect::new(0, 0, 100, 30));
        let id = crate::widget::runtime::register(Box::new(field)).expect("mount line edit");
        let bridge = MacOsImeBridge::new();
        bridge.focus_in(id);
        bridge.set_marked_text("ni", 2, 2);
        let composition = || {
            crate::widget::runtime::with_widget(id, |widget| {
                (widget as &dyn std::any::Any)
                    .downcast_ref::<LineEdit>()
                    .expect("line edit")
                    .composition()
                    .map(str::to_string)
            })
            .expect("mounted line edit")
        };
        assert_eq!(composition().as_deref(), Some("ni"));
        withdraw(&bridge, id);
        assert_eq!(composition(), None, "withdrawn preedit must disappear from the widget");
        assert!(crate::widget::runtime::unregister(id));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn empty_marked_text_clears_widget_preedit() {
        assert_withdrawal_clears_widget_preedit(|bridge, _| bridge.set_marked_text("", 0, 0));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn discard_marked_text_clears_widget_preedit() {
        assert_withdrawal_clears_widget_preedit(|bridge, _| bridge.discard_marked_text());
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn focus_out_clears_widget_preedit() {
        assert_withdrawal_clears_widget_preedit(|bridge, id| bridge.focus_out(id));
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn focus_transfer_clears_old_widget_preedit() {
        let next = crate::widget::runtime::register(Box::new(
            crate::widget::input_widgets::LineEdit::new(crate::core::Rect::new(0, 0, 100, 30)),
        ))
        .expect("mount next line edit");
        assert_withdrawal_clears_widget_preedit(|bridge, _| bridge.focus_in(next));
        assert!(crate::widget::runtime::unregister(next));
    }

    #[test]
    fn stale_focus_out_preserves_the_new_widgets_composition() {
        let bridge = MacOsImeBridge::new();
        bridge.focus_in(2);
        bridge.set_marked_text("pending", 7, 7);
        bridge.focus_out(1);
        assert_eq!(bridge.focused_widget_id(), Some(2));
        assert!(bridge.is_active());
        assert_eq!(bridge.get_marked_text().as_deref(), Some("pending"));

        bridge.focus_out(2);
        assert!(!bridge.is_active());
        assert!(bridge.get_marked_text().is_none());
    }

    #[test]
    fn composition_selection_clamps_invalid_byte_boundaries() {
        let bridge = MacOsImeBridge::new();
        bridge.set_composition(&ImeComposition {
            text: "A你🚀B".to_string(),
            cursor_position: Some(2),
            selection_length: 4,
        });
        assert_eq!(*lock(&bridge.selected_range), (1, 1));
        let composition = bridge.composition().unwrap();
        assert_eq!(
            (composition.cursor_position, composition.selection_length),
            (Some(1), "你".len())
        );
    }

    #[test]
    fn test_set_composition_empty_clears() {
        let bridge = MacOsImeBridge::new();
        bridge.set_marked_text("something", 4, 0);

        let empty = ImeComposition::default();
        bridge.set_composition(&empty);
        assert!(!bridge.has_marked_text());
    }

    #[test]
    fn test_discard_marked_text() {
        let bridge = MacOsImeBridge::new();
        bridge.set_marked_text("你好世界", 2, 2);
        assert!(bridge.has_marked_text());

        bridge.discard_marked_text();
        assert!(!bridge.has_marked_text());
        assert_eq!(bridge.get_marked_text(), None);
    }

    #[test]
    fn test_set_marked_text_with_selection() {
        let bridge = MacOsImeBridge::new();
        bridge.set_marked_text("hello world", 3, 7);
        assert!(bridge.has_marked_text());
        assert_eq!(bridge.get_marked_text(), Some("hello world".to_string()));

        // Verify selected range was set (UTF-16).
        let sel = *lock(&bridge.selected_range);
        assert_eq!(sel, (3, 4)); // offset 3, length 4 -> "lo w"
    }

    #[test]
    fn test_set_marked_text_negative_sel_defaults_cursor_at_end() {
        let bridge = MacOsImeBridge::new();
        bridge.set_marked_text("test", -1, -1);
        let sel = *lock(&bridge.selected_range);
        // UTF-16 length of "test" is 4, so cursor at end = (4, 0)
        assert_eq!(sel, (4, 0));
    }

    #[test]
    fn test_is_active_after_events() {
        let bridge = MacOsImeBridge::new();
        assert!(!bridge.is_active());
        bridge.focus_in(1);
        assert!(bridge.is_active());
        bridge.focus_out(1);
        assert!(!bridge.is_active());
    }

    #[test]
    fn test_process_key_event_no_composition() {
        let bridge = MacOsImeBridge::new();
        // Printable ASCII 'A' with shift
        let result = bridge.process_key_event(0x61, 0x02, true);
        assert_eq!(result, Some("A".to_string()));

        // Without shift
        let result = bridge.process_key_event(0x61, 0x00, true);
        assert_eq!(result, Some("a".to_string()));

        // Enter
        let result = bridge.process_key_event(0x0d, 0x00, true);
        assert_eq!(result, Some("\n".to_string()));

        // Function key (escape) => None
        let result = bridge.process_key_event(0x1b, 0x00, true);
        assert_eq!(result, None);
    }

    #[test]
    fn test_process_key_event_during_composition() {
        let bridge = MacOsImeBridge::new();
        bridge.set_marked_text(" composing", 10, 0);
        // During composition, key events should return None (IME consumes them).
        let result = bridge.process_key_event(0x61, 0x00, true);
        assert_eq!(result, None);
    }

    #[test]
    fn test_set_candidate_window_position() {
        let bridge = MacOsImeBridge::new();
        // Should not panic.
        bridge.set_candidate_window_position(ImeCandidatePosition { x: 100, y: 200 });
    }

    #[test]
    fn test_utf16_len() {
        assert_eq!(MacOsImeBridge::utf16_len("hello"), 5);
        assert_eq!(MacOsImeBridge::utf16_len("你好"), 2);
        // Emoji (supplementary plane) = 2 UTF-16 code units
        assert_eq!(MacOsImeBridge::utf16_len("🚀"), 2);
    }

    #[test]
    fn test_byte_offset_to_utf16_ascii() {
        assert_eq!(byte_offset_to_utf16("hello", 0), 0);
        assert_eq!(byte_offset_to_utf16("hello", 3), 3);
        assert_eq!(byte_offset_to_utf16("hello", 5), 5);
    }

    #[test]
    fn test_byte_offset_to_utf16_cjk() {
        assert_eq!(byte_offset_to_utf16("你好", 0), 0);
        assert_eq!(byte_offset_to_utf16("你好", 3), 1); // '你' is 3 bytes
        assert_eq!(byte_offset_to_utf16("你好", 6), 2);
    }

    /// N-P-02: an offset inside a multi-byte code point snaps down to a char boundary.
    ///
    /// `"你好"` is six bytes; offset `4` lands in the middle of the second code point (`好`
    /// occupies bytes `3..6`). The old `.min(s.len())`-only clamp sliced `s[..4]`, which panics in
    /// Rust because a `str` slice must start and end on a char boundary. The contract documented at
    /// the function is "clamp to the nearest valid boundary", so the answer is the offset of `好`,
    /// i.e. one UTF-16 code unit for `你`.
    #[test]
    fn test_byte_offset_to_utf16_inside_a_multibyte_codepoint() {
        assert_eq!(byte_offset_to_utf16("你好", 1), 0);
        assert_eq!(byte_offset_to_utf16("你好", 2), 0);
        assert_eq!(byte_offset_to_utf16("你好", 4), 1);
        assert_eq!(byte_offset_to_utf16("你好", 5), 1);
        // Past the end still clamps to the whole string.
        assert_eq!(byte_offset_to_utf16("你好", 99), 2);
        // A four-byte code point (emoji) has three interior byte offsets.
        assert_eq!(byte_offset_to_utf16("a\u{1F600}b", 2), 1);
        assert_eq!(byte_offset_to_utf16("a\u{1F600}b", 5), 3);
    }

    /// The inverse conversion used when AppKit hands back a UTF-16 selection.
    #[test]
    fn test_utf16_offset_to_byte_is_the_inverse() {
        assert_eq!(utf16_offset_to_byte("abc", 0), 0);
        assert_eq!(utf16_offset_to_byte("abc", 2), 2);
        assert_eq!(utf16_offset_to_byte("abc", 99), 3);
        // CJK: one UTF-16 unit is three UTF-8 bytes.
        assert_eq!(utf16_offset_to_byte("你好", 1), 3);
        // An offset inside an emoji's surrogate pair clamps to the character start.
        assert_eq!(utf16_offset_to_byte("a\u{1F600}b", 1), 1);
        assert_eq!(utf16_offset_to_byte("a\u{1F600}b", 2), 1);
        assert_eq!(utf16_offset_to_byte("a\u{1F600}b", 3), 5);
    }

    #[test]
    fn test_focus_out_discards_composition() {
        let bridge = MacOsImeBridge::new();
        bridge.set_marked_text("pending", 7, 0);
        assert!(bridge.has_marked_text());

        bridge.focus_out(1);
        assert!(!bridge.has_marked_text());
        assert!(!bridge.is_active());
    }

    #[test]
    fn test_set_cursor_rect() {
        let bridge = MacOsImeBridge::new();
        bridge.set_cursor_rect(10, 20, 100, 30);
        assert_eq!(*lock(&bridge.cursor_rect), (10, 20, 100, 30));
    }

    #[test]
    fn setting_the_candidate_position_does_not_panic() {
        let bridge = MacOsImeBridge::new();
        let position = ImeCandidatePosition { x: 42, y: 84 };
        bridge.set_candidate_window_position(position);
        assert_eq!(bridge.candidate_window_position(), position);
    }

    #[test]
    fn test_attach_to_view() {
        let bridge = MacOsImeBridge::new();
        let null_ptr = std::ptr::null_mut();
        // Should not panic (no-op without the `macos` feature).
        bridge.attach_to_view(null_ptr);
    }

    /// A commit callback that re-enters the bridge (focus_out) must not deadlock.
    ///
    /// `commit_text` used to hold the `focused_widget` lock for the whole synchronous
    /// `deliver_commit`, so a widget whose `ImeCommit` handler changed focus re-locked
    /// the same mutex and hung. The lock must be released before delivery.
    #[cfg(not(alloc_frugal))]
    #[test]
    fn commit_text_releases_the_focus_lock_before_delivery() {
        use crate::event::{Event, EventHandler};
        use std::rc::Rc;

        let bridge = Rc::new(MacOsImeBridge::new());
        let reentered = Rc::new(core::cell::Cell::new(false));
        let id_cell = Rc::new(core::cell::Cell::new(0u64));

        struct Reentrant {
            bridge: Rc<MacOsImeBridge>,
            id: Rc<core::cell::Cell<u64>>,
            reentered: Rc<core::cell::Cell<bool>>,
            base: crate::widget::BaseWidget,
        }
        impl crate::widget::Widget for Reentrant {
            fn base(&self) -> &crate::widget::BaseWidget {
                &self.base
            }
            fn base_mut(&mut self) -> &mut crate::widget::BaseWidget {
                &mut self.base
            }
        }
        impl EventHandler for Reentrant {
            fn handle_event(&mut self, event: &Event) {
                if matches!(event, Event::ImeCommit { .. }) {
                    assert!(
                        crate::compat::try_lock(&self.bridge.focused_widget).is_some(),
                        "commit delivery must not hold the focused_widget lock"
                    );
                    self.bridge.focus_out(self.id.get());
                    self.reentered.set(true);
                }
            }
        }

        let id = crate::widget::runtime::register(Box::new(Reentrant {
            bridge: Rc::clone(&bridge),
            id: Rc::clone(&id_cell),
            reentered: Rc::clone(&reentered),
            base: crate::widget::BaseWidget::new(
                crate::widget::WidgetKind::LineEdit,
                crate::core::Rect::new(0, 0, 10, 10),
                "reentrant",
            ),
        }))
        .expect("mount the reentrant widget");
        id_cell.set(id);

        bridge.focus_in(id);
        bridge.commit_text("hi");

        assert!(reentered.get(), "the commit handler must have run");
        assert!(
            lock(&bridge.focused_widget).is_none(),
            "focus_out must have re-entered and cleared"
        );

        crate::widget::runtime::unregister(id);
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn preedit_clear_allows_focus_reentry() {
        use crate::event::{Event, EventHandler};
        use std::rc::Rc;

        struct Reentrant {
            bridge: Rc<MacOsImeBridge>,
            id: Rc<core::cell::Cell<ObjectId>>,
            called: Rc<core::cell::Cell<bool>>,
            base: crate::widget::BaseWidget,
        }
        impl crate::widget::Widget for Reentrant {
            fn base(&self) -> &crate::widget::BaseWidget {
                &self.base
            }
            fn base_mut(&mut self) -> &mut crate::widget::BaseWidget {
                &mut self.base
            }
        }
        impl EventHandler for Reentrant {
            fn handle_event(&mut self, event: &Event) {
                if matches!(event, Event::ImePreedit { text, .. } if text.is_empty()) {
                    assert!(crate::compat::try_lock(&self.bridge.focused_widget).is_some());
                    self.bridge.focus_in(self.id.get());
                    self.called.set(true);
                }
            }
        }

        let bridge = Rc::new(MacOsImeBridge::new());
        let id = Rc::new(core::cell::Cell::new(0));
        let called = Rc::new(core::cell::Cell::new(false));
        let mounted = crate::widget::runtime::register(Box::new(Reentrant {
            bridge: Rc::clone(&bridge),
            id: Rc::clone(&id),
            called: Rc::clone(&called),
            base: crate::widget::BaseWidget::new(
                crate::widget::WidgetKind::LineEdit,
                crate::core::Rect::new(0, 0, 10, 10),
                "reentrant preedit",
            ),
        }))
        .expect("mount widget");
        id.set(mounted);
        bridge.focus_in(mounted);
        bridge.set_marked_text("ni", 2, 2);
        bridge.focus_out(mounted);
        assert!(called.get());
        assert_eq!(bridge.focused_widget_id(), Some(mounted));
        assert!(crate::widget::runtime::unregister(mounted));
    }
}
