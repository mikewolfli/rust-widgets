// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The pump between the two halves of accessibility that already existed.
//!
//! # Why this module exists
//!
//! Accessibility in this crate had three stages, and the middle one was missing entirely
//! (BLUE24 §0A.1, measurement 5):
//!
//! | stage | state before this module |
//! |---|---|
//! | ① derive a meaning from a control | **already built** — [`A11yState::from_widget`], with a unit test per branch |
//! | ② submit it to the platform bridge when the tree changes | **did not exist** |
//! | ③ bridge to the OS accessibility bus | **already built** — AT-SPI2/D-Bus, `NSAccessibility`, UI Automation |
//!
//! The shape of the gap is what makes it worth a module of its own: ① and ③ are both complete and
//! both tested, so any reading of the code concludes accessibility is done. And it was not — the
//! AT-SPI2 bridge, the `NSAccessibility` bridge and the UI Automation bridge each had **zero**
//! production callers of `set_accessibility_name`, `notify_state_changed` and the rest. A screen
//! reader on any of the three platforms received nothing.
//!
//! # Why it must push rather than be pulled
//!
//! `widget_a11y_state` is a **pull** entry point: a caller can ask "what is this widget's meaning?".
//! A screen reader never does that. Its trigger is the *notification* this module posts, so
//! without a push the pull has no reason to ever be called — an open loop. The two entry points are
//! therefore complementary, not alternatives: this module pushes a change, and the bridge may then
//! pull the full state through the existing accessor.
//!
//! # Why the bridge is behind a seam
//!
//! The platform bridge is a real OS object, so a test can only exercise the submit path through a
//! substitute. The installed bridge is therefore a thread-local slot, the same shape
//! `crate::style::environment` uses for the device facts and for the same reason: every submit
//! point is then reachable in a unit test with no window and no accessibility bus.
//!
//! # Honesty about what this does not do
//!
//! This module owns *when* a change is pushed and *what* is pushed. It does not own how a bridge
//! talks to its OS, and it makes no claim that a native control's appearance matches a library
//! one — those are platform facts (see BLUE24 §7's "honest boundary").
//!
//! [`A11yState::from_widget`]: crate::platform::accessibility::A11yState::from_widget

use crate::core::ObjectId;
use crate::platform::accessibility::{A11yState, AccessibilityBridge};

/// The bridge a submit point reports to, or `None` when the host has installed none.
///
/// # Why the installed bridge can be replaced
///
/// A test has to count what was pushed — "three controls mounted, so three nodes were created,
/// each with a non-empty role and label" is the only statement that distinguishes a real pump from
/// a function that returns success without doing anything (BLUE24 §6 criterion 1). The seam is the
/// installation, exactly as it is for the environment provider.
///
/// A raw pointer rather than a trait object, because the referenced bridge is a `'static` value
/// owned jointly by the platform and by whichever test installed its substitute; the pointer is
/// only ever dereferenced inside a call that does not outlive the borrow it was made under.
struct InstalledBridge {
    ptr: *const dyn AccessibilityBridge,
}

thread_local! {
    /// The bridge submit points report to, or `None`.
    ///
    /// # Why thread-local
    ///
    /// Widgets are `!Send` and every desktop backend runs UI work on the platform main thread, so
    /// the tree this module reports on only ever exists there. A thread-local also lets a test
    /// install a counting substitute without racing a parallel test — the same reasoning as the
    /// environment provider's slot.
    #[allow(clippy::missing_const_for_thread_local)]
    static INSTALLED: core::cell::RefCell<Option<InstalledBridge>> =
        const { core::cell::RefCell::new(None) };

    static PENDING_CHANGES: core::cell::RefCell<std::collections::HashMap<ObjectId, Vec<Change>>> =
        core::cell::RefCell::new(std::collections::HashMap::new());

    static PENDING_STRUCTURE: core::cell::RefCell<std::collections::HashSet<ObjectId>> =
        core::cell::RefCell::new(std::collections::HashSet::new());
}

#[derive(Clone, Copy)]
enum Change {
    Name,
    State,
    Value,
    Focus,
}

fn notify_change(bridge: &dyn AccessibilityBridge, id: ObjectId, change: Change) {
    match change {
        Change::Name => bridge.notify_name_changed(id),
        Change::State => bridge.notify_state_changed(id),
        Change::Value => bridge.notify_value_changed(id),
        Change::Focus => bridge.notify_focus_changed(id),
    }
}

fn submit_change(id: ObjectId, change: Change) {
    with_bridge(|bridge| {
        let state = crate::widget::runtime::with_widget(id, A11yState::from_widget);
        if let Some(state) = state {
            bridge.submit_node_state(id, &state);
            notify_change(bridge, id, change);
        } else if crate::widget::runtime::is_mounted(id) {
            PENDING_CHANGES
                .with(|pending| pending.borrow_mut().entry(id).or_default().push(change));
        } else {
            notify_change(bridge, id, change);
        }
    });
}

pub(crate) fn discard_pending_changes(id: ObjectId) {
    let _ = PENDING_CHANGES.try_with(|pending| pending.borrow_mut().remove(&id));
    let _ = PENDING_STRUCTURE.try_with(|pending| pending.borrow_mut().remove(&id));
}

pub(crate) fn flush_pending_changes(id: ObjectId) {
    let changes = PENDING_CHANGES.with(|pending| pending.borrow_mut().remove(&id));
    let structure_changed = PENDING_STRUCTURE.with(|pending| pending.borrow_mut().remove(&id));
    if changes.is_none() && !structure_changed {
        return;
    }
    let Some(state) = crate::widget::runtime::with_widget(id, A11yState::from_widget) else {
        log::warn!("[a11y] Cannot refresh pending changes for widget {id}");
        return;
    };
    with_bridge(|bridge| {
        bridge.submit_node_state(id, &state);
        for change in changes.into_iter().flatten() {
            notify_change(bridge, id, change);
        }
    });
}

#[cfg(not(alloc_frugal))]
pub(crate) fn submit_structure_changed(id: ObjectId) {
    with_bridge(|bridge| {
        let state = crate::widget::runtime::with_widget(id, A11yState::from_widget);
        if let Some(state) = state {
            bridge.submit_node_state(id, &state);
        } else if crate::widget::runtime::is_mounted(id) {
            PENDING_STRUCTURE.with(|pending| {
                pending.borrow_mut().insert(id);
            });
        }
    });
}

/// Installs `bridge` as the bridge submit points report to.
///
/// Returns whether one was already installed, so a test can tell "I replaced something" from "I
/// was the first" — and, at the platform boundary, so a later installation can be recognised as a
/// replacement rather than a first pinning.
///
/// # Safety
///
/// The caller must guarantee `bridge` outlives every subsequent submit call on this thread. The
/// intended uses are a `'static` platform bridge and a test substitute that is kept alive by the
/// test's own scope. [`uninstall_bridge`] reverses this and is what a test calls on the way out.
pub fn install_bridge(bridge: &'static dyn AccessibilityBridge) -> bool {
    INSTALLED
        .try_with(|slot| slot.borrow_mut().replace(InstalledBridge { ptr: bridge }).is_some())
        .unwrap_or(false)
}

/// Removes the installed bridge, if any. Returns whether one was removed.
///
/// The counterpart of [`install_bridge`] for a test that wants to leave the thread as it found it.
pub fn uninstall_bridge() -> bool {
    INSTALLED.try_with(|slot| slot.borrow_mut().take().is_some()).unwrap_or(false)
}

/// Calls `f` with the bridge submit points report to, or does nothing when there is none.
///
/// # Why "no bridge" is a silent no-op rather than an error
///
/// A build with no accessibility bridge — `mini`, `embedded`, a backend that has not implemented
/// one — must still mount, unmount and restyle controls. Reporting is not a precondition for
/// rendering, so a missing bridge is an absent capability, not a failure (principle #37: a missing
/// capability is stated by an honest default, never fabricated and never fatal).
fn with_bridge<R>(f: impl FnOnce(&dyn AccessibilityBridge) -> R) -> Option<R> {
    // A test-installed bridge takes precedence and is never overwritten by the platform's.
    let installed = INSTALLED
        .try_with(|slot| slot.borrow().as_ref().map(|installed| installed.ptr))
        .ok()
        .flatten();
    let ptr = match installed {
        Some(ptr) => ptr,
        None => platform_bridge_ptr()?,
    };
    // SAFETY: the pointer was produced from a reference whose lifetime the installer promised
    // covers every submit call; `with_bridge` does not store or leak it.
    Some(f(unsafe { &*ptr }))
}

/// Resolves the current platform's snapshot bridge, returning its pointer.
///
/// This runs on every call by design: `get_platform()` answers from `PLATFORM_OVERRIDE`, which a
/// host may replace at run time, so a cached pointer would keep reporting to a bridge that is no
/// longer installed. The resolution is a cheap trait-object lookup, and correctness here is worth
/// more than the saved lookup at each submit point. Linux retains local snapshots even when its
/// native registry is unavailable, without exposing the native bridge as an available capability.
fn platform_bridge_ptr() -> Option<*const dyn AccessibilityBridge> {
    let platform = crate::platform::runtime::get_platform();
    let bridge = crate::platform::a11y_wiring::snapshot_bridge(platform)?;
    Some(bridge as *const dyn AccessibilityBridge)
}

/// An action a screen reader may ask a control to perform.
///
/// The values mirror the accessible action vocabulary every platform exposes on a control
/// ("press", "focus", "increase", "decrease"). They are deliberately payload-free here:
/// the widget's own model owns the current value, and an action asks it to move, not to be
/// overwritten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessibleAction {
    /// Activate the control, as a pointer click would.
    Click,
    /// Move keyboard focus to the control.
    Focus,
    /// Increase a value control by one step.
    Increment,
    /// Decrease a value control by one step.
    Decrement,
}

