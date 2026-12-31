// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Android IME bridge — soft-keyboard control plus in-process composition state.
//!
//! # What winit does, and what is copied here
//!
//! winit's Android backend implements `request_ime_update(Enable/Disable)` by calling
//! `AndroidApp::show_soft_input` / `hide_soft_input`; it does **not** speak the Android
//! `GameTextInput` composition protocol, so winit makes no claim about preedit text. This bridge
//! follows the same split:
//!
//! * focus entering a widget asks the `InputMethodManager` to show the soft keyboard, and focus
//!   leaving asks it to hide the keyboard (`android_jni::show_soft_input` /
//!   `hide_soft_input`);
//! * the composition/marked-text state machine is kept in process (the same shape the Linux and
//!   Windows bridges use) so a caller that drives [`set_composition`](ImeBridge::set_composition)
//!   has somewhere to observe it;
//! * a commit is delivered to the focused widget as [`Event::ImeCommit`](crate::event::Event::ImeCommit)
//!   through [`deliver_commit`](crate::platform::ime::deliver_commit), so the widget layer sees
//!   the same event it would on every other backend.
//!
//! The soft-keyboard calls are real JNI calls against the host `Activity`'s `InputMethodManager`.
//! On a host build (or before `nativeAttachContext`) they return `false`, and
//! `AndroidPlatform::ime_bridge()` answers `None`, so the capability is not claimed before there
//! is anything to control.

use crate::compat::{lock, Mutex, String};
use crate::core::ObjectId;
use crate::platform::ime::{ImeBridge, ImeCandidatePosition, ImeComposition};

/// The Android input-method bridge.
#[derive(Debug)]
pub struct AndroidImeBridge {
    focus: Mutex<FocusState>,
    marked_text: Mutex<String>,
    cursor_position: Mutex<usize>,
    composition: Mutex<ImeComposition>,
}

#[derive(Debug, Default)]
struct FocusState {
    focused_widget: Option<ObjectId>,
    soft_keyboard_shown: bool,
    request_in_progress: bool,
    request_pending: bool,
}

struct FocusRequestGuard<'a> {
    focus: &'a Mutex<FocusState>,
    finished: bool,
}

impl Drop for FocusRequestGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            {
                let mut state = lock(self.focus);
                state.request_in_progress = false;
                state.soft_keyboard_shown = false;
            }
            log::error!("[Android IME] focus request aborted before completion");
        }
    }
}

impl Default for AndroidImeBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl AndroidImeBridge {
    /// Creates a bridge with no focused widget and no soft-keyboard request.
    pub fn new() -> Self {
        Self {
            focus: Mutex::new(FocusState::default()),
            marked_text: Mutex::new(String::new()),
            cursor_position: Mutex::new(0),
            composition: Mutex::new(ImeComposition::default()),
        }
    }

    /// The process-wide bridge.
    ///
    /// The bridge holds only process state (the focused widget and the composition preview), so
    /// one instance serves every window the Activity owns — the same shape the Windows and Linux
    /// bridges use.
    pub fn bridge() -> &'static AndroidImeBridge {
        static BRIDGE: std::sync::OnceLock<AndroidImeBridge> = std::sync::OnceLock::new();
        BRIDGE.get_or_init(AndroidImeBridge::new)
    }

    /// Clears the in-process composition without touching focus.
    fn clear_composition(&self) {
        *lock(&self.marked_text) = String::new();
        *lock(&self.cursor_position) = 0;
        *lock(&self.composition) = ImeComposition::default();
    }

    fn update_focus(&self, widget_id: ObjectId, focused: bool, request: impl Fn(bool) -> bool) {
        {
            let mut state = lock(&self.focus);
            if focused {
                state.focused_widget = Some(widget_id);
            } else {
                if state.focused_widget.is_some_and(|current| current != widget_id) {
                    return;
                }
                state.focused_widget = None;
                self.clear_composition();
            }
            state.soft_keyboard_shown = false;
            state.request_pending = true;
            if state.request_in_progress {
                return;
            }
            state.request_in_progress = true;
        }

        let mut guard = FocusRequestGuard { focus: &self.focus, finished: false };
        loop {
            let target = {
                let mut state = lock(&self.focus);
                state.request_pending = false;
                state.focused_widget
            };
            let accepted = request(target.is_some());
            if target.is_some() && !accepted {
                log::warn!(
                    "[Android IME] focus_in: the soft keyboard could not be shown (no Activity \
                     decor view, or the host has not attached a Context)"
                );
            } else if target.is_none() && !accepted {
                log::debug!(
                    "[Android IME] focus_out: the soft keyboard was not visible or the host has \
                     no decor view"
                );
            }
            log::info!("[Android IME] focus request: widget={target:?} accepted={accepted}");
            let mut state = lock(&self.focus);
            if !state.request_pending {
                state.soft_keyboard_shown = target.is_some() && accepted;
                state.request_in_progress = false;
                guard.finished = true;
                break;
            }
        }
    }
}

