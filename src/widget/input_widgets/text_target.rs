// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Shared queue between a text host and an attached input companion (W25-28/W25-29).
//!
//! An emoji picker or an on-screen keyboard emits its choices through a signal, while the text
//! host owns the caret the chosen text must be inserted at. The companion writes the edit into
//! the host's queue and wakes the host through its redraw signal; the host drains the queue on its
//! next paint or event, so insertion goes through the host's own editing path (caret, selection,
//! undo, `text_changed`) instead of a second copy of it.

use crate::compat::{lock, Arc, Mutex, String, Vec};
use crate::signal::GenericSignal;

/// One edit a companion asked its attached text host to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TextTargetEdit {
    /// Insert `text` at the host's caret.
    Insert(String),
    /// Delete the character before the host's caret.
    Backspace,
    /// Commit the host's Enter action.
    Enter,
}

/// The shared edit queue an attached host and companion both hold.
pub(crate) type TextTargetQueue = Arc<Mutex<Vec<TextTargetEdit>>>;

/// The host-side handle returned by [`TextTargetBinding`].
#[derive(Clone)]
pub(crate) struct TextTargetBinding {
    /// The queue the companion pushes edits into.
    pub(crate) queue: TextTargetQueue,
    /// The host's paint wake-up signal.
    pub(crate) redraw: GenericSignal,
}

/// Creates an empty edit queue.
pub(crate) fn new_queue() -> TextTargetQueue {
    Arc::new(Mutex::new(Vec::new()))
}

/// Appends one edit to `queue`.
pub(crate) fn push(queue: &TextTargetQueue, edit: TextTargetEdit) {
    lock(queue).push(edit);
}

/// Takes every edit currently queued, oldest first.
pub(crate) fn take(queue: &TextTargetQueue) -> Vec<TextTargetEdit> {
    core::mem::take(&mut *lock(queue))
}