/// The host half of the accessible action channel.
///
/// The accessibility bridge exports a control's state (role, label, value) but has no way to
/// carry an *incoming* action, so a screen reader could not press a button. This trait is the
/// missing direction: the host installs one handler, and [`perform_accessible_action`] asks it
/// to run the action on the widget with the given id.
pub trait AccessibleActionHandler: Send + Sync {
    /// Performs `action` on `id`, returning whether the control accepted it.
    fn perform_action(&self, id: ObjectId, action: AccessibleAction) -> bool;
}

thread_local! {
    /// The installed action handler, if any.
    #[allow(clippy::missing_const_for_thread_local)]
    static ACTION_HANDLER: core::cell::RefCell<Option<&'static dyn AccessibleActionHandler>> =
        const { core::cell::RefCell::new(None) };
}

/// Installs `handler` as the receiver of accessible actions.
///
/// Returns whether a handler was already installed. Like [`install_bridge`], the caller must
/// keep `handler` alive for as long as actions may arrive on this thread.
pub fn install_action_handler(handler: &'static dyn AccessibleActionHandler) -> bool {
    ACTION_HANDLER.try_with(|slot| slot.borrow_mut().replace(handler).is_some()).unwrap_or(false)
}

/// Removes the installed action handler. Returns whether one was removed.
pub fn uninstall_action_handler() -> bool {
    ACTION_HANDLER.try_with(|slot| slot.borrow_mut().take().is_some()).unwrap_or(false)
}

/// Asks the installed action handler to perform `action` on `id`.
///
/// Returns `false` when no handler is installed or the control refused the action, so a caller
/// can tell "nothing is listening" from "the control said no". With no handler this is a silent
/// no-op, the same honest boundary as a build with no accessibility bridge.
pub fn perform_accessible_action(id: ObjectId, action: AccessibleAction) -> bool {
    let handler = ACTION_HANDLER.try_with(|slot| slot.borrow().as_ref().copied()).ok().flatten();
    let Some(handler) = handler else {
        return false;
    };
    handler.perform_action(id, action)
}

/// Reports that `text` was inserted at `byte_offset` in a text control's value.
///
/// The bridge trait carries a "value changed" notification without a payload, so the detail
/// lives in this call's arguments and the bridge re-reads the control's value through the
/// normal pull path. A caret move is announced separately so a screen reader can follow typing.
pub fn submit_text_inserted(id: ObjectId, byte_offset: usize, text: &str) {
    let _ = (byte_offset, text);
    submit_change(id, Change::Value);
}

/// Reports that `len` bytes were removed at `byte_offset` from a text control's value.
pub fn submit_text_removed(id: ObjectId, byte_offset: usize, len: usize) {
    let _ = (byte_offset, len);
    submit_change(id, Change::Value);
}

/// Reports that a text control's caret moved to `byte_offset`.
pub fn submit_caret_moved(id: ObjectId, byte_offset: usize) {
    let _ = byte_offset;
    with_bridge(|bridge| bridge.notify_focus_changed(id));
}

/// Reports that a control has been mounted, creating its node in the accessibility tree.
///
/// Submit point 1 of BLUE24 §6.3. The state is derived through [`A11yState::from_widget`] (stage ①)
/// rather than built here, so the meaning a screen reader is handed and the meaning
/// [`crate::widget::Widget::accessible_value`] reports cannot disagree.
///
/// A control whose derive yields no label still gets a node: a role with an empty label is a
/// control a screen reader can navigate past by role, whereas no node at all is a control that
/// does not exist to it. What is *not* invented is a label — an empty field is reported as empty.
pub fn submit_mounted(id: ObjectId, state: &A11yState) {
    with_bridge(|bridge| {
        // D09-A11Y-02: the *whole* derived state is submitted, not the label alone. Before this the
        // bridge boundary kept only `state.label`, so role, description, enabled/focused/selected/
        // expanded, value, checked/mixed and the child relations never left the widget. The bridge
        // stores what this carries and a screen reader can query it.
        bridge.submit_node_state(id, state);
        // And the creation is announced; a bridge that keeps its own tree has the node by now.
        bridge.notify_state_changed(id);
    });
}

/// Reports that a control has been unmounted, so its node can be torn down.
///
/// Submit point 2 of BLUE24 §6.3. Paired with [`submit_mounted`]: a node that outlives its control
/// is the failure a screen reader experiences as "focus lands on nothing".
pub fn submit_unmounted(id: ObjectId) {
    discard_pending_changes(id);
    with_bridge(|bridge| {
        // D09-A11Y-03: the node is *removed*, not blanked. `unregister_node` drops the entry from
        // the bridge's store, so the maps return to their baseline across repeated mount/unmount
        // cycles instead of accumulating one empty-named entry per historical widget id.
        bridge.unregister_node(id);
        // Only then is the removal announced — a notification about a node the bridge has already
        // dropped is exactly the "event source the application does not own" defect of D09-A11Y-01.
        bridge.notify_state_changed(id);
    });
}

/// Reports that a control's geometry changed, so its bounds can be re-read.
///
/// Submit point 3 of BLUE24 §6.3. Reports the fact rather than a rectangle, because bounds are a
/// pull: the bridge asks the mounted control through the existing accessor, so there is one answer
/// to "where is this control" rather than one answer in the emit and another in the pull.
pub fn submit_geometry_changed(id: ObjectId) {
    with_bridge(|bridge| bridge.notify_state_changed(id));
}

/// Reports that a control's accessible name changed.
pub fn submit_name_changed(id: ObjectId) {
    submit_change(id, Change::Name);
}

/// Reports that a control's interaction state changed.
///
/// Submit point 4 of BLUE24 §6.3. Called *only when the state actually differs* — the caller
/// compares, so a repeated write of the same state posts nothing. That idempotence is BLUE24 §6
/// criterion 4 and is the same coalescing rule the frame's repaint accounting uses.
pub fn submit_state_changed(id: ObjectId) {
    submit_change(id, Change::State);
}

/// Reports that a control's **meaning** changed (BLUE24 §3's third consumer).
///
/// Submit point 5, and the newest: once `error`/`warning`/`success` left the interaction chain and
/// became [`crate::style::SemanticState`], they needed a consumer, and "this field failed
/// validation" is precisely a thing a screen reader is expected to announce.
pub fn submit_semantic_changed(id: ObjectId) {
    submit_change(id, Change::State);
}

/// Reports that a control's value changed.
///
/// Not one of the five §6.3 points (those cover the *tree*, "this control's text is now longer" is
/// the control's own fact), but it travels the same pump so there is one place that knows how to
/// reach a bridge. A caller that has already announced a value has no reason to call this.
pub fn submit_value_changed(id: ObjectId) {
    submit_change(id, Change::Value);
}

/// Reports that focus moved to `id`, so a screen reader follows the keyboard.
pub fn submit_focus_changed(id: ObjectId) {
    submit_change(id, Change::Focus);
}

#[cfg(all(test, not(alloc_frugal)))]
mod tests {
    use super::*;
    use crate::platform::accessibility::{A11yRole, A11yState};
    use std::sync::Mutex;

    /// What a submit point was asked to do, recorded for assertion.
    #[derive(Debug, Clone, PartialEq)]
    enum Call {
        Name(ObjectId, String),
        NameChanged(ObjectId),
        State(ObjectId),
        Value(ObjectId),
        Focus(ObjectId),
        /// D09-A11Y-02: the complete derived state that reached the bridge boundary.
        Node(ObjectId, A11yState),
        /// D09-A11Y-03: the explicit removal of a node.
        Unregister(ObjectId),
    }

    /// A bridge that records the calls made to it, so the submit path can be asserted.
    ///
    /// `Mutex` rather than `RefCell` because the trait is `Send + Sync` (a real bridge is posted
    /// to from the platform's own threads); the substitute has to satisfy the same bound.
    struct Recording {
        calls: Mutex<Vec<Call>>,
    }

    impl Recording {
        fn new() -> Self {
            Self { calls: Mutex::new(Vec::new()) }
        }

        fn calls(&self) -> Vec<Call> {
            self.calls.lock().expect("recording mutex is never poisoned").clone()
        }
    }

    impl AccessibilityBridge for Recording {
        fn set_accessibility_name(&self, id: ObjectId, name: &str) {
            self.calls.lock().expect("not poisoned").push(Call::Name(id, name.to_string()));
        }
        fn accessibility_name(&self, _id: ObjectId) -> Option<String> {
            None
        }
        fn notify_name_changed(&self, id: ObjectId) {
            self.calls.lock().expect("not poisoned").push(Call::NameChanged(id));
        }
        fn notify_value_changed(&self, id: ObjectId) {
            self.calls.lock().expect("not poisoned").push(Call::Value(id));
        }
        fn notify_state_changed(&self, id: ObjectId) {
            self.calls.lock().expect("not poisoned").push(Call::State(id));
        }
        fn notify_focus_changed(&self, id: ObjectId) {
            self.calls.lock().expect("not poisoned").push(Call::Focus(id));
        }
        // D09-A11Y-02 and D09-A11Y-03: the recording substitute adopts the full-state contract so
        // the assertions can see the whole submitted state and the explicit removal, rather than
        // only the label and a payload-less notification.
        fn submit_node_state(&self, id: ObjectId, state: &A11yState) {
            self.calls.lock().expect("not poisoned").push(Call::Node(id, state.clone()));
        }
        fn unregister_node(&self, id: ObjectId) {
            self.calls.lock().expect("not poisoned").push(Call::Unregister(id));
        }
    }