fn request_soft_keyboard(show: bool) -> bool {
    if show {
        crate::platform::android_jni::show_soft_input()
    } else {
        crate::platform::android_jni::hide_soft_input()
    }
}

impl ImeBridge for AndroidImeBridge {
    fn focus_in(&self, widget_id: ObjectId) {
        self.update_focus(widget_id, true, request_soft_keyboard);
    }

    fn focus_out(&self, widget_id: ObjectId) {
        self.update_focus(widget_id, false, request_soft_keyboard);
    }

    fn commit_text(&self, text: &str) {
        log::info!("[Android IME] commit_text: '{text}'");
        self.clear_composition();
        #[cfg(not(alloc_frugal))]
        {
            // Copy the focused id out before delivering: the widget's handler may change focus,
            // which re-enters this bridge's mutex. The Windows bridge documents the same rule.
            let focused = lock(&self.focus).focused_widget;
            if let Some(widget_id) = focused {
                if !crate::platform::ime::deliver_commit(widget_id, text) {
                    log::debug!(
                        "[Android IME] commit_text: widget {widget_id} is no longer mounted; the \
                         commit was not delivered"
                    );
                }
            }
        }
        #[cfg(alloc_frugal)]
        {
            let _ = text;
        }
    }

    fn set_composition(&self, composition: &ImeComposition) {
        // A hidden composition cursor has no offset; anchor the stored position at the end of the
        // preedit (see `ImeComposition::cursor_position`).
        let cursor = composition
            .cursor_position
            .unwrap_or(composition.text.len())
            .min(composition.text.len());
        *lock(&self.marked_text) = composition.text.clone();
        *lock(&self.cursor_position) = cursor;
        *lock(&self.composition) = composition.clone();
    }

    fn set_candidate_window_position(&self, position: ImeCandidatePosition) {
        // PL2-02: `InputMethodManager` places the candidate window for the focused input
        // connection; this bridge has no call that moves it, so the value is not stored.
        let _ = position;
    }

    /// Whether an input session is **actually controllable**.
    ///
    /// Focus alone is not enough: `show_soft_input` reports whether the `InputMethodManager`
    /// accepted the request. This is the same honest conjunction the Linux bridge uses (focus
    /// plus a live IBus connection) and the Windows bridge uses (focus plus a live TSF
    /// connection).
    fn is_active(&self) -> bool {
        let state = lock(&self.focus);
        state.focused_widget.is_some() && state.soft_keyboard_shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(alloc_frugal)]
    use crate::compat::ToString;

    #[test]
    fn delayed_focus_out_cannot_hide_a_new_focused_widget() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc;