    /// Installs a recording bridge for the duration of `f`, then removes it.
    fn with_recording<R>(f: impl FnOnce(&Recording) -> R) -> R {
        // Boxed and leaked so the reference is `'static`. The `Box` is reclaimed when the thread's
        // slot is replaced at the end of the test; the leak is one small allocation per test.
        let recorder: &'static Recording = Box::leak(Box::new(Recording::new()));
        let had = install_bridge(recorder);
        let result = f(recorder);
        let removed = uninstall_bridge();
        assert!(!had, "no bridge should have been installed before this test");
        assert!(removed, "the substitute must be removable, or it leaks into the next test");
        result
    }

    /// BLUE24 §6 criterion 1: mounting a control creates a node, with role and label.
    ///
    /// D09-A11Y-02 strengthens the assertion: the node the bridge receives carries the *full*
    /// derived state, not only the label. The comparison is against the whole `A11yState`, so any
    /// field silently dropped at the boundary makes it fail.
    #[test]
    fn mounting_submits_a_node() {
        with_recording(|recorder| {
            let state = A11yState {
                role: A11yRole::Button,
                label: "Save".to_string(),
                ..A11yState::default()
            };
            submit_mounted(7, &state);

            let calls = recorder.calls();
            assert!(
                calls.contains(&Call::Node(7, state.clone())),
                "the node's complete state must reach the bridge: {calls:?}"
            );
            assert!(
                calls.contains(&Call::State(7)),
                "and its creation must be reported: {calls:?}"
            );
        });
    }

    #[test]
    fn a_mounted_widget_state_change_refreshes_the_submitted_snapshot() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;

        with_recording(|recorder| {
            let id =
                crate::widget::runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                    .expect("register checkbox");
            assert!(crate::widget::runtime::with_widget_mut(id, |widget| {
                widget.set_enabled(false);
            })
            .is_some());
            let calls = recorder.calls();
            let latest = calls.iter().rev().find_map(|call| match call {
                Call::Node(node_id, state) if *node_id == id => Some(state),
                _ => None,
            });
            assert!(!latest.expect("submitted checkbox state").enabled);
            assert!(matches!(
                &calls[calls.len() - 2..],
                [Call::Node(node_id, state), Call::State(changed_id)]
                    if *node_id == id && *changed_id == id && !state.enabled
            ));

            submit_state_changed(id);
            let calls = recorder.calls();
            assert!(matches!(
                &calls[calls.len() - 2..],
                [Call::Node(node_id, state), Call::State(changed_id)]
                    if *node_id == id && *changed_id == id && !state.enabled
            ));
            crate::widget::runtime::unregister(id);
        });
    }

    #[test]
    fn mounted_text_changes_refresh_and_announce_names() {
        use crate::core::Rect;
        use crate::widget::base_widgets::button::Button;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::base_widgets::label::Label;
        use crate::widget::base_widgets::radiobutton::RadioButton;
        #[cfg(widgets_unstripped)]
        use crate::widget::base_widgets::toggle_button::ToggleButton;
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::{runtime, Widget};

        with_recording(|recorder| {
            let rect = Rect::new(0, 0, 10, 10);
            let mut checkbox = CheckBox::new(rect);
            checkbox.set_text("Before");
            let mut radio = RadioButton::new(rect);
            radio.set_text("Before");
            let widgets: Vec<Box<dyn Widget>> = vec![
                Box::new(Button::new("Before".to_string(), rect)),
                Box::new(checkbox),
                Box::new(radio),
                Box::new(Label::new("Before".to_string(), rect)),
            ];
            #[cfg(widgets_unstripped)]
            let widgets = {
                let mut widgets = widgets;
                widgets.push(Box::new(ToggleButton::new("Before".to_string(), rect)));
                widgets
            };
            for widget in widgets {
                let id = runtime::register(widget).expect("register widget");
                let set_text = |text: &str| {
                    runtime::with_widget_mut(id, |widget| {
                        widget_property_set(
                            widget,
                            "text",
                            CapabilityValue::String(text.to_string()),
                        )
                        .expect("text property");
                    })
                    .expect("mounted widget");
                };
                set_text("After");
                let calls = recorder.calls();
                assert!(
                    matches!(
                        &calls[calls.len().saturating_sub(2)..],
                        [Call::Node(node_id, state), Call::NameChanged(changed_id)]
                            if *node_id == id && *changed_id == id && state.label == "After"
                    ),
                    "updated accessible name must be submitted and announced: {calls:?}"
                );
                let count = calls.len();
                set_text("After");
                assert_eq!(recorder.calls().len(), count, "unchanged text is silent");
                assert!(runtime::unregister(id));
            }
        });
    }

    #[test]
    fn mounted_tooltip_change_refreshes_and_announces_the_name() {
        use crate::core::Rect;
        use crate::widget::base_widgets::button::Button;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let id = runtime::register(Box::new(Button::new(
                "Caption".to_string(),
                Rect::new(0, 0, 10, 10),
            )))
            .expect("register button");
            let set_tooltip = |text: &str| {
                runtime::with_widget_mut(id, |widget| widget.set_tooltip(text.to_string()))
                    .expect("mounted button");
            };
            set_tooltip("Helpful tooltip");
            let calls = recorder.calls();
            assert!(matches!(
                &calls[calls.len().saturating_sub(2)..],
                [Call::Node(node_id, state), Call::NameChanged(changed_id)]
                    if *node_id == id && *changed_id == id && state.label == "Helpful tooltip"
            ));
            let count = calls.len();
            set_tooltip("Helpful tooltip");
            assert_eq!(recorder.calls().len(), count, "unchanged tooltip is silent");
            set_tooltip("");
            let calls = recorder.calls();
            assert!(matches!(
                &calls[calls.len().saturating_sub(2)..],
                [Call::Node(node_id, state), Call::NameChanged(changed_id)]
                    if *node_id == id && *changed_id == id && state.label == "Caption"
            ));
            assert!(runtime::unregister(id));
        });
    }

    #[test]
    fn clearing_a_mounted_label_refreshes_and_announces_the_name() {
        use crate::core::Rect;
        use crate::widget::base_widgets::label::Label;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let id = runtime::register(Box::new(Label::new(
                "Caption".to_string(),
                Rect::new(0, 0, 10, 10),
            )))
            .expect("register label");
            let clear = || {
                runtime::with_widget_mut(id, |widget| {
                    let label =
                        (widget as &mut dyn std::any::Any).downcast_mut::<Label>().expect("label");
                    label.clear();
                })
                .expect("mounted label");
            };
            clear();
            let calls = recorder.calls();
            assert!(matches!(
                &calls[calls.len().saturating_sub(2)..],
                [Call::Node(node_id, state), Call::NameChanged(changed_id)]
                    if *node_id == id && *changed_id == id && state.label != "Caption"
            ));
            let count = calls.len();
            clear();
            assert_eq!(recorder.calls().len(), count, "already-empty text is silent");
            assert!(runtime::unregister(id));
        });
    }

    #[test]
    fn mounted_titles_and_tool_labels_refresh_and_announce_names() {
        use crate::core::Rect;
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::container_widgets::groupbox::GroupBox;
        #[cfg(full_widgets)]
        use crate::widget::menu_toolbar::tool_button::ToolButton;
        use crate::widget::window::Window;
        use crate::widget::{runtime, Widget};

        with_recording(|recorder| {
            let rect = Rect::new(0, 0, 10, 10);
            let mut group = GroupBox::new(rect);
            group.set_title("Before".to_string());
            let widgets: Vec<(Box<dyn Widget>, &str)> = vec![
                (Box::new(Window::new("Before".to_string(), rect)), "title"),
                (Box::new(group), "title"),
            ];
            #[cfg(full_widgets)]
            let widgets = {
                let mut widgets = widgets;
                widgets.push((Box::new(ToolButton::new("Before", rect)), "text"));
                widgets
            };
            for (widget, property) in widgets {
                let id = runtime::register(widget).expect("register widget");
                let set_name = |text: &str| {
                    runtime::with_widget_mut(id, |widget| {
                        widget_property_set(
                            widget,
                            property,
                            CapabilityValue::String(text.to_string()),
                        )
                        .expect("name property");
                    })
                    .expect("mounted widget");
                };
                set_name("After");
                let calls = recorder.calls();
                assert!(
                    matches!(
                        &calls[calls.len().saturating_sub(2)..],
                        [Call::Node(node_id, state), Call::NameChanged(changed_id)]
                            if *node_id == id && *changed_id == id && state.label == "After"
                    ),
                    "updated accessible name must be submitted and announced: {calls:?}"
                );
                let count = calls.len();
                set_name("After");
                assert_eq!(recorder.calls().len(), count, "unchanged name is silent");
                assert!(runtime::unregister(id));
            }
        });
    }

    #[test]
    fn mounted_numeric_values_refresh_and_announce_changes() {
        use crate::core::Rect;
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::display_widgets::progressbar::ProgressBar;
        use crate::widget::display_widgets::slider::Slider;
        use crate::widget::{runtime, Widget};

        with_recording(|recorder| {
            let rect = Rect::new(0, 0, 10, 10);
            let widgets: Vec<Box<dyn Widget>> =
                vec![Box::new(ProgressBar::new(rect)), Box::new(Slider::new(rect))];
            for widget in widgets {
                let id = runtime::register(widget).expect("register widget");
                let set_value = |value| {
                    runtime::with_widget_mut(id, |widget| {
                        widget_property_set(widget, "value", CapabilityValue::Int(value))
                    })
                    .expect("mounted widget")
                };
                set_value(50).expect("set value");
                let calls = recorder.calls();
                assert!(
                    matches!(
                        &calls[calls.len().saturating_sub(2)..],
                        [Call::Node(node_id, state), Call::Value(changed_id)]
                            if *node_id == id && *changed_id == id && state.value == "50"
                    ),
                    "updated value must be submitted and announced: {calls:?}"
                );
                let count = calls.len();
                set_value(50).expect("set unchanged value");
                assert_eq!(recorder.calls().len(), count, "unchanged value is silent");
                assert!(set_value(200).is_err(), "property reports the clamped input");
                let calls = recorder.calls();
                assert!(
                    matches!(
                        &calls[calls.len().saturating_sub(2)..],
                        [Call::Node(node_id, state), Call::Value(changed_id)]
                            if *node_id == id && *changed_id == id && state.value == "100"
                    ),
                    "clamped value must reach the bridge: {calls:?}"
                );
                assert!(runtime::unregister(id));
            }
        });
    }

    #[test]
    fn mounted_range_displays_announce_value_and_range_clamps() {
        use crate::core::Rect;
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::display_widgets::arc::Arc as ArcWidget;
        use crate::widget::display_widgets::meter::Meter;
        use crate::widget::display_widgets::scrollbar::ScrollBar;
        use crate::widget::{runtime, Widget};

        with_recording(|recorder| {
            let rect = Rect::new(0, 0, 10, 10);
            let widgets: Vec<Box<dyn Widget>> = vec![
                Box::new(ArcWidget::new(rect)),
                Box::new(Meter::new(rect)),
                Box::new(ScrollBar::new(rect)),
            ];
            for widget in widgets {
                let id = runtime::register(widget).expect("register widget");
                let set = |property, value| {
                    runtime::with_widget_mut(id, |widget| {
                        widget_property_set(widget, property, CapabilityValue::Int(value))
                            .expect("numeric property");
                    })
                    .expect("mounted widget");
                };
                let assert_value = |expected: &str| {
                    let calls = recorder.calls();
                    assert!(
                        matches!(
                            &calls[calls.len().saturating_sub(2)..],
                            [Call::Node(node_id, state), Call::Value(changed_id)]
                                if *node_id == id && *changed_id == id && state.value == expected
                        ),
                        "updated value must reach the bridge: {calls:?}"
                    );
                };
                set("value", 50);
                assert_value("50");
                let count = recorder.calls().len();
                set("value", 50);
                assert_eq!(recorder.calls().len(), count, "unchanged value is silent");
                set("maximum", 20);
                assert_value("20");
                assert!(runtime::unregister(id));
            }
        });
    }

    #[test]
    fn meter_announces_only_changes_to_its_exposed_integer_value() {
        use crate::core::Rect;
        use crate::widget::display_widgets::meter::Meter;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let id = runtime::register(Box::new(Meter::new(Rect::new(0, 0, 10, 10))))
                .expect("register meter");
            let set = |value| {
                runtime::with_widget_mut(id, |widget| {
                    (widget as &mut dyn std::any::Any)
                        .downcast_mut::<Meter>()
                        .expect("meter")
                        .set_value_exact(value);
                })
                .expect("mounted meter");
            };
            let before = recorder.calls().len();
            set(0.1);
            assert_eq!(recorder.calls().len(), before, "same rounded value is silent");
            set(0.6);
            let calls = recorder.calls();
            assert!(matches!(
                &calls[calls.len().saturating_sub(2)..],
                [Call::Node(node_id, state), Call::Value(changed_id)]
                    if *node_id == id && *changed_id == id && state.value == "1"
            ));
            assert!(runtime::unregister(id));
        });
    }

    #[test]
    fn signed_arc_reports_its_published_offset_value() {
        use crate::core::Rect;
        use crate::widget::display_widgets::arc::Arc as ArcWidget;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let id = runtime::register(Box::new(ArcWidget::new(Rect::new(0, 0, 10, 10))))
                .expect("register arc");
            let drive = |f: &dyn Fn(&mut ArcWidget)| {
                runtime::with_widget_mut(id, |widget| {
                    let arc = (widget as &mut dyn std::any::Any)
                        .downcast_mut::<ArcWidget>()
                        .expect("arc");
                    f(arc);
                })
                .expect("mounted arc");
            };
            let assert_value = |expected: &str| {
                let calls = recorder.calls();
                assert!(matches!(
                    &calls[calls.len().saturating_sub(2)..],
                    [Call::Node(node_id, state), Call::Value(changed_id)]
                        if *node_id == id && *changed_id == id && state.value == expected
                ));
            };
            drive(&|arc| arc.set_range_signed(-40, 40));
            assert_value("40");
            drive(&|arc| arc.set_signed_value(-30));
            assert_value("10");
            assert!(runtime::unregister(id));
        });
    }

    #[cfg(widgets_unstripped)]
    #[test]
    fn number_picker_announces_direct_scrolled_and_resnapped_values() {
        use crate::core::{Point, Rect};
        use crate::event::{Event, EventHandler};
        use crate::widget::input_widgets::number_picker::NumberPicker;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let id = runtime::register(Box::new(NumberPicker::new(Rect::new(0, 0, 80, 200))))
                .expect("register number picker");
            let calls = recorder.calls();
            assert!(calls.iter().any(|call| matches!(
                call,
                Call::Node(node_id, state) if *node_id == id && state.role == A11yRole::SpinButton
            )), "number picker must expose its spin-button role: {calls:?}");
            assert_eq!(
                runtime::with_widget(id, |widget| widget.accessible_role()),
                Some(crate::platform::accessibility::AccessibleRole::SpinButton)
            );
            let drive = |f: &dyn Fn(&mut NumberPicker)| {
                runtime::with_widget_mut(id, |widget| {
                    let picker = (widget as &mut dyn std::any::Any)
                        .downcast_mut::<NumberPicker>()
                        .expect("number picker");
                    f(picker);
                })
                .expect("mounted number picker");
            };
            let assert_value = |expected: &str| {
                let calls = recorder.calls();
                assert!(
                    matches!(
                        &calls[calls.len().saturating_sub(2)..],
                        [Call::Node(node_id, state), Call::Value(changed_id)]
                            if *node_id == id && *changed_id == id && state.value == expected
                    ),
                    "updated number picker value must reach the bridge: {calls:?}"
                );
            };
            drive(&|picker| picker.set_value(25));
            assert_value("25");
            drive(&|picker| {
                assert!(picker.scroll_rows(1));
            });
            assert_value("26");
            drive(&|picker| picker.set_step(5));
            assert_value("25");
            drive(&|picker| picker.set_range(0, 20));
            assert_value("20");
            drive(&|picker| {
                let start = Point::new(30, 100);
                picker.handle_event(&Event::MousePress { pos: start, button: 1, modifiers: 0 });
                picker.handle_event(&Event::MouseMove {
                    pos: Point::new(start.x, start.y + picker.row_height() as i32 + 6),
                });
            });
            assert_value("15");
            assert!(runtime::unregister(id));
        });
    }

    #[cfg(widgets_unstripped)]
    #[test]
    fn fractional_rating_changes_refresh_the_accessible_value() {
        use crate::core::Rect;
        use crate::widget::display_widgets::rating::Rating;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let id = runtime::register(Box::new(Rating::new(Rect::new(0, 0, 100, 20))))
                .expect("register rating");
            let drive = |f: &dyn Fn(&mut Rating)| {
                runtime::with_widget_mut(id, |widget| {
                    let rating = (widget as &mut dyn std::any::Any)
                        .downcast_mut::<Rating>()
                        .expect("rating");
                    f(rating);
                })
                .expect("mounted rating");
            };
            let assert_value = |expected: &str| {
                let calls = recorder.calls();
                assert!(
                    matches!(calls.last(), Some(Call::Value(changed_id)) if *changed_id == id)
                        && calls
                            .iter()
                            .rev()
                            .find_map(|call| match call {
                                Call::Node(node_id, state) if *node_id == id => Some(&state.value),
                                _ => None,
                            })
                            .is_some_and(|value| value == expected),
                    "updated rating must reach the bridge: {calls:?}"
                );
            };
            drive(&|rating| rating.set_rating_exact(0.25));
            assert_value("0.25");
            let before = recorder.calls().len();
            drive(&|rating| rating.set_rating_exact(0.25));
            assert_eq!(recorder.calls().len(), before);
            drive(&|rating| rating.set_rating_exact(4.5));
            assert_value("4.5");
            drive(&|rating| rating.set_max_rating(3));
            assert_value("3");
            assert!(runtime::unregister(id));
        });
    }

    #[cfg(widgets_unstripped)]
    #[test]
    fn numeric_displays_progress_circle_updates_accessible_value() {
        use crate::core::Rect;
        use crate::widget::display_widgets::progress_circle::ProgressCircle;
        use crate::widget::{runtime, Widget};

        with_recording(|recorder| {
            let id = runtime::register(Box::new(ProgressCircle::new(Rect::new(0, 0, 40, 40))))
                .expect("register progress circle");
            let drive = |f: &dyn Fn(&mut ProgressCircle)| {
                runtime::with_widget_mut(id, |widget| {
                    f((widget as &mut dyn std::any::Any)
                        .downcast_mut::<ProgressCircle>()
                        .expect("progress circle"));
                })
                .expect("mounted progress circle");
            };
            let assert_value = |expected: &str| {
                let calls = recorder.calls();
                assert!(
                    matches!(
                        &calls[calls.len().saturating_sub(2)..],
                        [Call::Node(node_id, state), Call::Value(changed_id)]
                            if *node_id == id && *changed_id == id && state.value == expected
                    ),
                    "progress circle value must reach the bridge: {calls:?}"
                );
            };
            drive(&|circle| circle.set_value(0.5));
            assert_value("0.5");
            let count = recorder.calls().len();
            drive(&|circle| circle.set_value(0.5));
            assert_eq!(recorder.calls().len(), count);
            drive(&|circle| circle.set_enabled(false));
            drive(&|circle| circle.set_value(2.0));
            assert_value("1");
            assert!(runtime::unregister(id));
        });
    }

    #[cfg(widgets_unstripped)]
    #[test]
    fn numeric_displays_lcd_updates_accessible_value() {
        use crate::core::Rect;
        use crate::widget::display_widgets::lcd_number::LCDNumber;
        use crate::widget::{runtime, Widget};

        with_recording(|recorder| {
            let id = runtime::register(Box::new(LCDNumber::new(Rect::new(0, 0, 80, 30))))
                .expect("register lcd");
            let drive = |f: &dyn Fn(&mut LCDNumber)| {
                runtime::with_widget_mut(id, |widget| {
                    f((widget as &mut dyn std::any::Any).downcast_mut::<LCDNumber>().expect("lcd"));
                })
                .expect("mounted lcd");
            };
            let assert_value = |expected: &str| {
                let calls = recorder.calls();
                assert!(
                    matches!(
                        &calls[calls.len().saturating_sub(2)..],
                        [Call::Node(node_id, state), Call::Value(changed_id)]
                            if *node_id == id && *changed_id == id && state.value == expected
                    ),
                    "lcd value must reach the bridge: {calls:?}"
                );
            };
            drive(&|lcd| lcd.set_value(42.5));
            assert_value("42.5");
            let count = recorder.calls().len();
            drive(&|lcd| lcd.set_value(42.5));
            assert_eq!(recorder.calls().len(), count);
            drive(&|lcd| lcd.set_enabled(false));
            drive(&|lcd| lcd.set_max_value(20.0));
            assert_value("20");
            assert!(runtime::unregister(id));
        });
    }

    #[test]
    fn mounted_slider_action_and_range_clamp_announce_values() {
        use crate::core::Rect;
        use crate::widget::display_widgets::slider::{Slider, SliderAction};
        use crate::widget::runtime;

        with_recording(|recorder| {
            let id = runtime::register(Box::new(Slider::new(Rect::new(0, 0, 10, 10))))
                .expect("register slider");
            let drive = |f: &dyn Fn(&mut Slider)| {
                runtime::with_widget_mut(id, |widget| {
                    let slider = (widget as &mut dyn std::any::Any)
                        .downcast_mut::<Slider>()
                        .expect("slider");
                    f(slider);
                })
                .expect("mounted slider");
            };
            let assert_value = |expected: &str| {
                let calls = recorder.calls();
                assert!(
                    matches!(
                        &calls[calls.len().saturating_sub(2)..],
                        [Call::Node(node_id, state), Call::Value(changed_id)]
                            if *node_id == id && *changed_id == id && state.value == expected
                    ),
                    "updated slider value must reach the bridge: {calls:?}"
                );
            };
            drive(&|slider| slider.trigger_action(SliderAction::SliderSingleStepAdd));
            assert_value("1");
            drive(&|slider| slider.set_value(50));
            assert_value("50");
            drive(&|slider| slider.set_maximum(20));
            assert_value("20");
            assert!(runtime::unregister(id));
        });
    }

    #[test]
    fn linked_numeric_controls_refresh_both_accessible_values() {
        use crate::core::Rect;
        use crate::widget::display_widgets::slider::{LinkMode, Slider};
        use crate::widget::input_widgets::spinbox::SpinBox;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let rect = Rect::new(0, 0, 10, 10);
            let spin = SpinBox::new(rect);
            let mut slider = Slider::new(rect);
            slider.bind_to_spin_box(&spin);
            slider.set_link_mode(LinkMode::TwoWay);
            let spin_id = runtime::register(Box::new(spin)).expect("register spin box");
            let slider_id = runtime::register(Box::new(slider)).expect("register slider");
            let assert_value = |id, expected: &str| {
                let calls = recorder.calls();
                let state = calls.iter().rev().find_map(|call| match call {
                    Call::Node(node_id, state) if *node_id == id => Some(state),
                    _ => None,
                });
                assert_eq!(state.expect("submitted node").value, expected, "calls: {calls:?}");
                assert!(calls.contains(&Call::Value(id)), "missing value notification: {calls:?}");
            };
            let value_count =
                |id| recorder.calls().iter().filter(|call| **call == Call::Value(id)).count();
            runtime::with_widget_mut(spin_id, |widget| {
                (widget as &mut dyn std::any::Any)
                    .downcast_mut::<SpinBox>()
                    .expect("spin box")
                    .set_value(25);
            })
            .expect("mounted spin box");
            assert_value(spin_id, "25");
            assert_value(slider_id, "25");
            let spin_before = value_count(spin_id);
            let slider_before = value_count(slider_id);
            runtime::with_widget_mut(slider_id, |widget| {
                (widget as &mut dyn std::any::Any)
                    .downcast_mut::<Slider>()
                    .expect("slider")
                    .set_value(50);
            })
            .expect("mounted slider");
            assert_value(slider_id, "50");
            assert_value(spin_id, "50");
            assert_eq!(value_count(slider_id), slider_before + 1);
            assert_eq!(value_count(spin_id), spin_before + 1);
            runtime::with_widget_mut(slider_id, |widget| {
                (widget as &mut dyn std::any::Any)
                    .downcast_mut::<Slider>()
                    .expect("slider")
                    .set_link_mode(LinkMode::OneWay);
            })
            .expect("mounted slider");
            let slider_before = value_count(slider_id);
            runtime::with_widget_mut(spin_id, |widget| {
                (widget as &mut dyn std::any::Any)
                    .downcast_mut::<SpinBox>()
                    .expect("spin box")
                    .set_value(60);
            })
            .expect("mounted spin box");
            assert_value(spin_id, "60");
            assert_eq!(
                value_count(slider_id),
                slider_before,
                "one-way link must not notify slider"
            );
            assert_value(slider_id, "50");
            assert!(runtime::unregister(slider_id));
            assert!(runtime::unregister(spin_id));
        });
    }

    #[test]
    fn spinbox_precision_changes_refresh_accessible_value() {
        use crate::core::Rect;
        use crate::widget::input_widgets::spinbox::SpinBox;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let mut spin = SpinBox::new(Rect::new(0, 0, 10, 10));
            spin.set_decimals(2);
            spin.set_value_f64(1.25);
            let id = runtime::register(Box::new(spin)).expect("register spin box");
            runtime::with_widget_mut(id, |widget| {
                (widget as &mut dyn std::any::Any)
                    .downcast_mut::<SpinBox>()
                    .expect("spin box")
                    .set_decimals(1);
            })
            .expect("mounted spin box");
            let calls = recorder.calls();
            assert!(
                matches!(
                    &calls[calls.len().saturating_sub(2)..],
                    [Call::Node(node_id, state), Call::Value(changed_id)]
                        if *node_id == id && *changed_id == id && state.value == "1.2"
                ),
                "rounded value must reach the bridge: {calls:?}"
            );
            assert!(runtime::unregister(id));
        });
    }

    #[test]
    fn spinbox_defers_accessible_notification_with_keyboard_tracking() {
        use crate::core::Rect;
        use crate::widget::input_widgets::spinbox::SpinBox;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let id = runtime::register(Box::new(SpinBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register spin box");
            let drive = |f: &dyn Fn(&mut SpinBox)| {
                runtime::with_widget_mut(id, |widget| {
                    let spin = (widget as &mut dyn std::any::Any)
                        .downcast_mut::<SpinBox>()
                        .expect("spin box");
                    f(spin);
                })
                .expect("mounted spin box");
            };
            drive(&|spin| {
                spin.set_keyboard_tracking(false);
                spin.begin_edit();
            });
            let before = recorder.calls().len();
            drive(&|spin| spin.step_up());
            assert_eq!(recorder.calls().len(), before, "deferred step must stay silent");
            drive(&|spin| spin.cancel_edit());
            let calls = recorder.calls();
            assert!(matches!(
                &calls[calls.len().saturating_sub(2)..],
                [Call::Node(node_id, state), Call::Value(changed_id)]
                    if *node_id == id && *changed_id == id && state.value == "1"
            ));
            assert!(runtime::unregister(id));
        });
    }

    #[test]
    fn protected_line_edit_text_is_not_used_as_its_name() {
        use crate::core::Rect;
        use crate::widget::input_widgets::text_entry::lineedit::{EchoMode, LineEdit};
        use crate::widget::runtime;

        with_recording(|recorder| {
            for mode in [EchoMode::Password, EchoMode::NoEcho] {
                let mut field = LineEdit::new(Rect::new(0, 0, 10, 10));
                field.set_echo_mode(mode);
                field.set_text("synthetic-secret");
                let id = runtime::register(Box::new(field)).expect("register field");
                let calls = recorder.calls();
                let state = calls.iter().find_map(|call| match call {
                    Call::Node(node_id, state) if *node_id == id => Some(state),
                    _ => None,
                });
                let state = state.expect("submitted field");
                assert!(!state.label.contains("synthetic-secret"), "password exposed: {state:?}");
                assert!(!state.value.contains("synthetic-secret"), "password exposed: {state:?}");
                assert!(runtime::unregister(id));
            }
        });
    }

    #[test]
    fn changing_echo_mode_refreshes_mounted_accessible_name() {
        use crate::core::Rect;
        use crate::widget::input_widgets::text_entry::lineedit::{EchoMode, LineEdit};
        use crate::widget::runtime;

        with_recording(|recorder| {
            let mut field = LineEdit::new(Rect::new(0, 0, 10, 10));
            field.set_text("synthetic-secret");
            let id = runtime::register(Box::new(field)).expect("register field");
            let set_mode = |mode| {
                runtime::with_widget_mut(id, |widget| {
                    (widget as &mut dyn std::any::Any)
                        .downcast_mut::<LineEdit>()
                        .expect("line edit")
                        .set_echo_mode(mode);
                })
                .expect("mounted field");
            };
            set_mode(EchoMode::Password);
            let calls = recorder.calls();
            assert!(
                matches!(
                    &calls[calls.len().saturating_sub(2)..],
                    [Call::Node(node_id, state), Call::NameChanged(changed_id)]
                        if *node_id == id && *changed_id == id
                            && !state.label.contains("synthetic-secret")
                ),
                "mode change must replace and announce the old name: {calls:?}"
            );
            runtime::with_widget_mut(id, |widget| widget.set_tooltip("Account".to_string()))
                .expect("mounted field");
            let calls = recorder.calls();
            assert!(matches!(
                &calls[calls.len().saturating_sub(2)..],
                [Call::Node(node_id, state), Call::NameChanged(changed_id)]
                    if *node_id == id && *changed_id == id && state.label == "Account"
            ));
            runtime::with_widget_mut(id, |widget| widget.set_tooltip(String::new()))
                .expect("mounted field");
            set_mode(EchoMode::Normal);
            let calls = recorder.calls();
            assert!(matches!(
                &calls[calls.len().saturating_sub(2)..],
                [Call::Node(node_id, state), Call::NameChanged(changed_id)]
                    if *node_id == id && *changed_id == id && state.label == "synthetic-secret"
            ));
            assert!(runtime::unregister(id));
        });
    }

    #[cfg(not(alloc_frugal))]
    #[test]
    fn child_list_changes_refresh_the_mounted_parent_snapshot() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::{runtime, Widget};

        with_recording(|recorder| {
            let first = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register first child");
            let second = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register second child");
            let mut parent = CheckBox::new(Rect::new(0, 0, 20, 20));
            parent.add_child(first);
            let parent = runtime::register(Box::new(parent)).expect("register parent");
            let children = || {
                recorder.calls().into_iter().rev().find_map(|call| match call {
                    Call::Node(id, state) if id == parent => Some(state.children),
                    _ => None,
                })
            };
            assert_eq!(children(), Some(vec![first]), "initial children reach the bridge");
            runtime::with_widget_mut(parent, |widget| widget.add_child(second)).expect("parent");
            assert_eq!(children(), Some(vec![first, second]), "addition reaches the bridge");
            runtime::with_widget_mut(parent, |widget| widget.remove_child(first)).expect("parent");
            assert_eq!(children(), Some(vec![second]), "removal reaches the bridge");
            runtime::with_widget_mut(parent, |widget| {
                assert!(widget.base_mut().replace_child_linked(second, first));
            })
            .expect("parent");
            assert_eq!(children(), Some(vec![first]), "replacement reaches the bridge");
            assert!(runtime::unregister(first));
            assert_eq!(children(), Some(Vec::new()), "unmount reaches the bridge");
            assert!(runtime::unregister(second));
            assert!(runtime::unregister(parent));
        });
    }

    #[test]
    fn focus_transitions_refresh_both_widget_snapshots() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let first = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register first");
            let second = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register second");
            let focused = |id| {
                recorder.calls().into_iter().rev().find_map(|call| match call {
                    Call::Node(node_id, state) if node_id == id => Some(state.focused),
                    _ => None,
                })
            };
            assert!(runtime::focus_widget(first));
            assert_eq!(focused(first), Some(true));
            assert!(runtime::focus_widget(second));
            assert_eq!(focused(first), Some(false));
            assert_eq!(focused(second), Some(true));
            assert!(runtime::clear_focus());
            assert_eq!(focused(second), Some(false));
            assert!(runtime::report_state(first, runtime::StateFact::Focused(true)));
            assert_eq!(focused(first), Some(true), "native focus reaches the snapshot");
            assert!(runtime::report_state(first, runtime::StateFact::Focused(false)));
            assert_eq!(focused(first), Some(false), "native focus loss reaches the snapshot");
            assert!(runtime::focus_widget(first));
            runtime::with_widget_mut(first, |_| {
                assert!(runtime::focus_widget(second));
            })
            .expect("mutate focused widget");
            assert_eq!(focused(first), Some(false), "borrowed widget loses focus after return");
            assert_eq!(focused(second), Some(true));
            assert!(runtime::clear_focus());
            let calls = recorder.calls();
            assert!(calls.contains(&Call::Focus(first)));
            assert!(calls.contains(&Call::Focus(second)));
            assert!(runtime::unregister(first));
            assert!(runtime::unregister(second));
        });
    }

    #[test]
    fn reentrant_focus_move_does_not_leave_the_original_snapshot_focused() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let first = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register first");
            let second = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register second");
            assert!(runtime::subscribe_focus(first, true, move || {
                assert!(runtime::focus_widget(second));
            }));
            assert!(runtime::focus_widget(first));
            assert_eq!(runtime::focused_widget(), Some(second));
            let latest = |id| {
                recorder.calls().into_iter().rev().find_map(|call| match call {
                    Call::Node(node_id, state) if node_id == id => Some(state.focused),
                    _ => None,
                })
            };
            assert_eq!(latest(first), Some(false));
            assert_eq!(latest(second), Some(true));
            assert!(runtime::clear_focus());
            assert!(runtime::unregister(first));
            assert!(runtime::unregister(second));
        });
    }

    #[test]
    fn reentrant_focus_return_does_not_announce_a_superseded_target() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let first = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register first");
            let second = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register second");
            assert!(runtime::focus_widget(first));
            assert!(runtime::subscribe_focus(first, false, move || {
                assert!(runtime::focus_widget(first));
            }));
            assert!(runtime::focus_widget(second));
            assert_eq!(runtime::focused_widget(), Some(first));
            let calls = recorder.calls();
            let latest = |id| {
                calls.iter().rev().find_map(|call| match call {
                    Call::Node(node_id, state) if *node_id == id => Some(state.focused),
                    _ => None,
                })
            };
            assert_eq!(latest(first), Some(true));
            assert_eq!(latest(second), Some(false));
            assert!(!calls.contains(&Call::Focus(second)));
            assert!(runtime::unregister(first));
            assert!(runtime::unregister(second));
        });
    }

    #[test]
    fn focus_manager_updates_snapshot_without_a_base_event_handler() {
        use crate::core::Rect;
        use crate::event::{Event, EventHandler};
        use crate::widget::{runtime, BaseWidget, Widget, WidgetKind};

        struct CustomWidget {
            base: BaseWidget,
            events: usize,
        }
        impl Widget for CustomWidget {
            fn base(&self) -> &BaseWidget {
                &self.base
            }
            fn base_mut(&mut self) -> &mut BaseWidget {
                &mut self.base
            }
        }
        impl EventHandler for CustomWidget {
            fn handle_event(&mut self, _event: &Event) {
                self.events += 1;
            }
        }
        with_recording(|recorder| {
            let id = runtime::register(Box::new(CustomWidget {
                base: BaseWidget::new(WidgetKind::Panel, Rect::new(0, 0, 10, 10), "custom"),
                events: 0,
            }))
            .expect("register custom widget");
            let focused = || {
                recorder.calls().into_iter().rev().find_map(|call| match call {
                    Call::Node(node_id, state) if node_id == id => Some(state.focused),
                    _ => None,
                })
            };
            assert!(runtime::focus_widget(id));
            assert_eq!(focused(), Some(true));
            submit_value_changed(id);
            assert_eq!(focused(), Some(true), "other updates must retain real focus");
            assert!(runtime::clear_focus());
            assert_eq!(focused(), Some(false));
            assert!(runtime::unregister(id));
        });
    }

    #[test]
    fn entering_modal_clears_the_previous_accessibility_focus() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let outside = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register outside");
            let modal = runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                .expect("register modal");
            assert!(runtime::focus_widget(outside));
            assert!(runtime::enter_modal(modal));
            assert!(runtime::focus_widget(modal));
            let latest = recorder.calls().into_iter().rev().find_map(|call| match call {
                Call::Node(id, state) if id == outside => Some(state.focused),
                _ => None,
            });
            assert_eq!(latest, Some(false), "blocked previous owner must lose focus");
            assert!(runtime::exit_modal(modal));
            assert!(runtime::clear_focus());
            assert!(runtime::unregister(outside));
            assert!(runtime::unregister(modal));
        });
    }

    fn assert_exclusive_pair_updates_accessibility(
        first: Box<dyn crate::widget::Widget>,
        second: Box<dyn crate::widget::Widget>,
    ) {
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let first_id = 9_000_001;
            let second_id = 9_000_002;
            assert_ne!(first.id(), first_id);
            assert_ne!(second.id(), second_id);
            runtime::register_with_id(first, first_id).expect("register first");
            runtime::register_with_id(second, second_id).expect("register second");

            let set_checked = |id| {
                runtime::with_widget_mut(id, |widget| {
                    widget_property_set(widget, "checked", CapabilityValue::Bool(true))
                        .expect("checked property");
                })
                .expect("mounted widget");
            };
            let last_checked = |id| {
                recorder.calls().into_iter().rev().find_map(|call| match call {
                    Call::Node(node_id, state) if node_id == id => state.checked,
                    _ => None,
                })
            };
            set_checked(first_id);
            assert_eq!(last_checked(first_id), Some(true), "first selection reaches bridge");
            set_checked(second_id);
            assert_eq!(last_checked(first_id), Some(false), "displaced peer reaches bridge");
            assert_eq!(last_checked(second_id), Some(true), "new selection reaches bridge");
            let before = recorder.calls().len();
            set_checked(second_id);
            assert_eq!(recorder.calls().len(), before, "repeated selection is silent");
            assert!(runtime::unregister(first_id));
            assert!(runtime::unregister(second_id));
        });
    }

    #[test]
    fn exclusive_checkbox_changes_reach_the_accessibility_bridge() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::Widget;

        let mut first = CheckBox::new(Rect::new(0, 0, 10, 10));
        let mut second = CheckBox::new(Rect::new(0, 20, 10, 10));
        first.set_parent(Some(8_000_001));
        second.set_parent(Some(8_000_001));
        first.set_auto_exclusive(true);
        second.set_auto_exclusive(true);
        assert_exclusive_pair_updates_accessibility(Box::new(first), Box::new(second));
    }

    #[test]
    fn exclusive_radio_changes_reach_the_accessibility_bridge() {
        use crate::core::Rect;
        use crate::widget::base_widgets::radiobutton::RadioButton;

        let mut first = RadioButton::new(Rect::new(0, 0, 10, 10));
        let mut second = RadioButton::new(Rect::new(0, 20, 10, 10));
        first.set_group_id(Some("a11y-radio".to_string()));
        second.set_group_id(Some("a11y-radio".to_string()));
        assert_exclusive_pair_updates_accessibility(Box::new(first), Box::new(second));
    }

    #[cfg(widgets_unstripped)]
    #[test]
    fn exclusive_toggle_changes_reach_the_accessibility_bridge() {
        use crate::core::Rect;
        use crate::widget::base_widgets::toggle_button::ToggleButton;

        let mut first = ToggleButton::new("first".to_string(), Rect::new(0, 0, 10, 10));
        let mut second = ToggleButton::new("second".to_string(), Rect::new(0, 20, 10, 10));
        first.set_group_id(Some("a11y-toggle".to_string()));
        second.set_group_id(Some("a11y-toggle".to_string()));
        first.set_auto_exclusive(true);
        second.set_auto_exclusive(true);
        assert_exclusive_pair_updates_accessibility(Box::new(first), Box::new(second));
    }

    fn assert_departing_exclusive_peer_updates_accessibility(
        mut first: Box<dyn crate::widget::Widget>,
        mut second: Box<dyn crate::widget::Widget>,
    ) {
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::runtime;

        with_recording(|recorder| {
            for widget in [&mut first, &mut second] {
                widget.set_parent(Some(8_000_003));
                widget_property_set(widget.as_mut(), "auto_exclusive", CapabilityValue::Bool(true))
                    .expect("auto exclusive");
                widget_property_set(widget.as_mut(), "checked", CapabilityValue::Bool(true))
                    .expect("checked");
            }
            let first_id = runtime::register(first).expect("first");
            let second_id = runtime::register(second).expect("second");
            let latest = || {
                recorder.calls().into_iter().rev().find_map(|call| match call {
                    Call::Node(id, state) if id == first_id => state.checked,
                    _ => None,
                })
            };
            assert_eq!(latest(), Some(false), "peer was displaced before mount");
            runtime::with_widget_mut(first_id, |widget| widget.set_parent(None))
                .expect("first is mounted");
            assert_eq!(latest(), Some(true), "leaving the group restores its checked state");
            runtime::with_widget_mut(first_id, |widget| widget.set_parent(Some(8_000_003)))
                .expect("first is mounted");
            assert_eq!(latest(), Some(false), "rejoining the selected group displaces it");
            runtime::with_widget_mut(first_id, |widget| {
                widget_property_set(widget, "auto_exclusive", CapabilityValue::Bool(false))
                    .expect("disable auto exclusive");
            })
            .expect("first is mounted");
            assert_eq!(latest(), Some(true), "disabling exclusivity restores its checked state");
            assert!(runtime::unregister(first_id));
            assert!(runtime::unregister(second_id));
        });
    }

    #[test]
    fn exclusive_peer_departure_refreshes_checkbox_and_radio() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::base_widgets::radiobutton::RadioButton;

        assert_departing_exclusive_peer_updates_accessibility(
            Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))),
            Box::new(CheckBox::new(Rect::new(0, 20, 10, 10))),
        );
        assert_departing_exclusive_peer_updates_accessibility(
            Box::new(RadioButton::new(Rect::new(0, 0, 10, 10))),
            Box::new(RadioButton::new(Rect::new(0, 20, 10, 10))),
        );
    }

    #[cfg(widgets_unstripped)]
    #[test]
    fn exclusive_peer_departure_refreshes_toggle() {
        use crate::core::Rect;
        use crate::widget::base_widgets::toggle_button::ToggleButton;

        assert_departing_exclusive_peer_updates_accessibility(
            Box::new(ToggleButton::new("first".to_string(), Rect::new(0, 0, 10, 10))),
            Box::new(ToggleButton::new("second".to_string(), Rect::new(0, 20, 10, 10))),
        );
    }

    #[test]
    fn a_borrowed_exclusive_peer_is_refreshed_after_selection_moves() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::{runtime, Widget};

        with_recording(|recorder| {
            let mut first = CheckBox::new(Rect::new(0, 0, 10, 10));
            let mut second = CheckBox::new(Rect::new(0, 20, 10, 10));
            first.set_parent(Some(8_000_002));
            second.set_parent(Some(8_000_002));
            first.set_auto_exclusive(true);
            second.set_auto_exclusive(true);
            first.set_checked(true);
            let first_id = runtime::register(Box::new(first)).expect("first");
            let second_id = runtime::register(Box::new(second)).expect("second");
            runtime::with_widget_mut(first_id, |_| {
                runtime::with_widget_mut(second_id, |widget| {
                    widget_property_set(widget, "checked", CapabilityValue::Bool(true))
                        .expect("checked property");
                })
                .expect("second is mounted");
            })
            .expect("first is mounted");
            let calls = recorder.calls();
            let first = calls.iter().rev().find_map(|call| match call {
                Call::Node(id, state) if *id == first_id => Some(state),
                _ => None,
            });
            assert_eq!(first.expect("first node").checked, Some(false));
            assert!(runtime::unregister(first_id));
            assert!(runtime::unregister(second_id));
        });
    }

    #[test]
    fn partially_checked_state_is_submitted_without_a_redundant_notification() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::runtime;

        with_recording(|recorder| {
            let mut checkbox = CheckBox::new(Rect::new(0, 0, 10, 10));
            checkbox.set_tristate_enabled(true);
            let id = runtime::register(Box::new(checkbox)).expect("checkbox");
            let set_partial = || {
                runtime::with_widget_mut(id, |widget| {
                    widget_property_set(
                        widget,
                        "state",
                        CapabilityValue::String("partially_checked".to_string()),
                    )
                    .expect("partial state");
                })
                .expect("mounted checkbox");
            };
            set_partial();
            let calls = recorder.calls();
            assert!(matches!(
                &calls[calls.len() - 2..],
                [Call::Node(node_id, state), Call::State(changed_id)]
                    if *node_id == id && *changed_id == id
                        && state.checked == Some(true) && state.mixed
            ));
            set_partial();
            assert_eq!(recorder.calls().len(), calls.len());
            assert!(runtime::unregister(id));
        });
    }

    #[cfg(full_widgets)]
    #[test]
    fn optional_checkability_updates_the_bridge() {
        use crate::core::Rect;
        use crate::widget::capability::properties_trait::widget_property_set;
        use crate::widget::capability::types::CapabilityValue;
        use crate::widget::container_widgets::groupbox::GroupBox;
        use crate::widget::menu_toolbar::tool_button::ToolButton;
        use crate::widget::{runtime, Widget};

        with_recording(|recorder| {
            let widgets: Vec<Box<dyn Widget>> = vec![
                Box::new(GroupBox::new(Rect::new(0, 0, 20, 20))),
                Box::new(ToolButton::new("tool", Rect::new(0, 0, 20, 20))),
            ];
            for widget in widgets {
                let id = runtime::register(widget).expect("register widget");
                let latest = || {
                    recorder
                        .calls()
                        .into_iter()
                        .rev()
                        .find_map(|call| match call {
                            Call::Node(node_id, state) if node_id == id => Some(state),
                            _ => None,
                        })
                        .expect("node")
                };
                let set = |property, value| {
                    runtime::with_widget_mut(id, |widget| {
                        widget_property_set(widget, property, CapabilityValue::Bool(value))
                            .expect("property");
                    })
                    .expect("mounted widget");
                };
                assert_eq!(latest().checked, None);
                set("checkable", true);
                let initial = latest().checked.expect("checkable widget");
                set("checked", !initial);
                assert_eq!(latest().checked, Some(!initial));
                let before = recorder.calls().len();
                set("checked", !initial);
                assert_eq!(recorder.calls().len(), before);
                set("checkable", false);
                assert_eq!(latest().checked, None);
                assert!(runtime::unregister(id));
            }
        });
    }

    #[test]
    fn event_dispatch_refreshes_before_queued_state_and_value_notifications() {
        use crate::core::Rect;
        use crate::event::{Event, EventHandler};
        use crate::widget::{BaseWidget, Widget, WidgetKind};

        struct ChangingWidget {
            base: BaseWidget,
            value: String,
        }
        impl Widget for ChangingWidget {
            fn base(&self) -> &BaseWidget {
                &self.base
            }
            fn base_mut(&mut self) -> &mut BaseWidget {
                &mut self.base
            }
            fn accessible_value(&self) -> String {
                self.value.clone()
            }
        }
        impl EventHandler for ChangingWidget {
            fn handle_event(&mut self, _event: &Event) {
                self.value = "updated".to_string();
                let id = crate::widget::runtime::registry_id_of(self.base.id()).expect("mounted");
                submit_value_changed(id);
                #[cfg(not(alloc_frugal))]
                self.base.add_child(42);
                self.set_enabled(false);
                submit_value_changed(id);
            }
        }

        with_recording(|recorder| {
            let id = crate::widget::runtime::register(Box::new(ChangingWidget {
                base: BaseWidget::new(WidgetKind::Panel, Rect::new(0, 0, 10, 10), "test"),
                value: "before".to_string(),
            }))
            .expect("register widget");
            let before = recorder.calls().len();
            assert!(crate::widget::runtime::dispatch_event(id, &Event::KeyDown((0, 0))));
            let calls = recorder.calls();
            assert!(
                matches!(
                    &calls[before..],
                    [Call::Node(node_id, state), Call::Value(first), Call::State(second), Call::Value(third)]
                        if *node_id == id && *first == id && *second == id && *third == id
                            && state.value == "updated" && !state.enabled
                ),
                "{:?}",
                &calls[before..]
            );
            #[cfg(not(alloc_frugal))]
            assert!(matches!(&calls[before], Call::Node(_, state) if state.children == vec![42]));
            crate::widget::runtime::unregister(id);
        });
    }

    #[test]
    fn destroyed_or_unwound_mutations_discard_pending_notifications() {
        use crate::core::Rect;
        use crate::widget::base_widgets::checkbox::CheckBox;

        with_recording(|recorder| {
            let id =
                crate::widget::runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                    .expect("register checkbox");
            crate::widget::runtime::with_widget_mut(id, |widget| {
                widget.set_enabled(false);
                #[cfg(not(alloc_frugal))]
                widget.add_child(42);
                assert!(crate::widget::runtime::unregister(id));
                submit_state_changed(id);
            })
            .expect("drive checkbox");
            assert!(!PENDING_CHANGES.with(|pending| pending.borrow().contains_key(&id)));
            assert!(!PENDING_STRUCTURE.with(|pending| pending.borrow().contains(&id)));

            crate::widget::runtime::register_with_id(
                Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))),
                id,
            )
            .expect("reuse id");
            let before = recorder.calls().len();
            crate::widget::runtime::with_widget_mut(id, |_| ()).expect("drive replacement");
            assert_eq!(recorder.calls().len(), before);
            assert!(crate::widget::runtime::unregister(id));

            let id =
                crate::widget::runtime::register(Box::new(CheckBox::new(Rect::new(0, 0, 10, 10))))
                    .expect("register checkbox");
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::widget::runtime::with_widget_mut(id, |widget| {
                    widget.set_enabled(false);
                    #[cfg(not(alloc_frugal))]
                    widget.add_child(42);
                    panic!("exercise unwind cleanup");
                });
            }));
            assert!(result.is_err());
            assert!(!PENDING_CHANGES.with(|pending| pending.borrow().contains_key(&id)));
            assert!(!PENDING_STRUCTURE.with(|pending| pending.borrow().contains(&id)));
        });
    }

    /// D09-A11Y-02: every field of the derived state crosses the bridge boundary intact.
    ///
    /// The old `submit_mounted` sent only `state.label`, so role, description, enabled, focused,
    /// selected, expanded, value, checked, mixed and children were all lost. This asserts each one
    /// individually against the substitute, which is the "observable assertion" the defect asks
    /// for — not a claim that a function was called.
    #[test]
    fn mounting_submits_every_derived_field() {
        with_recording(|recorder| {
            let state = A11yState {
                role: A11yRole::CheckBox,
                label: "Subscribe".to_string(),
                description: "Toggles the newsletter".to_string(),
                enabled: false,
                focused: true,
                selected: true,
                expanded: true,
                value: "on".to_string(),
                checked: Some(true),
                mixed: true,
                children: vec![11, 12, 13],
            };
            submit_mounted(21, &state);

            let submitted = recorder
                .calls()
                .into_iter()
                .find_map(|call| match call {
                    Call::Node(21, recorded) => Some(recorded),
                    _ => None,
                })
                .expect("the full node state must have been submitted");
            assert_eq!(submitted.role, A11yRole::CheckBox, "role crossed the boundary");
            assert_eq!(submitted.label, "Subscribe", "label crossed the boundary");
            assert_eq!(
                submitted.description, "Toggles the newsletter",
                "description crossed the boundary"
            );
            assert!(!submitted.enabled, "enabled crossed the boundary");
            assert!(submitted.focused, "focused crossed the boundary");
            assert!(submitted.selected, "selected crossed the boundary");
            assert!(submitted.expanded, "expanded crossed the boundary");
            assert_eq!(submitted.value, "on", "value crossed the boundary");
            assert_eq!(submitted.checked, Some(true), "checked crossed the boundary");
            assert!(submitted.mixed, "mixed crossed the boundary");
            assert_eq!(submitted.children, vec![11, 12, 13], "children crossed the boundary");
        });
    }

    /// Unmounting reports the removal, paired with the mount.
    ///
    /// D09-A11Y-03: the removal must be an explicit `unregister_node`, not a name blanked to "".
    /// A blanked name is exactly what left the map entry behind for the life of the process.
    #[test]
    fn unmounting_submits_the_removal() {
        with_recording(|recorder| {
            submit_unmounted(9);
            assert_eq!(recorder.calls(), vec![Call::Unregister(9), Call::State(9)]);
        });
    }

    /// The remaining submit points each reach the bridge, so none is a function that does nothing.
    #[test]
    fn every_submit_point_reaches_the_bridge() {
        with_recording(|recorder| {
            submit_geometry_changed(1);
            submit_state_changed(2);
            submit_semantic_changed(3);
            submit_value_changed(4);
            submit_focus_changed(5);
            assert_eq!(
                recorder.calls(),
                vec![
                    Call::State(1),
                    Call::State(2),
                    Call::State(3),
                    Call::Value(4),
                    Call::Focus(5),
                ]
            );
        });
    }

    /// D09-A11Y-02 and D09-A11Y-03, end to end through one bridge that keeps a real store.
    ///
    /// A `Storing` substitute that models the tree like the platform bridges do proves the pump
    /// twice over: after a mount the store holds the full state (role, value, checked) and not just
    /// the name, and after an unmount the store is back to empty rather than holding a blanked
    /// entry — so repeated cycles cannot grow it.
    #[test]
    fn the_submit_pump_round_trips_full_state_and_removes_on_unmount() {
        use std::collections::HashMap as StdHashMap;
        use std::sync::Mutex as StdMutex;

        struct Storing {
            nodes: StdMutex<StdHashMap<ObjectId, A11yState>>,
        }
        impl AccessibilityBridge for Storing {
            fn set_accessibility_name(&self, _id: ObjectId, _name: &str) {}
            fn accessibility_name(&self, _id: ObjectId) -> Option<String> {
                None
            }
            fn notify_name_changed(&self, _id: ObjectId) {}
            fn notify_value_changed(&self, _id: ObjectId) {}
            fn notify_state_changed(&self, _id: ObjectId) {}
            fn notify_focus_changed(&self, _id: ObjectId) {}
            fn submit_node_state(&self, id: ObjectId, state: &A11yState) {
                self.nodes.lock().expect("not poisoned").insert(id, state.clone());
            }
            fn node_state(&self, id: ObjectId) -> Option<A11yState> {
                self.nodes.lock().expect("not poisoned").get(&id).cloned()
            }
            fn unregister_node(&self, id: ObjectId) {
                self.nodes.lock().expect("not poisoned").remove(&id);
            }
            fn node_count(&self) -> usize {
                self.nodes.lock().expect("not poisoned").len()
            }
        }

        let bridge: &'static Storing =
            Box::leak(Box::new(Storing { nodes: StdMutex::new(StdHashMap::new()) }));
        let had = install_bridge(bridge);
        assert!(!had, "no bridge should have been installed before this test");

        let baseline = bridge.node_count();
        assert_eq!(baseline, 0, "a fresh store is empty");

        for cycle in 0..3u64 {
            let id = 100 + cycle;
            let state = A11yState {
                role: A11yRole::Slider,
                label: String::new(),
                value: "42".to_string(),
                ..A11yState::default()
            };
            submit_mounted(id, &state);
            let stored = bridge.node_state(id).expect("the node must be readable after mount");
            assert_eq!(stored.role, A11yRole::Slider, "role survived cycle {cycle}");
            assert_eq!(stored.value, "42", "value survived cycle {cycle}");
            assert_eq!(bridge.node_count(), baseline + 1, "one live node in cycle {cycle}");

            submit_unmounted(id);
            assert!(bridge.node_state(id).is_none(), "the node is gone after unmount");
            assert_eq!(
                bridge.node_count(),
                baseline,
                "the store returns to baseline after cycle {cycle}"
            );
        }

        let removed = uninstall_bridge();
        assert!(removed, "the substitute must be removable, or it leaks into the next test");
    }

    /// With no bridge installed every submit point is a no-op that does not panic — the
    /// `mini`/`embedded` case, where there is no bridge to report to.
    ///
    /// BLUE24 §6 criterion 5. The assertion is the absence of a panic *and* the honest answer that
    /// nothing happened: a submit path that fabricated success would be indistinguishable from one
    /// that worked.
    #[test]
    fn without_a_bridge_every_submit_point_is_a_no_op() {
        let _ = uninstall_bridge();
        let state = A11yState { role: A11yRole::Label, ..A11yState::default() };
        submit_mounted(11, &state);
        submit_unmounted(11);
        submit_geometry_changed(11);
        submit_state_changed(11);
        submit_semantic_changed(11);
        submit_value_changed(11);
        submit_focus_changed(11);
        submit_text_inserted(11, 0, "a");
        submit_text_removed(11, 0, 1);
        submit_caret_moved(11, 1);
        assert!(!perform_accessible_action(11, AccessibleAction::Click));
        // Reaching here without a panic is the assertion; there is no bridge to have recorded to.
    }

    struct RecordingActions {
        calls: std::sync::Mutex<Vec<(ObjectId, AccessibleAction)>>,
    }

    impl AccessibleActionHandler for RecordingActions {
        fn perform_action(&self, id: ObjectId, action: AccessibleAction) -> bool {
            self.calls.lock().expect("action log").push((id, action));
            true
        }
    }

    #[test]
    fn a_screen_reader_action_reaches_the_installed_handler() {
        static HANDLER: std::sync::OnceLock<RecordingActions> = std::sync::OnceLock::new();
        let handler =
            HANDLER.get_or_init(|| RecordingActions { calls: std::sync::Mutex::new(Vec::new()) });
        let _ = install_action_handler(handler);
        assert!(perform_accessible_action(7, AccessibleAction::Click));
        assert!(perform_accessible_action(7, AccessibleAction::Increment));
        let calls = handler.calls.lock().expect("action log");
        assert_eq!(calls[0], (7, AccessibleAction::Click));
        assert_eq!(calls[1], (7, AccessibleAction::Increment));
        drop(calls);
        let _ = uninstall_action_handler();
    }
}