        let bridge = AndroidImeBridge::new();
        let keyboard = AtomicBool::new(false);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let resume_rx = std::sync::Mutex::new(resume_rx);
        let request = |show: bool| {
            if !show {
                entered_tx.send(()).unwrap();
                resume_rx.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            }
            keyboard.store(show, Ordering::SeqCst);
            true
        };
        bridge.update_focus(1, true, &request);
        std::thread::scope(|scope| {
            let bridge_ref = &bridge;
            let request_ref = &request;
            scope.spawn(move || {
                bridge_ref.update_focus(1, false, request_ref);
            });
            entered_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            bridge.update_focus(2, true, &request);
            resume_tx.send(()).unwrap();
        });
        assert!(keyboard.load(Ordering::SeqCst), "the latest focus must leave the keyboard shown");
        assert!(bridge.is_active(), "the latest successful show must remain active");
    }

    #[test]
    fn delayed_focus_in_cannot_show_after_focus_out() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc;

        let bridge = AndroidImeBridge::new();
        let keyboard = AtomicBool::new(false);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let resume_rx = std::sync::Mutex::new(resume_rx);
        let request = |show: bool| {
            if show {
                entered_tx.send(()).unwrap();
                resume_rx.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            }
            keyboard.store(show, Ordering::SeqCst);
            true
        };
        std::thread::scope(|scope| {
            let bridge_ref = &bridge;
            let request_ref = &request;
            scope.spawn(move || {
                bridge_ref.update_focus(1, true, request_ref);
            });
            entered_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            bridge.update_focus(1, false, &request);
            assert!(!bridge.is_active());
            resume_tx.send(()).unwrap();
        });
        assert!(!keyboard.load(Ordering::SeqCst));
        assert!(!bridge.is_active());
    }

    #[test]
    fn focus_request_can_reenter_without_holding_the_focus_lock() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let bridge = AndroidImeBridge::new();
        let keyboard = AtomicBool::new(false);
        bridge.update_focus(1, true, |show| {
            if show {
                bridge.focus_out(1);
            }
            keyboard.store(show, Ordering::SeqCst);
            true
        });
        assert!(!keyboard.load(Ordering::SeqCst));
        assert!(!bridge.is_active());
    }

    #[test]
    fn rejected_latest_show_does_not_leave_the_bridge_active() {
        let bridge = AndroidImeBridge::new();
        bridge.update_focus(1, true, |_| true);
        assert!(bridge.is_active());
        bridge.update_focus(2, true, |_| false);
        assert!(!bridge.is_active());
    }

    #[test]
    fn aborted_request_does_not_block_later_focus_requests() {
        let bridge = AndroidImeBridge::new();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            bridge.update_focus(1, true, |_| panic!("injected request failure"));
        }));
        assert!(result.is_err());
        assert!(!bridge.is_active());
        bridge.update_focus(2, true, |_| true);
        assert!(bridge.is_active());
    }

    #[test]
    fn stale_focus_out_preserves_the_new_widgets_composition() {
        let bridge = AndroidImeBridge::new();
        bridge.focus_in(2);
        bridge.set_composition(&ImeComposition {
            text: "pending".to_string(),
            cursor_position: Some(7),
            selection_length: 0,
        });
        bridge.focus_out(1);
        assert_eq!(lock(&bridge.focus).focused_widget, Some(2));
        assert_eq!(&*lock(&bridge.marked_text), "pending");
        bridge.focus_out(2);
        assert!(lock(&bridge.focus).focused_widget.is_none());
        assert!(lock(&bridge.marked_text).is_empty());
    }

    #[test]
    fn focus_out_clears_the_composition_and_the_keyboard_request() {
        let bridge = AndroidImeBridge::new();
        bridge.set_composition(&ImeComposition {
            text: "ni hao".to_string(),
            cursor_position: Some(6),
            selection_length: 0,
        });
        bridge.focus_in(7);
        // The host build has no JNI context, so `show_soft_input` answers false; `is_active`
        // must therefore stay false rather than claiming a keyboard it could not show.
        assert!(!bridge.is_active());
        bridge.focus_out(7);
        assert_eq!(*lock(&bridge.marked_text), "");
        assert!(!bridge.is_active());
    }

    #[test]
    fn a_commit_with_no_focus_is_harmless() {
        let bridge = AndroidImeBridge::new();
        bridge.commit_text("你好");
        assert_eq!(*lock(&bridge.marked_text), "");
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn commit_reaches_only_the_currently_focused_line_edit() {
        use crate::widget::input_widgets::LineEdit;

        let mount = || {
            crate::widget::runtime::register(Box::new(LineEdit::new(crate::core::Rect::new(
                0, 0, 100, 30,
            ))))
            .expect("mount line edit")
        };
        let first = mount();
        let second = mount();
        let text = |id| {
            crate::widget::runtime::with_widget(id, |widget| {
                (widget as &dyn std::any::Any)
                    .downcast_ref::<LineEdit>()
                    .expect("line edit")
                    .text()
                    .to_owned()
            })
            .expect("mounted line edit")
        };
        let bridge = AndroidImeBridge::new();
        bridge.update_focus(first, true, |_| true);
        bridge.commit_text("你");
        bridge.update_focus(second, true, |_| true);
        bridge.update_focus(first, false, |_| true);
        bridge.commit_text("🚀");
        assert_eq!(text(first), "你");
        assert_eq!(text(second), "🚀");
        bridge.update_focus(second, false, |_| true);
        bridge.commit_text("ignored");
        assert_eq!(text(second), "🚀");
        assert!(crate::widget::runtime::unregister(first));
        assert!(crate::widget::runtime::unregister(second));
    }
}
